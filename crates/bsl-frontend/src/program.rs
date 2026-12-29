use std::fs;
use std::path::{Path, PathBuf};

use bsl_ir::{encode_module, lower_program, optimize_module_in_place, AirModule, BytecodeModule};
use bsl_semantics::{bind_graph, standard_registry, ContextRegistry, LinkedProgram, ModuleId};

use crate::error::CompileError;
use crate::format::{format_air_errors, format_bytecode_errors};
use crate::loader::ModuleLoader;

/// Optimized AIR and linked metadata for one compiled entry file.
#[derive(Debug)]
pub struct CompiledProgram {
    pub linked: LinkedProgram,
    pub modules: Vec<AirModule>,
    pub module_paths: Vec<PathBuf>,
    pub module_sources: Vec<Option<String>>,
    pub entry_module: ModuleId,
}

/// Directory with shared BSL standard modules (currently `asserts.os`).
pub fn stdlib_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib")
}

/// Runs the shared frontend pipeline: module loading, binding, AIR lowering
/// and per-module optimization.
pub fn compile_to_air(
    path: &Path,
    registry: &ContextRegistry,
    search_paths: &[PathBuf],
) -> Result<CompiledProgram, CompileError> {
    let mut graph = ModuleLoader::new(search_paths.to_vec())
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

    let linked = bind_graph(&graph, registry);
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
    Ok(CompiledProgram {
        linked,
        modules,
        module_paths,
        module_sources,
        entry_module,
    })
}

/// Convenience wrapper used by `bslco test`/`run`/`build` and tests.
pub fn compile_to_air_standard(path: &Path) -> Result<CompiledProgram, CompileError> {
    compile_to_air(path, &standard_registry(), &[stdlib_path()])
}

/// Encodes already optimized AIR modules into validated VM bytecode.
pub fn encode_bytecodes(program: &CompiledProgram) -> Result<Vec<BytecodeModule>, CompileError> {
    let mut bytecodes = Vec::with_capacity(program.modules.len());
    for module in &program.modules {
        let bytecode = encode_module(module)
            .map_err(|errors| CompileError::Bytecode(format_air_errors(&errors)))?;
        bytecode
            .validate()
            .map_err(|errors| CompileError::Bytecode(format_bytecode_errors(&errors)))?;
        bytecodes.push(bytecode);
    }
    Ok(bytecodes)
}

/// Compiles a BSL source file into the linked program and optimized AIR
/// modules for the LLVM AOT backend.
pub fn compile_file_air(path: &Path) -> Result<(LinkedProgram, Vec<AirModule>), CompileError> {
    let compiled = compile_to_air_standard(path)?;
    Ok((compiled.linked, compiled.modules))
}

/// Compiles a BSL source file into linked optimized AIR, module path metadata
/// and the actual entry module id.
///
/// The loader recursively loads imports before pushing the entry module, so
/// the entry module is not necessarily module 0. The entry id is resolved by
/// matching the canonical entry path against the loaded graph paths; module
/// paths are aligned by module id.
pub fn compile_file_air_with_paths(
    path: &Path,
) -> Result<(LinkedProgram, Vec<AirModule>, Vec<PathBuf>, ModuleId), CompileError> {
    let compiled = compile_to_air_standard(path)?;
    Ok((
        compiled.linked,
        compiled.modules,
        compiled.module_paths,
        compiled.entry_module,
    ))
}

/// Compiles a BSL source file into linked optimized AIR, module path metadata,
/// the actual entry module id, and retained per-module source texts aligned by
/// module id for source-aware AOT error descriptions.
///
/// Entry module resolution follows [`compile_file_air_with_paths`].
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
    let compiled = compile_to_air_standard(path)?;
    Ok((
        compiled.linked,
        compiled.modules,
        compiled.module_paths,
        compiled.entry_module,
        compiled.module_sources,
    ))
}
