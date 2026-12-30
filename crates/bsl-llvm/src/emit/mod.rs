//! Deterministic textual LLVM IR emission for the core AIR subset.
//!
//! The emitter targets LLVM 18+ opaque-pointer textual IR. Every AIR function
//! becomes an `extern "C"`-compatible native entry
//! `@bsl_fn_m{module}_f{func}(ptr %rt, ptr %args, i32 %argc, ptr %out)` with
//! a shadow-frame slot array, static `FrameDesc`, prologue parameter binding,
//! helper calls from `bsl-abi`, status-based exception routing, and explicit
//! GC safepoints.

mod consts;
mod decls;
mod entry;
mod function;
mod scan;

use std::collections::HashMap;
use std::fmt::Display;

use bsl_ir::{AirModule, FuncId, GlobalId};
use bsl_semantics::{ExportId, ExportKind, LinkedProgram, ModuleId, SymbolId};

use self::entry::{emit_main_ir, emit_main_ir_with_mode, MainMode};
use self::scan::emit_module;

const TOO_MANY_ARGS_MESSAGE: &str = "Слишком много фактических параметров";
const NOT_ENOUGH_ARGS_MESSAGE: &str = "Недостаточно фактических параметров";
const UNREACHABLE_MESSAGE: &str = "Достигнута недостижимая инструкция";

/// Supported AOT targets (M4a: Windows x64 MSVC and Linux x64 GNU).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AotTarget {
    WindowsX64Msvc,
    LinuxX64Gnu,
}

impl AotTarget {
    /// Host target for the current build platform.
    pub fn host() -> Self {
        if cfg!(windows) {
            Self::WindowsX64Msvc
        } else {
            // cfg!(target_os) is a constant, so asserting it here would trip
            // clippy::assertions_on_constants; unsupported hosts surface at
            // toolchain discovery instead.
            Self::LinuxX64Gnu
        }
    }

    /// LLVM target triple emitted in module headers.
    pub fn triple(self) -> &'static str {
        match self {
            Self::WindowsX64Msvc => "x86_64-pc-windows-msvc",
            Self::LinuxX64Gnu => "x86_64-unknown-linux-gnu",
        }
    }
}

/// Precomputed line-start index for source-position lookups during emission.
struct SourceLines<'a> {
    source: &'a str,
    starts: Vec<usize>,
}

impl<'a> SourceLines<'a> {
    fn new(source: &'a str) -> Self {
        let mut starts = vec![0usize];
        for (index, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(index + 1);
            }
        }
        Self { source, starts }
    }

    fn len(&self) -> usize {
        self.source.len()
    }

    /// Computes the 1-based line number and source line text for a byte offset.
    fn line_at(&self, offset: usize) -> (u32, String) {
        let bytes = self.source.as_bytes();
        let offset = offset.min(bytes.len());
        let line_index = self
            .starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1);
        let line_start = self.starts.get(line_index).copied().unwrap_or(0);
        let line_end = self
            .starts
            .get(line_index + 1)
            .map(|&next| next.saturating_sub(1))
            .unwrap_or(bytes.len());
        let mut line_text =
            String::from_utf8_lossy(&bytes[line_start..line_end.min(bytes.len())]).into_owned();
        if line_text.ends_with('\r') {
            line_text.pop();
        }
        ((line_index + 1) as u32, line_text)
    }
}

/// Errors produced by the LLVM emitter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlvmError {
    /// Statically unsupported AIR instruction or construct for this backend.
    Unsupported(String),
    /// Malformed input module/program or unresolved static reference.
    InvalidProgram(String),
}

impl Display for LlvmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(message) => write!(f, "unsupported AIR: {message}"),
            Self::InvalidProgram(message) => write!(f, "invalid AIR program: {message}"),
        }
    }
}

impl std::error::Error for LlvmError {}

/// One emitted LLVM module with deterministic metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlvmModule {
    pub module_id: ModuleId,
    pub name: String,
    pub file: String,
    pub ir: String,
    pub global_count: usize,
    pub entry_symbol: Option<String>,
}

/// Metadata for one emitted native function symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlvmSymbol {
    pub module_id: ModuleId,
    pub func_id: FuncId,
    pub symbol: String,
    pub air_name: String,
    pub is_entry: bool,
}

/// Result of emitting all core AIR modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlvmProgram {
    pub target: AotTarget,
    pub modules: Vec<LlvmModule>,
    /// Textual LLVM IR for the generated `main.ll` entry point: creates the
    /// runtime, registers module entries, ensures modules `0..N` in order,
    /// flushes output, prints uncaught exceptions/internal errors, frees the
    /// runtime and returns exit code 0/1/2.
    pub main_ir: String,
    pub symbols: Vec<LlvmSymbol>,
}

/// Emits deterministic textual LLVM IR for the core AIR subset.
///
/// `modules` must align one-to-one with `program.modules` (as produced by
/// `bsl_ir::lower_program`). Unsupported AIR instructions are rejected with
/// [`LlvmError::Unsupported`] before any IR for the offending module is
/// returned.
pub fn emit_program_core(
    program: &LinkedProgram,
    modules: &[AirModule],
    target: AotTarget,
) -> Result<LlvmProgram, LlvmError> {
    emit_program_core_impl(program, modules, target, None, &[])
}

fn emit_program_core_impl(
    program: &LinkedProgram,
    modules: &[AirModule],
    target: AotTarget,
    script_path: Option<&str>,
    sources: &[Option<&str>],
) -> Result<LlvmProgram, LlvmError> {
    let (emitted_modules, _) = emit_program_modules(program, modules, target, sources)?;
    let main_ir = match script_path {
        Some(script_path) => emit_main_ir_with_mode(
            target,
            modules,
            &emitted_modules,
            MainMode::WithPath(script_path),
        )?,
        None => emit_main_ir(target, modules, &emitted_modules)?,
    };
    Ok(assemble_program(target, emitted_modules, main_ir))
}

/// Emits deterministic textual LLVM IR for the core AIR subset with script
/// path metadata set before module initialization.
pub fn emit_program_core_with_script_path(
    program: &LinkedProgram,
    modules: &[AirModule],
    target: AotTarget,
    script_path: &str,
) -> Result<LlvmProgram, LlvmError> {
    emit_program_core_impl(program, modules, target, Some(script_path), &[])
}

/// Emits deterministic textual LLVM IR with script path metadata and module
/// source texts used to attach raise locations to explicit `Raise` terms.
pub fn emit_program_core_with_script_path_and_sources(
    program: &LinkedProgram,
    modules: &[AirModule],
    target: AotTarget,
    script_path: &str,
    sources: &[Option<&str>],
) -> Result<LlvmProgram, LlvmError> {
    emit_program_core_impl(program, modules, target, Some(script_path), sources)
}

/// Emits deterministic textual LLVM IR for static AOT test mode.
///
/// The generated `main` sets script path metadata, initializes all modules,
/// and invokes `bsl_run_test_module` with the export table of `entry_module`.
pub fn emit_test_program_core(
    program: &LinkedProgram,
    modules: &[AirModule],
    target: AotTarget,
    entry_module: ModuleId,
    script_path: &str,
) -> Result<LlvmProgram, LlvmError> {
    emit_test_program_core_with_sources(program, modules, target, entry_module, script_path, &[])
}

/// Emits deterministic textual LLVM IR for static AOT test mode with module
/// source texts used for raise location descriptions.
pub fn emit_test_program_core_with_sources(
    program: &LinkedProgram,
    modules: &[AirModule],
    target: AotTarget,
    entry_module: ModuleId,
    script_path: &str,
    sources: &[Option<&str>],
) -> Result<LlvmProgram, LlvmError> {
    let (emitted_modules, index) = emit_program_modules(program, modules, target, sources)?;
    let test_exports = resolve_test_exports(program, modules, &index, entry_module)?;
    let main_ir = emit_main_ir_with_mode(
        target,
        modules,
        &emitted_modules,
        MainMode::Test {
            script_path,
            exports: &test_exports,
        },
    )?;
    Ok(assemble_program(target, emitted_modules, main_ir))
}

fn validate_program_modules(
    program: &LinkedProgram,
    modules: &[AirModule],
) -> Result<(), LlvmError> {
    if modules.len() != program.modules.len() {
        return Err(LlvmError::InvalidProgram(format!(
            "module count mismatch: input has {} modules, linked program has {}",
            modules.len(),
            program.modules.len()
        )));
    }
    for (index, module) in modules.iter().enumerate() {
        let expected = index as ModuleId;
        if let Some(id) = module.module_id {
            if id != expected {
                return Err(LlvmError::InvalidProgram(format!(
                    "module id {} does not match its index {} in module '{}'",
                    id, index, module.name
                )));
            }
        }
        module.validate().map_err(|errors| {
            let messages: Vec<String> = errors
                .iter()
                .map(|error| format!("{}: {}", error.code, error.message))
                .collect();
            LlvmError::InvalidProgram(format!(
                "invalid AIR in module '{}': {}",
                module.name,
                messages.join("; ")
            ))
        })?;
    }
    Ok(())
}

fn emit_program_modules(
    program: &LinkedProgram,
    modules: &[AirModule],
    target: AotTarget,
    sources: &[Option<&str>],
) -> Result<(Vec<EmittedModule>, ProgramIndex), LlvmError> {
    validate_program_modules(program, modules)?;
    let index = ProgramIndex::new(program, modules);
    let mut emitted_modules = Vec::with_capacity(modules.len());
    for (module_index, module) in modules.iter().enumerate() {
        let module_id = module_index as ModuleId;
        let source = sources.get(module_index).and_then(|source| *source);
        let emitted = emit_module(program, modules, &index, module_id, module, target, source)?;
        emitted_modules.push(emitted);
    }
    Ok((emitted_modules, index))
}

fn assemble_program(
    target: AotTarget,
    emitted_modules: Vec<EmittedModule>,
    main_ir: String,
) -> LlvmProgram {
    let mut modules_meta = Vec::with_capacity(emitted_modules.len());
    let mut symbols = Vec::new();
    for emitted in emitted_modules {
        modules_meta.push(emitted.module);
        symbols.extend(emitted.symbols);
    }
    LlvmProgram {
        target,
        modules: modules_meta,
        main_ir,
        symbols,
    }
}

struct TestExport {
    name: String,
    function_symbol: String,
}

fn resolve_test_exports(
    program: &LinkedProgram,
    modules: &[AirModule],
    index: &ProgramIndex,
    entry_module: ModuleId,
) -> Result<Vec<TestExport>, LlvmError> {
    let module = modules.get(entry_module as usize).ok_or_else(|| {
        LlvmError::InvalidProgram(format!(
            "test entry module id {entry_module} is out of range ({} modules)",
            modules.len()
        ))
    })?;
    let module_exports = program.module_exports(entry_module).ok_or_else(|| {
        LlvmError::InvalidProgram(format!(
            "test entry module '{}' (id {entry_module}) has no export metadata",
            module.name
        ))
    })?;
    let mut methods = Vec::new();
    let mut seen_names: HashMap<String, String> = HashMap::new();
    for export in &module_exports.exports {
        if export.module != entry_module || export.kind != ExportKind::Method {
            continue;
        }
        let lower = export.name.to_lowercase();
        if let Some(previous) = seen_names.insert(lower, export.name.clone()) {
            return Err(LlvmError::InvalidProgram(format!(
                "module '{}' (id {entry_module}) has duplicate exported method name '{}' (case-insensitive with '{}')",
                module.name, export.name, previous
            )));
        }
        methods.push(export);
    }
    let mut result = Vec::with_capacity(methods.len());
    for export in methods {
        let symbol = export.target_symbol.ok_or_else(|| {
            LlvmError::InvalidProgram(format!(
                "exported method '{}' in module '{}' (id {entry_module}) has no resolved target symbol",
                export.name, module.name
            ))
        })?;
        let func_id = index
            .function_for_symbol(entry_module, symbol)
            .ok_or_else(|| {
                LlvmError::InvalidProgram(format!(
                    "exported method '{}' in module '{}' (id {entry_module}) target symbol {symbol} does not resolve to a function",
                    export.name, module.name
                ))
            })?;
        result.push(TestExport {
            name: export.name.clone(),
            function_symbol: function_symbol(entry_module, func_id),
        });
    }
    Ok(result)
}

struct EmittedModule {
    module: LlvmModule,
    symbols: Vec<LlvmSymbol>,
}

fn function_symbol(module_id: ModuleId, func_id: FuncId) -> String {
    format!("bsl_fn_m{module_id}_f{func_id}")
}

struct ProgramIndex {
    function_symbols: Vec<HashMap<SymbolId, FuncId>>,
    export_functions: HashMap<(ModuleId, ExportId), FuncId>,
    export_globals: HashMap<(ModuleId, ExportId), GlobalId>,
}

impl ProgramIndex {
    fn new(program: &LinkedProgram, modules: &[AirModule]) -> Self {
        let mut function_symbols = Vec::with_capacity(modules.len());
        for module in modules {
            let mut map = HashMap::new();
            for function in &module.functions {
                if let Some(symbol) = function.symbol {
                    map.entry(symbol).or_insert(function.id);
                }
            }
            function_symbols.push(map);
        }
        let mut export_functions = HashMap::new();
        let mut export_globals = HashMap::new();
        for module_index in 0..modules.len() {
            let module_id = module_index as ModuleId;
            let Some(exports) = program.module_exports(module_id) else {
                continue;
            };
            for export in &exports.exports {
                if export.module != module_id {
                    continue;
                }
                let Some(symbol) = export.target_symbol else {
                    continue;
                };
                match export.kind {
                    ExportKind::Method => {
                        if let Some(&func_id) = function_symbols[module_index].get(&symbol) {
                            export_functions.insert((module_id, export.id), func_id);
                        }
                    }
                    ExportKind::Var => {
                        if let Some(global_id) = modules[module_index]
                            .globals
                            .iter()
                            .position(|global| global.symbol == symbol)
                        {
                            export_globals.insert((module_id, export.id), global_id as GlobalId);
                        }
                    }
                }
            }
        }
        Self {
            function_symbols,
            export_functions,
            export_globals,
        }
    }

    fn function_for_symbol(&self, module_id: ModuleId, symbol: SymbolId) -> Option<FuncId> {
        self.function_symbols
            .get(module_id as usize)?
            .get(&symbol)
            .copied()
    }

    fn resolve_imported_function(
        &self,
        program: &LinkedProgram,
        modules: &[AirModule],
        module_id: ModuleId,
        export: ExportId,
        name: &str,
    ) -> Result<FuncId, LlvmError> {
        let Some(module) = modules.get(module_id as usize) else {
            return Err(LlvmError::InvalidProgram(format!(
                "imported call references module id {module_id} out of range"
            )));
        };
        let export_info = program
            .module_exports(module_id)
            .and_then(|exports| {
                exports
                    .exports
                    .iter()
                    .find(|item| item.id == export && item.module == module_id)
            })
            .ok_or_else(|| {
                LlvmError::InvalidProgram(format!(
                    "module '{}' has no export id {} for imported function '{}'",
                    module.name, export.0, name
                ))
            })?;
        if export_info.kind != ExportKind::Method {
            return Err(LlvmError::InvalidProgram(format!(
                "module '{}' export '{}' (id {}) referenced as function '{}' is not a method export",
                module.name, export_info.name, export.0, name
            )));
        }
        if let Some(&func_id) = self.export_functions.get(&(module_id, export)) {
            return Ok(func_id);
        }
        Err(LlvmError::InvalidProgram(format!(
            "module '{}' export '{}' (id {}, referenced as '{}') does not resolve to a function",
            module.name, export_info.name, export.0, name
        )))
    }

    fn resolve_imported_global(
        &self,
        program: &LinkedProgram,
        modules: &[AirModule],
        module_id: ModuleId,
        export: ExportId,
        name: &str,
    ) -> Result<GlobalId, LlvmError> {
        let Some(module) = modules.get(module_id as usize) else {
            return Err(LlvmError::InvalidProgram(format!(
                "imported variable references module id {module_id} out of range"
            )));
        };
        let export_info = program
            .module_exports(module_id)
            .and_then(|exports| {
                exports
                    .exports
                    .iter()
                    .find(|item| item.id == export && item.module == module_id)
            })
            .ok_or_else(|| {
                LlvmError::InvalidProgram(format!(
                    "module '{}' has no export id {} for imported variable '{}'",
                    module.name, export.0, name
                ))
            })?;
        if export_info.kind != ExportKind::Var {
            return Err(LlvmError::InvalidProgram(format!(
                "module '{}' export '{}' (id {}) referenced as variable '{}' is not a variable export",
                module.name, export_info.name, export.0, name
            )));
        }
        if let Some(&global_id) = self.export_globals.get(&(module_id, export)) {
            return Ok(global_id);
        }
        Err(LlvmError::InvalidProgram(format!(
            "module '{}' export '{}' (id {}, referenced as '{}') does not resolve to a global",
            module.name, export_info.name, export.0, name
        )))
    }
}
