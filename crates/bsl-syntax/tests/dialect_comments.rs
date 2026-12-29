use bsl_syntax::{lex, parse_module, SourceId, SourceText, TokenKind};

#[test]
fn block_comment_is_trivia_in_tbsl_and_keeps_line_positions() {
    let source = SourceText::new(
        SourceId(0),
        "t.tbsl",
        "А = 1; /* комментарий\n   в две строки */ Б = 2;",
    );
    let out = lex(&source);
    assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
    let idents: Vec<_> = out
        .tokens
        .iter()
        .filter(|t| t.kind == TokenKind::Ident)
        .map(|t| &source.text[t.span.start..t.span.end])
        .collect();
    assert_eq!(idents, vec!["А", "Б"]);
    let b_span = out
        .tokens
        .iter()
        .find(|t| {
            t.kind == TokenKind::Ident && &source.text[t.span.start..t.span.end] == "Б"
        })
        .unwrap()
        .span;
    let (line, _) = source.line_col(b_span.start);
    assert_eq!(line, 2);
}

#[test]
fn unterminated_block_comment_reports_diagnostic() {
    let source = SourceText::new(SourceId(0), "t.tbsl", "А = 1; /* нет конца");
    let out = lex(&source);
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "lex.unterminated_comment"),
        "{:?}",
        out.diagnostics
    );
}

#[test]
fn block_comment_remains_error_in_bsl_dialect() {
    let source = SourceText::new(SourceId(0), "t.os", "А = 1; /* нет */");
    let out = lex(&source);
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == "lex.unexpected_char"),
        "{:?}",
        out.diagnostics
    );
}

#[test]
fn hash_inside_tbsl_block_comment_is_not_a_preprocessor_directive() {
    let source = SourceText::new(
        SourceId(0),
        "t.tbsl",
        "А = 1;\n/*\n#Если Windows Тогда\n*/\nБ = 2;",
    );
    let parsed = parse_module(&source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.module.body.len(), 2);
}
