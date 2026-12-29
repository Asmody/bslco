use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use bsl_frontend::ModuleLoader;
use bsl_ir::{
    encode_module, lower_program, optimize_module_in_place, AirModule, AirValidationError,
    BytecodeValidationError,
};
use bsl_semantics::{bind_graph, LinkedProgram, ModuleId};
use bsl_syntax::Diagnostic;
use bsl_vm::{compile_source_module, validate_source_module, SourceCompileError, VmProgram};

use crate::registry::standard_registry;

#[derive(Debug)]
pub enum CompileError {
    Io(std::io::Error),
    Diagnostics {
        stage: &'static str,
        diagnostics: Vec<Diagnostic>,
    },
    Bytecode(String),
    Build(String),
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompileError::Io(error) => write!(f, "{error}"),
            CompileError::Diagnostics { stage, diagnostics } => {
                write!(f, "Ошибки на этапе '{stage}':")?;
                for diagnostic in diagnostics {
                    write!(f, "\n  {}: {}", diagnostic.code, diagnostic.message)?;
                }
                Ok(())
            }
            CompileError::Bytecode(message) => write!(f, "Ошибка байткода: {message}"),
            CompileError::Build(message) => write!(f, "Ошибка сборки программы: {message}"),
        }
    }
}

impl std::error::Error for CompileError {}

struct LinkedAirProgram {
    linked: LinkedProgram,
    modules: Vec<AirModule>,
    module_paths: Vec<PathBuf>,
    module_sources: Vec<Option<String>>,
    entry_module: ModuleId,
}

/// Runs the shared frontend pipeline up to optimized AIR modules.
///
/// Module loading, binding, AIR lowering and per-module optimization are
/// shared by [`compile_file`] (bytecode/VM) and [`compile_file_air`] (LLVM
/// AOT) so both backends observe identical linked modules and AIR.
fn compile_file_to_air(path: &Path) -> Result<LinkedAirProgram, CompileError> {
    let stdlib = stdlib_path();
    let mut graph = ModuleLoader::new(vec![stdlib])
        .load(path)
        .map_err(CompileError::Io)?;
    if !graph.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "module",
            diagnostics: graph.diagnostics,
        });
    }
    let mut module_paths = vec![PathBuf::new(); graph.modules.len()];
    for module in &graph.modules {
        if let Some(slot) = module_paths.get_mut(module.id as usize) {
            *slot = module.path.clone();
        }
    }
    let canonical_entry = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let entry_module = graph
        .modules
        .iter()
        .find(|module| module.path == canonical_entry)
        .map(|module| module.id)
        .ok_or_else(|| {
            CompileError::Build(format!(
                "Не удалось определить модуль точки входа для '{}'",
                path.display()
            ))
        })?;

    let registry = standard_registry();
    let linked = bind_graph(&graph, &registry);
    if !linked.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "bind",
            diagnostics: linked.diagnostics,
        });
    }
    let mut module_sources = vec![None; graph.modules.len()];
    for module in &mut graph.modules {
        if let Some(slot) = module_sources.get_mut(module.id as usize) {
            *slot = Some(std::mem::take(&mut module.source.text));
        }
    }

    let lowered = lower_program(&linked);
    if !lowered.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "lower",
            diagnostics: lowered.diagnostics,
        });
    }
    if lowered.modules.len() != linked.modules.len() {
        return Err(CompileError::Build(format!(
            "Количество пониженных модулей ({}) не совпадает с количеством связанных модулей ({})",
            lowered.modules.len(),
            linked.modules.len()
        )));
    }

    let mut modules = lowered.modules;
    for module in &mut modules {
        optimize_module_in_place(module);
    }
    Ok(LinkedAirProgram {
        linked,
        modules,
        module_paths,
        module_sources,
        entry_module,
    })
}

/// Compiles a BSL source file through the full pipeline:
/// module loading, binding, AIR lowering, optimization, bytecode encoding,
/// validation and `VmProgram` construction.
pub fn compile_file(path: &Path) -> Result<VmProgram, CompileError> {
    let compiled = compile_file_to_air(path)?;
    let start_script_path = compiled
        .module_paths
        .get(compiled.entry_module as usize)
        .cloned();
    let mut bytecodes = Vec::with_capacity(compiled.modules.len());
    for module in &compiled.modules {
        let bytecode = encode_module(module)
            .map_err(|errors| CompileError::Bytecode(format_air_errors(&errors)))?;
        bytecode
            .validate()
            .map_err(|errors| CompileError::Bytecode(format_bytecode_errors(&errors)))?;
        bytecodes.push(bytecode);
    }

    let mut program = VmProgram::from_linked(&compiled.linked, bytecodes)
        .map_err(|error| CompileError::Build(error.message))?;
    program.start_script_path = start_script_path;
    for (module_id, module_path) in compiled.module_paths.into_iter().enumerate() {
        program.set_module_path(module_id as ModuleId, module_path);
    }
    for (module_id, source) in compiled.module_sources.into_iter().enumerate() {
        if let Some(source) = source {
            program.set_module_source(module_id as ModuleId, source);
        }
    }
    Ok(program)
}

/// Compiles a BSL source file into the linked program plus optimized AIR
/// modules for the LLVM AOT backend.
///
/// Returns modules in the same order and with the same optimized AIR that
/// [`compile_file`] encodes into bytecode.
pub fn compile_file_air(path: &Path) -> Result<(LinkedProgram, Vec<AirModule>), CompileError> {
    let (linked, modules, _, _) = compile_file_air_with_paths(path)?;
    Ok((linked, modules))
}

/// Compiles a BSL source file into linked AIR plus module path metadata and
/// the actual entry module id.
///
/// The loader recursively loads imports before pushing the entry module, so
/// the entry module is not necessarily module 0. The entry id is resolved by
/// matching the canonical entry path against the loaded graph paths.
pub fn compile_file_air_with_paths(
    path: &Path,
) -> Result<(LinkedProgram, Vec<AirModule>, Vec<PathBuf>, ModuleId), CompileError> {
    let compiled = compile_file_to_air(path)?;
    Ok((
        compiled.linked,
        compiled.modules,
        compiled.module_paths,
        compiled.entry_module,
    ))
}

/// Compiles a BSL source file into linked AIR along with module path metadata,
/// the actual entry module id, and retained per-module source texts (aligned by
/// module id) for source-aware AOT error descriptions.
pub fn compile_file_air_with_sources(
    path: &Path,
) -> Result<
    (
        LinkedProgram,
        Vec<AirModule>,
        Vec<PathBuf>,
        ModuleId,
        Vec<Option<String>>,
    ),
    CompileError,
> {
    let compiled = compile_file_to_air(path)?;
    Ok((
        compiled.linked,
        compiled.modules,
        compiled.module_paths,
        compiled.entry_module,
        compiled.module_sources,
    ))
}

fn map_source_error(error: SourceCompileError) -> CompileError {
    match error {
        SourceCompileError::Diagnostics { stage, diagnostics } => {
            CompileError::Diagnostics { stage, diagnostics }
        }
        SourceCompileError::Bytecode(message) => CompileError::Bytecode(message),
        SourceCompileError::Build(message) => CompileError::Build(message),
    }
}

/// Validates a BSL source string through parsing, binding and lowering without
/// executing it. Returns the first stage whose diagnostics are present.
pub fn validate_source(source_text: &str) -> Result<(), CompileError> {
    let registry = standard_registry();
    validate_source_module(source_text, "snippet", &registry).map_err(map_source_error)
}

/// Compiles a BSL source string into a single-module `VmProgram` for runtime
/// execution of snippets. Diagnostics use the same stage labels as
/// [`validate_source`].
pub fn compile_source(source_text: &str) -> Result<VmProgram, CompileError> {
    let registry = standard_registry();
    compile_source_module(source_text, "snippet", &registry)
        .map(|compiled| compiled.into_program())
        .map_err(map_source_error)
}

pub(crate) fn stdlib_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib")
}

fn format_air_errors(errors: &[AirValidationError]) -> String {
    errors
        .iter()
        .map(|error| format!("{}: {}", error.code, error.message))
        .collect::<Vec<_>>()
        .join("; ")
}

fn format_bytecode_errors(errors: &[BytecodeValidationError]) -> String {
    errors
        .iter()
        .map(|error| format!("{}: {}", error.code, error.message))
        .collect::<Vec<_>>()
        .join("; ")
}
