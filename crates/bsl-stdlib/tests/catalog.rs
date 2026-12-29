use std::collections::{BTreeMap, BTreeSet};

use bsl_stdlib::{is_vm_only_global, FUNCTIONS, GLOBAL_PROPERTIES, TYPES, VM_ONLY_GLOBALS};

#[test]
fn catalog_primary_names_are_unique_inside_each_namespace() {
    let mut types = BTreeSet::new();
    for spec in TYPES {
        assert!(
            types.insert(spec.name.to_lowercase()),
            "duplicate type {}",
            spec.name
        );
    }
    let mut functions = BTreeSet::new();
    for spec in FUNCTIONS {
        assert!(
            functions.insert(spec.name.to_lowercase()),
            "duplicate function {}",
            spec.name
        );
    }
    let mut properties = BTreeSet::new();
    for spec in GLOBAL_PROPERTIES {
        assert!(
            properties.insert(spec.name.to_lowercase()),
            "duplicate property {}",
            spec.name
        );
    }
}

#[test]
fn catalog_function_names_and_aliases_do_not_collide() {
    let mut owners: BTreeMap<String, &str> = BTreeMap::new();
    for spec in FUNCTIONS {
        let mut own = BTreeSet::new();
        let names = std::iter::once(spec.name).chain(spec.aliases.iter().copied());
        for name in names {
            let lower = name.to_lowercase();
            if !own.insert(lower.clone()) {
                continue; // case variants within one entry (HTTP/Http) are allowed
            }
            if let Some(previous) = owners.insert(lower, spec.name) {
                panic!(
                    "name '{name}' is declared by both '{previous}' and '{}'",
                    spec.name
                );
            }
        }
    }
}

#[test]
fn vm_only_policy_is_lowercase_unique_and_excludes_current_script() {
    let expected = [
        "eval",
        "выполнить",
        "вычислить",
        "загрузитьсценарий",
        "загрузитьсценарийизстроки",
        "подключитьсценарий",
        "рефлектор",
        "вызватьсобытие",
    ];
    assert_eq!(VM_ONLY_GLOBALS, expected);
    assert!(is_vm_only_global("вычислить"));
    assert!(is_vm_only_global("рефлектор"));
    assert!(!is_vm_only_global("текущийсценарий"));
}
