use std::fs;
use std::path::{Path, PathBuf};

use bsl_ir::{encode_module, lower_program, optimize_module_in_place, AirModule, BytecodeModule};
use bsl_semantics::{
    bind_graph_with_external, standard_registry, ContextRegistry, ExternalModule, LinkedProgram,
    ModuleId,
};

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
///
/// Resolution order: `BSLCO_STDLIB_DIR` override (when it is an existing
/// directory), `stdlib/` next to the running executable, and finally the
/// development-tree fallback (`CARGO_MANIFEST_DIR/stdlib`).
pub fn stdlib_path() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let override_dir = std::env::var_os("BSLCO_STDLIB_DIR").map(PathBuf::from);
    resolve_stdlib_dir(override_dir, exe_dir.as_deref(), &manifest_dir)
}

fn resolve_stdlib_dir(
    override_dir: Option<PathBuf>,
    exe_dir: Option<&Path>,
    manifest_dir: &Path,
) -> PathBuf {
    if let Some(dir) = override_dir.as_deref() {
        if dir.is_dir() {
            return dir.to_path_buf();
        }
    }
    if let Some(exe_dir) = exe_dir {
        let candidate = exe_dir.join("stdlib");
        if candidate.is_dir() {
            return candidate;
        }
    }
    manifest_dir.join("stdlib")
}

/// Runs the shared frontend pipeline: module loading, binding, AIR lowering
/// and per-module optimization.
pub fn compile_to_air(
    path: &Path,
    registry: &ContextRegistry,
    search_paths: &[PathBuf],
) -> Result<CompiledProgram, CompileError> {
    compile_to_air_with_external(path, registry, search_paths, &[])
}

/// Same as [`compile_to_air`], but additionally binds the supplied
/// already-loaded modules as ambient module objects (used when dynamically
/// compiling scripts inside a running VM session).
pub fn compile_to_air_with_external(
    path: &Path,
    registry: &ContextRegistry,
    search_paths: &[PathBuf],
    external_modules: &[ExternalModule],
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

    let linked = bind_graph_with_external(&graph, registry, external_modules);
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
    let paths = crate::library::library_search_paths(path);
    compile_to_air(path, &standard_registry(), &paths)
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

/// Linked AIR with module path metadata, the entry module id and retained
/// per-module source texts aligned by module id (source-aware AOT errors).
pub type CompiledAirWithSources = (
    LinkedProgram,
    Vec<AirModule>,
    Vec<PathBuf>,
    ModuleId,
    Vec<Option<String>>,
);

/// Compiles a BSL source file into linked optimized AIR, module path metadata,
/// the actual entry module id, and retained per-module source texts aligned by
/// module id for source-aware AOT error descriptions.
///
/// Entry module resolution follows [`compile_file_air_with_paths`].
pub fn compile_file_air_with_sources(path: &Path) -> Result<CompiledAirWithSources, CompileError> {
    let compiled = compile_to_air_standard(path)?;
    Ok((
        compiled.linked,
        compiled.modules,
        compiled.module_paths,
        compiled.entry_module,
        compiled.module_sources,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("bslco_stdlib_path_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn stdlib_dir_prefers_env_override_then_exe_relative_then_manifest() {
        let root = temp_dir("resolve");
        let override_dir = root.join("override");
        let exe_dir = root.join("exe");
        let manifest_dir = root.join("manifest");
        std::fs::create_dir_all(&override_dir).unwrap();
        std::fs::create_dir_all(exe_dir.join("stdlib")).unwrap();
        std::fs::create_dir_all(manifest_dir.join("stdlib")).unwrap();

        assert_eq!(
            resolve_stdlib_dir(Some(override_dir.clone()), Some(&exe_dir), &manifest_dir),
            override_dir
        );
        assert_eq!(
            resolve_stdlib_dir(None, Some(&exe_dir), &manifest_dir),
            exe_dir.join("stdlib")
        );
        assert_eq!(
            resolve_stdlib_dir(None, Some(&root.join("no-exe-stdlib")), &manifest_dir),
            manifest_dir.join("stdlib")
        );
        assert_eq!(
            resolve_stdlib_dir(Some(root.join("missing-override")), None, &manifest_dir),
            manifest_dir.join("stdlib")
        );
        let file_override = root.join("override-file");
        std::fs::write(&file_override, b"").unwrap();
        assert_eq!(
            resolve_stdlib_dir(Some(file_override), Some(&exe_dir), &manifest_dir),
            exe_dir.join("stdlib")
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
