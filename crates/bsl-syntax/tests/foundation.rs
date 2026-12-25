use bsl_syntax::{Diagnostic, DiagnosticBag, Severity, SourceId, SourceText, Span};

#[test]
fn line_col_counts_lines_and_unicode_columns() {
    let text = "Первая\nВторая строка\n";
    let src = SourceText::new(SourceId(0), "test.os", text);

    assert_eq!(src.line_col(0), (1, 1));
    // byte offset of the start of line 2: 6 Cyrillic chars * 2 bytes + '\n'
    assert_eq!(src.line_col(13), (2, 1));
    // 6 chars into line 2 ("Вторая")
    assert_eq!(src.line_col(13 + "Вторая".len()), (2, 7));
    // clamp past the end
    assert_eq!(src.line_col(9999), (3, 1));
}

#[test]
fn source_slice_and_span_merge() {
    let src = SourceText::new(SourceId(7), "a.os", "абв");
    let span = Span::new(SourceId(7), 0, 2);
    assert_eq!(src.slice(span), "а");
    let merged = span.merge(Span::new(SourceId(7), 4, 6));
    assert_eq!(merged.start, 0);
    assert_eq!(merged.end, 6);
}

#[test]
fn leading_bom_is_stripped() {
    let src = SourceText::new(SourceId(0), "bom.os", "\u{feff}А = 1;");
    assert_eq!(src.text, "А = 1;");
    assert_eq!(src.line_col(0), (1, 1));
}

#[test]
fn diagnostic_bag_collects_errors_and_warnings() {
    let mut bag = DiagnosticBag::default();
    let span = Span::new(SourceId(0), 1, 2);
    bag.error(span, "test.error", "boom");
    assert!(bag.has_errors());
    bag.extend(vec![Diagnostic::warning(span, "test.warn", "careful")]);
    let items = bag.into_vec();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].severity, Severity::Error);
    assert_eq!(items[1].severity, Severity::Warning);
}
