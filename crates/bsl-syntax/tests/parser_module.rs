use bsl_syntax::{
    lex, parse_module_tokens, AnnotationValue, Expr, MethodKind, ParseOutput, Severity, SourceId,
    SourceText, Stmt,
};

fn parse(src: &str) -> ParseOutput {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let lexed = lex(&text);
    let mut out = parse_module_tokens(&text, &lexed.tokens);
    let mut diagnostics = lexed.diagnostics;
    diagnostics.extend(out.diagnostics);
    out.diagnostics = diagnostics;
    out
}

#[test]
fn module_with_imports_directives_vars_methods_and_body() {
    let out = parse(
        "#Использовать asserts\n\
         #native\n\
         Перем Старт, Стоп Экспорт;\n\
         Функция Тест() Экспорт\n\
             Возврат 1;\n\
         КонецФункции\n\
         Тест();",
    );
    assert!(
        !out.diagnostics.iter().any(|d| d.severity == Severity::Error),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.imports.len(), 1);
    assert_eq!(out.module.imports[0].path, "asserts");
    assert_eq!(out.module.module_directives.len(), 1);
    assert_eq!(out.module.module_directives[0].name, "native");
    assert_eq!(out.module.vars.len(), 1);
    assert_eq!(out.module.vars[0].names.len(), 2);
    assert!(out.module.vars[0].export);
    assert_eq!(out.module.methods.len(), 1);
    assert_eq!(out.module.methods[0].kind, MethodKind::Function);
    assert!(out.module.methods[0].export);
    assert_eq!(out.module.body.len(), 1);
}

#[test]
fn quoted_import_and_import_after_code_is_error() {
    let out = parse("#Использовать \"component\"\nПерем А;\n#Использовать logos\n");
    assert_eq!(out.module.imports[0].path, "component");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.import_not_at_top"));
}

#[test]
fn regions_are_recorded_case_insensitively() {
    let out = parse(
        "#RegioN Область1\nФункция Ф() Экспорт\nКонецФункции\n#EnDRegion\n\
         #Область Вложенная\n#КонецОбласти\n",
    );
    assert!(
        !out.diagnostics.iter().any(|d| d.severity == Severity::Error),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.regions.len(), 2);
    assert_eq!(out.module.regions[0].name, "Область1");
    assert_eq!(out.module.regions[1].name, "Вложенная");
}

#[test]
fn annotations_on_methods_params_and_nested_values() {
    let out = parse(
        "&АннотацияБезПараметра\n\
         &Аннотация(П = &ТожеАннотация(Х, Имя = \"знач\", 4, -5))\n\
         Процедура САннотированнымиПараметрами(\n\
             &АннотацияДляПараметра\n\
             Знач Парам1,\n\
             &АннотацияДляПараметра1\n\
             &АннотацияДляПараметра2(СПараметрами = 3, 4, -5)\n\
             Знач Парам2,\n\
             Парам3,\n\
             Парам4 = Неопределено\n\
         ) Экспорт\n\
         КонецПроцедуры",
    );
    assert!(
        !out.diagnostics.iter().any(|d| d.severity == Severity::Error),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    let method = &out.module.methods[0];
    assert_eq!(method.annotations.len(), 2);
    let outer = &method.annotations[1];
    assert_eq!(outer.name.name, "Аннотация");
    assert_eq!(outer.params.len(), 1);
    assert_eq!(outer.params[0].name.as_ref().unwrap().name, "П");
    match &outer.params[0].value {
        Some(AnnotationValue::Annotation(inner)) => {
            assert_eq!(inner.name.name, "ТожеАннотация");
            assert_eq!(inner.params.len(), 4);
            assert_eq!(inner.params[0].name.as_ref().unwrap().name, "Х");
            assert!(inner.params[0].value.is_none());
            assert_eq!(inner.params[1].name.as_ref().unwrap().name, "Имя");
            assert!(matches!(
                &inner.params[1].value,
                Some(AnnotationValue::Expr(Expr::String { .. }))
            ));
            assert!(inner.params[2].name.is_none());
            assert!(matches!(
                &inner.params[3].value,
                Some(AnnotationValue::Expr(Expr::Unary { .. }))
            ));
        }
        other => panic!("expected nested annotation, got {other:?}"),
    }
    assert_eq!(method.params.len(), 4);
    assert!(method.params[0].by_value);
    assert_eq!(method.params[0].annotations.len(), 1);
    assert_eq!(method.params[1].annotations.len(), 2);
    assert!(matches!(&method.params[3].default, Some(Expr::Undefined { .. })));
}

#[test]
fn method_body_may_use_keyword_member_and_body_statement() {
    let out = parse(
        "Процедура П() Экспорт\n\
             Действие.Выполнить(1);\n\
             Если А Тогда Б = 1; КонецЕсли;\n\
         КонецПроцедуры",
    );
    assert!(
        !out.diagnostics.iter().any(|d| d.severity == Severity::Error),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.methods[0].body.len(), 2);
    assert!(matches!(&out.module.methods[0].body[0], Stmt::Expr { .. }));
}

#[test]
fn unknown_directive_reports_error() {
    let out = parse("#Неизвестная директива\n");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.unknown_directive"));
}
