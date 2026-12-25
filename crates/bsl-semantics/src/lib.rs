pub mod binder;
pub mod hir;
pub mod registry;
pub mod symbols;

pub use binder::{bind_module, BindResult};
pub use hir::*;
pub use registry::{
    ContextRegistry, GlobalFunctionId, GlobalFunctionInfo, GlobalPropertyId, GlobalPropertyInfo,
    MethodInfo, PropertyInfo, TypeId, TypeInfo,
};
pub use symbols::{ParamInfo, Symbol, SymbolId, SymbolKind, SymbolTable};
