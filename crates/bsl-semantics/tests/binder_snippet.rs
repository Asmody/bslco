use bsl_semantics::{
    bind_snippet_expression, bind_snippet_statements, ContextRegistry, HirArgMode, HirCallTarget,
    HirExpr, HirNewType, HirStmt, ParamInfo,
};
use bsl_syntax::{parse_code_batch, parse_expression, Expr, SourceId, SourceText, Stmt};

fn registry() -> ContextRegistry {
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    registry.register_global_function("СтрДлина", &[], vec![ParamInfo::required("Строка")], true);
    registry
}

fn parse_expr(src: &str) -> Expr {
    let source = SourceText::new(SourceId(0), "eval.tbsl", src);
    let (expr, diagnostics) = parse_expression(&source);
    assert!(diagnostics.is_empty(), "parse diagnostics: {diagnostics:?}");
    expr.expect("expression")
}

fn parse_stmts(src: &str) -> Vec<Stmt> {
    let source = SourceText::new(SourceId(0), "eval", src);
    let output = parse_code_batch(&source);
    assert!(
        output.diagnostics.is_empty(),
        "parse diagnostics: {:?}",
        output.diagnostics
    );
    output.statements
}

#[test]
fn snippet_expression_binds_identifiers_as_eval_names() {
    let result = bind_snippet_expression(&parse_expr("x + 1"), &registry());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    match result.expression.expect("expression") {
        HirExpr::Binary { left, right, .. } => {
            assert!(matches!(*left, HirExpr::EvalName { ref name, .. } if name == "x"));
            assert!(matches!(*right, HirExpr::Number { ref raw, .. } if raw == "1"));
        }
        other => panic!("unexpected expression: {other:?}"),
    }
}

#[test]
fn snippet_call_binds_ident_callee_and_dynamic_arg_modes() {
    let result = bind_snippet_expression(&parse_expr("Ф(1, Лок)"), &registry());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    match result.expression.expect("expression") {
        HirExpr::Call {
            target,
            args,
            arg_modes,
            ..
        } => {
            assert!(matches!(target, HirCallTarget::EvalName { ref name } if name == "Ф"));
            assert!(matches!(args[0], HirExpr::Number { ref raw, .. } if raw == "1"));
            assert!(matches!(args[1], HirExpr::EvalName { ref name, .. } if name == "Лок"));
            assert_eq!(arg_modes, vec![HirArgMode::Value, HirArgMode::ByRef]);
        }
        other => panic!("unexpected expression: {other:?}"),
    }
}

#[test]
fn snippet_member_call_binds_dynamic_target_with_byref_args() {
    let result = bind_snippet_expression(&parse_expr("Объект.Метод(А)"), &registry());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    match result.expression.expect("expression") {
        HirExpr::Call {
            target,
            args,
            arg_modes,
            ..
        } => {
            let HirCallTarget::Dynamic(callee) = target else {
                panic!("expected dynamic target");
            };
            match *callee {
                HirExpr::Member { object, name, .. } => {
                    assert!(
                        matches!(*object, HirExpr::EvalName { ref name, .. } if name == "Объект")
                    );
                    assert_eq!(name, "Метод");
                }
                other => panic!("unexpected callee: {other:?}"),
            }
            assert!(matches!(args[0], HirExpr::EvalName { ref name, .. } if name == "А"));
            assert_eq!(arg_modes, vec![HirArgMode::ByRef]);
        }
        other => panic!("unexpected expression: {other:?}"),
    }
}

#[test]
fn snippet_new_binds_unresolved_and_dynamic_types() {
    let result = bind_snippet_expression(&parse_expr("Новый Массив(1)"), &registry());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    match result.expression.expect("expression") {
        HirExpr::New { type_ref, args, .. } => {
            assert!(matches!(
                type_ref,
                HirNewType::Unresolved { ref name, .. } if name == "Массив"
            ));
            assert_eq!(args.len(), 1);
        }
        other => panic!("unexpected expression: {other:?}"),
    }

    let result = bind_snippet_expression(&parse_expr("Новый (Имя)"), &registry());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    match result.expression.expect("expression") {
        HirExpr::New { type_ref, .. } => match type_ref {
            HirNewType::Dynamic(inner) => {
                assert!(matches!(*inner, HirExpr::EvalName { ref name, .. } if name == "Имя"));
            }
            other => panic!("unexpected type ref: {other:?}"),
        },
        other => panic!("unexpected expression: {other:?}"),
    }

    let result = bind_snippet_expression(&parse_expr("Новый (\"Массив\")"), &registry());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    match result.expression.expect("expression") {
        HirExpr::New { type_ref, .. } => match type_ref {
            HirNewType::Dynamic(inner) => {
                assert!(matches!(*inner, HirExpr::String { .. }));
            }
            other => panic!("unexpected type ref: {other:?}"),
        },
        other => panic!("unexpected expression: {other:?}"),
    }
}

#[test]
fn snippet_var_declaration_binds_eval_declare() {
    let result = bind_snippet_statements(&parse_stmts("Перем А, Б;"), &registry());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    match &result.statements[0] {
        HirStmt::EvalDeclare { names, .. } => {
            assert_eq!(names, &vec!["А".to_string(), "Б".to_string()])
        }
        other => panic!("unexpected statement: {other:?}"),
    }
}

#[test]
fn snippet_typedbsl_literals_are_rejected_with_exact_message() {
    for src in ["[1, 2]", "{А: 1}"] {
        let result = bind_snippet_expression(&parse_expr(src), &registry());
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.message == "Литералы TypedBSL не поддерживаются в Вычислить"),
            "{src}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn snippet_unknown_names_do_not_produce_unknown_identifier() {
    let result = bind_snippet_expression(&parse_expr("Неизвестное + 1"), &registry());
    assert!(
        result
            .diagnostics
            .iter()
            .all(|d| d.code != "sem.unknown_identifier"),
        "{:?}",
        result.diagnostics
    );
    let result = bind_snippet_statements(
        &parse_stmts("Неизвестное = 5; Ф(Неизвестное);"),
        &registry(),
    );
    assert!(
        result
            .diagnostics
            .iter()
            .all(|d| d.code != "sem.unknown_identifier"),
        "{:?}",
        result.diagnostics
    );
}
