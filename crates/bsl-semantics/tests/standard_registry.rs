use bsl_semantics::standard_registry;

#[test]
fn standard_registry_is_built_from_bsl_stdlib_catalog() {
    let registry = standard_registry();
    assert!(registry.find_type("Массив").is_some());
    assert!(registry.find_type("Array").is_some());
    assert!(registry.find_global_property("Символы").is_some());
    assert!(registry.find_global_property("Chars").is_some());

    let template = registry
        .find_global_function("СтрШаблон")
        .expect("СтрШаблон must be registered");
    assert_eq!(template.params.len(), 11);
    assert!(template.params[0].by_value);
    assert!(!template.params[0].optional);
    assert!(template.params[1].optional);
    assert!(template.params[1].by_value);

    let min = registry
        .find_global_function("Мин")
        .expect("Мин must be registered");
    assert_eq!(min.params.len(), 1);
    assert!(min.params[0].by_value);
    assert!(min.params[0].variadic);

    assert!(registry.find_global_function("IsFile").is_some());
    assert!(registry.find_global_function("IsDir").is_some());
}
