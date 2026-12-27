use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use bsl_ir::{
    encode_module, lower_module, lower_program, optimize_module, AirValidationError,
    BytecodeValidationError,
};
use bsl_semantics::{bind_graph, bind_module, ExportId, HirModule, ModuleLoader};
use bsl_syntax::{
    parse_module, Diagnostic, Expr, Ident, Module, SourceId, SourceText, Stmt, VarDecl,
};
use bsl_vm::{VmExport, VmExportKind, VmModule, VmProgram};

use crate::registry::standard_registry;

#[derive(Debug)]
pub enum CompileError {
    Io(std::io::Error),
    Diagnostics {
        stage: &'static str,
        diagnostics: Vec<Diagnostic>,
    },
    Bytecode(String),
    Build(String),
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompileError::Io(error) => write!(f, "{error}"),
            CompileError::Diagnostics { stage, diagnostics } => {
                write!(f, "Ошибки на этапе '{stage}':")?;
                for diagnostic in diagnostics {
                    write!(f, "\n  {}: {}", diagnostic.code, diagnostic.message)?;
                }
                Ok(())
            }
            CompileError::Bytecode(message) => write!(f, "Ошибка байткода: {message}"),
            CompileError::Build(message) => write!(f, "Ошибка сборки программы: {message}"),
        }
    }
}

impl std::error::Error for CompileError {}

/// Compiles a BSL source file through the full pipeline:
/// module loading, binding, AIR lowering, optimization, bytecode encoding,
/// validation and `VmProgram` construction.
pub fn compile_file(path: &Path) -> Result<VmProgram, CompileError> {
    let stdlib = stdlib_path();
    let graph = ModuleLoader::new(vec![stdlib])
        .load(path)
        .map_err(CompileError::Io)?;
    if !graph.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "module",
            diagnostics: graph.diagnostics,
        });
    }

    let registry = standard_registry();
    let linked = bind_graph(&graph, &registry);
    if !linked.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "bind",
            diagnostics: linked.diagnostics,
        });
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

    let mut bytecodes = Vec::with_capacity(lowered.modules.len());
    for module in &lowered.modules {
        let optimized = optimize_module(module);
        let bytecode = encode_module(&optimized)
            .map_err(|errors| CompileError::Bytecode(format_air_errors(&errors)))?;
        bytecode
            .validate()
            .map_err(|errors| CompileError::Bytecode(format_bytecode_errors(&errors)))?;
        bytecodes.push(bytecode);
    }

    let mut program = VmProgram::from_linked(&linked, bytecodes)
        .map_err(|error| CompileError::Build(error.message))?;
    for module in &graph.modules {
        program.set_module_path(module.id, module.path.clone());
    }
    Ok(program)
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

fn parse_source_for_snippet(source_text: &str) -> Result<Module, CompileError> {
    let source = SourceText::new(SourceId(0), "snippet", source_text);
    let mut parsed = parse_module(&source);
    if !parsed.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "parse",
            diagnostics: parsed.diagnostics,
        });
    }
    add_implicit_module_vars(&mut parsed.module);
    Ok(parsed.module)
}

/// Validates a BSL source string through parsing, binding and lowering without
/// executing it. Returns the first stage whose diagnostics are present.
pub fn validate_source(source_text: &str) -> Result<(), CompileError> {
    let module = parse_source_for_snippet(source_text)?;

    let registry = standard_registry();
    let bound = bind_module(&module, &registry);
    if !bound.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "bind",
            diagnostics: bound.diagnostics,
        });
    }

    let lowered = lower_module(&bound.module, "snippet");
    if !lowered.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "lower",
            diagnostics: lowered.diagnostics,
        });
    }
    Ok(())
}

fn source_exports(module: &HirModule) -> Vec<VmExport> {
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

/// Compiles a BSL source string into a single-module `VmProgram` for runtime
/// execution of snippets. Diagnostics use the same stage labels as
/// [`validate_source`].
pub fn compile_source(source_text: &str) -> Result<VmProgram, CompileError> {
    let module = parse_source_for_snippet(source_text)?;

    let registry = standard_registry();
    let bound = bind_module(&module, &registry);
    if !bound.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "bind",
            diagnostics: bound.diagnostics,
        });
    }

    let lowered = lower_module(&bound.module, "snippet");
    if !lowered.diagnostics.is_empty() {
        return Err(CompileError::Diagnostics {
            stage: "lower",
            diagnostics: lowered.diagnostics,
        });
    }

    let optimized = optimize_module(&lowered.module);
    let bytecode = encode_module(&optimized)
        .map_err(|errors| CompileError::Bytecode(format_air_errors(&errors)))?;
    bytecode
        .validate()
        .map_err(|errors| CompileError::Bytecode(format_bytecode_errors(&errors)))?;

    let mut symbol_functions = HashMap::new();
    for function in &bytecode.functions {
        if let Some(symbol) = function.symbol {
            symbol_functions.insert(symbol, function.id);
        }
    }
    let mut global_symbols = HashMap::new();
    for (index, global) in bytecode.globals.iter().enumerate() {
        let global_id = u32::try_from(index).map_err(|_| {
            CompileError::Build(format!("Некорректный идентификатор глобальной переменной {index}"))
        })?;
        global_symbols.insert(global.symbol, global_id);
    }
    let module = VmModule {
        id: 0,
        name: "snippet".to_string(),
        bytecode,
        exports: source_exports(&bound.module),
        symbol_functions,
        global_symbols,
        module_objects: HashMap::new(),
    };
    Ok(VmProgram {
        modules: vec![module],
        module_paths: vec![None],
    })
}

pub(crate) fn stdlib_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib")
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
