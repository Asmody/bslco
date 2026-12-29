use bsl_semantics::{bind_module, BindResult, ContextRegistry, HirExpr, HirStmt, SymbolKind};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn bind(src: &str) -> BindResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse: {:?}",
        parsed.diagnostics
    );
    bind_module(&parsed.module, &ContextRegistry::new())
}

#[test]
fn if_while_for_foreach_bind_nested_bodies() {
    let result = bind(
        "Перем Массив, А, В;\n\
         Процедура П()\n\
             Если А Тогда\n\
                 Б = 1;\n\
             ИначеЕсли В Тогда\n\
                 Б = 2;\n\
             Иначе\n\
                 Б = 3;\n\
             КонецЕсли;\n\
             Пока Б > 0 Цикл\n\
                 Б = Б - 1;\n\
             КонецЦикла;\n\
             Для Индекс = 1 По 3 Цикл\n\
                 Б = Индекс;\n\
             КонецЦикла;\n\
             Для Каждого Элемент Из Массив Цикл\n\
                 Б = Элемент;\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let body = &result.module.methods[0].body;
    match &body[0] {
        HirStmt::If {
            branches,
            else_branch,
            ..
        } => {
            assert_eq!(branches.len(), 2);
            assert!(branches[0].1.len() == 1);
            assert!(branches[1].1.len() == 1);
            assert_eq!(else_branch.as_ref().unwrap().len(), 1);
        }
        other => panic!("expected If, got {other:?}"),
    }
    assert!(matches!(body[1], HirStmt::While { .. }));
    assert!(matches!(body[2], HirStmt::For { .. }));
    assert!(matches!(body[3], HirStmt::ForEach { .. }));

    for name in ["Индекс", "Элемент"] {
        let sym = result
            .module
            .symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("missing symbol {name}"));
        assert_eq!(sym.kind, SymbolKind::LocalVar);
    }
}

#[test]
fn implicit_local_from_nested_branch_is_visible_after_branch() {
    let result = bind(
        "Процедура П(Условие)\n\
             Если Условие Тогда\n\
                 А = 1;\n\
             КонецЕсли;\n\
             Возврат А;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let symbols: Vec<_> = result
        .module
        .symbols
        .iter()
        .filter(|s| s.name == "А")
        .map(|s| s.kind)
        .collect();
    assert_eq!(symbols, vec![SymbolKind::LocalVar]);
    assert!(matches!(
        &result.module.methods[0].body[1],
        HirStmt::Return {
            value: Some(HirExpr::Var { .. }),
            ..
        }
    ));
}

#[test]
fn try_raise_flow_control_and_goto_bind() {
    let result = bind(
        "Процедура П()\n\
             Попытка\n\
                 А = 1;\n\
             Исключение\n\
                 Б = 2;\n\
             КонецПопытки;\n\
             ВызватьИсключение \"ошибка\";\n\
             ВызватьИсключение;\n\
             Возврат;\n\
             Продолжить;\n\
             Прервать;\n\
             Перейти ~Метка;\n\
             ~Метка:\n\
             Выполнить \"А = 1\";\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let body = &result.module.methods[0].body;
    assert!(matches!(body[0], HirStmt::Try { .. }));
    assert!(matches!(body[1], HirStmt::Raise { value: Some(_), .. }));
    assert!(matches!(body[2], HirStmt::Raise { value: None, .. }));
    assert!(matches!(body[3], HirStmt::Return { value: None, .. }));
    assert!(matches!(body[4], HirStmt::Continue { .. }));
    assert!(matches!(body[5], HirStmt::Break { .. }));
    assert!(matches!(body[6], HirStmt::Goto { ref label, .. } if label == "Метка"));
    assert!(matches!(body[7], HirStmt::Label { ref name, .. } if name == "Метка"));
    assert!(matches!(body[8], HirStmt::Execute { .. }));
}

#[test]
fn invalid_assignment_targets_are_diagnosed() {
    let result = bind(
        "Процедура П()\n\
             1 = 2;\n\
             (1 + 2) = 3;\n\
         КонецПроцедуры",
    );
    let codes: Vec<_> = result.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(
        codes
            .iter()
            .filter(|c| **c == "sem.invalid_assignment_target")
            .count(),
        2,
        "{codes:?}"
    );
}

#[test]
fn foreach_loop_variable_requires_valid_lvalue() {
    let invalid = bind(
        "Перем Массив;\n\
         Процедура П()\n\
             Для Каждого ЭтотОбъект Из Массив Цикл\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    let codes: Vec<_> = invalid.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(
        codes,
        vec!["sem.invalid_assignment_target"],
        "{:?}",
        invalid.diagnostics
    );

    let valid = bind(
        "Перем Массив;\n\
         Процедура П()\n\
             Для Каждого Элемент Из Массив Цикл\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    assert!(valid.diagnostics.is_empty(), "{:?}", valid.diagnostics);
    match &valid.module.methods[0].body[0] {
        HirStmt::ForEach {
            var: HirExpr::Var { symbol, .. },
            ..
        } => {
            assert_eq!(valid.module.symbols.get(*symbol).kind, SymbolKind::LocalVar);
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn module_body_control_flow_binds_with_module_scope() {
    let result = bind(
        "Перем Флаг;\n\
         Если Флаг Тогда\n\
             Начать();\n\
         КонецЕсли;",
    );
    // Начать is unknown → diagnostic, but control flow itself binds.
    assert!(result
        .diagnostics
        .iter()
        .any(|d| d.code == "sem.unknown_identifier"));
    assert!(matches!(result.module.body[0], HirStmt::If { .. }));
}
