use std::collections::HashMap;

use bsl_syntax::{Diagnostic, DiagnosticBag, MethodKind, Module};

use crate::binder::{bind_module_with_imports, BindContext};
use crate::hir::*;
use crate::module_graph::{ModuleGraph, ModuleId, ModuleSymbolKind};
use crate::registry::{names_equal, ContextRegistry};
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

/// An already-loaded module exposed as an ambient module object to a
/// separately compiled script (dynamic `ЗагрузитьСценарий`/`Выполнить` sees
/// the running session's OneScript library modules).
#[derive(Debug, Clone)]
pub struct ExternalModule {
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
    /// Class symbols of loaded OneScript libraries: `(name, module)` pairs
    /// usable with `Новый Имя` / `Новый("Имя")`.
    pub class_symbols: Vec<(String, ModuleId)>,
    /// Class-only library modules: their bodies are not executed at module
    /// initialization time (OneScript runs them per `Новый` instance).
    pub class_only_modules: Vec<ModuleId>,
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
    bind_graph_with_external(graph, registry, &[])
}

pub fn bind_graph_with_external(
    graph: &ModuleGraph,
    registry: &ContextRegistry,
    external_modules: &[ExternalModule],
) -> LinkedProgram {
    let mut exports = Vec::with_capacity(graph.modules.len());
    let mut next_export = 0u32;
    for loaded in &graph.modules {
        let module_name = loaded.export_name();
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
    let modules_by_id: HashMap<ModuleId, &crate::module_graph::LoadedModule> =
        graph.modules.iter().map(|m| (m.id, m)).collect();

    // OneScript library packages expose their modules and classes globally:
    // a library loaded anywhere in the graph makes all its module symbols
    // visible as module objects and all its class symbols as types.
    let mut global_module_objects: Vec<(String, ModuleId)> = Vec::new();
    let mut class_symbols: Vec<(String, ModuleId)> = Vec::new();
    let class_only_modules: Vec<ModuleId> = graph
        .modules
        .iter()
        .filter(|module| {
            module.library.is_some()
                && !module.symbols.is_empty()
                && module
                    .symbols
                    .iter()
                    .all(|symbol| symbol.kind == ModuleSymbolKind::Class)
        })
        .map(|module| module.id)
        .collect();
    for loaded in &graph.modules {
        if loaded.library.is_none() {
            continue;
        }
        for symbol in &loaded.symbols {
            match symbol.kind {
                ModuleSymbolKind::Module => {
                    let key = symbol.name.to_lowercase();
                    if !global_module_objects
                        .iter()
                        .any(|(existing, _)| existing == &key)
                    {
                        global_module_objects.push((key, loaded.id));
                    }
                }
                ModuleSymbolKind::Class => {
                    let key = symbol.name.to_lowercase();
                    if !class_symbols
                        .iter()
                        .any(|(existing, _)| existing.eq_ignore_ascii_case(&key))
                    {
                        class_symbols.push((symbol.name.clone(), loaded.id));
                    }
                }
            }
        }
    }

    let external_base = graph.modules.len() as ModuleId;
    let mut binding_exports = exports.clone();
    for (index, external) in external_modules.iter().enumerate() {
        let placeholder = external_base + index as ModuleId;
        binding_exports.push(ModuleExports {
            module: placeholder,
            name: external.name.clone(),
            exports: external
                .exports
                .iter()
                .map(|export| ExportInfo {
                    module: placeholder,
                    ..export.clone()
                })
                .collect(),
        });
    }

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
                    add_imported_module_objects(
                        module_id,
                        &modules_by_id,
                        &exports_by_id,
                        &mut import_objects,
                    );
                }
            }
        }
        for (key, module_id) in &global_module_objects {
            import_objects.entry(key.clone()).or_insert(*module_id);
        }
        for (index, external) in external_modules.iter().enumerate() {
            import_objects
                .entry(external.name.to_lowercase())
                .or_insert(external_base + index as ModuleId);
        }
        let context = BindContext {
            imports: hir_imports,
            module_objects: import_objects,
            exports: &binding_exports,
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
                    .find(|v| v.export && names_equal(&v.name, &export.name))
                    .map(|v| v.symbol),
                ExportKind::Method => module
                    .methods
                    .iter()
                    .find(|m| m.export && names_equal(&m.name, &export.name))
                    .map(|m| m.symbol),
            };
        }
    }
    let mut items = diagnostics.into_vec();
    items.sort_by_key(|d| (d.span.source.0, d.span.start, d.span.end));
    LinkedProgram {
        modules,
        exports,
        class_symbols,
        class_only_modules,
        diagnostics: items,
    }
}

/// Registers the module objects provided by an imported file/directory target.
/// OneScript library classes are types only and are not added as module
/// objects; library modules use their declared symbol name. Ordinary modules
/// keep the file-stem naming used by bslco.
fn add_imported_module_objects(
    module_id: ModuleId,
    modules_by_id: &HashMap<ModuleId, &crate::module_graph::LoadedModule>,
    exports_by_id: &HashMap<ModuleId, &ModuleExports>,
    import_objects: &mut HashMap<String, ModuleId>,
) {
    if let Some(target) = modules_by_id.get(&module_id) {
        if !target.symbols.is_empty() {
            for symbol in &target.symbols {
                if symbol.kind == ModuleSymbolKind::Module {
                    import_objects.insert(symbol.name.to_lowercase(), module_id);
                }
            }
            return;
        }
    }
    if let Some(export_module) = exports_by_id.get(&module_id) {
        if !export_module.name.eq_ignore_ascii_case("package-loader") {
            import_objects.insert(export_module.name.to_lowercase(), module_id);
        }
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
