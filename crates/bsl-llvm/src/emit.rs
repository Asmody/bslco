//! Deterministic textual LLVM IR emission for the core AIR subset.
//!
//! The emitter targets LLVM 18+ opaque-pointer textual IR. Every AIR function
//! becomes an `extern "C"`-compatible native entry
//! `@bsl_fn_m{module}_f{func}(ptr %rt, ptr %args, i32 %argc, ptr %out)` with
//! a shadow-frame slot array, static `FrameDesc`, prologue parameter binding,
//! helper calls from `bsl-abi`, status-based exception routing, and explicit
//! GC safepoints.

use std::collections::HashMap;
use std::rc::Rc;
use std::fmt::Display;
use std::fmt::Write as _;

use bsl_abi::helpers::{
    ENSURE_MODULE, RT_FLUSH_OUTPUT, RT_FREE, RT_NEW, RT_PRINT_EXCEPTION, RT_REGISTER_MODULE,
    RT_SET_SCRIPT_PATH, RUN_TEST_MODULE,
};
use bsl_abi::{AbiType, AOT_VM_ONLY_GLOBALS, AotBinaryOp, AotUnaryOp, HelperSpec, HELPERS};
use bsl_ir::{
    AirBlock, AirCallTarget, AirConst, AirFunction, AirInstr, AirModule, AirNewType, AirOp,
    AirTerminator, BlockId, FuncId, GlobalId, SlotRef, ValueId,
};
use bsl_semantics::{ExportId, ExportKind, LinkedProgram, ModuleId, SymbolId};
use bsl_syntax::{BinaryOp, UnaryOp};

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
            debug_assert!(cfg!(target_os = "linux"));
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
    emit_test_program_core_with_sources(
        program,
        modules,
        target,
        entry_module,
        script_path,
        &[],
    )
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

struct StringPool {
    module_id: ModuleId,
    names: HashMap<String, Rc<str>>,
    definitions: Vec<(Rc<str>, Vec<u8>)>,
}

impl StringPool {
    fn new(module_id: ModuleId) -> Self {
        Self {
            module_id,
            names: HashMap::new(),
            definitions: Vec::new(),
        }
    }

    fn intern(&mut self, text: &str) -> Rc<str> {
        if let Some(name) = self.names.get(text) {
            return name.clone();
        }
        let raw = format!("bsl.str.m{}.{}", self.module_id, self.definitions.len());
        let name: Rc<str> = Rc::from(raw.as_str());
        self.names.insert(text.to_string(), name.clone());
        self.definitions
            .push((name.clone(), text.as_bytes().to_vec()));
        name
    }

    fn symbol(&self, text: &str) -> Rc<str> {
        self.names
            .get(text)
            .cloned()
            .unwrap_or_else(|| panic!("string literal was not interned: {text:?}"))
    }

    fn render_into(&self, out: &mut String) {
        for (name, bytes) in &self.definitions {
            out.push('@');
            out.push_str(name);
            out.push_str(" = private unnamed_addr constant [");
            out.push_str(&(bytes.len() + 1).to_string());
            out.push_str(" x i8] c\"");
            escape_ir_bytes_into(bytes, out);
            out.push_str("\\00\", align 1\n");
        }
    }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

fn push_hex(out: &mut String, byte: u8) {
    out.push('\\');
    out.push(HEX[(byte >> 4) as usize] as char);
    out.push(HEX[(byte & 0x0f) as usize] as char);
}

fn escape_ir_bytes_into(bytes: &[u8], out: &mut String) {
    for &byte in bytes {
        match byte {
            b'"' | b'\\' => push_hex(out, byte),
            0x20..=0x7e => out.push(byte as char),
            _ => push_hex(out, byte),
        }
    }
}

fn escape_ir_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    escape_ir_bytes_into(bytes, &mut out);
    out
}

fn abi_llvm_type(ty: AbiType) -> &'static str {
    match ty {
        AbiType::Void => "void",
        AbiType::Status | AbiType::U32 => "i32",
        AbiType::PtrMutRt
        | AbiType::PtrConstValue
        | AbiType::PtrMutValue
        | AbiType::PtrConstU8
        | AbiType::PtrMutI32
        | AbiType::PtrConstFrameDesc
        | AbiType::PtrConstNativeExport
        | AbiType::NativeEntry => "ptr",
    }
}

fn helper_declaration(spec: &HelperSpec) -> String {
    let params: Vec<&str> = spec
        .params
        .iter()
        .map(|param| abi_llvm_type(param.ty))
        .collect();
    format!(
        "declare {} @{}({})",
        abi_llvm_type(spec.ret),
        spec.name,
        params.join(", ")
    )
}

#[derive(Clone, Copy)]
enum MainMode<'a> {
    Normal,
    WithPath(&'a str),
    Test {
        script_path: &'a str,
        exports: &'a [TestExport],
    },
}

impl<'a> MainMode<'a> {
    fn script_path(self) -> Option<&'a str> {
        match self {
            Self::Normal => None,
            Self::WithPath(path) => Some(path),
            Self::Test { script_path, .. } => Some(script_path),
        }
    }

    fn is_test(self) -> bool {
        matches!(self, Self::Test { .. })
    }
}

fn emit_main_ir(
    target: AotTarget,
    modules: &[AirModule],
    emitted_modules: &[EmittedModule],
) -> Result<String, LlvmError> {
    emit_main_ir_with_mode(target, modules, emitted_modules, MainMode::Normal)
}

fn emit_main_ir_with_mode(
    target: AotTarget,
    modules: &[AirModule],
    emitted_modules: &[EmittedModule],
    mode: MainMode<'_>,
) -> Result<String, LlvmError> {
    let mut entries: Vec<(String, usize)> = Vec::with_capacity(emitted_modules.len());
    for (module_index, emitted) in emitted_modules.iter().enumerate() {
        let meta = &emitted.module;
        let module_id = module_index as ModuleId;
        let symbol = match &meta.entry_symbol {
            Some(symbol) => symbol.clone(),
            None => {
                // Compatibility for minimal single-function handcrafted AIR
                // fixtures: only a one-function module may omit `$entry`.
                // Real lowered modules always carry `$entry`; malformed
                // multi-function modules are rejected deterministically.
                let functions = modules
                    .get(module_index)
                    .map(|module| module.functions.as_slice())
                    .unwrap_or(&[]);
                match functions {
                    [only] => function_symbol(module_id, only.id),
                    _ => {
                        return Err(LlvmError::InvalidProgram(format!(
                            "module '{}' (id {module_id}) has no entry function named '$entry'",
                            meta.name
                        )));
                    }
                }
            }
        };
        entries.push((symbol, meta.global_count));
    }

    let test_mode = mode.is_test();
    let path = mode.script_path();
    let mut ir = String::new();
    if test_mode {
        writeln!(ir, "; bsl-llvm M4b generated test main").unwrap();
    } else {
        writeln!(ir, "; bsl-llvm M4a generated main").unwrap();
    }
    writeln!(ir, "source_filename = \"main\"").unwrap();
    writeln!(ir, "target triple = \"{}\"", target.triple()).unwrap();
    writeln!(ir).unwrap();
    if test_mode {
        writeln!(ir, "%bsl.NativeExport = type {{ ptr, i32, i32, ptr }}").unwrap();
        writeln!(ir).unwrap();
    }
    writeln!(ir, "; runtime helpers (bsl-abi manifest)").unwrap();
    let mut helper_specs: Vec<&HelperSpec> = vec![
        &RT_NEW,
        &RT_FREE,
        &RT_REGISTER_MODULE,
        &ENSURE_MODULE,
        &RT_FLUSH_OUTPUT,
        &RT_PRINT_EXCEPTION,
    ];
    if path.is_some() {
        helper_specs.push(&RT_SET_SCRIPT_PATH);
    }
    if test_mode {
        helper_specs.push(&RUN_TEST_MODULE);
    }
    for spec in helper_specs {
        writeln!(ir, "{}", helper_declaration(spec)).unwrap();
    }
    if !entries.is_empty() {
        writeln!(ir).unwrap();
        writeln!(ir, "; module entry functions").unwrap();
        for (symbol, _) in &entries {
            writeln!(ir, "declare i32 @{symbol}(ptr, ptr, i32, ptr)").unwrap();
        }
    }
    if let MainMode::Test { exports, .. } = mode {
        let extra_symbols: Vec<&str> = exports
            .iter()
            .map(|export| export.function_symbol.as_str())
            .filter(|symbol| !entries.iter().any(|(entry, _)| entry == symbol))
            .collect();
        if !extra_symbols.is_empty() {
            writeln!(ir).unwrap();
            writeln!(ir, "; test export functions").unwrap();
            let mut declared: Vec<&str> = Vec::new();
            for symbol in extra_symbols {
                if declared.contains(&symbol) {
                    continue;
                }
                declared.push(symbol);
                writeln!(ir, "declare i32 @{symbol}(ptr, ptr, i32, ptr)").unwrap();
            }
        }
    }
    if let Some(script_path) = path {
        if !script_path.is_empty() {
            writeln!(ir).unwrap();
            writeln!(ir, "; script path metadata").unwrap();
            writeln!(
                ir,
                "@bsl.main.script_path = private unnamed_addr constant [{} x i8] c\"{}\", align 1",
                script_path.len(),
                escape_ir_bytes(script_path.as_bytes())
            )
            .unwrap();
        }
    }
    if let MainMode::Test { exports, .. } = mode {
        if !exports.is_empty() {
            writeln!(ir).unwrap();
            writeln!(ir, "; test export table").unwrap();
            for (index, export) in exports.iter().enumerate() {
                if !export.name.is_empty() {
                    writeln!(
                        ir,
                        "@bsl.main.export_name.{index} = private unnamed_addr constant [{} x i8] c\"{}\", align 1",
                        export.name.len(),
                        escape_ir_bytes(export.name.as_bytes())
                    )
                    .unwrap();
                }
            }
            writeln!(
                ir,
                "@bsl.main.exports = private unnamed_addr constant [{} x %bsl.NativeExport] [",
                exports.len()
            )
            .unwrap();
            for (index, export) in exports.iter().enumerate() {
                let (name_ptr, name_len) = if export.name.is_empty() {
                    ("null".to_string(), 0)
                } else {
                    (format!("@bsl.main.export_name.{index}"), export.name.len())
                };
                let comma = if index + 1 < exports.len() { "," } else { "" };
                writeln!(
                    ir,
                    "  %bsl.NativeExport {{ ptr {name_ptr}, i32 {name_len}, i32 0, ptr @{} }}{comma}",
                    export.function_symbol
                )
                .unwrap();
            }
            writeln!(ir, "], align 8").unwrap();
        }
    }
    writeln!(ir).unwrap();
    writeln!(ir, "define i32 @main() {{").unwrap();
    let after_new = if !entries.is_empty() {
        "main.register.0".to_string()
    } else if path.is_some() {
        "main.set_path".to_string()
    } else if test_mode {
        "main.test.run".to_string()
    } else {
        "main.success".to_string()
    };
    writeln!(ir, "entry:").unwrap();
    writeln!(ir, "  %rt = call ptr @bsl_rt_new(i32 {})", entries.len()).unwrap();
    writeln!(ir, "  %rt.null = icmp eq ptr %rt, null").unwrap();
    writeln!(
        ir,
        "  br i1 %rt.null, label %main.no_rt, label %{after_new}"
    )
    .unwrap();

    for (index, (entry, global_count)) in entries.iter().enumerate() {
        let next = if index + 1 < entries.len() {
            format!("main.register.{}", index + 1)
        } else if path.is_some() {
            "main.set_path".to_string()
        } else if test_mode {
            "main.test.run".to_string()
        } else {
            "main.ensure.0".to_string()
        };
        writeln!(ir, "main.register.{index}:").unwrap();
        writeln!(
            ir,
            "  %st.reg.{index} = call i32 @bsl_rt_register_module(ptr %rt, i32 {index}, i32 {global_count}, ptr @{entry})"
        )
        .unwrap();
        writeln!(
            ir,
            "  switch i32 %st.reg.{index}, label %main.exit.internal [ i32 0, label %{next} ]"
        )
        .unwrap();
    }

    if let Some(script_path) = path {
        let (pointer, length) = if script_path.is_empty() {
            ("null".to_string(), 0)
        } else {
            ("@bsl.main.script_path".to_string(), script_path.len())
        };
        let next = if !entries.is_empty() {
            "main.ensure.0".to_string()
        } else if test_mode {
            "main.test.run".to_string()
        } else {
            "main.success".to_string()
        };
        writeln!(ir, "main.set_path:").unwrap();
        writeln!(
            ir,
            "  %st.path = call i32 @bsl_rt_set_script_path(ptr %rt, ptr {pointer}, i32 {length})"
        )
        .unwrap();
        writeln!(
            ir,
            "  switch i32 %st.path, label %main.exit.internal [ i32 0, label %{next} ]"
        )
        .unwrap();
    }

    for index in 0..entries.len() {
        let next = if index + 1 < entries.len() {
            format!("main.ensure.{}", index + 1)
        } else if test_mode {
            "main.test.run".to_string()
        } else {
            "main.success".to_string()
        };
        writeln!(ir, "main.ensure.{index}:").unwrap();
        writeln!(
            ir,
            "  %st.ensure.{index} = call i32 @bsl_ensure_module(ptr %rt, i32 {index})"
        )
        .unwrap();
        writeln!(
            ir,
            "  switch i32 %st.ensure.{index}, label %main.exit.internal [ i32 0, label %{next} i32 1, label %main.exit.bsl ]"
        )
        .unwrap();
    }

    if let MainMode::Test { exports, .. } = mode {
        let (pointer, length) = if exports.is_empty() {
            ("null".to_string(), 0)
        } else {
            ("@bsl.main.exports".to_string(), exports.len())
        };
        writeln!(ir, "main.test.run:").unwrap();
        writeln!(
            ir,
            "  %st.test = call i32 @bsl_run_test_module(ptr %rt, ptr {pointer}, i32 {length})"
        )
        .unwrap();
        writeln!(
            ir,
            "  switch i32 %st.test, label %main.exit.internal [ i32 0, label %main.success i32 1, label %main.exit.bsl i32 2, label %main.exit.internal ]"
        )
        .unwrap();
    }

    writeln!(ir, "main.success:").unwrap();
    writeln!(ir, "  call void @bsl_rt_flush_output(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_free(ptr %rt)").unwrap();
    writeln!(ir, "  ret i32 0").unwrap();
    writeln!(ir, "main.no_rt:").unwrap();
    writeln!(ir, "  ret i32 2").unwrap();
    writeln!(ir, "main.exit.bsl:").unwrap();
    writeln!(ir, "  call void @bsl_rt_print_exception(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_flush_output(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_free(ptr %rt)").unwrap();
    writeln!(ir, "  ret i32 1").unwrap();
    writeln!(ir, "main.exit.internal:").unwrap();
    writeln!(ir, "  call void @bsl_rt_print_exception(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_flush_output(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_free(ptr %rt)").unwrap();
    writeln!(ir, "  ret i32 2").unwrap();
    writeln!(ir, "}}").unwrap();
    Ok(ir)
}

fn sanitize_file_component(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "module".to_string()
    } else {
        trimmed
    }
}

fn sanitize_comment(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch == '\n' || ch == '\r' || ch.is_control() {
                ' '
            } else {
                ch
            }
        })
        .collect()
}

fn module_file_name(module_id: ModuleId, name: &str) -> String {
    format!("module_{}_{}.ll", module_id, sanitize_file_component(name))
}

fn instr_name(instr: &AirInstr) -> &'static str {
    match instr {
        AirInstr::Const { .. } => "Const",
        AirInstr::SlotGet { .. } => "SlotGet",
        AirInstr::SlotSet { .. } => "SlotSet",
        AirInstr::RefMakeSlot { .. } => "RefMakeSlot",
        AirInstr::RefMakeMember { .. } => "RefMakeMember",
        AirInstr::RefMakeIndex { .. } => "RefMakeIndex",
        AirInstr::RefGet { .. } => "RefGet",
        AirInstr::RefSet { .. } => "RefSet",
        AirInstr::This { .. } => "This",
        AirInstr::ToBool { .. } => "ToBool",
        AirInstr::Unary { .. } => "Unary",
        AirInstr::Binary { .. } => "Binary",
        AirInstr::MethodRef { .. } => "MethodRef",
        AirInstr::GlobalFunctionRef { .. } => "GlobalFunctionRef",
        AirInstr::GlobalProperty { .. } => "GlobalProperty",
        AirInstr::ModuleRef { .. } => "ModuleRef",
        AirInstr::ImportedVar { .. } => "ImportedVar",
        AirInstr::ImportedMethodRef { .. } => "ImportedMethodRef",
        AirInstr::MemberGet { .. } => "MemberGet",
        AirInstr::MemberSet { .. } => "MemberSet",
        AirInstr::IndexGet { .. } => "IndexGet",
        AirInstr::IndexSet { .. } => "IndexSet",
        AirInstr::Call { .. } => "Call(Dynamic)",
        AirInstr::New { .. } => "New",
        AirInstr::Execute { .. } => "Execute",
        AirInstr::AddHandler { .. } => "AddHandler",
        AirInstr::RemoveHandler { .. } => "RemoveHandler",
        AirInstr::IteratorCreate { .. } => "IteratorCreate",
        AirInstr::IteratorNext { .. } => "IteratorNext",
        AirInstr::IteratorClose { .. } => "IteratorClose",
        AirInstr::CatchException { .. } => "CatchException",
        AirInstr::EndTry => "EndTry",
    }
}

fn unsupported_construct(instr: &AirInstr) -> String {
    match instr {
        AirInstr::MethodRef { name, .. } => format!("MethodRef '{name}'"),
        AirInstr::GlobalFunctionRef { name, .. } => format!("GlobalFunctionRef '{name}'"),
        AirInstr::ModuleRef { name, .. } => format!("ModuleRef '{name}'"),
        AirInstr::ImportedMethodRef { name, .. } => format!("ImportedMethodRef '{name}'"),
        AirInstr::Execute { .. } => "Execute (Выполнить)".to_string(),
        AirInstr::AddHandler { .. } => "AddHandler (ДобавитьОбработчик)".to_string(),
        AirInstr::RemoveHandler { .. } => "RemoveHandler (УдалитьОбработчик)".to_string(),
        AirInstr::New { .. } => "New(Dynamic)".to_string(),
        other => instr_name(other).to_string(),
    }
}

fn is_reflector_type_name(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "рефлектор" | "reflector"
    )
}

fn unsupported_instruction(
    module: &AirModule,
    function: &AirFunction,
    block_id: BlockId,
    op_index: usize,
    instr: &AirInstr,
) -> LlvmError {
    LlvmError::Unsupported(format!(
        "unsupported AIR instruction {} in module '{}' function '{}' block {} op {} is unavailable in static AOT builds",
        unsupported_construct(instr),
        module.name,
        function.name,
        block_id,
        op_index
    ))
}

fn scan_module(
    program: &LinkedProgram,
    modules: &[AirModule],
    index: &ProgramIndex,
    module_id: ModuleId,
    module: &AirModule,
    source: Option<&SourceLines<'_>>,
    strings: &mut StringPool,
) -> Result<Vec<String>, LlvmError> {
    let mut external_functions: Vec<String> = Vec::new();
    if !module.functions.is_empty() {
        strings.intern(TOO_MANY_ARGS_MESSAGE);
        if module
            .functions
            .iter()
            .any(|function| function.params.iter().any(|param| !param.optional))
        {
            strings.intern(NOT_ENOUGH_ARGS_MESSAGE);
        }
    }
    for function in &module.functions {
        for block in &function.blocks {
            if matches!(block.terminator, AirTerminator::Unreachable) {
                strings.intern(UNREACHABLE_MESSAGE);
            }
            if let AirTerminator::Raise {
                value: Some(_),
                span,
                ..
            } = &block.terminator
            {
                if let Some(source) = source {
                    if span.start <= source.len() {
                        strings.intern(&module.name);
                        let (_, line_text) = source.line_at(span.start);
                        strings.intern(&line_text);
                    }
                }
            }
            for (op_index, op) in block.ops.iter().enumerate() {
                match &op.instr {
                    AirInstr::Const { value, .. } => match value {
                        AirConst::Number(raw) | AirConst::String(raw) | AirConst::Date(raw) => {
                            strings.intern(raw);
                        }
                        AirConst::Undefined
                        | AirConst::Null
                        | AirConst::Bool(_)
                        | AirConst::Omitted => {}
                    },
                    AirInstr::SlotGet { .. }
                    | AirInstr::SlotSet { .. }
                    | AirInstr::RefMakeSlot { .. }
                    | AirInstr::RefMakeIndex { .. }
                    | AirInstr::RefGet { .. }
                    | AirInstr::RefSet { .. }
                    | AirInstr::This { .. }
                    | AirInstr::ToBool { .. }
                    | AirInstr::Unary { .. }
                    | AirInstr::Binary { .. }
                    | AirInstr::ImportedVar { .. }
                    | AirInstr::IndexGet { .. }
                    | AirInstr::IndexSet { .. }
                    | AirInstr::IteratorCreate { .. }
                    | AirInstr::IteratorNext { .. }
                    | AirInstr::IteratorClose { .. }
                    | AirInstr::CatchException { .. }
                    | AirInstr::EndTry => {}
                    AirInstr::RefMakeMember { name, .. }
                    | AirInstr::MemberGet { name, .. }
                    | AirInstr::MemberSet { name, .. }
                    | AirInstr::GlobalProperty { name, .. } => {
                        strings.intern(name);
                    }
                    AirInstr::New { type_ref, .. } => match type_ref {
                        AirNewType::Resolved { name, .. } | AirNewType::Unresolved { name } => {
                            if is_reflector_type_name(name) {
                                return Err(LlvmError::Unsupported(format!(
                                    "unsupported AIR: type '{name}' is unavailable in static AOT builds"
                                )));
                            }
                            strings.intern(name);
                        }
                        AirNewType::Dynamic(_) => {
                            return Err(unsupported_instruction(
                                module,
                                function,
                                block.id,
                                op_index,
                                &op.instr,
                            ));
                        }
                    },
                    AirInstr::Call { target, .. } => match target {
                        AirCallTarget::Method { .. } => {}
                        AirCallTarget::Imported {
                            module: target_module,
                            export,
                            name,
                        } => {
                            let target_func = index.resolve_imported_function(
                                program,
                                modules,
                                *target_module,
                                *export,
                                name,
                            )?;
                            if *target_module != module_id {
                                let symbol = function_symbol(*target_module, target_func);
                                if !external_functions.contains(&symbol) {
                                    external_functions.push(symbol);
                                }
                            }
                        }
                        AirCallTarget::Global { name, .. } => {
                            if AOT_VM_ONLY_GLOBALS.contains(&name.to_lowercase().as_str()) {
                                return Err(LlvmError::Unsupported(format!(
                                    "unsupported AIR: global function '{name}' is unavailable in static AOT builds"
                                )));
                            }
                            strings.intern(name);
                        }
                        AirCallTarget::Dynamic(_) => {}
                    },
                    AirInstr::MethodRef { .. }
                    | AirInstr::GlobalFunctionRef { .. }
                    | AirInstr::ModuleRef { .. }
                    | AirInstr::ImportedMethodRef { .. }
                    | AirInstr::Execute { .. }
                    | AirInstr::AddHandler { .. }
                    | AirInstr::RemoveHandler { .. } => {
                        return Err(unsupported_instruction(
                            module, function, block.id, op_index, &op.instr,
                        ));
                    }
                }
            }
        }
    }
    Ok(external_functions)
}

fn emit_module(
    program: &LinkedProgram,
    modules: &[AirModule],
    index: &ProgramIndex,
    module_id: ModuleId,
    module: &AirModule,
    target: AotTarget,
    source: Option<&str>,
) -> Result<EmittedModule, LlvmError> {
    let mut strings = StringPool::new(module_id);
    let source_lines = source.map(SourceLines::new);
    let source_lines = source_lines.as_ref();
    let external_functions = scan_module(
        program, modules, index, module_id, module, source_lines, &mut strings,
    )?;

    let mut ir = String::new();
    writeln!(ir, "; bsl-llvm M4a core module").unwrap();
    writeln!(
        ir,
        "; module: {} (id {})",
        sanitize_comment(&module.name),
        module_id
    )
    .unwrap();
    writeln!(ir, "source_filename = \"module_{module_id}\"").unwrap();
    writeln!(ir, "target triple = \"{}\"", target.triple()).unwrap();
    writeln!(ir).unwrap();
    writeln!(ir, "%bsl.Value = type {{ i8, [7 x i8], i64 }}").unwrap();
    writeln!(ir, "%bsl.FrameDesc = type {{ i32, i32 }}").unwrap();
    writeln!(ir).unwrap();
    writeln!(ir, "; runtime helpers (bsl-abi manifest)").unwrap();
    for spec in HELPERS {
        writeln!(ir, "{}", helper_declaration(spec)).unwrap();
    }
    if !external_functions.is_empty() {
        writeln!(ir).unwrap();
        writeln!(ir, "; external module functions").unwrap();
        for symbol in &external_functions {
            writeln!(ir, "declare i32 @{symbol}(ptr, ptr, i32, ptr)").unwrap();
        }
    }
    writeln!(ir).unwrap();
    writeln!(ir, "; module constants").unwrap();
    strings.render_into(&mut ir);
    for function in &module.functions {
        let total_slots = function.slots.len() + function.value_count as usize;
        writeln!(
            ir,
            "@bsl.frame.m{module_id}.f{} = private unnamed_addr constant %bsl.FrameDesc {{ i32 {total_slots}, i32 0 }}, align 4",
            function.id
        )
        .unwrap();
    }

    let mut symbols = Vec::with_capacity(module.functions.len());
    let mut entry_symbol = None;
    if !module.functions.is_empty() {
        writeln!(ir).unwrap();
    }
    for (function_index, function) in module.functions.iter().enumerate() {
        if function_index > 0 {
            writeln!(ir).unwrap();
        }
        let symbol = function_symbol(module_id, function.id);
        let is_entry = function.name == "$entry";
        if is_entry && entry_symbol.is_none() {
            entry_symbol = Some(symbol.clone());
        }
        symbols.push(LlvmSymbol {
            module_id,
            func_id: function.id,
            symbol,
            air_name: function.name.clone(),
            is_entry,
        });
        emit_function_into(
            program,
            modules,
            index,
            module_id,
            module,
            function,
            &strings,
            source_lines,
            &mut ir,
        )?;
    }

    Ok(EmittedModule {
        module: LlvmModule {
            module_id,
            name: module.name.clone(),
            file: module_file_name(module_id, &module.name),
            ir,
            global_count: module.globals.len(),
            entry_symbol,
        },
        symbols,
    })
}

fn emit_function_into<'a, 's, 'o>(
    program: &'a LinkedProgram,
    modules: &'a [AirModule],
    index: &'a ProgramIndex,
    module_id: ModuleId,
    module: &'a AirModule,
    function: &'a AirFunction,
    strings: &'a StringPool,
    module_source: Option<&'s SourceLines<'s>>,
    out: &'o mut String,
) -> Result<(), LlvmError> {
    let mut emitter = FunctionEmitter::new(
        program,
        modules,
        index,
        module_id,
        module,
        function,
        strings,
        module_source,
        out,
    );
    emitter.emit()
}

struct FunctionPlan {
    arg_buffer_len: usize,
    needs_flag: bool,
    needs_retval: bool,
    needs_scratch: bool,
    has_return: bool,
    /// True when the function can reach a safepoint (call, back edge, catch
    /// scope) and therefore must register a GC-visible shadow frame.
    needs_frame: bool,
}

fn plan_function(function: &AirFunction) -> FunctionPlan {
    let mut plan = FunctionPlan {
        arg_buffer_len: 0,
        needs_flag: false,
        needs_retval: false,
        needs_scratch: false,
        has_return: false,
        // Module entry functions are invoked directly from the runtime and
        // default-thunk calls can reach a safepoint during prologue binding;
        // both keep a frame even without internal block calls.
        needs_frame: function.name == "$entry"
            || function
                .params
                .iter()
                .any(|param| param.default_thunk.is_some()),
    };
    let mut note_args = |args: &[ValueId]| {
        if args.len() > plan.arg_buffer_len {
            plan.arg_buffer_len = args.len();
        }
    };
    for block in &function.blocks {
        match &block.terminator {
            AirTerminator::Branch {
                then_block,
                else_block,
                ..
            } => {
                plan.needs_flag = true;
                if *then_block <= block.id || *else_block <= block.id {
                    plan.needs_frame = true;
                }
            }
            AirTerminator::Jump(target) => {
                if *target <= block.id {
                    plan.needs_frame = true;
                }
            }
            AirTerminator::Return { .. } => {
                plan.has_return = true;
                plan.needs_retval = true;
            }
            AirTerminator::Raise { value: None, .. } => plan.needs_frame = true,
            _ => {}
        }
        for op in &block.ops {
            match &op.instr {
                AirInstr::ToBool { .. } => plan.needs_flag = true,
                AirInstr::Call { dest, target, args } => {
                    note_args(args);
                    plan.needs_frame = true;
                    if matches!(
                        target,
                        AirCallTarget::Global { .. } | AirCallTarget::Dynamic(_)
                    ) && dest.is_none()
                    {
                        plan.needs_scratch = true;
                    }
                }
                AirInstr::New { args, .. } => {
                    note_args(args);
                    plan.needs_frame = true;
                }
                AirInstr::CatchException { .. } | AirInstr::EndTry => {
                    plan.needs_frame = true;
                }
                AirInstr::ImportedVar { .. } => {
                    plan.needs_frame = true;
                }
                _ => {}
            }
        }
    }
    plan
}

struct FunctionEmitter<'a, 's, 'o> {
    program: &'a LinkedProgram,
    modules: &'a [AirModule],
    index: &'a ProgramIndex,
    module_id: ModuleId,
    module: &'a AirModule,
    function: &'a AirFunction,
    strings: &'a StringPool,
    module_source: Option<&'s SourceLines<'s>>,
    plan: FunctionPlan,
    local_slots: usize,
    alloc_slots: usize,
    out: &'o mut String,
    temp_counter: u32,
    cont_counter: u32,
    last_was_safepoint: bool,
}

impl<'a, 's, 'o> FunctionEmitter<'a, 's, 'o> {
    fn new(
        program: &'a LinkedProgram,
        modules: &'a [AirModule],
        index: &'a ProgramIndex,
        module_id: ModuleId,
        module: &'a AirModule,
        function: &'a AirFunction,
        strings: &'a StringPool,
        module_source: Option<&'s SourceLines<'s>>,
        out: &'o mut String,
    ) -> Self {
        let plan = plan_function(function);
        let local_slots = function.slots.len();
        let total_slots = local_slots + function.value_count as usize;
        let alloc_slots = total_slots.max(1);
        Self {
            program,
            modules,
            index,
            module_id,
            module,
            function,
            strings,
            module_source,
            plan,
            local_slots,
            alloc_slots,
            out,
            temp_counter: 0,
            cont_counter: 0,
            last_was_safepoint: false,
        }
    }

    fn symbol(&self) -> String {
        function_symbol(self.module_id, self.function.id)
    }

    fn frame_desc_symbol(&self) -> String {
        format!("bsl.frame.m{}.f{}", self.module_id, self.function.id)
    }

    fn temp(&mut self, prefix: &str) -> String {
        let name = format!("%{prefix}.{}", self.temp_counter);
        self.temp_counter += 1;
        name
    }

    fn next_cont_label(&mut self) -> String {
        let label = format!("air.cont.{}", self.cont_counter);
        self.cont_counter += 1;
        label
    }

    fn next_label(&mut self, prefix: &str) -> String {
        let label = format!("bsl.{prefix}.{}", self.cont_counter);
        self.cont_counter += 1;
        label
    }

    fn raw_line(&mut self, line: &str) {
        self.out.push_str(line);
        self.out.push('\n');
    }

    fn emit_line(&mut self, line: &str) {
        self.out.push_str("  ");
        self.out.push_str(line);
        self.out.push('\n');
        self.last_was_safepoint = false;
    }

    fn label(&mut self, name: &str) {
        self.out.push_str(name);
        self.out.push_str(":\n");
        self.last_was_safepoint = false;
    }

    fn emit_safepoint(&mut self) {
        if !self.last_was_safepoint {
            self.emit_line("call void @bsl_safepoint(ptr %rt)");
            self.last_was_safepoint = true;
        }
    }

    fn slot_ptr(&mut self, slot_index: usize) -> String {
        let ptr = self.temp("slotp");
        self.emit_line(&format!(
            "{ptr} = getelementptr inbounds %bsl.Value, ptr %slots, i64 {slot_index}"
        ));
        ptr
    }

    fn value_ptr(&mut self, value: ValueId) -> String {
        self.slot_ptr(self.local_slots + value as usize)
    }

    fn store_const(&mut self, ptr: &str, tag: u8, payload: u64) {
        self.emit_line(&format!(
            "store %bsl.Value {}, ptr {ptr}, align 8",
            value_const(tag, payload)
        ));
    }

    fn status_switch(&mut self, status: &str, unwind: Option<BlockId>) -> String {
        let cont = self.next_cont_label();
        let bsl_target = match unwind {
            Some(block) => format!("air.b{block}"),
            None => "bsl.exit.bsl".to_string(),
        };
        self.emit_line(&format!(
            "switch i32 {status}, label %bsl.exit.internal [ i32 0, label %{cont} i32 1, label %{bsl_target} ]"
        ));
        self.label(&cont);
        cont
    }

    fn raise_switch(&mut self, status: &str, unwind: Option<BlockId>) {
        let target = match unwind {
            Some(block) => format!("air.b{block}"),
            None => "bsl.exit.bsl".to_string(),
        };
        self.emit_line(&format!(
            "switch i32 {status}, label %bsl.exit.internal [ i32 1, label %{target} ]"
        ));
    }

    fn emit_status_invoke(
        &mut self,
        callee: &str,
        args: &str,
        unwind: Option<BlockId>,
        safepoint_after: bool,
    ) {
        let status = self.temp("st");
        self.emit_line(&format!("{status} = call i32 {callee}({args})"));
        self.status_switch(&status, unwind);
        // Safepoints are emitted explicitly at function entry, call sites and
        // back edges, matching docs/architecture.md, instead of after every
        // runtime helper. The parameter is kept for call-site readability.
        let _ = safepoint_after;
    }

    fn emit_raise_message(&mut self, message: &str) {
        let symbol = self.strings.symbol(message);
        let status = self.temp("st");
        self.emit_line(&format!(
            "{status} = call i32 @bsl_raise_message(ptr %rt, ptr @{symbol}, i32 {})",
            message.len()
        ));
        self.raise_switch(&status, None);
    }

    fn emit(&mut self) -> Result<(), LlvmError> {
        self.raw_line(&format!(
            "define dso_local i32 @{}(ptr %rt, ptr %args, i32 %argc, ptr %out) {{",
            self.symbol()
        ));
        self.label("entry");
        self.emit_entry_allocas();
        for index in 0..self.alloc_slots {
            let ptr = self.slot_ptr(index);
            self.store_const(&ptr, 0, 0);
        }
        if self.plan.needs_frame {
            let frame_desc = self.frame_desc_symbol();
            self.emit_line(&format!(
                "call void @bsl_frame_push(ptr %rt, ptr %slots, ptr @{frame_desc})"
            ));
        }
        self.emit_prologue_binding();
        for block in &self.function.blocks {
            self.emit_air_block(block)?;
        }
        self.emit_exit_blocks();
        self.raw_line("}");
        Ok(())
    }

    fn emit_entry_allocas(&mut self) {
        self.emit_line(&format!(
            "%slots = alloca [{} x %bsl.Value], align 8",
            self.alloc_slots
        ));
        if self.plan.needs_flag {
            self.emit_line("%bsl.flag = alloca i32, align 4");
        }
        if self.plan.needs_retval {
            self.emit_line("%bsl.retval = alloca %bsl.Value, align 8");
        }
        if self.plan.needs_scratch {
            self.emit_line("%bsl.scratch = alloca %bsl.Value, align 8");
        }
        if self.plan.arg_buffer_len > 0 {
            self.emit_line(&format!(
                "%bsl.args = alloca [{} x %bsl.Value], align 8",
                self.plan.arg_buffer_len
            ));
        }
    }

    fn next_param_label(&self, param_index: usize) -> String {
        if param_index + 1 < self.function.params.len() {
            format!("bsl.bind.{}", param_index + 1)
        } else {
            format!("air.b{}", self.function.entry)
        }
    }

    fn emit_prologue_binding(&mut self) {
        let param_count = self.function.params.len();
        let first_label = if param_count == 0 {
            format!("air.b{}", self.function.entry)
        } else {
            "bsl.bind.0".to_string()
        };
        self.emit_line(&format!(
            "%argc.too_many = icmp ugt i32 %argc, {param_count}"
        ));
        self.emit_line(&format!(
            "br i1 %argc.too_many, label %bsl.bind.too_many, label %{first_label}"
        ));
        self.label("bsl.bind.too_many");
        self.emit_raise_message(TOO_MANY_ARGS_MESSAGE);
        for (param_index, param) in self.function.params.iter().enumerate() {
            self.emit_param_block(param_index, param);
        }
    }

    fn emit_param_block(&mut self, param_index: usize, param: &bsl_ir::AirParam) {
        let next_label = self.next_param_label(param_index);
        let present = format!("bsl.bind.{param_index}.present");
        let omitted = format!("bsl.bind.{param_index}.omitted");
        let missing = format!("bsl.bind.{param_index}.missing");
        let value_label = format!("bsl.bind.{param_index}.value");
        let store_label = format!("bsl.bind.{param_index}.store");
        let refget_label = format!("bsl.bind.{param_index}.refget");
        let default_label = format!("bsl.bind.{param_index}.default");

        self.label(&format!("bsl.bind.{param_index}"));
        let has = self.temp("has");
        self.emit_line(&format!("{has} = icmp ugt i32 %argc, {param_index}"));
        self.emit_line(&format!("br i1 {has}, label %{present}, label %{missing}"));

        self.label(&present);
        let arg_ptr = self.temp("argp");
        self.emit_line(&format!(
            "{arg_ptr} = getelementptr inbounds %bsl.Value, ptr %args, i64 {param_index}"
        ));
        let arg_value = self.temp("argv");
        self.emit_line(&format!(
            "{arg_value} = load %bsl.Value, ptr {arg_ptr}, align 8"
        ));
        let tag = self.temp("tag");
        self.emit_line(&format!("{tag} = extractvalue %bsl.Value {arg_value}, 0"));
        let omitted_flag = self.temp("omitted");
        self.emit_line(&format!("{omitted_flag} = icmp eq i8 {tag}, 10"));
        self.emit_line(&format!(
            "br i1 {omitted_flag}, label %{omitted}, label %{value_label}"
        ));

        self.label(&omitted);
        if param.optional {
            self.emit_line(&format!("br label %{default_label}"));
        } else {
            let slot = self.slot_ptr(param.slot as usize);
            self.store_const(&slot, 0, 0);
            self.emit_line(&format!("br label %{next_label}"));
        }

        self.label(&missing);
        if param.optional {
            self.emit_line(&format!("br label %{default_label}"));
        } else {
            self.emit_raise_message(NOT_ENOUGH_ARGS_MESSAGE);
        }

        self.label(&value_label);
        if param.by_value {
            let is_ref = self.temp("isref");
            self.emit_line(&format!("{is_ref} = icmp eq i8 {tag}, 9"));
            self.emit_line(&format!(
                "br i1 {is_ref}, label %{refget_label}, label %{store_label}"
            ));
        } else {
            let slot = self.slot_ptr(param.slot as usize);
            self.emit_line(&format!(
                "store %bsl.Value {arg_value}, ptr {slot}, align 8"
            ));
            self.emit_line(&format!("br label %{next_label}"));
        }

        if param.by_value {
            self.label(&store_label);
            let slot = self.slot_ptr(param.slot as usize);
            self.emit_line(&format!(
                "store %bsl.Value {arg_value}, ptr {slot}, align 8"
            ));
            self.emit_line(&format!("br label %{next_label}"));

            self.label(&refget_label);
            let slot = self.slot_ptr(param.slot as usize);
            self.emit_status_invoke(
                "@bsl_ref_get",
                &format!("ptr %rt, ptr {arg_ptr}, ptr {slot}"),
                None,
                true,
            );
            self.emit_line(&format!("br label %{next_label}"));
        }

        if param.optional {
            self.label(&default_label);
            let slot = self.slot_ptr(param.slot as usize);
            match param.default_thunk {
                Some(thunk_id) => {
                    let callee = format!("@{}", function_symbol(self.module_id, thunk_id));
                    self.emit_status_invoke(
                        &callee,
                        &format!("ptr %rt, ptr null, i32 0, ptr {slot}"),
                        None,
                        true,
                    );
                    self.emit_line(&format!("br label %{next_label}"));
                }
                None => {
                    self.store_const(&slot, 0, 0);
                    self.emit_line(&format!("br label %{next_label}"));
                }
            }
        }
    }

    fn emit_air_block(&mut self, block: &AirBlock) -> Result<(), LlvmError> {
        self.label(&format!("air.b{}", block.id));
        for op in &block.ops {
            self.emit_op(op)?;
        }
        self.emit_terminator(&block.terminator, block.id);
        Ok(())
    }

    fn emit_op(&mut self, op: &AirOp) -> Result<(), LlvmError> {
        let unwind = op.unwind;
        match &op.instr {
            AirInstr::Const { dest, value } => {
                let dest_ptr = self.value_ptr(*dest);
                match value {
                    AirConst::Undefined => self.store_const(&dest_ptr, 0, 0),
                    AirConst::Null => self.store_const(&dest_ptr, 1, 0),
                    AirConst::Bool(value) => {
                        self.store_const(&dest_ptr, 2, u64::from(*value));
                    }
                    AirConst::Omitted => self.store_const(&dest_ptr, 10, 0),
                    AirConst::Number(raw) => match parse_int_literal(raw) {
                        Some(value) => self.store_const(&dest_ptr, 3, value as u64),
                        None => {
                            self.emit_const_decode("bsl_const_number", raw, &dest_ptr, unwind);
                        }
                    },
                    AirConst::String(raw) => {
                        self.emit_const_decode("bsl_const_string", raw, &dest_ptr, unwind);
                    }
                    AirConst::Date(raw) => {
                        self.emit_const_decode("bsl_const_date", raw, &dest_ptr, unwind);
                    }
                }
            }
            AirInstr::SlotGet { dest, slot } => {
                let dest_ptr = self.value_ptr(*dest);
                match slot {
                    SlotRef::Local(index) => self.emit_local_get(*index, &dest_ptr, unwind),
                    SlotRef::Global(index) => self.emit_status_invoke(
                        "@bsl_global_get",
                        &format!(
                            "ptr %rt, i32 {}, i32 {index}, ptr {dest_ptr}",
                            self.module_id
                        ),
                        unwind,
                        false,
                    ),
                }
            }
            AirInstr::SlotSet { slot, value } => {
                let value_ptr = self.value_ptr(*value);
                match slot {
                    SlotRef::Local(index) => self.emit_local_set(*index, &value_ptr, unwind),
                    SlotRef::Global(index) => self.emit_status_invoke(
                        "@bsl_global_set",
                        &format!(
                            "ptr %rt, i32 {}, i32 {index}, ptr {value_ptr}",
                            self.module_id
                        ),
                        unwind,
                        false,
                    ),
                }
            }
            AirInstr::RefMakeSlot { dest, slot } => {
                let dest_ptr = self.value_ptr(*dest);
                match slot {
                    SlotRef::Local(index) => self.emit_status_invoke(
                        "@bsl_ref_make_local",
                        &format!("ptr %rt, ptr %slots, i32 {index}, ptr {dest_ptr}"),
                        unwind,
                        true,
                    ),
                    SlotRef::Global(index) => self.emit_status_invoke(
                        "@bsl_ref_make_global",
                        &format!(
                            "ptr %rt, i32 {}, i32 {index}, ptr {dest_ptr}",
                            self.module_id
                        ),
                        unwind,
                        true,
                    ),
                }
            }
            AirInstr::RefMakeMember { dest, object, name } => {
                let dest_ptr = self.value_ptr(*dest);
                let object_ptr = self.value_ptr(*object);
                let symbol = self.strings.symbol(name);
                self.emit_status_invoke(
                    "@bsl_ref_make_member",
                    &format!(
                        "ptr %rt, ptr {object_ptr}, ptr @{symbol}, i32 {}, ptr {dest_ptr}",
                        name.len()
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::RefMakeIndex {
                dest,
                object,
                index,
            } => {
                let dest_ptr = self.value_ptr(*dest);
                let object_ptr = self.value_ptr(*object);
                let index_ptr = self.value_ptr(*index);
                self.emit_status_invoke(
                    "@bsl_ref_make_index",
                    &format!("ptr %rt, ptr {object_ptr}, ptr {index_ptr}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::RefGet { dest, reference } => {
                let dest_ptr = self.value_ptr(*dest);
                let reference_ptr = self.value_ptr(*reference);
                self.emit_status_invoke(
                    "@bsl_ref_get",
                    &format!("ptr %rt, ptr {reference_ptr}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::RefSet { reference, value } => {
                let reference_ptr = self.value_ptr(*reference);
                let value_ptr = self.value_ptr(*value);
                self.emit_status_invoke(
                    "@bsl_ref_set",
                    &format!("ptr %rt, ptr {reference_ptr}, ptr {value_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::This { dest } => {
                let dest_ptr = self.value_ptr(*dest);
                self.store_const(&dest_ptr, 0, 0);
            }
            AirInstr::ToBool { dest, value } => {
                let value_ptr = self.value_ptr(*value);
                let dest_ptr = self.value_ptr(*dest);
                self.emit_to_bool_fast(&value_ptr, &dest_ptr, unwind);
            }
            AirInstr::Unary { dest, op, operand } => {
                let operand_ptr = self.value_ptr(*operand);
                let dest_ptr = self.value_ptr(*dest);
                self.emit_status_invoke(
                    "@bsl_unary",
                    &format!(
                        "ptr %rt, i32 {}, ptr {operand_ptr}, ptr {dest_ptr}",
                        unary_code(*op)
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::Binary {
                dest,
                op,
                left,
                right,
            } => {
                let left_ptr = self.value_ptr(*left);
                let right_ptr = self.value_ptr(*right);
                let dest_ptr = self.value_ptr(*dest);
                if matches!(
                    op,
                    BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Mod
                        | BinaryOp::Eq
                        | BinaryOp::NotEq
                        | BinaryOp::Lt
                        | BinaryOp::Le
                        | BinaryOp::Gt
                        | BinaryOp::Ge
                ) {
                    self.emit_binary_fast(
                        *op,
                        &left_ptr,
                        &right_ptr,
                        &dest_ptr,
                        unwind,
                    );
                } else {
                    self.emit_status_invoke(
                        "@bsl_binary",
                        &format!(
                            "ptr %rt, i32 {}, ptr {left_ptr}, ptr {right_ptr}, ptr {dest_ptr}",
                            binary_code(*op)
                        ),
                        unwind,
                        false,
                    );
                }
            }
            AirInstr::MemberGet { dest, object, name } => {
                let dest_ptr = self.value_ptr(*dest);
                let object_ptr = self.value_ptr(*object);
                let symbol = self.strings.symbol(name);
                self.emit_status_invoke(
                    "@bsl_member_get",
                    &format!(
                        "ptr %rt, ptr {object_ptr}, ptr @{symbol}, i32 {}, ptr {dest_ptr}",
                        name.len()
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::MemberSet {
                object,
                name,
                value,
            } => {
                let object_ptr = self.value_ptr(*object);
                let value_ptr = self.value_ptr(*value);
                let symbol = self.strings.symbol(name);
                self.emit_status_invoke(
                    "@bsl_member_set",
                    &format!(
                        "ptr %rt, ptr {object_ptr}, ptr @{symbol}, i32 {}, ptr {value_ptr}",
                        name.len()
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::IndexGet {
                dest,
                object,
                index,
            } => {
                let dest_ptr = self.value_ptr(*dest);
                let object_ptr = self.value_ptr(*object);
                let index_ptr = self.value_ptr(*index);
                self.emit_status_invoke(
                    "@bsl_index_get",
                    &format!("ptr %rt, ptr {object_ptr}, ptr {index_ptr}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::IndexSet {
                object,
                index,
                value,
            } => {
                let object_ptr = self.value_ptr(*object);
                let index_ptr = self.value_ptr(*index);
                let value_ptr = self.value_ptr(*value);
                self.emit_status_invoke(
                    "@bsl_index_set",
                    &format!("ptr %rt, ptr {object_ptr}, ptr {index_ptr}, ptr {value_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::GlobalProperty { dest, name, .. } => {
                let dest_ptr = self.value_ptr(*dest);
                let symbol = self.strings.symbol(name);
                self.emit_status_invoke(
                    "@bsl_global_property",
                    &format!("ptr %rt, ptr @{symbol}, i32 {}, ptr {dest_ptr}", name.len()),
                    unwind,
                    true,
                );
            }
            AirInstr::New {
                dest,
                type_ref,
                args,
            } => {
                let type_name = match type_ref {
                    AirNewType::Resolved { name, .. } | AirNewType::Unresolved { name } => name,
                    AirNewType::Dynamic(_) => {
                        return Err(LlvmError::Unsupported(format!(
                            "unsupported AIR instruction New(Dynamic) in module '{}' function '{}'",
                            self.module.name, self.function.name
                        )));
                    }
                };
                let buffer = if args.is_empty() {
                    None
                } else {
                    Some(self.consume_arg_buffer())
                };
                if let Some(buffer) = &buffer {
                    self.copy_call_args(buffer, args);
                }
                let args_ptr = buffer
                    .as_ref()
                    .map(|buffer| format!("ptr %{buffer}"))
                    .unwrap_or_else(|| "ptr null".to_string());
                let symbol = self.strings.symbol(type_name);
                let dest_ptr = self.value_ptr(*dest);
                self.emit_status_invoke(
                    "@bsl_new",
                    &format!(
                        "ptr %rt, ptr @{symbol}, i32 {}, {args_ptr}, i32 {}, ptr {dest_ptr}",
                        type_name.len(),
                        args.len()
                    ),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
            AirInstr::IteratorCreate { dest, collection } => {
                let dest_ptr = self.value_ptr(*dest);
                let collection_ptr = self.value_ptr(*collection);
                self.emit_status_invoke(
                    "@bsl_iterator_create",
                    &format!("ptr %rt, ptr {collection_ptr}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::IteratorNext {
                value_dest,
                done_dest,
                iterator,
            } => {
                let value_dest_ptr = self.value_ptr(*value_dest);
                let done_dest_ptr = self.value_ptr(*done_dest);
                let iterator_ptr = self.value_ptr(*iterator);
                self.emit_status_invoke(
                    "@bsl_iterator_next",
                    &format!(
                        "ptr %rt, ptr {iterator_ptr}, ptr {value_dest_ptr}, ptr {done_dest_ptr}"
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::IteratorClose { iterator } => {
                let iterator_ptr = self.value_ptr(*iterator);
                self.emit_status_invoke(
                    "@bsl_iterator_close",
                    &format!("ptr %rt, ptr {iterator_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::ImportedVar {
                dest,
                module,
                export,
                name,
            } => {
                let global_index = self.index.resolve_imported_global(
                    self.program,
                    self.modules,
                    *module,
                    *export,
                    name,
                )?;
                self.emit_ensure_module(*module, unwind);
                let dest_ptr = self.value_ptr(*dest);
                self.emit_status_invoke(
                    "@bsl_global_get",
                    &format!("ptr %rt, i32 {module}, i32 {global_index}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::Call { dest, target, args } => {
                self.emit_call(*dest, target, args, unwind)?;
            }
            AirInstr::CatchException { dest } => {
                let dest_ptr = self.value_ptr(*dest);
                self.emit_status_invoke(
                    "@bsl_catch_exception",
                    &format!("ptr %rt, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::EndTry => {
                self.emit_line("call void @bsl_end_try(ptr %rt)");
            }
            other => {
                return Err(LlvmError::Unsupported(format!(
                    "unsupported AIR instruction {} in module '{}' function '{}'",
                    instr_name(other),
                    self.module.name,
                    self.function.name
                )));
            }
        }
        Ok(())
    }

    fn emit_const_decode(
        &mut self,
        helper: &str,
        raw: &str,
        dest_ptr: &str,
        unwind: Option<BlockId>,
    ) {
        let symbol = self.strings.symbol(raw);
        self.emit_status_invoke(
            &format!("@{helper}"),
            &format!("ptr %rt, ptr @{symbol}, i32 {}, ptr {dest_ptr}", raw.len()),
            unwind,
            false,
        );
    }

    fn emit_ensure_module(&mut self, target_module: ModuleId, unwind: Option<BlockId>) {
        self.emit_status_invoke(
            "@bsl_ensure_module",
            &format!("ptr %rt, i32 {target_module}"),
            unwind,
            true,
        );
        self.emit_safepoint();
    }

    fn consume_arg_buffer(&mut self) -> String {
        "bsl.args".to_string()
    }

    /// Emits an inline fast path for reading a local slot: if the slot does
    /// not contain a `Ref` alias the value is copied directly, otherwise the
    /// `bsl_local_get` helper dereferences it.
    fn emit_local_get(&mut self, index: u32, dest_ptr: &str, unwind: Option<BlockId>) {
        let source_ptr = self.slot_ptr(index as usize);
        let loaded = self.temp("slotv");
        self.emit_line(&format!(
            "{loaded} = load %bsl.Value, ptr {source_ptr}, align 8"
        ));
        let tag = self.temp("tag");
        self.emit_line(&format!("{tag} = extractvalue %bsl.Value {loaded}, 0"));
        let is_ref = self.temp("isref");
        self.emit_line(&format!("{is_ref} = icmp eq i8 {tag}, 9"));
        let fast = self.next_label("loc.get.fast");
        let slow = self.next_label("loc.get.slow");
        let join = self.next_label("loc.get.join");
        self.emit_line(&format!("br i1 {is_ref}, label %{slow}, label %{fast}"));
        self.label(&fast);
        self.emit_line(&format!(
            "store %bsl.Value {loaded}, ptr {dest_ptr}, align 8"
        ));
        self.emit_line(&format!("br label %{join}"));
        self.label(&slow);
        self.emit_status_invoke(
            "@bsl_local_get",
            &format!("ptr %rt, ptr %slots, i32 {index}, ptr {dest_ptr}"),
            unwind,
            false,
        );
        self.emit_line(&format!("br label %{join}"));
        self.label(&join);
    }

    /// Emits an inline fast path for writing a local slot: direct store for
    /// plain values, `bsl_local_set` only for alias (`Ref`) slots.
    fn emit_local_set(&mut self, index: u32, value_ptr: &str, unwind: Option<BlockId>) {
        let slot_ptr = self.slot_ptr(index as usize);
        let value = self.temp("setv");
        self.emit_line(&format!(
            "{value} = load %bsl.Value, ptr {value_ptr}, align 8"
        ));
        let existing = self.temp("oldv");
        self.emit_line(&format!(
            "{existing} = load %bsl.Value, ptr {slot_ptr}, align 8"
        ));
        let tag = self.temp("tag");
        self.emit_line(&format!(
            "{tag} = extractvalue %bsl.Value {existing}, 0"
        ));
        let is_ref = self.temp("isref");
        self.emit_line(&format!("{is_ref} = icmp eq i8 {tag}, 9"));
        let fast = self.next_label("loc.set.fast");
        let slow = self.next_label("loc.set.slow");
        let join = self.next_label("loc.set.join");
        self.emit_line(&format!("br i1 {is_ref}, label %{slow}, label %{fast}"));
        self.label(&fast);
        self.emit_line(&format!(
            "store %bsl.Value {value}, ptr {slot_ptr}, align 8"
        ));
        self.emit_line(&format!("br label %{join}"));
        self.label(&slow);
        self.emit_status_invoke(
            "@bsl_local_set",
            &format!("ptr %rt, ptr %slots, i32 {index}, ptr {value_ptr}"),
            unwind,
            false,
        );
        self.emit_line(&format!("br label %{join}"));
        self.label(&join);
    }

    /// Converts a value to a `Bool` with an inline fast path for `Bool`/`Int`.
    fn emit_to_bool_fast(&mut self, value_ptr: &str, dest_ptr: &str, unwind: Option<BlockId>) {
        let value = self.temp("tobv");
        self.emit_line(&format!(
            "{value} = load %bsl.Value, ptr {value_ptr}, align 8"
        ));
        let tag = self.temp("tag");
        self.emit_line(&format!("{tag} = extractvalue %bsl.Value {value}, 0"));
        let is_bool = self.temp("isbool");
        self.emit_line(&format!("{is_bool} = icmp eq i8 {tag}, 2"));
        let is_int = self.temp("isint");
        self.emit_line(&format!("{is_int} = icmp eq i8 {tag}, 3"));
        let simple = self.temp("simple");
        self.emit_line(&format!("{simple} = or i1 {is_bool}, {is_int}"));
        let fast = self.next_label("tob.fast");
        let slow = self.next_label("tob.slow");
        let join = self.next_label("tob.join");
        self.emit_line(&format!("br i1 {simple}, label %{fast}, label %{slow}"));
        self.label(&fast);
        let payload = self.temp("payload");
        self.emit_line(&format!("{payload} = extractvalue %bsl.Value {value}, 2"));
        let nonzero = self.temp("nz");
        self.emit_line(&format!("{nonzero} = icmp ne i64 {payload}, 0"));
        let flag64 = self.temp("flag64");
        self.emit_line(&format!("{flag64} = zext i1 {nonzero} to i64"));
        let bool_value = self.temp("boolval");
        self.emit_line(&format!(
            "{bool_value} = insertvalue %bsl.Value {{ i8 2, [7 x i8] zeroinitializer, i64 0 }}, i64 {flag64}, 2"
        ));
        self.emit_line(&format!(
            "store %bsl.Value {bool_value}, ptr {dest_ptr}, align 8"
        ));
        self.emit_line(&format!("br label %{join}"));
        self.label(&slow);
        let status = self.temp("st");
        self.emit_line(&format!(
            "{status} = call i32 @bsl_to_bool(ptr %rt, ptr {value_ptr}, ptr %bsl.flag)"
        ));
        self.status_switch(&status, unwind);
        let flag = self.temp("flag");
        self.emit_line(&format!("{flag} = load i32, ptr %bsl.flag, align 4"));
        let flag64 = self.temp("flag64");
        self.emit_line(&format!("{flag64} = zext i32 {flag} to i64"));
        let bool_value = self.temp("boolval");
        self.emit_line(&format!(
            "{bool_value} = insertvalue %bsl.Value {{ i8 2, [7 x i8] zeroinitializer, i64 0 }}, i64 {flag64}, 2"
        ));
        self.emit_line(&format!(
            "store %bsl.Value {bool_value}, ptr {dest_ptr}, align 8"
        ));
        self.emit_line(&format!("br label %{join}"));
        self.label(&join);
    }

    /// Emits an inline `Int` fast path for arithmetic/comparison ops, falling
    /// back to `bsl_binary` for other value types or overflow.
    fn emit_binary_fast(
        &mut self,
        op: BinaryOp,
        left_ptr: &str,
        right_ptr: &str,
        dest_ptr: &str,
        unwind: Option<BlockId>,
    ) {
        let left_value = self.temp("binl");
        self.emit_line(&format!(
            "{left_value} = load %bsl.Value, ptr {left_ptr}, align 8"
        ));
        let right_value = self.temp("binr");
        self.emit_line(&format!(
            "{right_value} = load %bsl.Value, ptr {right_ptr}, align 8"
        ));
        let left_tag = self.temp("ltag");
        self.emit_line(&format!(
            "{left_tag} = extractvalue %bsl.Value {left_value}, 0"
        ));
        let right_tag = self.temp("rtag");
        self.emit_line(&format!(
            "{right_tag} = extractvalue %bsl.Value {right_value}, 0"
        ));
        let left_int = self.temp("lint");
        self.emit_line(&format!("{left_int} = icmp eq i8 {left_tag}, 3"));
        let right_int = self.temp("rint");
        self.emit_line(&format!("{right_int} = icmp eq i8 {right_tag}, 3"));
        let both_int = self.temp("bothint");
        self.emit_line(&format!("{both_int} = and i1 {left_int}, {right_int}"));
        let fast = self.next_label("bin.fast");
        let slow = self.next_label("bin.slow");
        let join = self.next_label("bin.join");
        self.emit_line(&format!(
            "br i1 {both_int}, label %{fast}, label %{slow}"
        ));
        self.label(&fast);
        let left = self.temp("l");
        self.emit_line(&format!("{left} = extractvalue %bsl.Value {left_value}, 2"));
        let right = self.temp("r");
        self.emit_line(&format!(
            "{right} = extractvalue %bsl.Value {right_value}, 2"
        ));
        let fast_result = match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                let intrinsic = match op {
                    BinaryOp::Add => "llvm.sadd.with.overflow.i64",
                    BinaryOp::Sub => "llvm.ssub.with.overflow.i64",
                    _ => "llvm.smul.with.overflow.i64",
                };
                let pair = self.temp("ovf");
                self.emit_line(&format!(
                    "{pair} = call {{ i64, i1 }} @{intrinsic}(i64 {left}, i64 {right})"
                ));
                let result = self.temp("sum");
                self.emit_line(&format!("{result} = extractvalue {{ i64, i1 }} {pair}, 0"));
                let overflow = self.temp("ov");
                self.emit_line(&format!("{overflow} = extractvalue {{ i64, i1 }} {pair}, 1"));
                let ok = self.next_label("bin.ok");
                self.emit_line(&format!(
                    "br i1 {overflow}, label %{slow}, label %{ok}"
                ));
                self.label(&ok);
                Some((result, 3u8))
            }
            BinaryOp::Div | BinaryOp::Mod => {
                let zero = self.temp("zero");
                self.emit_line(&format!("{zero} = icmp eq i64 {right}, 0"));
                let min = self.temp("min");
                self.emit_line(&format!("{min} = icmp eq i64 {left}, -9223372036854775808"));
                let neg_one = self.temp("negone");
                self.emit_line(&format!("{neg_one} = icmp eq i64 {right}, -1"));
                let overflow = self.temp("divov");
                self.emit_line(&format!("{overflow} = and i1 {min}, {neg_one}"));
                let bad = self.temp("divbad");
                self.emit_line(&format!("{bad} = or i1 {zero}, {overflow}"));
                let guard = self.next_label("bin.guard");
                self.emit_line(&format!("br i1 {bad}, label %{slow}, label %{guard}"));
                self.label(&guard);
                if op == BinaryOp::Div {
                    // BSL integer division yields an Int only for exact
                    // quotients; otherwise it falls back to Decimal division.
                    let remainder = self.temp("rem");
                    self.emit_line(&format!("{remainder} = srem i64 {left}, {right}"));
                    let inexact = self.temp("inexact");
                    self.emit_line(&format!("{inexact} = icmp ne i64 {remainder}, 0"));
                    let exact = self.next_label("bin.exact");
                    self.emit_line(&format!(
                        "br i1 {inexact}, label %{slow}, label %{exact}"
                    ));
                    self.label(&exact);
                    let result = self.temp("q");
                    self.emit_line(&format!("{result} = sdiv i64 {left}, {right}"));
                    Some((result, 3u8))
                } else {
                    let result = self.temp("rem");
                    self.emit_line(&format!("{result} = srem i64 {left}, {right}"));
                    Some((result, 3u8))
                }
            }
            BinaryOp::Eq
            | BinaryOp::NotEq
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge => {
                let predicate = match op {
                    BinaryOp::Eq => "eq",
                    BinaryOp::NotEq => "ne",
                    BinaryOp::Lt => "slt",
                    BinaryOp::Le => "sle",
                    BinaryOp::Gt => "sgt",
                    _ => "sge",
                };
                let cmp = self.temp("cmp");
                self.emit_line(&format!("{cmp} = icmp {predicate} i64 {left}, {right}"));
                let extended = self.temp("cmpext");
                self.emit_line(&format!("{extended} = zext i1 {cmp} to i64"));
                Some((extended, 2u8))
            }
            _ => None,
        };
        if let Some((payload, tag)) = fast_result {
            let result_value = self.temp("binres");
            self.emit_line(&format!(
                "{result_value} = insertvalue %bsl.Value {{ i8 {tag}, [7 x i8] zeroinitializer, i64 0 }}, i64 {payload}, 2"
            ));
            self.emit_line(&format!(
                "store %bsl.Value {result_value}, ptr {dest_ptr}, align 8"
            ));
            self.emit_line(&format!("br label %{join}"));
        }
        self.label(&slow);
        self.emit_status_invoke(
            "@bsl_binary",
            &format!(
                "ptr %rt, i32 {}, ptr {left_ptr}, ptr {right_ptr}, ptr {dest_ptr}",
                binary_code(op)
            ),
            unwind,
            false,
        );
        self.emit_line(&format!("br label %{join}"));
        self.label(&join);
    }

    fn copy_call_args(&mut self, buffer: &str, args: &[ValueId]) {
        for (index, arg) in args.iter().enumerate() {
            let source = self.value_ptr(*arg);
            let loaded = self.temp("argval");
            self.emit_line(&format!(
                "{loaded} = load %bsl.Value, ptr {source}, align 8"
            ));
            let target = self.temp("argp");
            self.emit_line(&format!(
                "{target} = getelementptr inbounds %bsl.Value, ptr %{buffer}, i64 {index}"
            ));
            self.emit_line(&format!("store %bsl.Value {loaded}, ptr {target}, align 8"));
        }
    }

    fn emit_call(
        &mut self,
        dest: Option<ValueId>,
        target: &AirCallTarget,
        args: &[ValueId],
        unwind: Option<BlockId>,
    ) -> Result<(), LlvmError> {
        let buffer = if args.is_empty() {
            None
        } else {
            Some(self.consume_arg_buffer())
        };
        match target {
            AirCallTarget::Method { symbol, name } => {
                let Some(target_func) = self.index.function_for_symbol(self.module_id, *symbol)
                else {
                    return Err(LlvmError::InvalidProgram(format!(
                        "function symbol {symbol} named '{}' was not found in module '{}'",
                        name, self.module.name
                    )));
                };
                if let Some(buffer) = &buffer {
                    self.copy_call_args(buffer, args);
                }
                let args_ptr = buffer
                    .as_ref()
                    .map(|buffer| format!("ptr %{buffer}"))
                    .unwrap_or_else(|| "ptr null".to_string());
                let out_ptr = match dest {
                    Some(dest) => format!("ptr {}", self.value_ptr(dest)),
                    None => "ptr null".to_string(),
                };
                let callee = format!("@{}", function_symbol(self.module_id, target_func));
                self.emit_status_invoke(
                    &callee,
                    &format!("ptr %rt, {args_ptr}, i32 {}, {out_ptr}", args.len()),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
            AirCallTarget::Imported {
                module,
                export,
                name,
            } => {
                let target_func = self.index.resolve_imported_function(
                    self.program,
                    self.modules,
                    *module,
                    *export,
                    name,
                )?;
                self.emit_ensure_module(*module, unwind);
                if let Some(buffer) = &buffer {
                    self.copy_call_args(buffer, args);
                }
                let args_ptr = buffer
                    .as_ref()
                    .map(|buffer| format!("ptr %{buffer}"))
                    .unwrap_or_else(|| "ptr null".to_string());
                let out_ptr = match dest {
                    Some(dest) => format!("ptr {}", self.value_ptr(dest)),
                    None => "ptr null".to_string(),
                };
                let callee = format!("@{}", function_symbol(*module, target_func));
                self.emit_status_invoke(
                    &callee,
                    &format!("ptr %rt, {args_ptr}, i32 {}, {out_ptr}", args.len()),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
            AirCallTarget::Global { id: _, name } => {
                if let Some(buffer) = &buffer {
                    self.copy_call_args(buffer, args);
                }
                let symbol = self.strings.symbol(name);
                let args_ptr = buffer
                    .as_ref()
                    .map(|buffer| format!("ptr %{buffer}"))
                    .unwrap_or_else(|| "ptr null".to_string());
                let out_ptr = match dest {
                    Some(dest) => format!("ptr {}", self.value_ptr(dest)),
                    None => "ptr %bsl.scratch".to_string(),
                };
                self.emit_status_invoke(
                    "@bsl_call_builtin",
                    &format!(
                        "ptr %rt, ptr @{symbol}, i32 {}, {args_ptr}, i32 {}, {out_ptr}",
                        name.len(),
                        args.len()
                    ),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
            AirCallTarget::Dynamic(callee) => {
                let callee_ptr = self.value_ptr(*callee);
                if let Some(buffer) = &buffer {
                    self.copy_call_args(buffer, args);
                }
                let args_ptr = buffer
                    .as_ref()
                    .map(|buffer| format!("ptr %{buffer}"))
                    .unwrap_or_else(|| "ptr null".to_string());
                let out_ptr = match dest {
                    Some(dest) => format!("ptr {}", self.value_ptr(dest)),
                    None => "ptr %bsl.scratch".to_string(),
                };
                self.emit_status_invoke(
                    "@bsl_call_dynamic",
                    &format!(
                        "ptr %rt, ptr {callee_ptr}, {args_ptr}, i32 {}, {out_ptr}",
                        args.len()
                    ),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
        }
        Ok(())
    }

    fn emit_terminator(&mut self, terminator: &AirTerminator, block_id: BlockId) {
        match terminator {
            AirTerminator::Jump(target) => {
                if *target <= block_id {
                    self.emit_safepoint();
                }
                self.emit_line(&format!("br label %air.b{target}"));
            }
            AirTerminator::Branch {
                condition,
                then_block,
                else_block,
            } => {
                if *then_block <= block_id || *else_block <= block_id {
                    self.emit_safepoint();
                }
                let condition_ptr = self.value_ptr(*condition);
                let value = self.temp("condv");
                self.emit_line(&format!(
                    "{value} = load %bsl.Value, ptr {condition_ptr}, align 8"
                ));
                let tag = self.temp("condtag");
                self.emit_line(&format!("{tag} = extractvalue %bsl.Value {value}, 0"));
                let is_bool = self.temp("isbool");
                self.emit_line(&format!("{is_bool} = icmp eq i8 {tag}, 2"));
                let is_int = self.temp("isint");
                self.emit_line(&format!("{is_int} = icmp eq i8 {tag}, 3"));
                let simple = self.temp("simple");
                self.emit_line(&format!("{simple} = or i1 {is_bool}, {is_int}"));
                let fast = self.next_label("cond.fast");
                let slow = self.next_label("cond.slow");
                self.emit_line(&format!("br i1 {simple}, label %{fast}, label %{slow}"));
                self.label(&fast);
                let payload = self.temp("condpayload");
                self.emit_line(&format!("{payload} = extractvalue %bsl.Value {value}, 2"));
                let fast_cond = self.temp("cond");
                self.emit_line(&format!("{fast_cond} = icmp ne i64 {payload}, 0"));
                self.emit_line(&format!(
                    "br i1 {fast_cond}, label %air.b{then_block}, label %air.b{else_block}"
                ));
                self.label(&slow);
                let status = self.temp("st");
                self.emit_line(&format!(
                    "{status} = call i32 @bsl_condition(ptr %rt, ptr {condition_ptr}, ptr %bsl.flag)"
                ));
                self.status_switch(&status, None);
                let flag = self.temp("flag");
                self.emit_line(&format!("{flag} = load i32, ptr %bsl.flag, align 4"));
                let condition_i1 = self.temp("cond");
                self.emit_line(&format!("{condition_i1} = icmp ne i32 {flag}, 0"));
                self.emit_line(&format!(
                    "br i1 {condition_i1}, label %air.b{then_block}, label %air.b{else_block}"
                ));
            }
            AirTerminator::Return { value } => {
                let retval = match value {
                    Some(value) => {
                        let ptr = self.value_ptr(*value);
                        let loaded = self.temp("retv");
                        self.emit_line(&format!("{loaded} = load %bsl.Value, ptr {ptr}, align 8"));
                        loaded
                    }
                    None => value_const(0, 0),
                };
                self.emit_line(&format!(
                    "store %bsl.Value {retval}, ptr %bsl.retval, align 8"
                ));
                self.emit_line("br label %bsl.exit.ok");
            }
            AirTerminator::Raise { value, unwind, span } => {
                let status = self.temp("st");
                match value {
                    Some(value) => {
                        let ptr = self.value_ptr(*value);
                        let location = self
                            .module_source
                            .filter(|source| span.start <= source.len())
                            .map(|source| source.line_at(span.start));
                        if let Some((line, source_line)) = location {
                            let module_symbol = self.strings.symbol(&self.module.name);
                            let line_symbol = self.strings.symbol(&source_line);
                            self.emit_line(&format!(
                                "{status} = call i32 @bsl_raise_value_at(ptr %rt, ptr {ptr}, ptr @{module_symbol}, i32 {}, i32 {line}, ptr @{line_symbol}, i32 {})",
                                self.module.name.len(),
                                source_line.len()
                            ));
                        } else {
                            self.emit_line(&format!(
                                "{status} = call i32 @bsl_raise_value(ptr %rt, ptr {ptr})"
                            ));
                        }
                    }
                    None => {
                        self.emit_line(&format!("{status} = call i32 @bsl_raise_current(ptr %rt)"));
                    }
                }
                self.raise_switch(&status, *unwind);
            }
            AirTerminator::Unreachable => {
                let symbol = self.strings.symbol(UNREACHABLE_MESSAGE);
                let status = self.temp("st");
                self.emit_line(&format!(
                    "{status} = call i32 @bsl_fail_internal(ptr %rt, ptr @{symbol}, i32 {})",
                    UNREACHABLE_MESSAGE.len()
                ));
                self.emit_line("br label %bsl.exit.internal");
            }
        }
    }

    fn emit_exit_blocks(&mut self) {
        if self.plan.has_return {
            self.label("bsl.exit.ok");
            if self.plan.needs_frame {
                self.emit_safepoint();
            }
            let out_null = self.temp("outnull");
            self.emit_line(&format!("{out_null} = icmp eq ptr %out, null"));
            self.emit_line(&format!(
                "br i1 {out_null}, label %bsl.exit.ok.ret, label %bsl.exit.ok.write"
            ));
            self.label("bsl.exit.ok.write");
            let retval = self.temp("ret");
            self.emit_line(&format!(
                "{retval} = load %bsl.Value, ptr %bsl.retval, align 8"
            ));
            self.emit_line(&format!("store %bsl.Value {retval}, ptr %out, align 8"));
            self.emit_line("br label %bsl.exit.ok.ret");
            self.label("bsl.exit.ok.ret");
            if self.plan.needs_frame {
                self.emit_line("call void @bsl_frame_pop(ptr %rt)");
            }
            self.emit_line("ret i32 0");
        }
        self.label("bsl.exit.bsl");
        if self.plan.needs_frame {
            self.emit_safepoint();
            self.emit_line("call void @bsl_frame_pop(ptr %rt)");
        }
        self.emit_line("ret i32 1");
        self.label("bsl.exit.internal");
        if self.plan.needs_frame {
            self.emit_safepoint();
            self.emit_line("call void @bsl_frame_pop(ptr %rt)");
        }
        self.emit_line("ret i32 2");
    }
}

fn value_const(tag: u8, payload: u64) -> String {
    format!("{{ i8 {tag}, [7 x i8] zeroinitializer, i64 {payload} }}")
}

/// Returns the integer value for a plain BSL number literal that fits in
/// `i64`, matching `parse_number_literal` (which falls back to Decimal for
/// fractional/exponent forms and overflowing integers).
fn parse_int_literal(raw: &str) -> Option<i64> {
    let text = raw.trim();
    if text.contains('.') || text.contains('e') || text.contains('E') {
        return None;
    }
    text.parse::<i64>().ok()
}

fn unary_code(op: UnaryOp) -> u32 {
    match op {
        UnaryOp::Plus => AotUnaryOp::Plus as u32,
        UnaryOp::Minus => AotUnaryOp::Minus as u32,
        UnaryOp::Not => AotUnaryOp::Not as u32,
    }
}

fn binary_code(op: BinaryOp) -> u32 {
    match op {
        BinaryOp::Add => AotBinaryOp::Add as u32,
        BinaryOp::Sub => AotBinaryOp::Sub as u32,
        BinaryOp::Mul => AotBinaryOp::Mul as u32,
        BinaryOp::Div => AotBinaryOp::Div as u32,
        BinaryOp::Mod => AotBinaryOp::Mod as u32,
        BinaryOp::Eq => AotBinaryOp::Eq as u32,
        BinaryOp::NotEq => AotBinaryOp::NotEq as u32,
        BinaryOp::Lt => AotBinaryOp::Lt as u32,
        BinaryOp::Le => AotBinaryOp::Le as u32,
        BinaryOp::Gt => AotBinaryOp::Gt as u32,
        BinaryOp::Ge => AotBinaryOp::Ge as u32,
        BinaryOp::And => AotBinaryOp::And as u32,
        BinaryOp::Or => AotBinaryOp::Or as u32,
    }
}
