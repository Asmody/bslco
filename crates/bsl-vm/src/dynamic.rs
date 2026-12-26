use std::path::{Path, PathBuf};

use bsl_ir::{
    encode_module, lower_module, lower_program, optimize_module, AirValidationError,
    BytecodeValidationError,
};
use bsl_semantics::{
    bind_graph, bind_module, ContextRegistry, ExportId, HirModule, ModuleId, ModuleLoader,
};
use bsl_syntax::{parse_module, Diagnostic, SourceId, SourceText};

use crate::program::{VmExport, VmExportKind, VmModule, VmProgram};

/// A self-contained batch of modules compiled for dynamic loading. Module ids
/// inside are local (starting at zero) and are remapped to global ids when the
/// unit is appended to a running [`crate::Vm`](crate::Vm).
pub(crate) struct CompiledUnit {
    pub modules: Vec<VmModule>,
    pub paths: Vec<Option<PathBuf>>,
    pub entry: ModuleId,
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
    if !graph.diagnostics.is_empty() {
        return Err(format_diagnostics(&graph.diagnostics, &sources));
    }

    let linked = bind_graph(&graph, registry);
    if !linked.diagnostics.is_empty() {
        return Err(format_diagnostics(&linked.diagnostics, &sources));
    }
    let lowered = lower_program(&linked);
    if !lowered.diagnostics.is_empty() {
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

    let program = VmProgram::from_linked(&linked, bytecodes)
        .map_err(|error| format!("Ошибка компиляции: {}", error.message))?;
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
/// `ЗагрузитьСценарийИзСтроки`.
pub(crate) fn compile_source_unit(
    source_text: &str,
    registry: &ContextRegistry,
    module_name: &str,
) -> Result<CompiledUnit, String> {
    let source = SourceText::new(SourceId(0), module_name, source_text);
    let parsed = parse_module(&source);
    let sources = [&source];
    if !parsed.diagnostics.is_empty() {
        return Err(format_diagnostics(&parsed.diagnostics, &sources));
    }
    let bound = bind_module(&parsed.module, registry);
    if !bound.diagnostics.is_empty() {
        return Err(format_diagnostics(&bound.diagnostics, &sources));
    }
    let lowered = lower_module(&bound.module, module_name);
    if !lowered.diagnostics.is_empty() {
        return Err(format_diagnostics(&lowered.diagnostics, &sources));
    }

    let exports = build_exports(&bound.module);
    let optimized = optimize_module(&lowered.module);
    let bytecode = encode_module(&optimized)
        .map_err(|errors| format!("Ошибка компиляции: {}", format_air_errors(&errors)))?;
    bytecode
        .validate()
        .map_err(|errors| format!("Ошибка компиляции: {}", format_bytecode_errors(&errors)))?;

    let mut symbol_functions = std::collections::HashMap::new();
    for function in &bytecode.functions {
        if let Some(symbol) = function.symbol {
            symbol_functions.insert(symbol, function.id);
        }
    }
    let mut global_symbols = std::collections::HashMap::new();
    for (index, global) in bytecode.globals.iter().enumerate() {
        global_symbols.insert(global.symbol, index as u32);
    }
    let module = VmModule {
        id: 0,
        name: module_name.to_string(),
        bytecode,
        exports,
        symbol_functions,
        global_symbols,
        module_objects: std::collections::HashMap::new(),
    };
    Ok(CompiledUnit {
        modules: vec![module],
        paths: vec![None],
        entry: 0,
    })
}

fn build_exports(module: &HirModule) -> Vec<VmExport> {
    let mut next_export = 0u32;
    let mut exports = Vec::new();
    for var in &module.vars {
        if !var.export {
            continue;
        }
        exports.push(VmExport {
            id: ExportId(next_export),
            name: var.name.clone(),
            kind: VmExportKind::Var,
            target_symbol: Some(var.symbol),
        });
        next_export += 1;
    }
    for method in &module.methods {
        if !method.export {
            continue;
        }
        exports.push(VmExport {
            id: ExportId(next_export),
            name: method.name.clone(),
            kind: VmExportKind::Method,
            target_symbol: Some(method.symbol),
        });
        next_export += 1;
    }
    exports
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
