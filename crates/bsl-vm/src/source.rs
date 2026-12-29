use std::collections::HashMap;
use std::path::PathBuf;

use bsl_ir::{AirValidationError, BytecodeModule, BytecodeValidationError};
use bsl_semantics::{ContextRegistry, ExportId, HirModule, ModuleId};

use crate::program::{VmExport, VmExportKind, VmModule, VmProgram};

pub use bsl_frontend::SourceCompileError;

#[derive(Debug, Clone, PartialEq)]
pub struct CompiledSource {
    pub modules: Vec<VmModule>,
    pub module_paths: Vec<Option<PathBuf>>,
    pub entry: ModuleId,
}

impl CompiledSource {
    pub fn into_program(self) -> VmProgram {
        let module_by_lower = self
            .modules
            .iter()
            .map(|module| {
                (
                    bsl_runtime::ops::lower_name(&module.name).into_owned(),
                    module.id,
                )
            })
            .collect();
        VmProgram {
            modules: self.modules,
            module_paths: self.module_paths,
            start_script_path: None,
            module_by_lower,
        }
    }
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

fn assemble_module(
    module_name: &str,
    exports: Vec<VmExport>,
    bytecode: BytecodeModule,
    source_text: Option<String>,
) -> Result<VmModule, SourceCompileError> {
    let mut symbol_functions = HashMap::new();
    let mut functions_by_lower = HashMap::new();
    for function in &bytecode.functions {
        if let Some(symbol) = function.symbol {
            symbol_functions.insert(symbol, function.id);
        }
        if !function.name.starts_with('$') {
            functions_by_lower
                .entry(function.name.to_lowercase())
                .or_insert(function.id);
        }
    }
    let exports_by_lower = exports
        .iter()
        .enumerate()
        .map(|(index, export)| (export.name.to_lowercase(), index))
        .collect();
    let mut global_symbols = HashMap::new();
    for (index, global) in bytecode.globals.iter().enumerate() {
        let global_id = u32::try_from(index).map_err(|_| {
            SourceCompileError::Build(format!(
                "Некорректный идентификатор глобальной переменной {index}"
            ))
        })?;
        global_symbols.insert(global.symbol, global_id);
    }
    let entry_function = bytecode
        .functions
        .iter()
        .find(|function| function.name == "$entry")
        .map(|function| function.id)
        .unwrap_or(0);
    Ok(VmModule {
        id: 0,
        name: module_name.to_string(),
        bytecode,
        entry_function,
        exports,
        exports_by_lower,
        symbol_functions,
        functions_by_lower,
        global_symbols,
        module_objects: HashMap::new(),
        source_text,
    })
}

pub(crate) fn format_air_errors(errors: &[AirValidationError]) -> String {
    errors
        .iter()
        .map(|error| format!("{}: {}", error.code, error.message))
        .collect::<Vec<_>>()
        .join("; ")
}

pub(crate) fn format_bytecode_errors(errors: &[BytecodeValidationError]) -> String {
    errors
        .iter()
        .map(|error| format!("{}: {}", error.code, error.message))
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn validate_source_module(
    source_text: &str,
    module_name: &str,
    registry: &ContextRegistry,
) -> Result<(), SourceCompileError> {
    bsl_frontend::validate_source_module(source_text, module_name, registry)
}

pub fn compile_source_module(
    source_text: &str,
    module_name: &str,
    registry: &ContextRegistry,
) -> Result<CompiledSource, SourceCompileError> {
    let compiled = bsl_frontend::compile_source_module(source_text, module_name, registry)?;
    let exports = build_exports(&compiled.hir);
    let module = assemble_module(
        &compiled.module_name,
        exports,
        compiled.bytecode,
        Some(compiled.source_text),
    )?;
    Ok(CompiledSource {
        modules: vec![module],
        module_paths: vec![None],
        entry: 0,
    })
}
