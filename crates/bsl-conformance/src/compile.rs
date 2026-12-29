use std::path::Path;

use bsl_vm::{compile_source_module, validate_source_module, SourceCompileError, VmProgram};

use crate::registry::standard_registry;

pub use bsl_frontend::CompileError;
pub use bsl_frontend::{
    compile_file_air, compile_file_air_with_paths, compile_file_air_with_sources,
};

/// Compiles a BSL source file into a `VmProgram` by delegating to the VM's
/// file compiler, which shares the `bsl_frontend` pipeline (module loading,
/// binding, AIR lowering/optimization and bytecode encoding).
pub fn compile_file(path: &Path) -> Result<VmProgram, CompileError> {
    bsl_vm::compile_file_program(path)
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
