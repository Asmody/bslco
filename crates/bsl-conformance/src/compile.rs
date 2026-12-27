use std::fmt;
use std::path::{Path, PathBuf};

use bsl_ir::{
    encode_module, lower_program, optimize_module, AirValidationError, BytecodeValidationError,
};
use bsl_semantics::{bind_graph, ModuleLoader};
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

/// Compiles a BSL source file through the full pipeline:
/// module loading, binding, AIR lowering, optimization, bytecode encoding,
/// validation and `VmProgram` construction.
pub fn compile_file(path: &Path) -> Result<VmProgram, CompileError> {
    let stdlib = stdlib_path();
    let graph = ModuleLoader::new(vec![stdlib])
        .load(path)
        .map_err(CompileError::Io)?;
    if !graph.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "module",
            diagnostics: graph.diagnostics,
        });
    }

    let registry = standard_registry();
    let linked = bind_graph(&graph, &registry);
    if !linked.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "bind",
            diagnostics: linked.diagnostics,
        });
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

    let mut bytecodes = Vec::with_capacity(lowered.modules.len());
    for module in &lowered.modules {
        let optimized = optimize_module(module);
        let bytecode = encode_module(&optimized)
            .map_err(|errors| CompileError::Bytecode(format_air_errors(&errors)))?;
        bytecode
            .validate()
            .map_err(|errors| CompileError::Bytecode(format_bytecode_errors(&errors)))?;
        bytecodes.push(bytecode);
    }

    let mut program = VmProgram::from_linked(&linked, bytecodes)
        .map_err(|error| CompileError::Build(error.message))?;
    for module in &graph.modules {
        program.set_module_path(module.id, module.path.clone());
    }
    Ok(program)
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
