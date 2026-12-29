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
        !out.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error),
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
        !out.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error),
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
        !out.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error),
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
    assert!(matches!(
        &method.params[3].default,
        Some(Expr::Undefined { .. })
    ));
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
        !out.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error),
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

#[test]
fn inline_comments_are_stripped_from_directives() {
    let out = parse(
        "#Использовать asserts // комментарий\n\
         #Использовать \"x\" // комментарий\n\
         #Использовать \"a b\" // комментарий\n\
         #Использовать \"a//b\" // комментарий\n\
         #Область X // комментарий\n\
         #native // комментарий\n\
         #КонецОбласти // комментарий\n",
    );
    assert!(
        out.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    let paths: Vec<&str> = out
        .module
        .imports
        .iter()
        .map(|import| import.path.as_str())
        .collect();
    assert_eq!(paths, vec!["asserts", "x", "a b", "a//b"]);
    assert_eq!(out.module.regions.len(), 1);
    assert_eq!(out.module.regions[0].name, "X");
    assert_eq!(out.module.module_directives.len(), 1);
    assert_eq!(out.module.module_directives[0].name, "native");
}

#[test]
fn quoted_import_with_spaces_stays_valid() {
    let out = parse("#Использовать \"a b\"\n");
    assert!(
        !out.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.imports.len(), 1);
    assert_eq!(out.module.imports[0].path, "a b");
}

#[test]
fn malformed_imports_are_reported_without_recording() {
    let cases = [
        ("#Использовать\n", "parse.import_empty"),
        ("#Использовать   // комментарий\n", "parse.import_empty"),
        ("#Использовать \"\"\n", "parse.import_empty"),
        ("#Использовать a b\n", "parse.import_extra_arguments"),
        ("#Использовать \"a\" b\n", "parse.import_extra_arguments"),
        ("#Использовать \"a\n", "parse.import_unterminated_string"),
    ];
    for (source, expected_code) in cases {
        let out = parse(source);
        let matching: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.code == expected_code)
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "source {source:?}, diagnostics: {:?}",
            out.diagnostics
        );
        assert!(matching[0].span.start < matching[0].span.end);
        assert!(
            !matching[0].message.is_empty(),
            "empty message for {source:?}"
        );
        assert!(
            out.module.imports.is_empty(),
            "bogus import stored for {source:?}: {:?}",
            out.module.imports
        );
    }
}

#[test]
fn malformed_regions_are_reported_without_recording() {
    let cases = [
        ("#Область\n", "parse.region_empty_name"),
        ("#Область   // комментарий\n", "parse.region_empty_name"),
        ("#Область 123\n", "parse.invalid_region_name"),
        ("#Область 1А\n", "parse.invalid_region_name"),
        ("#Область X Y\n", "parse.region_extra_arguments"),
    ];
    for (source, expected_code) in cases {
        let out = parse(source);
        let matching: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.code == expected_code)
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "source {source:?}, diagnostics: {:?}",
            out.diagnostics
        );
        assert!(matching[0].span.start < matching[0].span.end);
        assert!(!matching[0].message.is_empty());
        assert!(
            out.module.regions.is_empty(),
            "bogus region stored for {source:?}: {:?}",
            out.module.regions
        );
    }

    let out = parse("#Область 123\n#КонецОбласти\n");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.invalid_region_name"));
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.unmatched_region_end"));

    let valid = parse("#Область _X1\n#КонецОбласти\n");
    assert!(
        valid.diagnostics.is_empty(),
        "diagnostics: {:?}",
        valid.diagnostics
    );
    assert_eq!(valid.module.regions.len(), 1);
    assert_eq!(valid.module.regions[0].name, "_X1");
}

#[test]
fn duplicate_or_conflicting_runtime_directives_are_reported() {
    for source in [
        "#native\n#native\n",
        "#native\n#stack\n",
        "#stack\n#native\n",
        "#stack\n#stack\n",
    ] {
        let out = parse(source);
        let duplicates: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.code == "parse.duplicate_directive")
            .collect();
        assert_eq!(
            duplicates.len(),
            1,
            "source {source:?}, diagnostics: {:?}",
            out.diagnostics
        );
        assert!(duplicates[0].span.start < duplicates[0].span.end);
        assert!(!duplicates[0].message.is_empty());
        assert_eq!(out.module.module_directives.len(), 1);
    }

    let out = parse("#native extra // комментарий\n");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.directive_extra_arguments"));
    assert!(out.module.module_directives.is_empty());
}

#[test]
fn iterator_module_directive_is_recognized_case_insensitively() {
    for (source, expected_name) in [
        ("#Итератор\nФункция Следующий()\nКонецФункции\n", "итератор"),
        ("#ITERATOR\nПроцедура Привет() КонецПроцедуры\n", "iterator"),
    ] {
        let out = parse(source);
        assert!(
            out.diagnostics.is_empty(),
            "unexpected diagnostics for {source:?}: {:?}",
            out.diagnostics
        );
        assert_eq!(out.module.module_directives.len(), 1, "source {source:?}");
        assert_eq!(
            out.module.module_directives[0].name, expected_name,
            "source {source:?}"
        );
    }
}

#[test]
fn iterator_directive_after_module_content_is_error() {
    let out = parse("Процедура Привет() КонецПроцедуры\n#Итератор\n");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.directive_not_at_top"));
    assert!(out.module.module_directives.is_empty());
}
