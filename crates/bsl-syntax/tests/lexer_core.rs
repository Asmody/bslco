use bsl_syntax::{lex, Severity, SourceId, SourceText, TokenKind};

fn kinds(src: &str) -> Vec<TokenKind> {
    let text = SourceText::new(SourceId(0), "t.os", src);
    lex(&text).tokens.into_iter().map(|t| t.kind).collect()
}

#[test]
fn keywords_are_case_insensitive_cyrillic_and_english() {
    assert_eq!(
        kinds("Если IF перем Var Или OR Не NOT"),
        vec![
            TokenKind::KwIf,
            TokenKind::KwIf,
            TokenKind::KwVar,
            TokenKind::KwVar,
            TokenKind::KwOr,
            TokenKind::KwOr,
            TokenKind::KwNot,
            TokenKind::KwNot,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn identifiers_numbers_operators_and_comments() {
    assert_eq!(
        kinds("Сумма1 = 12 + 3.5 * 2; // comment\nА <> Б <= 10"),
        vec![
            TokenKind::Ident,
            TokenKind::Eq,
            TokenKind::Number,
            TokenKind::Plus,
            TokenKind::Number,
            TokenKind::Star,
            TokenKind::Number,
            TokenKind::Semicolon,
            TokenKind::Ident,
            TokenKind::NotEq,
            TokenKind::Ident,
            TokenKind::Le,
            TokenKind::Number,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn token_spans_slice_the_original_source() {
    let text = SourceText::new(SourceId(0), "t.os", "А = 42;");
    let out = lex(&text);
    let first = out.tokens[0];
    assert_eq!(text.slice(first.span), "А");
    let number = out.tokens[2];
    assert_eq!(text.slice(number.span), "42");
    assert_eq!((number.span.start, number.span.end), (5, 7));
}

#[test]
fn unknown_character_reports_diagnostic() {
    let text = SourceText::new(SourceId(0), "t.os", "А = #;");
    let out = lex(&text);
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error && d.code == "lex.unexpected_char"));
}
