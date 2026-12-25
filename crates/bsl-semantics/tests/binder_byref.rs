use bsl_semantics::{
    bind_module, BindResult, ContextRegistry, HirArgMode, HirCallTarget, HirExpr, HirStmt,
};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn bind(src: &str) -> BindResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    bind_module(&parsed.module, &ContextRegistry::new())
}

#[test]
fn byref_and_by_value_arg_modes_follow_param_declarations() {
    let result = bind(
        "Перем Об, М;\n\
         Процедура Изменить(А)\n\
             А = 5;\n\
         КонецПроцедуры\n\
         Функция Значение(Знач А)\n\
             Возврат А;\n\
         КонецФункции\n\
         Процедура Тест()\n\
             Х = 1;\n\
             Изменить(Х);\n\
             Изменить(Об.Поле);\n\
             Изменить(М[1]);\n\
             Значение(Х);\n\
             Значение(5);\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let body = &result.module.methods[2].body;
    for index in 1..=3 {
        match &body[index] {
            HirStmt::Expr { expr: HirExpr::Call { target: HirCallTarget::Method { name, .. }, arg_modes, .. }, .. } => {
                assert_eq!(name, "Изменить");
                assert_eq!(arg_modes, &vec![HirArgMode::ByRef], "stmt {index}");
            }
            other => panic!("expected local method call, got {other:?}"),
        }
    }
    for index in 4..=5 {
        match &body[index] {
            HirStmt::Expr { expr: HirExpr::Call { target: HirCallTarget::Method { name, .. }, arg_modes, .. }, .. } => {
                assert_eq!(name, "Значение");
                assert_eq!(arg_modes, &vec![HirArgMode::Value], "stmt {index}");
            }
            other => panic!("expected local function call, got {other:?}"),
        }
    }
}

#[test]
fn omitted_argument_is_passed_by_value_without_diagnostics() {
    let result = bind(
        "Процедура П(А, Б)\n\
         КонецПроцедуры\n\
         Процедура Тест()\n\
             П(, 4);\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    match &result.module.methods[1].body[0] {
        HirStmt::Expr {
            expr: HirExpr::Call { target: HirCallTarget::Method { name, .. }, args, arg_modes, .. },
            ..
        } => {
            assert_eq!(name, "П");
            assert_eq!(arg_modes, &vec![HirArgMode::Value, HirArgMode::Value]);
            assert!(matches!(args[0], HirExpr::Omitted { .. }));
            assert!(matches!(args[1], HirExpr::Number { .. }));
        }
        other => panic!("expected call, got {other:?}"),
    }
}

#[test]
fn non_lvalue_and_omitted_args_fall_back_to_value() {
    let result = bind(
        "Процедура Изменить(А)\n\
         КонецПроцедуры\n\
         Процедура ИзменитьДва(А, Б)\n\
         КонецПроцедуры\n\
         Функция Ф()\n\
             Возврат 1;\n\
         КонецФункции\n\
         Процедура Тест()\n\
             Изменить(5);\n\
             Изменить(Ф());\n\
             ИзменитьДва(, 4);\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let body = &result.module.methods[3].body;
    for index in 0..=1 {
        match &body[index] {
            HirStmt::Expr { expr: HirExpr::Call { arg_modes, .. }, .. } => {
                assert_eq!(arg_modes, &vec![HirArgMode::Value], "stmt {index}");
            }
            other => panic!("expected call, got {other:?}"),
        }
    }
    match &body[2] {
        HirStmt::Expr { expr: HirExpr::Call { args, arg_modes, .. }, .. } => {
            assert_eq!(arg_modes, &vec![HirArgMode::Value, HirArgMode::Value]);
            assert!(matches!(args[0], HirExpr::Omitted { .. }));
            assert!(matches!(args[1], HirExpr::Number { .. }));
        }
        other => panic!("expected call, got {other:?}"),
    }
}

#[test]
fn this_and_method_ref_args_fall_back_to_value() {
    let result = bind(
        "Процедура Изменить(А)\n\
         КонецПроцедуры\n\
         Функция Вспомогательная()\n\
             Возврат 1;\n\
         КонецФункции\n\
         Процедура Тест()\n\
             Изменить(ЭтотОбъект);\n\
             Изменить(Вспомогательная);\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let body = &result.module.methods[2].body;
    for (index, stmt) in body.iter().enumerate().take(2) {
        match stmt {
            HirStmt::Expr { expr: HirExpr::Call { arg_modes, .. }, .. } => {
                assert_eq!(arg_modes, &vec![HirArgMode::Value], "stmt {index}");
            }
            other => panic!("expected call, got {other:?}"),
        }
    }
}
