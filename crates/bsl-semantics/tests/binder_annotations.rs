use bsl_semantics::{bind_module, BindResult, ContextRegistry};
use bsl_syntax::{parse_module, AnnotationValue, SourceId, SourceText};

fn bind(src: &str) -> BindResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse diagnostics: {:?}",
        parsed.diagnostics
    );
    bind_module(&parsed.module, &ContextRegistry::new())
}

#[test]
fn annotations_on_module_vars_methods_and_params_are_preserved() {
    let result = bind(
        "&АннотацияПеременной(\"значение\")\n\
         Перем Значение Экспорт;\n\
         &АннотацияМетода\n\
         &Внешняя(Вложенная = &Внутренняя(1))\n\
         Процедура Метод(\n\
             &АннотацияПараметра\n\
             Знач Параметр = 1\n\
         )\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);

    assert_eq!(result.module.vars.len(), 1);
    let var = &result.module.vars[0];
    assert!(var.export);
    assert_eq!(var.annotations.len(), 1);
    assert_eq!(var.annotations[0].name.name, "АннотацияПеременной");
    assert_eq!(var.annotations[0].params.len(), 1);
    assert!(matches!(
        var.annotations[0].params[0].value,
        Some(AnnotationValue::Expr(_))
    ));

    assert_eq!(result.module.methods.len(), 1);
    let method = &result.module.methods[0];
    assert_eq!(method.annotations.len(), 2);
    assert_eq!(method.annotations[0].name.name, "АннотацияМетода");
    assert!(method.annotations[0].params.is_empty());
    let outer = &method.annotations[1];
    assert_eq!(outer.name.name, "Внешняя");
    assert_eq!(outer.params.len(), 1);
    assert_eq!(outer.params[0].name.as_ref().unwrap().name, "Вложенная");
    match &outer.params[0].value {
        Some(AnnotationValue::Annotation(inner)) => {
            assert_eq!(inner.name.name, "Внутренняя");
            assert_eq!(inner.params.len(), 1);
        }
        other => panic!("expected nested annotation, got {other:?}"),
    }

    assert_eq!(method.params.len(), 1);
    let param = &method.params[0];
    assert!(param.by_value);
    assert_eq!(param.annotations.len(), 1);
    assert_eq!(param.annotations[0].name.name, "АннотацияПараметра");
    assert!(param.annotations[0].params.is_empty());
}
