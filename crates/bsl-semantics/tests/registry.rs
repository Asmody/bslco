use bsl_semantics::{ContextRegistry, ParamInfo, SymbolKind, SymbolTable};
use bsl_syntax::{SourceId, Span};

fn span() -> Span {
    Span::new(SourceId(0), 0, 1)
}

#[test]
fn registry_finds_types_and_globals_case_insensitively_by_name_and_alias() {
    let mut registry = ContextRegistry::new();
    let array = registry.register_type("Массив", &["Array"], true);
    registry.register_type_method(
        array,
        bsl_semantics::MethodInfo::new("Добавить", vec![ParamInfo::required("Значение")], false)
            .alias("Add"),
    );
    registry.register_global_function(
        "Pow",
        &["Степень"],
        vec![ParamInfo::required("Число"), ParamInfo::required("Степень")],
        true,
    );
    registry.register_global_property("СтатусСообщения", &["MessageStatus"]);

    assert_eq!(registry.find_type("массив").unwrap().id, array);
    assert_eq!(registry.find_type("ARRAY").unwrap().id, array);
    assert!(registry.find_type("НетТакого").is_none());

    assert_eq!(
        registry.find_global_function("pow").unwrap().params.len(),
        2
    );
    assert_eq!(registry.find_global_function("СТЕПЕНЬ").unwrap().id.0, 0);
    assert!(registry.find_global_property("статуссообщения").is_some());
    assert!(registry.find_global_property("MESSAGESTATUS").is_some());
    assert!(registry.find_global_property("Нет").is_none());

    let ty = registry.find_type("Массив").unwrap();
    assert_eq!(ty.methods.len(), 1);
    assert_eq!(ty.methods[0].name, "Добавить");
    assert!(ty.methods[0].aliases.contains(&"Add".to_string()));
    assert!(ty.constructible);
}

#[test]
fn symbols_keep_declaration_order_and_metadata() {
    let mut table = SymbolTable::default();
    assert!(table.is_empty());
    let a = table.add("А", SymbolKind::ModuleVar, true, span(), None);
    let b = table.add(
        "Ф",
        SymbolKind::ModuleMethod,
        false,
        span(),
        Some(vec![ParamInfo::optional("Х")]),
    );
    assert_eq!((a, b), (0, 1));
    assert_eq!(table.len(), 2);
    assert_eq!(table.get(a).kind, SymbolKind::ModuleVar);
    assert_eq!(table.get(b).params.as_ref().unwrap()[0].name, "Х");
    assert!(table.try_get(99).is_none());
    assert_eq!(
        table.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        vec!["А", "Ф"]
    );
}
