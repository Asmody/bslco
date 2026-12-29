use std::collections::HashSet;

use bsl_ir::{
    encode_module, lower_module, optimize_module, AirValidationError, BytecodeModule,
    BytecodeValidationError,
};
use bsl_semantics::{bind_module, ContextRegistry, HirModule};
use bsl_syntax::{
    parse_module, Diagnostic, Expr, Ident, Module, Severity, SourceId, SourceText, Stmt, VarDecl,
};

#[derive(Debug)]
pub enum SourceCompileError {
    Diagnostics {
        stage: &'static str,
        diagnostics: Vec<Diagnostic>,
    },
    Bytecode(String),
    Build(String),
}

/// Compiled single-module source (snippet) ready for VM assembly.
#[derive(Debug, Clone)]
pub struct CompiledSourceModule {
    pub module_name: String,
    pub hir: HirModule,
    pub bytecode: BytecodeModule,
    pub source_text: String,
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
            Stmt::Try {
                body, except_body, ..
            } => {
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

fn parse_source_module(source_text: &str, module_name: &str) -> Result<Module, SourceCompileError> {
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

/// Validates standalone module source through parsing, implicit top-level
/// variable normalization, binding and lowering without encoding.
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

/// Compiles standalone module source into HIR + validated bytecode.
pub fn compile_source_module(
    source_text: &str,
    module_name: &str,
    registry: &ContextRegistry,
) -> Result<CompiledSourceModule, SourceCompileError> {
    let module = parse_source_module(source_text, module_name)?;
    let bound = bind_source_module(&module, registry)?;
    let lowered = lower_source_module(&bound, module_name)?;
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
    Ok(CompiledSourceModule {
        module_name: module_name.to_string(),
        hir: bound,
        bytecode,
        source_text: stored_source,
    })
}
