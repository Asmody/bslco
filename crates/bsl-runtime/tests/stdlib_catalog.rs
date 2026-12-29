use std::collections::BTreeMap;

use bsl_runtime::builtins::{lookup_builtin, BuiltinId};
use bsl_stdlib::{is_vm_only_global, FunctionSpec, FUNCTIONS, VM_ONLY_GLOBALS};

/// Functions resolved by the VM/runtime outside `builtins::lookup_builtin`
/// (dynamic script loading, eval and current-script metadata).
const RUNTIME_SPECIAL_GLOBALS: &[&str] = &[
    "вычислить",
    "загрузитьсценарий",
    "подключитьсценарий",
    "текущийсценарий",
    "стартовыйсценарий",
];

fn spec_names(spec: &FunctionSpec) -> impl Iterator<Item = String> + '_ {
    std::iter::once(spec.name.to_string()).chain(spec.aliases.iter().map(|alias| alias.to_string()))
}

#[test]
fn catalog_functions_resolve_to_runtime_builtins() {
    for spec in FUNCTIONS {
        let canonical = spec.name.to_lowercase();
        let canonical_id = lookup_builtin(&canonical);
        if canonical_id.is_none() {
            assert!(
                RUNTIME_SPECIAL_GLOBALS.contains(&canonical.as_str()),
                "catalog function '{}' is not handled by runtime builtins or a documented special global",
                spec.name
            );
        }
        for alias in spec.aliases {
            let lower = alias.to_lowercase();
            match lookup_builtin(&lower) {
                Some(alias_id) => assert_eq!(
                    Some(alias_id),
                    canonical_id,
                    "alias '{}' of '{}' resolves to a different builtin",
                    alias,
                    spec.name
                ),
                None => assert!(
                    RUNTIME_SPECIAL_GLOBALS.contains(&canonical.as_str()),
                    "alias '{}' of '{}' has no runtime builtin mapping",
                    alias,
                    spec.name
                ),
            }
        }
    }
}

#[test]
fn builtin_canonical_names_are_in_catalog() {
    let catalog: BTreeMap<String, &str> = FUNCTIONS
        .iter()
        .flat_map(|spec| {
            spec_names(spec)
                .into_iter()
                .map(move |name| (name.to_lowercase(), spec.name))
        })
        .collect();
    for id in BuiltinId::ALL {
        let canonical = id.canonical();
        assert!(
            catalog.contains_key(canonical),
            "builtin canonical '{}' is missing from the bsl-stdlib catalog",
            canonical
        );
    }
    assert_eq!(lookup_builtin("isfile"), lookup_builtin("этофайл"));
    assert_eq!(lookup_builtin("isdir"), lookup_builtin("этокаталог"));
    assert_eq!(catalog.get("isfile").copied(), Some("ЭтоФайл"));
    assert_eq!(catalog.get("isdir").copied(), Some("ЭтоКаталог"));
}

#[test]
fn catalog_function_aliases_do_not_collide() {
    let mut owners: BTreeMap<String, &str> = BTreeMap::new();
    for spec in FUNCTIONS {
        let mut own = std::collections::BTreeSet::new();
        for name in spec_names(spec) {
            let lower = name.to_lowercase();
            if !own.insert(lower.clone()) {
                continue; // case variants within one entry (HTTP/Http) are allowed
            }
            if let Some(previous) = owners.insert(lower.clone(), spec.name) {
                panic!(
                    "name '{name}' is declared by both '{previous}' and '{}'",
                    spec.name
                );
            }
        }
    }
}

#[test]
fn vm_only_policy_is_single_source() {
    let catalog_names: std::collections::BTreeSet<String> = FUNCTIONS
        .iter()
        .flat_map(|spec| spec_names(spec))
        .map(|name| name.to_lowercase())
        .collect();
    for name in VM_ONLY_GLOBALS {
        assert_eq!(
            *name,
            name.to_lowercase(),
            "VM-only name must be lowercase: {name}"
        );
        assert!(is_vm_only_global(name));
        let is_language_special = matches!(*name, "выполнить" | "рефлектор");
        assert!(
            catalog_names.contains(*name) || is_language_special,
            "VM-only name '{name}' must be declared in bsl-stdlib or be a documented language special"
        );
    }
    assert!(!is_vm_only_global("текущийсценарий"));
    assert!(!is_vm_only_global("стрдлина"));
}
