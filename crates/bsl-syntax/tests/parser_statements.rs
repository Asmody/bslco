use bsl_syntax::{parse_code_batch, SourceId, SourceText, Stmt};

fn parse(src: &str) -> (Vec<Stmt>, Vec<bsl_syntax::Diagnostic>) {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let out = parse_code_batch(&text);
    (out.statements, out.diagnostics)
}

fn parse_ok(src: &str) -> Vec<Stmt> {
    let (statements, diagnostics) = parse(src);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics for {src:?}: {diagnostics:?}"
    );
    statements
}

#[test]
fn assignment_and_call_statement() {
    let stmts = parse_ok("А = 1 + 2; Метод(1, 2);");
    assert_eq!(stmts.len(), 2);
    assert!(matches!(stmts[0], Stmt::Assign { .. }));
    assert!(matches!(stmts[1], Stmt::Expr { .. }));
}

#[test]
fn control_flow_constructs() {
    let stmts = parse_ok(
        "Если А Тогда Б = 1; ИначеЕсли В Тогда Б = 2; Иначе Б = 3; КонецЕсли; \
         Пока А Цикл А = А - 1; КонецЦикла; \
         Для Индекс = 1 По 10 Цикл Б = Индекс; КонецЦикла; \
         Для Каждого Эл Из Массив Цикл Б = Эл; КонецЦикла;",
    );
    assert_eq!(stmts.len(), 4);
    match &stmts[0] {
        Stmt::If {
            branches,
            else_branch,
            ..
        } => {
            assert_eq!(branches.len(), 2);
            assert!(else_branch.is_some());
        }
        other => panic!("expected If, got {other:?}"),
    }
    assert!(matches!(stmts[1], Stmt::While { .. }));
    assert!(matches!(stmts[2], Stmt::For { .. }));
    assert!(matches!(stmts[3], Stmt::ForEach { .. }));
}

#[test]
fn try_raise_flow_control_and_goto() {
    let stmts = parse_ok(
        "Попытка А = 1; Исключение Б = 2; КонецПопытки; \
         ВызватьИсключение \"ошибка\"; Возврат 1; Возврат; Продолжить; Прервать; \
         Перейти ~Метка; ~Метка:",
    );
    assert!(matches!(stmts[0], Stmt::Try { .. }));
    assert!(matches!(stmts[1], Stmt::Raise { .. }));
    assert!(matches!(stmts[2], Stmt::Return { value: Some(_), .. }));
    assert!(matches!(stmts[3], Stmt::Return { value: None, .. }));
    assert!(matches!(stmts[4], Stmt::Continue { .. }));
    assert!(matches!(stmts[5], Stmt::Break { .. }));
    assert!(matches!(stmts[6], Stmt::Goto { .. }));
    assert!(matches!(stmts[7], Stmt::Label { .. }));
}

#[test]
fn execute_and_event_handlers() {
    let stmts = parse_ok(
        "Выполнить \"А = 1\"; \
         Выполнить(Код); \
         ДобавитьОбработчик Источник.Событие, ЭтотОбъект.Обработчик; \
         УдалитьОбработчик Источник.Событие, ЭтотОбъект.Обработчик;",
    );
    assert!(matches!(stmts[0], Stmt::Execute { .. }));
    assert!(matches!(stmts[1], Stmt::Execute { .. }));
    assert!(matches!(stmts[2], Stmt::AddHandler { .. }));
    assert!(matches!(stmts[3], Stmt::RemoveHandler { .. }));
}

#[test]
fn local_var_declaration() {
    let stmts = parse_ok("Перем ИмяФайла, СтрокаЗапуска;");
    match &stmts[0] {
        Stmt::Var(v) => assert_eq!(v.names.len(), 2),
        other => panic!("expected Var, got {other:?}"),
    }
}

#[test]
fn missing_semicolon_recovers_and_keeps_parsing_next_statement() {
    let (stmts, diagnostics) = parse("А = 1\nБ = 2;");
    assert_eq!(stmts.len(), 2);
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "parse.expected_semicolon"));
}

#[test]
fn missing_endif_reports_diagnostic() {
    let (_, diagnostics) = parse("Если А Тогда Б = 1;");
    assert!(diagnostics.iter().any(|d| d.code == "parse.expected_endif"));
}

#[test]
fn bare_raise_has_no_value() {
    let stmts = parse_ok("Попытка ВызватьИсключение; Исключение ВызватьИсключение; КонецПопытки;");
    match &stmts[0] {
        Stmt::Try {
            body, except_body, ..
        } => {
            assert!(matches!(body.as_slice(), [Stmt::Raise { value: None, .. }]));
            assert!(matches!(
                except_body.as_slice(),
                [Stmt::Raise { value: None, .. }]
            ));
        }
        other => panic!("expected Try, got {other:?}"),
    }
}

#[test]
fn excessively_nested_statements_report_depth_diagnostic() {
    let source = format!(
        "{}А = 1;{}",
        "Если Истина Тогда ".repeat(300),
        " КонецЕсли;".repeat(300)
    );
    let (_statements, diagnostics) = parse(&source);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "parse.nesting_too_deep"),
        "expected nesting diagnostic, got {diagnostics:?}"
    );
}
