use bsl_semantics::{ContextRegistry, ParamInfo};

/// Builds the standard BSL context registry used by the conformance pipeline.
///
/// Builtin global functions declare their parameters as by-value so the binder
/// does not emit by-reference argument modes for variable arguments.
pub fn standard_registry() -> ContextRegistry {
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    registry.register_type("Структура", &["Structure"], true);
    registry.register_type("Соответствие", &["Map"], true);
    for name in ["ТипЗнч", "Строка", "Число", "СтрДлина"] {
        registry.register_global_function(
            name,
            &[],
            vec![ParamInfo::required("Значение").by_value()],
            true,
        );
    }
    registry
}
