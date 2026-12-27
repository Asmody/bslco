use std::collections::HashMap;

use bsl_syntax::{Diagnostic, DiagnosticBag, MethodKind, Module};

use crate::binder::{bind_module_with_imports, BindContext};
use crate::hir::*;
use crate::module_graph::{ModuleGraph, ModuleId};
use crate::registry::ContextRegistry;
use crate::symbols::{ParamInfo, SymbolId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExportKind {
    Var,
    Method,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportInfo {
    pub id: ExportId,
    pub module: ModuleId,
    pub name: String,
    pub kind: ExportKind,
    pub params: Vec<ParamInfo>,
    /// Symbol of the exporting HIR var/method, filled after all modules are bound.
    pub target_symbol: Option<SymbolId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModuleExports {
    pub module: ModuleId,
    pub name: String,
    pub exports: Vec<ExportInfo>,
}

#[derive(Debug, Clone)]
pub struct LinkedProgram {
    /// Bound HIR modules, indexed by `ModuleId`; length equals the number of
    /// modules in the source `ModuleGraph`.
    pub modules: Vec<HirModule>,
    /// Exports of each module, indexed by `ModuleId`; length equals the number
    /// of modules in the source `ModuleGraph`.
    pub exports: Vec<ModuleExports>,
    pub diagnostics: Vec<Diagnostic>,
}

impl LinkedProgram {
    /// Returns the bound HIR module for `id`; `modules` is indexed by `ModuleId`.
    pub fn module(&self, id: ModuleId) -> Option<&HirModule> {
        self.modules.get(id as usize)
    }

    /// Returns the exports of module `id`; `exports` is indexed by `ModuleId`.
    pub fn module_exports(&self, id: ModuleId) -> Option<&ModuleExports> {
        self.exports.get(id as usize)
    }
}

pub fn bind_graph(graph: &ModuleGraph, registry: &ContextRegistry) -> LinkedProgram {
    let mut exports = Vec::with_capacity(graph.modules.len());
    let mut next_export = 0u32;
    for loaded in &graph.modules {
        let module_name = loaded
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("module_{}", loaded.id));
        let mut infos = Vec::new();
        collect_exports(&loaded.ast, loaded.id, &mut next_export, &mut infos);
        exports.push(ModuleExports {
            module: loaded.id,
            name: module_name,
            exports: infos,
        });
    }

    let mut diagnostics = DiagnosticBag::default();
    diagnostics.extend(graph.diagnostics.iter().cloned());
    let exports_by_id: HashMap<ModuleId, &ModuleExports> =
        exports.iter().map(|e| (e.module, e)).collect();
    let mut modules = Vec::with_capacity(graph.modules.len());
    for loaded in &graph.modules {
        let mut import_objects = HashMap::new();
        let mut hir_imports = Vec::new();
        for (index, import) in loaded.ast.imports.iter().enumerate() {
            let resolved = loaded.imports.get(index);
            let target = resolved.and_then(|r| r.target);
            hir_imports.push(HirImport {
                path: import.path.clone(),
                target,
                span: import.span,
            });
            if let Some(resolved) = resolved {
                let module_ids = resolved
                    .target
                    .into_iter()
                    .chain(resolved.extra_targets.iter().copied());
                for module_id in module_ids {
                    if let Some(export_module) = exports_by_id.get(&module_id) {
                        if !export_module.name.eq_ignore_ascii_case("package-loader") {
                            import_objects.insert(export_module.name.to_lowercase(), module_id);
                        }
                    }
                }
            }
        }
        let context = BindContext {
            imports: hir_imports,
            module_objects: import_objects,
            exports: &exports,
        };
        let result = bind_module_with_imports(&loaded.ast, registry, &context);
        diagnostics.extend(result.diagnostics);
        modules.push(result.module);
    }
    for loaded in &graph.modules {
        let module = &modules[loaded.id as usize];
        let Some(module_exports) = exports.get_mut(loaded.id as usize) else {
            continue;
        };
        for export in &mut module_exports.exports {
            export.target_symbol = match export.kind {
                ExportKind::Var => module
                    .vars
                    .iter()
                    .find(|v| v.export && v.name.to_lowercase() == export.name.to_lowercase())
                    .map(|v| v.symbol),
                ExportKind::Method => module
                    .methods
                    .iter()
                    .find(|m| m.export && m.name.to_lowercase() == export.name.to_lowercase())
                    .map(|m| m.symbol),
            };
        }
    }
    let mut items = diagnostics.into_vec();
    items.sort_by_key(|d| (d.span.source.0, d.span.start, d.span.end));
    LinkedProgram {
        modules,
        exports,
        diagnostics: items,
    }
}

fn collect_exports(
    module: &Module,
    module_id: ModuleId,
    next_export: &mut u32,
    out: &mut Vec<ExportInfo>,
) {
    let mut push = |name: &str, kind: ExportKind, params: Vec<ParamInfo>| {
        let id = ExportId(*next_export);
        *next_export += 1;
        out.push(ExportInfo {
            id,
            module: module_id,
            name: name.to_string(),
            kind,
            params,
            target_symbol: None,
        });
    };
    for var in &module.vars {
        if !var.export {
            continue;
        }
        for name in &var.names {
            push(&name.name, ExportKind::Var, Vec::new());
        }
    }
    for method in &module.methods {
        if !method.export {
            continue;
        }
        let params = method
            .params
            .iter()
            .map(|p| ParamInfo {
                name: p.name.name.clone(),
                by_value: p.by_value,
                optional: p.default.is_some(),
                variadic: false,
            })
            .collect();
        let kind = match method.kind {
            MethodKind::Procedure | MethodKind::Function => ExportKind::Method,
        };
        push(&method.name.name, kind, params);
    }
}
