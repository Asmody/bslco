use std::sync::OnceLock;

use bsl_stdlib::{FUNCTIONS, GLOBAL_PROPERTIES, TYPES};

use crate::registry::ContextRegistry;
use crate::symbols::ParamInfo;

/// Returns the cached standard BSL context registry built from the
/// declarative catalog in `bsl-stdlib`.
pub fn standard_registry() -> ContextRegistry {
    static REGISTRY: OnceLock<ContextRegistry> = OnceLock::new();
    REGISTRY.get_or_init(build_standard_registry).clone()
}

fn build_standard_registry() -> ContextRegistry {
    let mut registry = ContextRegistry::new();
    for spec in TYPES {
        registry.register_type(spec.name, spec.aliases, spec.constructible);
    }
    for spec in GLOBAL_PROPERTIES {
        registry.register_global_property(spec.name, spec.aliases);
    }
    for spec in FUNCTIONS {
        let mut params = Vec::with_capacity(spec.required + spec.optional);
        for index in 0..spec.required {
            params.push(ParamInfo::required(&format!("Аргумент{}", index + 1)).by_value());
        }
        for index in 0..spec.optional {
            params.push(
                ParamInfo::optional(&format!("Аргумент{}", spec.required + index + 1)).by_value(),
            );
        }
        if spec.variadic {
            if let Some(last) = params.last_mut() {
                last.variadic = true;
            }
        }
        registry.register_global_function(spec.name, spec.aliases, params, true);
    }
    registry
}
