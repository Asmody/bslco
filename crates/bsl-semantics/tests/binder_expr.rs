use bsl_semantics::{
    bind_module, BindResult, ContextRegistry, HirCallTarget, HirExpr, HirNewType, HirStmt,
    ParamInfo, SymbolKind,
};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn registry() -> ContextRegistry {
    let mut r = ContextRegistry::new();
    r.register_type("Массив", &["Array"], true);
    r.register_global_function(
        "Pow",
        &[],
        vec![ParamInfo::required("Число"), ParamInfo::required("Степень")],
        true,
    );
    r.register_global_function(
        "СтрПолучитьСтроку",
        &[],
        vec![
            ParamInfo::required("Строка"),
            ParamInfo::required("НомерСтроки"),
        ],
        true,
    );
    r.register_global_property("СтатусСообщения", &["MessageStatus"]);
    r
}

fn bind(src: &str) -> BindResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse diagnostics: {:?}",
        parsed.diagnostics
    );
    bind_module(&parsed.module, &registry())
}

fn error_codes(result: &BindResult) -> Vec<&'static str> {
    result.diagnostics.iter().map(|d| d.code).collect()
}

fn method_body(result: &BindResult, index: usize) -> &[HirStmt] {
    &result.module.methods[index].body
}

#[test]
fn module_and_method_declarations_build_symbols() {
    let result = bind(
        "Перем А, Б Экспорт;\n\
         Функция Ф(П, Знач К = 1) Экспорт\n\
             Возврат П;\n\
         КонецФункции",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.module.vars.len(), 2);
    assert!(result.module.vars[0].export);
    assert_eq!(result.module.methods.len(), 1);
    let method = &result.module.methods[0];
    assert_eq!(method.name, "Ф");
    assert!(method.export);
    assert_eq!(method.params.len(), 2);
    assert!(!method.params[0].by_value);
    assert!(method.params[1].by_value);
    assert!(
        matches!(method.params[1].default, Some(HirExpr::Number { ref raw, .. }) if raw == "1")
    );

    let kinds: Vec<_> = result
        .module
        .symbols
        .iter()
        .map(|s| (s.name.as_str(), s.kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("А", SymbolKind::ModuleVar),
            ("Б", SymbolKind::ModuleVar),
            ("Ф", SymbolKind::ModuleMethod),
            ("П", SymbolKind::Param),
            ("К", SymbolKind::Param),
        ]
    );
    assert!(matches!(
        method_body(&result, 0)[0],
        HirStmt::Return {
            value: Some(HirExpr::Var { .. }),
            ..
        }
    ));
}

#[test]
fn implicit_locals_are_created_and_resolved() {
    let result = bind(
        "Процедура П()\n\
             А = 1;\n\
             Б = А + 2;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let locals: Vec<_> = result
        .module
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::LocalVar)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(locals, vec!["А", "Б"]);
    match &method_body(&result, 0)[1] {
        HirStmt::Assign {
            value: HirExpr::Binary { left, right, .. },
            ..
        } => {
            assert!(matches!(**left, HirExpr::Var { symbol: 1, .. }));
            assert!(matches!(**right, HirExpr::Number { ref raw, .. } if raw == "2"));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn module_variable_mutated_in_method_is_not_shadowed_by_local() {
    let result = bind(
        "Перем Счетчик;\n\
         Процедура П()\n\
             Счетчик = Счетчик + 1;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        result
            .module
            .symbols
            .iter()
            .filter(|s| s.name == "Счетчик")
            .count(),
        1
    );
    match &method_body(&result, 0)[0] {
        HirStmt::Assign {
            target: HirExpr::Var { symbol, .. },
            value: HirExpr::Binary { left, .. },
            ..
        } => {
            assert_eq!(
                result.module.symbols.get(*symbol).kind,
                SymbolKind::ModuleVar
            );
            assert!(matches!(**left, HirExpr::Var { symbol: left_sym, .. } if left_sym == *symbol));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn params_shadow_module_vars_and_this_is_a_fallback() {
    let result = bind(
        "Перем Х;\n\
         Функция Ф(Х)\n\
             Возврат Х + 1;\n\
         КонецФункции\n\
         Функция Г()\n\
             Возврат ЭтотОбъект;\n\
         КонецФункции",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let func_f = &result.module.methods[0];
    match &func_f.body[0] {
        HirStmt::Return {
            value: Some(HirExpr::Binary { left, .. }),
            ..
        } => match **left {
            HirExpr::Var { symbol, .. } => {
                assert_eq!(result.module.symbols.get(symbol).kind, SymbolKind::Param);
            }
            ref other => panic!("unexpected expr: {other:?}"),
        },
        other => panic!("unexpected stmt: {other:?}"),
    }
    assert!(matches!(
        &result.module.methods[1].body[0],
        HirStmt::Return {
            value: Some(HirExpr::This { .. }),
            ..
        }
    ));

    let declared_this =
        bind("Перем ЭтотОбъект Экспорт;\nФункция Г()\n Возврат ЭтотОбъект;\nКонецФункции");
    assert!(matches!(
        &declared_this.module.methods[0].body[0],
        HirStmt::Return { value: Some(HirExpr::Var { symbol, .. }), .. }
            if declared_this.module.symbols.get(*symbol).kind == SymbolKind::ModuleVar
    ));
}

#[test]
fn duplicate_and_ordering_diagnostics() {
    let result = bind(
        "Перем А, А;\n\
         Процедура П(Х, Х, Знач Y = 1, Z)\n\
         КонецПроцедуры\n\
         Процедура П()\n\
         КонецПроцедуры",
    );
    let codes = error_codes(&result);
    assert!(codes.contains(&"sem.duplicate_variable"), "{codes:?}");
    assert!(codes.contains(&"sem.duplicate_param"), "{codes:?}");
    assert!(codes.contains(&"sem.duplicate_method"), "{codes:?}");

    let shared = bind("Перем Имя;\nПроцедура Имя()\nКонецПроцедуры");
    assert!(shared.diagnostics.is_empty(), "{:?}", shared.diagnostics);
    let shared_symbols: Vec<_> = shared
        .module
        .symbols
        .iter()
        .filter(|s| s.name == "Имя")
        .map(|s| s.kind)
        .collect();
    assert_eq!(
        shared_symbols,
        vec![SymbolKind::ModuleVar, SymbolKind::ModuleMethod]
    );
}

#[test]
fn unknown_names_types_calls_and_arity_are_diagnosed() {
    let result = bind(
        "Процедура П()\n\
             А = Неизвестная;\n\
             Б = Новый НеизвестныйТип;\n\
             НетФункции(1);\n\
             В = 1;\n\
             В();\n\
             Pow(1);\n\
             Pow(1, 2, 3);\n\
         КонецПроцедуры",
    );
    let codes = error_codes(&result);
    assert_eq!(
        codes
            .iter()
            .filter(|c| **c == "sem.unknown_identifier")
            .count(),
        2,
        "{codes:?}"
    );
    assert!(
        !codes.contains(&"sem.unknown_type"),
        "unknown New type is deferred to runtime resolution: {codes:?}"
    );
    assert!(codes.contains(&"sem.not_callable"), "{codes:?}");
    assert_eq!(
        codes
            .iter()
            .filter(|c| **c == "sem.wrong_arg_count")
            .count(),
        2,
        "{codes:?}"
    );
    assert!(result.diagnostics.iter().all(|d| !d.message.is_empty()));
}

#[test]
fn calls_types_operators_and_simple_statements_bind() {
    let result = bind(
        "Перем Событие;\n\
         Функция Удвоить(А, Б = 1)\n\
             Возврат А * 2;\n\
         КонецФункции\n\
         Процедура Обработчик()\n\
         КонецПроцедуры\n\
         Процедура П(Имя)\n\
             М = Новый Массив(2);\n\
             Д = Новый (Имя);\n\
             В = ?(М = Д, 1, 2);\n\
             У = Pow(2, 3);\n\
             Ф = Удвоить;\n\
             Р = Удвоить(2);\n\
             ДобавитьОбработчик Событие, Обработчик;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let proc = &result.module.methods[2];
    let body = &proc.body;
    assert!(matches!(
        &body[0],
        HirStmt::Assign {
            value: HirExpr::New {
                type_ref: HirNewType::Resolved { .. },
                ..
            },
            ..
        }
    ));
    assert!(matches!(
        &body[1],
        HirStmt::Assign {
            value: HirExpr::New {
                type_ref: HirNewType::Dynamic(_),
                ..
            },
            ..
        }
    ));
    assert!(matches!(
        &body[2],
        HirStmt::Assign {
            value: HirExpr::Ternary { .. },
            ..
        }
    ));
    match &body[3] {
        HirStmt::Assign {
            value:
                HirExpr::Call {
                    target: HirCallTarget::GlobalFunction { name, .. },
                    ..
                },
            ..
        } => {
            assert_eq!(name, "Pow");
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    assert!(matches!(
        &body[4],
        HirStmt::Assign {
            value: HirExpr::MethodRef { .. },
            ..
        }
    ));
    match &body[5] {
        HirStmt::Assign {
            value:
                HirExpr::Call {
                    target: HirCallTarget::Method { name, .. },
                    ..
                },
            ..
        } => {
            assert_eq!(name, "Удвоить");
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &body[6] {
        HirStmt::AddHandler { event, handler, .. } => {
            assert!(matches!(event, HirExpr::Var { .. }));
            assert!(matches!(handler, HirExpr::MethodRef { .. }));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn module_body_unknown_identifier_is_an_error() {
    // Body assignments define implicit variables (OneScript oracle), so an
    // unknown identifier must appear in an expression, not in an assignment.
    let result = bind("Сообщить(Неизвестно);");
    assert!(error_codes(&result).contains(&"sem.unknown_identifier"));
}

#[test]
fn module_body_assignment_defines_implicit_variable() {
    let result = bind("Значение = 1;");
    assert!(error_codes(&result).is_empty(), "{:?}", result.diagnostics);
}

#[test]
fn deeply_nested_ast_reports_binding_depth_diagnostic() {
    let text = SourceText::new(SourceId(0), "t.os", "Функция Ф()\nВозврат 1;\nКонецФункции");
    let mut parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty());
    let span = parsed.module.span;

    let mut expr = bsl_syntax::Expr::Number {
        raw: "1".to_string(),
        span,
    };
    for _ in 0..300 {
        expr = bsl_syntax::Expr::Unary {
            op: bsl_syntax::UnaryOp::Not,
            operand: Box::new(expr),
            span,
        };
    }
    parsed.module.methods[0].body = vec![bsl_syntax::Stmt::Return {
        value: Some(expr),
        span,
    }];
    let result = bind_module(&parsed.module, &registry());
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "sem.nesting_too_deep"),
        "{:?}",
        result.diagnostics
    );

    let mut stmt = bsl_syntax::Stmt::Break { span };
    for _ in 0..300 {
        stmt = bsl_syntax::Stmt::While {
            condition: bsl_syntax::Expr::Bool { value: true, span },
            body: vec![stmt],
            span,
        };
    }
    parsed.module.methods[0].body = vec![stmt];
    let result = bind_module(&parsed.module, &registry());
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "sem.nesting_too_deep"),
        "{:?}",
        result.diagnostics
    );
}
