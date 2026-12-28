use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bsl_ir::{
    encode_module, lower_module, optimize_module, BytecodeModule, BytecodeValidationError,
    AirValidationError,
};
use bsl_semantics::{bind_module, ContextRegistry, ExportId, HirModule, ModuleId};
use bsl_syntax::{
    parse_module, Diagnostic, Expr, Ident, Module, Severity, SourceId, SourceText, Stmt, VarDecl,
};

use crate::program::{VmExport, VmExportKind, VmModule, VmProgram};

#[derive(Debug)]
pub enum SourceCompileError {
    Diagnostics {
        stage: &'static str,
        diagnostics: Vec<Diagnostic>,
    },
    Bytecode(String),
    Build(String),
}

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

fn collect_implicit_module_names(
    stmts: &[Stmt],
    names: &mut Vec<Ident>,
    seen: &mut HashSet<String>,
) {
    fn add(name: &Ident, names: &mut Vec<Ident>, seen: &mut HashSet<String>) {
        let key = name.name.to_lowercase();
        if key != "этотобъект" && seen.insert(key) {
            names.push(name.clone());
        }
    }
    for stmt in stmts {
        match stmt {
            Stmt::Assign {
                target: Expr::Ident(name),
                ..
            } => add(name, names, seen),
            Stmt::If {
                branches,
                else_branch,
                ..
            } => {
                for (_, body) in branches {
                    collect_implicit_module_names(body, names, seen);
                }
                if let Some(body) = else_branch {
                    collect_implicit_module_names(body, names, seen);
                }
            }
            Stmt::While { body, .. } => collect_implicit_module_names(body, names, seen),
            Stmt::For { counter, body, .. } => {
                if let Expr::Ident(name) = counter {
                    add(name, names, seen);
                }
                collect_implicit_module_names(body, names, seen);
            }
            Stmt::ForEach { var, body, .. } => {
                add(var, names, seen);
                collect_implicit_module_names(body, names, seen);
            }
            Stmt::Try { body, except_body, .. } => {
                collect_implicit_module_names(body, names, seen);
                collect_implicit_module_names(except_body, names, seen);
            }
            _ => {}
        }
    }
}

fn add_implicit_module_vars(module: &mut Module) {
    let mut seen: HashSet<String> = module
        .vars
        .iter()
        .flat_map(|decl| decl.names.iter())
        .map(|name| name.name.to_lowercase())
        .collect();
    let mut names = Vec::new();
    collect_implicit_module_names(&module.body, &mut names, &mut seen);
    if !names.is_empty() {
        module.vars.push(VarDecl {
            annotations: Vec::new(),
            names,
            export: false,
            span: module.span,
        });
    }
}

fn has_error(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
}

fn parse_source_module(
    source_text: &str,
    module_name: &str,
) -> Result<Module, SourceCompileError> {
    let source = SourceText::new(SourceId(0), module_name, source_text);
    let mut parsed = parse_module(&source);
    if has_error(&parsed.diagnostics) {
        return Err(SourceCompileError::Diagnostics {
            stage: "parse",
            diagnostics: parsed.diagnostics,
        });
    }
    // Standalone source snippets (used by both ЗагрузитьСценарийИзСтроки and
    // runtime ПроверитьКодСОшибкой) may assign top-level variables without
    // declaring them via Перем. Top-level procedure/function declarations are
    // left untouched and bind as normal module methods.
    add_implicit_module_vars(&mut parsed.module);
    Ok(parsed.module)
}

fn bind_source_module(
    module: &Module,
    registry: &ContextRegistry,
) -> Result<HirModule, SourceCompileError> {
    let bound = bind_module(module, registry);
    if has_error(&bound.diagnostics) {
        return Err(SourceCompileError::Diagnostics {
            stage: "bind",
            diagnostics: bound.diagnostics,
        });
    }
    Ok(bound.module)
}

fn lower_source_module(
    module: &HirModule,
    module_name: &str,
) -> Result<bsl_ir::AirModule, SourceCompileError> {
    let lowered = lower_module(module, module_name);
    if has_error(&lowered.diagnostics) {
        return Err(SourceCompileError::Diagnostics {
            stage: "lower",
            diagnostics: lowered.diagnostics,
        });
    }
    Ok(lowered.module)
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

/// Validates standalone module source through parsing, implicit top-level
/// variable normalization, binding and lowering without executing it.
pub fn validate_source_module(
    source_text: &str,
    module_name: &str,
    registry: &ContextRegistry,
) -> Result<(), SourceCompileError> {
    let module = parse_source_module(source_text, module_name)?;
    let bound = bind_source_module(&module, registry)?;
    let _lowered = lower_source_module(&bound, module_name)?;
    Ok(())
}

/// Compiles standalone module source into a single-module unit. Both
/// `ЗагрузитьСценарийИзСтроки` and `ПроверитьКодСОшибкой` use this pipeline so
/// identical source behaves consistently across entry points.
pub fn compile_source_module(
    source_text: &str,
    module_name: &str,
    registry: &ContextRegistry,
) -> Result<CompiledSource, SourceCompileError> {
    let module = parse_source_module(source_text, module_name)?;
    let bound = bind_source_module(&module, registry)?;
    let lowered = lower_source_module(&bound, module_name)?;
    let exports = build_exports(&bound);
    let optimized = optimize_module(&lowered);
    let bytecode = encode_module(&optimized)
        .map_err(|errors| SourceCompileError::Bytecode(format_air_errors(&errors)))?;
    bytecode
        .validate()
        .map_err(|errors| SourceCompileError::Bytecode(format_bytecode_errors(&errors)))?;
    let stored_source = source_text
        .strip_prefix('\u{feff}')
        .unwrap_or(source_text)
        .to_string();
    let module = assemble_module(module_name, exports, bytecode, Some(stored_source))?;
    Ok(CompiledSource {
        modules: vec![module],
        module_paths: vec![None],
        entry: 0,
    })
}
