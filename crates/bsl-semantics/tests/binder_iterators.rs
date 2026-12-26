use bsl_semantics::{bind_module, BindResult, ContextRegistry};
use bsl_syntax::{parse_module, Diagnostic, SourceId, SourceText};

fn bind_source(src: &str) -> (Vec<Diagnostic>, BindResult) {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    let result = bind_module(&parsed.module, &ContextRegistry::new());
    (parsed.diagnostics, result)
}

#[test]
fn iterator_directive_without_next_method_reports_diagnostic() {
    for directive in ["#Итератор", "#iterator", "#ITERATOR"] {
        let source = format!("{directive}\nПроцедура Привет()\nКонецПроцедуры\n");
        let (parse_diagnostics, result) = bind_source(&source);
        assert!(
            parse_diagnostics.is_empty(),
            "parse diagnostics for {source:?}: {parse_diagnostics:?}"
        );
        let matching: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "sem.iterator_missing_next")
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "diagnostics for {source:?}: {:?}",
            result.diagnostics
        );
        assert_eq!(
            matching[0].message,
            "Обязательный метод Следующий отсутствует"
        );
    }
}

#[test]
fn iterator_directive_accepts_case_insensitive_next_method() {
    for method in ["Следующий", "следующий", "СЛЕДУЮЩИЙ"] {
        let source = format!("#Итератор\nФункция {method}()\nКонецФункции\n");
        let (parse_diagnostics, result) = bind_source(&source);
        assert!(
            parse_diagnostics.is_empty(),
            "parse diagnostics for {source:?}: {parse_diagnostics:?}"
        );
        assert!(
            result.diagnostics.is_empty(),
            "unexpected diagnostics for {source:?}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn module_without_iterator_directive_needs_no_next_method() {
    let (parse_diagnostics, result) = bind_source("Процедура Привет()\nКонецПроцедуры\n");
    assert!(
        parse_diagnostics.is_empty(),
        "parse diagnostics: {parse_diagnostics:?}"
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
}

#[test]
fn iterator_constructor_annotation_is_accepted_when_next_exists() {
    let source = "&Итератор\n\
                  Процедура ПриСозданииОбъекта()\n\
                  КонецПроцедуры\n\
                  Функция Следующий()\n\
                  КонецФункции\n";
    let (parse_diagnostics, result) = bind_source(source);
    assert!(
        parse_diagnostics.is_empty(),
        "parse diagnostics: {parse_diagnostics:?}"
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
}

#[test]
fn bare_new_identifier_remains_class_alias_when_local_has_same_name() {
    let source = "Процедура Тест()\n\
                  \x20   Коллекция = Новый Коллекция;\n\
                  КонецПроцедуры\n";
    let (parse_diagnostics, result) = bind_source(source);
    assert!(
        parse_diagnostics.is_empty(),
        "parse diagnostics: {parse_diagnostics:?}"
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let method = &result.module.methods[0];
    let bsl_semantics::HirStmt::Assign { value, .. } = &method.body[0] else {
        panic!("expected assignment, got {:?}", method.body);
    };
    match value {
        bsl_semantics::HirExpr::New { type_ref, .. } => match type_ref {
            bsl_semantics::HirNewType::Unresolved { name, .. } => {
                assert_eq!(name, "Коллекция");
            }
            other => panic!("expected unresolved class alias, got {other:?}"),
        },
        other => panic!("expected New expression, got {other:?}"),
    }
}
