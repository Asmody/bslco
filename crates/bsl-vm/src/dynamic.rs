use std::path::{Path, PathBuf};

use bsl_frontend::{compile_to_air_with_external, library_search_paths, CompileError};
use bsl_semantics::{ContextRegistry, ExternalModule, ModuleId};
use bsl_syntax::{Diagnostic, SourceId, SourceText};

use crate::compile::program_from_compiled;
use crate::program::VmModule;
use crate::source::{compile_source_module, SourceCompileError};

/// A self-contained batch of modules compiled for dynamic loading. Module ids
/// inside are local (starting at zero) and are remapped to global ids when the
/// unit is appended to a running [`crate::Vm`](crate::Vm).
pub(crate) struct CompiledUnit {
    pub modules: Vec<VmModule>,
    pub paths: Vec<Option<PathBuf>>,
    pub entry: ModuleId,
    pub class_symbols: Vec<(String, ModuleId)>,
    pub class_only_modules: Vec<ModuleId>,
    /// `(local placeholder module id, existing global module id)` pairs for
    /// ambient modules resolved against the running VM.
    pub external_module_map: Vec<(ModuleId, ModuleId)>,
}

/// Compiles a BSL source file through the full pipeline for dynamic
/// `ПодключитьСценарий` / `ЗагрузитьСценарий` loading.
pub(crate) fn compile_file_unit(
    path: &Path,
    registry: &ContextRegistry,
    search_paths: &[PathBuf],
    external: &[(ModuleId, ExternalModule)],
) -> Result<CompiledUnit, String> {
    // Search directories configured for the running session (entry script
    // config) keep priority; the dynamically loaded file's own directory
    // config contributes only extra directories.
    let mut paths = search_paths.to_vec();
    for extra in library_search_paths(path) {
        if !paths.iter().any(|existing| existing == &extra) {
            paths.push(extra);
        }
    }
    let external_modules: Vec<ExternalModule> =
        external.iter().map(|(_, module)| module.clone()).collect();
    let compiled = compile_to_air_with_external(path, registry, &paths, &external_modules)
        .map_err(format_compile_error)?;
    let program = program_from_compiled(&compiled).map_err(format_compile_error)?;
    let local_count = program.modules.len() as ModuleId;
    let external_module_map = external
        .iter()
        .enumerate()
        .map(|(index, (global, _))| (local_count + index as ModuleId, *global))
        .collect();
    Ok(CompiledUnit {
        modules: program.modules,
        paths: program.module_paths,
        entry: compiled.entry_module,
        class_symbols: program.class_symbols,
        class_only_modules: program.class_only_modules,
        external_module_map,
    })
}

fn format_compile_error(error: CompileError) -> String {
    match error {
        CompileError::Io(error) => format!("Ошибка компиляции: {error}"),
        CompileError::Diagnostics { .. } => format!("Ошибка компиляции: {error}"),
        CompileError::Bytecode(message) => format!("Ошибка компиляции: {message}"),
        CompileError::Build(message) => format!("Ошибка компиляции: {message}"),
    }
}

/// Compiles a BSL source string into one module for
/// `ЗагрузитьСценарийИзСтроки`. Uses the shared standalone-source pipeline so
/// top-level implicit variables behave the same as in runtime check-code
/// snippets.
pub(crate) fn compile_source_unit(
    source_text: &str,
    registry: &ContextRegistry,
    module_name: &str,
) -> Result<CompiledUnit, String> {
    match compile_source_module(source_text, module_name, registry) {
        Ok(compiled) => Ok(CompiledUnit {
            modules: compiled.modules,
            paths: compiled.module_paths,
            entry: compiled.entry,
            class_symbols: Vec::new(),
            class_only_modules: Vec::new(),
            external_module_map: Vec::new(),
        }),
        Err(error) => Err(format_source_compile_error(
            &error,
            source_text,
            module_name,
        )),
    }
}

fn format_source_compile_error(
    error: &SourceCompileError,
    source_text: &str,
    module_name: &str,
) -> String {
    match error {
        SourceCompileError::Diagnostics { diagnostics, .. } => {
            let source = SourceText::new(SourceId(0), module_name, source_text);
            format_diagnostics(diagnostics, &[&source])
        }
        SourceCompileError::Bytecode(message) | SourceCompileError::Build(message) => {
            format!("Ошибка компиляции: {message}")
        }
    }
}

fn format_diagnostics(diagnostics: &[Diagnostic], sources: &[&SourceText]) -> String {
    let rendered = diagnostics
        .iter()
        .map(|diagnostic| {
            let location = sources
                .iter()
                .find(|source| source.id == diagnostic.span.source)
                .map(|source| {
                    let (line, column) = source.line_col(diagnostic.span.start);
                    format!(" (строка {line}, столбец {column})")
                })
                .unwrap_or_default();
            format!("{}: {}{}", diagnostic.code, diagnostic.message, location)
        })
        .collect::<Vec<_>>()
        .join("; ");
    format!("Ошибка компиляции: {rendered}")
}
