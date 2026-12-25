pub mod binder;
pub mod hir;
pub mod link;
pub mod module_graph;
pub mod registry;
pub mod symbols;

pub use binder::{bind_module, bind_module_with_imports, BindContext, BindResult};
pub use hir::*;
pub use link::{bind_graph, ExportInfo, ExportKind, LinkedProgram, ModuleExports};
pub use module_graph::{LoadedModule, ModuleGraph, ModuleId, ModuleLoader, ResolvedImport};
pub use registry::{
    ContextRegistry, GlobalFunctionId, GlobalFunctionInfo, GlobalPropertyId, GlobalPropertyInfo,
    MethodInfo, PropertyInfo, TypeId, TypeInfo,
};
pub use symbols::{ParamInfo, Symbol, SymbolId, SymbolKind, SymbolTable};
