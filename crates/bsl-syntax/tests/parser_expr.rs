use bsl_syntax::{parse_expression, BinaryOp, Expr, SourceId, SourceText, UnaryOp};

fn parse(src: &str) -> Expr {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let (expr, diagnostics) = parse_expression(&text);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics for {src:?}: {diagnostics:?}"
    );
    expr.expect("expression expected")
}

#[test]
fn arithmetic_precedence_and_associativity() {
    let expr = parse("1 + 2 * 3");
    match expr {
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => {
            assert!(matches!(*left, Expr::Number { ref raw, .. } if raw == "1"));
            assert!(matches!(
                *right,
                Expr::Binary {
                    op: BinaryOp::Mul,
                    ..
                }
            ));
        }
        other => panic!("unexpected AST: {other:?}"),
    }
    let expr = parse("1 - 2 - 3");
    match expr {
        Expr::Binary {
            op: BinaryOp::Sub,
            left,
            ..
        } => {
            assert!(matches!(
                *left,
                Expr::Binary {
                    op: BinaryOp::Sub,
                    ..
                }
            ));
        }
        other => panic!("unexpected AST: {other:?}"),
    }
}

#[test]
fn not_binds_looser_than_comparison_but_tighter_than_and() {
    // Не (А = Б) И В
    let expr = parse("Не А = Б И В");
    match expr {
        Expr::Binary {
            op: BinaryOp::And,
            left,
            ..
        } => match *left {
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
                ..
            } => {
                assert!(matches!(
                    *operand,
                    Expr::Binary {
                        op: BinaryOp::Eq,
                        ..
                    }
                ));
            }
            other => panic!("unexpected left: {other:?}"),
        },
        other => panic!("unexpected AST: {other:?}"),
    }
    // (-А) * Б
    let expr = parse("-А * Б");
    assert!(matches!(
        expr,
        Expr::Binary { op: BinaryOp::Mul, ref left, .. }
            if matches!(**left, Expr::Unary { op: UnaryOp::Minus, .. })
    ));
}

#[test]
fn postfix_chain_member_index_call() {
    let expr = parse("Объект.Свойство[0].Метод(1, \"x\")");
    match expr {
        Expr::Call { callee, args, .. } => {
            assert_eq!(args.len(), 2);
            assert!(matches!(*callee, Expr::Member { .. }));
        }
        other => panic!("unexpected AST: {other:?}"),
    }
}

#[test]
fn keyword_is_allowed_as_member_name_after_dot() {
    // Действие.Выполнить(1) — "Выполнить" is a keyword token but valid member name.
    let expr = parse("Действие.Выполнить(1)");
    match expr {
        Expr::Call { callee, .. } => match *callee {
            Expr::Member { name, .. } => assert_eq!(name.name, "Выполнить"),
            other => panic!("unexpected callee: {other:?}"),
        },
        other => panic!("unexpected AST: {other:?}"),
    }
}

#[test]
fn new_forms_and_ternary() {
    let expr = parse("Новый Массив(2, 4)");
    assert!(matches!(expr, Expr::New { ref args, .. } if args.len() == 2));

    let expr = parse("Новый Рефлектор");
    match expr {
        Expr::New {
            type_expr, args, ..
        } => {
            assert!(args.is_empty());
            assert!(matches!(*type_expr, Expr::Ident(ref id) if id.name == "Рефлектор"));
        }
        other => panic!("unexpected AST: {other:?}"),
    }

    let expr = parse("Новый (\"Области\")");
    assert!(matches!(expr, Expr::New { ref args, .. } if args.is_empty()));

    let expr = parse("Новый(\"Рефлектор\", Новый Массив)");
    match expr {
        Expr::New {
            type_expr, args, ..
        } => {
            assert!(matches!(*type_expr, Expr::String { .. }));
            assert_eq!(args.len(), 1);
            assert!(matches!(args[0], Expr::New { .. }));
        }
        other => panic!("unexpected AST: {other:?}"),
    }

    let expr = parse("Новый(ИмяКласса)");
    assert!(matches!(expr, Expr::New { ref args, .. } if args.is_empty()));

    let expr = parse("?(А = 1, \"да\", \"нет\")");
    assert!(matches!(expr, Expr::Ternary { .. }));
}

#[test]
fn missing_operand_reports_diagnostic() {
    let text = SourceText::new(SourceId(0), "t.os", "1 +");
    let (expr, diagnostics) = parse_expression(&text);
    assert!(expr.is_none());
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "parse.expected_expression"));
}

#[test]
fn adjacent_string_literals_form_single_string_expression() {
    let expr = parse("\"a\" \"b\"");
    match expr {
        Expr::String { raw, .. } => {
            assert!(raw.starts_with("\"a\""), "raw: {raw:?}");
            assert!(raw.ends_with("\"b\""), "raw: {raw:?}");
        }
        other => panic!("unexpected AST: {other:?}"),
    }
}

#[test]
fn omitted_call_arguments_become_placeholders() {
    let expr = parse("Ф(, 2, ,)");
    match expr {
        Expr::Call { args, .. } => {
            assert_eq!(args.len(), 4);
            assert!(matches!(args[0], Expr::Omitted { .. }));
            assert!(matches!(args[1], Expr::Number { .. }));
            assert!(matches!(args[2], Expr::Omitted { .. }));
            assert!(matches!(args[3], Expr::Omitted { .. }));
        }
        other => panic!("unexpected AST: {other:?}"),
    }
}

#[test]
fn excessively_nested_expression_reports_depth_diagnostic() {
    let source = format!("{}1{}", "(".repeat(300), ")".repeat(300));
    let text = SourceText::new(SourceId(0), "t.os", &source);
    let (expr, diagnostics) = parse_expression(&text);
    assert!(expr.is_none());
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "parse.nesting_too_deep"),
        "expected nesting diagnostic, got {diagnostics:?}"
    );
}
