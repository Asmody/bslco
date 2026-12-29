use std::path::Path;

use bsl_frontend::{compile_to_air_standard, encode_bytecodes, CompileError, CompiledProgram};
use bsl_semantics::ModuleId;

use crate::program::VmProgram;

/// Compiles a BSL file into a VM program through the shared frontend pipeline.
pub fn compile_file_program(path: &Path) -> Result<VmProgram, CompileError> {
    let compiled = compile_to_air_standard(path)?;
    program_from_compiled(&compiled)
}

/// Assembles a `VmProgram` from an already linked and optimized frontend program.
pub(crate) fn program_from_compiled(compiled: &CompiledProgram) -> Result<VmProgram, CompileError> {
    let start_script_path = compiled
        .module_paths
        .get(compiled.entry_module as usize)
        .cloned();
    let bytecodes = encode_bytecodes(compiled)?;
    let mut program = VmProgram::from_linked(&compiled.linked, bytecodes)
        .map_err(|error| CompileError::Build(error.message))?;
    program.start_script_path = start_script_path;
    for (module_id, module_path) in compiled.module_paths.iter().enumerate() {
        program.set_module_path(module_id as ModuleId, module_path.clone());
    }
    for (module_id, source) in compiled.module_sources.iter().enumerate() {
        if let Some(source) = source {
            program.set_module_source(module_id as ModuleId, source.clone());
        }
    }
    Ok(program)
}
