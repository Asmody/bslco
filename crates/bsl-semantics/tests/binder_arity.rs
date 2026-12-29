use bsl_semantics::{
    bind_module, BindResult, ContextRegistry, HirCallTarget, HirExpr, HirStmt, ParamInfo,
};
use bsl_syntax::{parse_module, SourceId, SourceText};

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

fn error_codes(result: &BindResult) -> Vec<&'static str> {
    result.diagnostics.iter().map(|d| d.code).collect()
}

#[test]
fn required_param_after_optional_declares_and_accepts_two_arguments() {
    let result = bind(
        "Процедура П(А = 1, Б)\n\
         КонецПроцедуры\n\
         Процедура Тест()\n\
             П(2, 3);\n\
             П(, 4);\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let params = result
        .module
        .symbols
        .get(result.module.methods[0].symbol)
        .params
        .clone()
        .expect("method params");
    assert_eq!(params.len(), 2);
    assert!(params[0].optional);
    assert!(!params[1].optional);

    let test = &result.module.methods[1];
    match &test.body[0] {
        HirStmt::Expr {
            expr:
                HirExpr::Call {
                    target: HirCallTarget::Method { name, .. },
                    args,
                    ..
                },
            ..
        } => {
            assert_eq!(name, "П");
            assert_eq!(args.len(), 2);
            assert!(args.iter().all(|a| matches!(a, HirExpr::Number { .. })));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &test.body[1] {
        HirStmt::Expr {
            expr: HirExpr::Call { args, .. },
            ..
        } => {
            assert_eq!(args.len(), 2);
            assert!(matches!(args[0], HirExpr::Omitted { .. }));
            assert!(matches!(args[1], HirExpr::Number { .. }));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn required_param_after_optional_rejects_too_few_arguments() {
    let result = bind(
        "Процедура П(А = 1, Б)\n\
         КонецПроцедуры\n\
         Процедура Тест()\n\
             П(2);\n\
             П();\n\
         КонецПроцедуры",
    );
    let codes = error_codes(&result);
    assert_eq!(
        codes,
        vec!["sem.wrong_arg_count", "sem.wrong_arg_count"],
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn optional_trailing_param_allows_short_calls() {
    let ok = bind(
        "Процедура Q(А, Б = 1)\n\
         КонецПроцедуры\n\
         Процедура Тест()\n\
             Q(1);\n\
         КонецПроцедуры",
    );
    assert!(ok.diagnostics.is_empty(), "{:?}", ok.diagnostics);

    let bad = bind(
        "Процедура Q(А, Б = 1)\n\
         КонецПроцедуры\n\
         Процедура Тест()\n\
             Q();\n\
         КонецПроцедуры",
    );
    assert_eq!(
        error_codes(&bad),
        vec!["sem.wrong_arg_count"],
        "{:?}",
        bad.diagnostics
    );
}

#[test]
fn all_optional_params_allow_empty_and_omitted_calls() {
    let result = bind(
        "Процедура R(А = 1, Б = 2)\n\
         КонецПроцедуры\n\
         Процедура Тест()\n\
             R(, 2);\n\
             R();\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let test = &result.module.methods[1];
    match &test.body[0] {
        HirStmt::Expr {
            expr: HirExpr::Call { args, .. },
            ..
        } => {
            assert_eq!(args.len(), 2);
            assert!(matches!(args[0], HirExpr::Omitted { .. }));
            assert!(matches!(args[1], HirExpr::Number { .. }));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &test.body[1] {
        HirStmt::Expr {
            expr: HirExpr::Call { args, .. },
            ..
        } => assert!(args.is_empty()),
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn variadic_global_function_accepts_extra_arguments() {
    let mut registry = ContextRegistry::new();
    registry.register_global_function(
        "Мин",
        &[],
        vec![ParamInfo::required("Значение").by_value().variadic()],
        true,
    );

    let text = SourceText::new(
        SourceId(0),
        "t.os",
        "Процедура Тест()\n    Мин(3, 1, 2, 5, 4);\nКонецПроцедуры",
    );
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let ok = bind_module(&parsed.module, &registry);
    assert!(ok.diagnostics.is_empty(), "{:?}", ok.diagnostics);

    let text = SourceText::new(
        SourceId(0),
        "t.os",
        "Процедура Тест()\n    Мин();\nКонецПроцедуры",
    );
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bad = bind_module(&parsed.module, &registry);
    assert_eq!(
        error_codes(&bad),
        vec!["sem.wrong_arg_count"],
        "{:?}",
        bad.diagnostics
    );
}
