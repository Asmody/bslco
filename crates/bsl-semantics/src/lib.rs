pub mod binder;
pub mod hir;
pub mod module_graph;
pub mod registry;
pub mod symbols;

pub use binder::{bind_module, BindResult};
pub use hir::*;
pub use module_graph::{LoadedModule, ModuleGraph, ModuleId, ModuleLoader, ResolvedImport};
pub use registry::{
    ContextRegistry, GlobalFunctionId, GlobalFunctionInfo, GlobalPropertyId, GlobalPropertyInfo,
    MethodInfo, PropertyInfo, TypeId, TypeInfo,
};
pub use symbols::{ParamInfo, Symbol, SymbolId, SymbolKind, SymbolTable};
