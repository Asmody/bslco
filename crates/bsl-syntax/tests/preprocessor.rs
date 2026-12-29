use bsl_syntax::{parse_module, preprocess_with_defines, Defines, Severity, SourceId, SourceText};

fn defines(windows: bool, linux: bool, macos: bool) -> Defines {
    let mut d = Defines::new();
    d.set("Windows", windows);
    d.set("Linux", linux);
    d.set("MacOS", macos);
    d
}

#[test]
fn excludes_code_in_false_branches_and_respects_elseif_else() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Если Windows И Linux Тогда\n\
         !!bad1\n\
         #КонецЕсли\n\
         #Если Windows ИЛИ Linux Тогда // ok\n\
         А = 1;\n\
         #ИначеЕсли НЕ MacOS Тогда\n\
         !!bad2\n\
         #Иначе\n\
         !!bad3\n\
         #КонецЕсли\n",
    );
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(
        pre.diagnostics.is_empty(),
        "diagnostics: {:?}",
        pre.diagnostics
    );
    assert!(!pre.text.contains("!!bad1"));
    assert!(!pre.text.contains("!!bad2"));
    assert!(!pre.text.contains("!!bad3"));
    assert!(pre.text.contains("А = 1;"));

    let stable_source = SourceText::new(
        SourceId(0),
        "stable.os",
        "#Если Истина Тогда\n\
         А = 1;\n\
         #Иначе\n\
         !!\n\
         #КонецЕсли\n",
    );
    let out = parse_module(&stable_source);
    assert!(
        !out.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error),
        "parse diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.body.len(), 1);
}

#[test]
fn nested_conditionals_are_evaluated_with_parent_state() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Если Windows Тогда\n\
         #Если Linux Тогда\n\
         !!inner\n\
         #Иначе\n\
         А = 1;\n\
         #КонецЕсли\n\
         #КонецЕсли\n",
    );
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(!pre.text.contains("!!inner"));
    assert!(pre.text.contains("А = 1;"));
    assert!(pre.diagnostics.is_empty());
}

#[test]
fn unknown_flag_evaluates_to_false_without_error() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Если Клиент Тогда\n\
         А = 1;\n\
         #Иначе\n\
         Б = 2;\n\
         #КонецЕсли\n",
    );
    let pre = preprocess_with_defines(&source, &Defines::new());
    assert!(
        pre.diagnostics.is_empty(),
        "diagnostics: {:?}",
        pre.diagnostics
    );
    assert!(!pre.text.contains("А = 1;"));
    assert!(pre.text.contains("Б = 2;"));

    let out = parse_module(&source);
    assert!(
        out.diagnostics.is_empty(),
        "diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.body.len(), 1);

    let only_false = SourceText::new(
        SourceId(0),
        "t.os",
        "#Если Клиент Тогда\nА = 1;\n#КонецЕсли\n",
    );
    let out = parse_module(&only_false);
    assert!(
        out.diagnostics.is_empty(),
        "diagnostics: {:?}",
        out.diagnostics
    );
    assert!(out.module.body.is_empty());
}

#[test]
fn else_and_endif_with_trailing_arguments_are_reported() {
    let cases = [
        ("#Если Истина Тогда\n#Иначе лишнее\n#КонецЕсли\n", "#Иначе"),
        ("#Если Истина Тогда\n#Else лишнее\n#КонецЕсли\n", "#Иначе"),
        ("#Если Истина Тогда\n#КонецЕсли лишнее\n", "#КонецЕсли"),
        ("#Если Истина Тогда\n#EndIf лишнее\n", "#КонецЕсли"),
    ];
    for (text, expected_name) in cases {
        let source = SourceText::new(SourceId(0), "t.os", text);
        let pre = preprocess_with_defines(&source, &Defines::new());
        let reported: Vec<_> = pre
            .diagnostics
            .iter()
            .filter(|d| d.code == "preproc.unexpected_arguments")
            .collect();
        assert_eq!(
            reported.len(),
            1,
            "source: {text:?}, diagnostics: {:?}",
            pre.diagnostics
        );
        assert!(
            reported[0].message.contains(expected_name),
            "message: {}",
            reported[0].message
        );
        assert!(reported[0].span.start < reported[0].span.end);
    }

    let clean = SourceText::new(
        SourceId(0),
        "t.os",
        "#Если Истина Тогда // комментарий\n\
         А = 1;\n\
         #Else // комментарий\n\
         Б = 2;\n\
         #EndIf // комментарий\n",
    );
    let pre = preprocess_with_defines(&clean, &Defines::new());
    assert!(
        pre.diagnostics.is_empty(),
        "diagnostics: {:?}",
        pre.diagnostics
    );
    assert!(pre.text.contains("А = 1;"));
    assert!(!pre.text.contains("Б = 2;"));
}

#[test]
fn multiline_directive_is_reported() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Если Windows\n или Linux\n Тогда\n//!!\n#КонецЕсли\n",
    );
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(
        pre.diagnostics
            .iter()
            .any(|d| d.code == "preproc.multiline_directive"),
        "diagnostics: {:?}",
        pre.diagnostics
    );
}

#[test]
fn unterminated_conditional_is_reported() {
    let source = SourceText::new(SourceId(0), "t.os", "#Если Windows Тогда\nА = 1;\n");
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(pre
        .diagnostics
        .iter()
        .any(|d| d.code == "preproc.unterminated_conditional"));
}

#[test]
fn regions_and_imports_pass_through_and_are_case_insensitive() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Использовать asserts\n#RegioN Область1\n#КонецОбласти\n",
    );
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(pre.diagnostics.is_empty());
    assert!(pre.text.contains("#RegioN Область1"));
    let out = parse_module(&source);
    assert_eq!(out.module.imports.len(), 1);
    assert_eq!(out.module.regions.len(), 1);
    assert_eq!(out.module.regions[0].name, "Область1");
}

#[test]
fn parse_module_reports_import_after_code() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Использовать asserts\n\nПроцедура ЗдесьНачатКод()\nКонецПроцедуры\n\n#Использовать logos\n",
    );
    let out = parse_module(&source);
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.import_not_at_top"));
}
