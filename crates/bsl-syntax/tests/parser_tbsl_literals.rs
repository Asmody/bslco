use bsl_syntax::{parse_expression, parse_module, Expr, SourceId, SourceText};

fn parse_tbsl(src: &str) -> Expr {
    let text = SourceText::new(SourceId(0), "t.tbsl", src);
    let (expr, diagnostics) = parse_expression(&text);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    expr.unwrap()
}

#[test]
fn parses_array_and_struct_literals_with_spread() {
    assert!(matches!(parse_tbsl("[]"), Expr::ArrayLiteral { items, .. } if items.is_empty()));
    assert!(matches!(parse_tbsl("{}"), Expr::StructLiteral { fields, .. } if fields.is_empty()));
    let arr = parse_tbsl("[1, ...A, \"x\"]");
    match arr {
        Expr::ArrayLiteral { items, .. } => {
            assert_eq!(items.len(), 3);
            assert!(!items[0].spread);
            assert!(items[1].spread);
            assert!(matches!(items[1].value, Expr::Ident(_)));
            assert!(!items[2].spread);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn parses_struct_keys_and_spread_fields() {
    let value = parse_tbsl("{Name: \"John\", \"Function\": 1, ...Base, Age: 30}");
    match value {
        Expr::StructLiteral { fields, .. } => {
            assert_eq!(fields.len(), 4);
            assert_eq!(fields[0].key.name, "Name");
            assert_eq!(fields[1].key.name, "Function");
            assert!(fields[2].spread);
            assert_eq!(fields[3].key.name, "Age");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn rejects_duplicate_keys_without_spread_and_bare_keywords_as_keys() {
    for src in ["{Name: 1, Name: 2}", "{Name: 1, name: 2}", "{Function: 1}"] {
        let text = SourceText::new(SourceId(0), "t.tbsl", src);
        let (_, diagnostics) = parse_expression(&text);
        assert!(!diagnostics.is_empty(), "{src}: expected diagnostics");
    }
}

#[test]
fn strict_bsl_still_rejects_literals_and_spread() {
    let text = SourceText::new(SourceId(0), "t.os", "А = [1, 2];");
    let parsed = parse_module(&text);
    assert!(!parsed.diagnostics.is_empty());
    let text = SourceText::new(SourceId(0), "t.os", "А = {...Б};");
    let parsed = parse_module(&text);
    assert!(!parsed.diagnostics.is_empty());
}
