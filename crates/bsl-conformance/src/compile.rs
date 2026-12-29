use std::path::Path;

use bsl_frontend::{compile_to_air_standard, encode_bytecodes};
use bsl_semantics::ModuleId;
use bsl_vm::{compile_source_module, validate_source_module, SourceCompileError, VmProgram};

use crate::registry::standard_registry;

pub use bsl_frontend::CompileError;
pub use bsl_frontend::{
    compile_file_air, compile_file_air_with_paths, compile_file_air_with_sources,
};

pub fn compile_file(path: &Path) -> Result<VmProgram, CompileError> {
    let compiled = compile_to_air_standard(path)?;
    let start_script_path = compiled
        .module_paths
        .get(compiled.entry_module as usize)
        .cloned();
    let bytecodes = encode_bytecodes(&compiled)?;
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
