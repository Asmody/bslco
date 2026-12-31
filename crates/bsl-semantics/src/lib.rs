pub mod binder;
pub mod hir;
pub mod link;
pub mod module_graph;
pub mod registry;
mod standard;
pub mod symbols;

pub use binder::{
    bind_module, bind_module_with_imports, bind_snippet_expression, bind_snippet_statements,
    BindContext, BindResult, SnippetBindResult,
};
pub use hir::*;
pub use link::{
    bind_graph, bind_graph_with_external, ExportInfo, ExportKind, ExternalModule, LinkedProgram,
    ModuleExports,
};
pub use module_graph::{
    LoadedModule, ModuleGraph, ModuleId, ModuleSymbol, ModuleSymbolKind, ResolvedImport,
};
pub use registry::{
    ContextRegistry, GlobalFunctionId, GlobalFunctionInfo, GlobalPropertyId, GlobalPropertyInfo,
    MethodInfo, PropertyInfo, TypeId, TypeInfo,
};
pub use standard::standard_registry;
pub use symbols::{ParamInfo, Symbol, SymbolId, SymbolKind, SymbolTable};
