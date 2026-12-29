use std::path::{Path, PathBuf};

use bsl_frontend::ModuleLoader;
use bsl_ir::{encode_module, lower_program, optimize_module};
use bsl_semantics::{bind_graph, ContextRegistry, ModuleId};
use bsl_syntax::{Diagnostic, Severity, SourceId, SourceText};

use crate::program::{VmModule, VmProgram};
use crate::source::{
    compile_source_module, format_air_errors, format_bytecode_errors, SourceCompileError,
};

/// A self-contained batch of modules compiled for dynamic loading. Module ids
/// inside are local (starting at zero) and are remapped to global ids when the
/// unit is appended to a running [`crate::Vm`](crate::Vm).
pub(crate) struct CompiledUnit {
    pub modules: Vec<VmModule>,
    pub paths: Vec<Option<PathBuf>>,
    pub entry: ModuleId,
}

fn has_error(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
}

/// Compiles a BSL source file through the full pipeline for dynamic
/// `ПодключитьСценарий` / `ЗагрузитьСценарий` loading.
pub(crate) fn compile_file_unit(
    path: &Path,
    registry: &ContextRegistry,
    search_paths: &[PathBuf],
) -> Result<CompiledUnit, String> {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let graph = ModuleLoader::new(search_paths.to_vec())
        .load(&canonical)
        .map_err(|error| format!("Ошибка компиляции: {error}"))?;
    let sources: Vec<&SourceText> = graph.modules.iter().map(|module| &module.source).collect();
    if has_error(&graph.diagnostics) {
        return Err(format_diagnostics(&graph.diagnostics, &sources));
    }

    let linked = bind_graph(&graph, registry);
    if has_error(&linked.diagnostics) {
        return Err(format_diagnostics(&linked.diagnostics, &sources));
    }
    let lowered = lower_program(&linked);
    if has_error(&lowered.diagnostics) {
        return Err(format_diagnostics(&lowered.diagnostics, &sources));
    }
    if lowered.modules.len() != linked.modules.len() {
        return Err(format!(
            "Ошибка компиляции: количество пониженных модулей ({}) не совпадает с количеством связанных модулей ({})",
            lowered.modules.len(),
            linked.modules.len()
        ));
    }

    let mut bytecodes = Vec::with_capacity(lowered.modules.len());
    for module in &lowered.modules {
        let optimized = optimize_module(module);
        let bytecode = encode_module(&optimized).map_err(|errors| {
            format!("Ошибка компиляции: {}", format_air_errors(&errors))
        })?;
        bytecode.validate().map_err(|errors| {
            format!("Ошибка компиляции: {}", format_bytecode_errors(&errors))
        })?;
        bytecodes.push(bytecode);
    }

    let mut program = VmProgram::from_linked(&linked, bytecodes)
        .map_err(|error| format!("Ошибка компиляции: {}", error.message))?;
    for module in &graph.modules {
        program.set_module_source(module.id, module.source.text.clone());
    }
    let paths = graph
        .modules
        .iter()
        .map(|module| Some(module.path.clone()))
        .collect();
    let entry = graph
        .modules
        .iter()
        .find(|module| module.path == canonical)
        .map(|module| module.id)
        .or_else(|| graph.modules.last().map(|module| module.id))
        .unwrap_or(0);
    Ok(CompiledUnit {
        modules: program.modules,
        paths,
        entry,
    })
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
