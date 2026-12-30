use bsl_syntax::{lex, SourceId, SourceText, TokenKind};

fn tokens(src: &str) -> Vec<(TokenKind, String)> {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let out = lex(&text);
    out.tokens
        .into_iter()
        .map(|t| (t.kind, text.text[t.span.start..t.span.end].to_string()))
        .collect()
}

#[test]
fn string_with_escaped_quote_is_one_token() {
    let items = tokens("\"а\"\"б\"");
    assert_eq!(items[0].0, TokenKind::String);
    assert_eq!(items[0].1, "\"а\"\"б\"");
    assert_eq!(items[1].0, TokenKind::Eof);
}

#[test]
fn multiline_string_with_pipe_continuation() {
    let src = "Текст = \"Первая\n\t|Вторая\";";
    let items = tokens(src);
    let string = items.iter().find(|(k, _)| *k == TokenKind::String).unwrap();
    assert!(string.1.contains("Первая"));
    assert!(string.1.contains("|Вторая"));
    assert!(string.1.ends_with('"'));
}

#[test]
fn multiline_string_skips_comment_and_blank_lines_between_continuations() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "Текст = \"Первая\n\t// комментарий\n\n\t|Вторая\";",
    );
    let out = lex(&source);
    assert!(
        out.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    let string = out
        .tokens
        .iter()
        .find(|token| token.kind == TokenKind::String)
        .unwrap();
    let raw = &source.text[string.span.start..string.span.end];
    assert!(raw.starts_with('"') && raw.ends_with('"'), "raw: {raw:?}");
    assert!(raw.contains("Вторая"));
}

#[test]
fn date_literal_is_one_token() {
    let items = tokens("Д = '20140101121727'");
    assert_eq!(items[2].0, TokenKind::Date);
    assert_eq!(items[2].1, "'20140101121727'");
}

#[test]
fn date_literals_with_separators_and_words_are_valid() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "А = '2014-01-01 12:17:27';\n\
         Б = '2014 год 01 месяц 01 число 12 часов 17 минут 27 секунд';\n\
         В = '2021-06-24';\n\
         Г = '0001-01-01 00:00';\n",
    );
    let out = lex(&source);
    assert!(
        out.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(
        out.tokens
            .iter()
            .filter(|token| token.kind == TokenKind::Date)
            .count(),
        4
    );
}

#[test]
fn directive_is_recognized_only_at_line_start() {
    let items = tokens("  #Если Windows Тогда\nА = 1;");
    assert_eq!(items[0].0, TokenKind::Directive);
    assert_eq!(items[0].1, "#Если Windows Тогда");
    assert_eq!(items[1].0, TokenKind::Ident); // А

    let text = SourceText::new(SourceId(0), "t.os", "А = #;");
    let out = lex(&text);
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "lex.unexpected_char"));
}

#[test]
fn unterminated_string_and_invalid_date_report_diagnostics() {
    let text = SourceText::new(SourceId(0), "t.os", "\"abc");
    let out = lex(&text);
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "lex.unterminated_string"));

    let text = SourceText::new(SourceId(0), "t.os", "Д = '12'");
    let out = lex(&text);
    assert!(out.diagnostics.iter().any(|d| d.code == "lex.invalid_date"));
}

#[test]
fn date_literals_follow_reference_digit_and_calendar_rules() {
    let valid = [
        "'00010101'",
        "'000101010000'",
        "'00010101000000'",
        "'20140101121727'",
        "'00000000'",
        "'000000000000'",
        "'00000000000000'",
        "'2014.01.01'",
        "'2014/01/01'",
        "'2021-06-21'",
        "'2020-02-29'",
        "'2000-02-29'",
        "'2014 год 01 месяц 01 число 12 часов 17 минут 27 секунд'",
    ];
    for literal in valid {
        let source = SourceText::new(SourceId(0), "t.os", format!("Д = {literal};"));
        let out = lex(&source);
        assert!(
            out.diagnostics.is_empty(),
            "unexpected diagnostics for {literal}: {:?}",
            out.diagnostics
        );
    }

    let invalid = [
        "'12'",
        "'2021-02-29'",
        "'1900-02-29'",
        "'2021-02-30'",
        "'2021-04-31'",
        "'9999-99-99'",
        "'2014-01-01 25:00'",
        "'2021-01-01 24:00'",
        "'2021-01-01 23:60'",
        "'2021-01-01 23:59:60'",
        "'00000101'",
        "'2014010112172700'",
        "'0000000000000000'",
    ];
    for literal in invalid {
        let source = SourceText::new(SourceId(0), "t.os", format!("Д = {literal};"));
        let out = lex(&source);
        assert_eq!(
            out.diagnostics.len(),
            1,
            "diagnostics for {literal}: {:?}",
            out.diagnostics
        );
        assert_eq!(out.diagnostics[0].code, "lex.invalid_date");
        assert!(out.diagnostics[0].span.start < out.diagnostics[0].span.end);
    }
}

#[test]
fn invalid_and_unterminated_date_literals_do_not_cascade() {
    let invalid = SourceText::new(SourceId(0), "t.os", "Д = '2021-02-30'; Б = 1;");
    let out = lex(&invalid);
    assert_eq!(
        out.diagnostics.len(),
        1,
        "diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.diagnostics[0].code, "lex.invalid_date");
    assert!(out.tokens.iter().any(|token| token.kind == TokenKind::Ident
        && &invalid.text[token.span.start..token.span.end] == "Б"));

    let unterminated = SourceText::new(SourceId(0), "t.os", "Д = '2014-01-01\nБ = 1;");
    let out = lex(&unterminated);
    let date_errors: Vec<_> = out
        .diagnostics
        .iter()
        .filter(|d| d.code.contains("date"))
        .collect();
    assert_eq!(date_errors.len(), 1, "diagnostics: {:?}", out.diagnostics);
    assert_eq!(date_errors[0].code, "lex.unterminated_date");
    assert!(date_errors[0].span.start < date_errors[0].span.end);
    assert!(out.tokens.iter().any(|token| token.kind == TokenKind::Ident
        && &unterminated.text[token.span.start..token.span.end] == "Б"));

    let at_eof = SourceText::new(SourceId(0), "t.os", "Д = '2014-01-01");
    let out = lex(&at_eof);
    assert_eq!(
        out.diagnostics.len(),
        1,
        "diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.diagnostics[0].code, "lex.unterminated_date");
}

#[test]
fn label_and_annotation_punctuation_tokens() {
    let kinds: Vec<TokenKind> = tokens("~Метка: &Аннотация")
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert_eq!(
        kinds,
        vec![
            TokenKind::Tilde,
            TokenKind::Ident,
            TokenKind::Colon,
            TokenKind::Amp,
            TokenKind::Ident,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn trailing_decimal_point_is_part_of_the_number() {
    // BSL accepts `17.` (see parse_number_literal); the lexer must not emit
    // the dot as a separate token.
    let items = tokens("17.");
    assert_eq!(items.len(), 2, "items: {items:?}");
    assert_eq!(items[0].1, "17.", "items: {items:?}");
    assert_eq!(items[1].0, TokenKind::Eof);
}
