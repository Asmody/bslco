use bsl_runtime::{value_to_string, Decimal, Runtime, Value, ValueTag};

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn dec(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_decimal(Decimal::parse(text).expect("decimal literal"))
}

fn date(rt: &mut Runtime, parts: [i64; 6]) -> Value {
    let args: Vec<Value> = parts.iter().map(|&part| Value::int(part)).collect();
    rt.call_builtin("Дата", &args).expect("Дата")
}

fn fmt(rt: &mut Runtime, value: Value, format: &str) -> String {
    let format_value = s(rt, format);
    let result = rt
        .call_builtin("Формат", &[value, format_value])
        .unwrap_or_else(|error| panic!("Формат({format:?}): {error}"));
    value_to_string(&rt.heap, result).expect("Формат result string")
}

fn expect_fmt(rt: &mut Runtime, value: Value, format: &str, expected: &str) {
    assert_eq!(fmt(rt, value, format), expected, "format {format:?}");
}

#[test]
fn formats_booleans_with_presentations_and_fallback() {
    let mut rt = Runtime::new();
    let format = "БИ='Ага'; БЛ = 'Ненене'";
    expect_fmt(&mut rt, Value::bool(true), format, "Ага");
    expect_fmt(&mut rt, Value::bool(false), format, "Ненене");
    expect_fmt(&mut rt, Value::bool(true), "ЧГ=0", "Да");
    expect_fmt(&mut rt, Value::bool(false), "ЧГ=0", "Нет");
    expect_fmt(&mut rt, Value::bool(true), "", "Да");
    expect_fmt(&mut rt, Value::bool(false), "", "Нет");
}

#[test]
fn formats_numbers_with_locale_separators() {
    let mut rt = Runtime::new();
    let number = dec(&mut rt, "12345.678");
    expect_fmt(&mut rt, number, "L=en_US", "12,345.678");
    expect_fmt(&mut rt, number, "Л=ru_RU", "12\u{a0}345,678");
}

#[test]
fn formats_number_width_fraction_and_rounding() {
    let mut rt = Runtime::new();
    let whole = Value::int(123);
    for (format, expected) in [
        ("ЧЦ=5; ЧДЦ=2; L=en_US", "123.00"),
        ("ЧЦ=5; ЧДЦ=0; L=en_US", "123"),
        ("ЧЦ=3; ЧДЦ=1; L=en_US", "99.9"),
        ("ЧЦ=2; ЧДЦ=0; L=en_US", "99"),
        ("ЧЦ=8; ЧДЦ=3; L=en_US", "123.000"),
        ("ЧЦ=-8; ЧДЦ=5; L=en_US", "123.00000"),
        ("ЧЦ=-8; ЧДЦ=-4; L=en_US", "123"),
        ("ЧЦ=8; ЧДЦ=-4; L=en_US", "123"),
        ("ЧЦ=0; L=en_US", "123"),
        ("ЧЦ=0; ЧДЦ=3; L=en_US", "123.000"),
        ("ЧЦ=; L=en_US", "123"),
        ("ЧЦ=; ЧДЦ=2; L=en_US", "123.00"),
        ("ЧЦ=; ЧДЦ=; L=en_US", "123"),
        ("ЧЦ=3; ЧДЦ=-2; L=en_US", "123"),
    ] {
        expect_fmt(&mut rt, whole, format, expected);
    }

    let fraction = dec(&mut rt, "123.345");
    for (format, expected) in [
        ("ЧЦ=5; ЧДЦ=2; L=en_US", "123.35"),
        ("ЧЦ=5; ЧДЦ=0; L=en_US", "123"),
        ("ЧЦ=3; ЧДЦ=1; L=en_US", "99.9"),
        ("ЧЦ=2; ЧДЦ=0; L=en_US", "99"),
        ("ЧЦ=8; ЧДЦ=4; L=en_US", "123.3450"),
        ("ЧЦ=0; L=en_US", "123"),
        ("ЧЦ=0; ЧДЦ=3; L=en_US", "123.345"),
        ("ЧЦ=; L=en_US", "123"),
        ("ЧЦ=; ЧДЦ=2; L=en_US", "123.35"),
        ("ЧЦ=; ЧДЦ=; L=en_US", "123"),
        ("ЧЦ=3; ЧДЦ=-2; L=en_US", "123"),
    ] {
        expect_fmt(&mut rt, fraction, format, expected);
    }

    let small = dec(&mut rt, "0.123456789");
    for (format, expected) in [
        ("ЧДЦ=6; L=en_US", "0.123457"),
        ("ЧДЦ=11; L=en_US", "0.12345678900"),
        ("ЧЦ=9; ЧДЦ=6; L=en_US", "0.123457"),
        ("ЧЦ=9; ЧДЦ=9; L=en_US", ".123456789"),
        ("ЧЦ=10; ЧДЦ=9; L=en_US", "0.123456789"),
        ("ЧЦ=9; ЧДЦ=10; L=en_US", ".123456789"),
        ("ЧЦ=5; ЧДЦ=8; L=en_US", ".12346"),
        ("ЧЦ=0; ЧДЦ=5; L=en_US", "0.12346"),
        ("ЧЦ=5; ЧДЦ=0; L=en_US", ""),
        ("ЧЦ=5; ЧДЦ=0; ЧН=Z; L=en_US", "Z"),
        ("ЧЦ=5; ЧДЦ=0; ЧН=; ЧВН=; L=en_US", "00,000"),
    ] {
        expect_fmt(&mut rt, small, format, expected);
    }

    let small_gt_one = dec(&mut rt, "3.123456789");
    for (format, expected) in [
        ("ЧДЦ=6; L=en_US", "3.123457"),
        ("ЧДЦ=11; L=en_US", "3.12345678900"),
        ("ЧЦ=9; ЧДЦ=6; L=en_US", "3.123457"),
        ("ЧЦ=9; ЧДЦ=9; L=en_US", ".999999999"),
        ("ЧЦ=10; ЧДЦ=9; L=en_US", "3.123456789"),
        ("ЧЦ=9; ЧДЦ=10; L=en_US", ".999999999"),
        ("ЧЦ=5; ЧДЦ=8; L=en_US", ".99999"),
        ("ЧЦ=0; ЧДЦ=5; L=en_US", "3.12346"),
        ("ЧЦ=5; ЧДЦ=0; L=en_US", "3"),
        ("ЧЦ=5; ЧДЦ=0; ЧН=Z; L=en_US", "3"),
        ("ЧДЦ=4;ЧДЦ=6;ЧДЦ=5; L=en_US", "3.12346"),
    ] {
        expect_fmt(&mut rt, small_gt_one, format, expected);
    }

    let large = dec(&mut rt, "123456789.12345678");
    for (format, expected) in [
        ("ЧЦ=12; ЧДЦ=2; L=en_US", "123,456,789.12"),
        ("ЧЦ=10; ЧДЦ=2; L=en_US", "99,999,999.99"),
        ("ЧЦ=12; ЧДЦ=4; L=en_US", "99,999,999.9999"),
        ("ЧЦ=13; ЧДЦ=4; L=en_US", "123,456,789.1235"),
    ] {
        expect_fmt(&mut rt, large, format, expected);
    }
}

#[test]
fn number_function_accepts_trailing_decimal_point() {
    let mut rt = Runtime::new();
    let text = s(&mut rt, "17.");
    let parsed = rt.call_builtin("Число", &[text]).expect("Число(\"17.\")");
    assert_eq!(value_to_string(&rt.heap, parsed).unwrap(), "17");
    assert_eq!(parsed.tag(), ValueTag::Int);
    assert_eq!(parsed.as_int(), Some(17));
    assert!(Decimal::parse("1.").is_err());
}

#[test]
fn formats_fraction_separators() {
    let mut rt = Runtime::new();
    let fraction = dec(&mut rt, "123.1234");
    expect_fmt(&mut rt, fraction, "ЧЦ=5; ЧДЦ=2; ЧРД='/'", "123/12");
    expect_fmt(&mut rt, fraction, "ЧЦ=5; ЧДЦ=2; ЧРД=':?'", "123:12");

    let long = dec(&mut rt, "123456789.123");
    expect_fmt(&mut rt, long, "ЧРД=0; L=en_US", "123,456,7890123");
    expect_fmt(&mut rt, long, "ЧРД=; L=en_US", "123,456,789.123");
    expect_fmt(&mut rt, long, "ЧРД=''; L=en_US", "123,456,789.123");
    expect_fmt(&mut rt, long, "ЧРД=,; L=en_US", "123,456,789,123");
}

#[test]
fn formats_grouping_sequences_and_separators() {
    let mut rt = Runtime::new();
    let number = Value::int(123456789);
    for (format, expected) in [
        ("ЧГ=; L=en_US", "123456789"),
        ("ЧГ=0; L=en_US", "123456789"),
        ("ЧГ=4; L=en_US", "12345,6789"),
        ("ЧГ=4,4; L=en_US", "1,2345,6789"),
        ("ЧГ=4,2; L=en_US", "1,23,45,6789"),
        ("ЧГ=0,4; L=en_US", "123456789"),
        ("ЧГ=,4; L=en_US", "12345,6789"),
        ("ЧГ=4,1,2; L=en_US", "1,2,3,4,5,6789"),
        ("ЧГ=4.1,2; L=en_US", "1,2,3,4,5,6789"),
        ("ЧГ=-4.1+2; L=en_US", "1,2,3,4,5,6789"),
    ] {
        expect_fmt(&mut rt, number, format, expected);
    }

    let fraction = dec(&mut rt, "123456789.1234");
    for (format, expected) in [
        ("ЧГ=4,2;ЧРГ=; L=en_US", "1,23,45,6789.1234"),
        ("ЧГ=4,2;ЧРГ=0; L=en_US", "102304506789.1234"),
        ("ЧГ=4,2;ЧРГ='.'; L=en_US", "1.23.45.6789.1234"),
        ("ЧГ=4,2;ЧРГ=','; L=en_US", "1,23,45,6789.1234"),
        ("ЧГ=4,2;ЧРГ=:; L=en_US", "1:23:45:6789.1234"),
        ("ЧГ=4,2;ЧРГ=';,'; L=en_US", "1;23;45;6789.1234"),
        ("ЧГ=4,2;ЧРГ=',';ЧРД=','; L=en_US", "1,23,45,6789,1234"),
    ] {
        expect_fmt(&mut rt, fraction, format, expected);
    }

    let huge = dec(&mut rt, "123456789123456789.12");
    for (format, expected) in [
        ("ЧГ=12; L=en_US", "123456,789123456789.12"),
        ("ЧГ=12,4; L=en_US", "12,3456,789123456789.12"),
        ("ЧГ=12,10; L=en_US", "123456,789123456789.12"),
        ("ЧГ=12,0,3; L=en_US", "123456,789123456789.12"),
        ("ЧГ=12,4;ЧРГ='.'; L=en_US", "12.3456.789123456789.12"),
        ("ЧГ=12,4;ЧРГ=','; L=en_US", "12,3456,789123456789.12"),
        (
            "ЧГ=12,4;ЧРГ=',';ЧРД=','; L=en_US",
            "12,3456,789123456789,12",
        ),
        ("ЧГ=6;ЧЦ=14; L=en_US", "99999999,999999"),
        ("ЧГ=12;ЧЦ=14; L=en_US", "99,999999999999"),
    ] {
        expect_fmt(&mut rt, huge, format, expected);
    }
}

#[test]
fn formats_leading_zeros_before_grouping() {
    let mut rt = Runtime::new();
    let number = Value::int(123);
    for (format, expected) in [
        ("ЧЦ=7; ЧВН=1; L=en_US", "0,000,123"),
        ("ЧЦ=7; ЧВН=0; L=en_US", "0,000,123"),
        ("ЧЦ=7; ЧВН=; L=en_US", "0,000,123"),
        ("ЧЦ=7; ЧВН=9; L=en_US", "0,000,123"),
        ("ЧЦ=7; ЧВН; L=en_US", "123"),
        ("ЧЦ=12; ЧВН=1; L=en_US", "000,000,000,123"),
    ] {
        expect_fmt(&mut rt, number, format, expected);
    }
}

#[test]
fn formats_zero_presentation_variants() {
    let mut rt = Runtime::new();
    let zero = Value::int(0);
    for (format, expected) in [
        ("ЧЦ=7", ""),
        ("ЧН=0;", "0"),
        ("ЧН='НОЛЬ';", "НОЛЬ"),
        ("ЧН='';", "0"),
        ("ЧН=' ';", " "),
        ("ЧЦ=7; ЧН=; ЧДЦ=2; ЧВН=; L=en_US", "00,000.00"),
    ] {
        expect_fmt(&mut rt, zero, format, expected);
    }
}

#[test]
fn formats_negative_presentations() {
    let mut rt = Runtime::new();
    let number = dec(&mut rt, "-123234.811");
    for (format, expected) in [
        ("ЧО=0; ЧГ=0; L=en_US", "(123234.811)"),
        ("ЧО=1; L=en_US", "-123,234.811"),
        ("ЧО=2; L=en_US", "- 123,234.811"),
        ("ЧО=3; L=en_US", "123,234.811-"),
        ("ЧО=4; L=en_US", "123,234.811 -"),
        ("ЧО=7; L=en_US", "-123,234.811"),
        ("ЧО=-2; L=en_US", "-123,234.811"),
        ("ЧО=0;ЧЦ=5; ЧГ=0; L=en_US", "(99999)"),
        ("ЧО=1;ЧЦ=5; L=en_US", "-99,999"),
        ("ЧО=2;ЧЦ=5; L=en_US", "- 99,999"),
        ("ЧО=3;ЧЦ=5; L=en_US", "99,999-"),
        ("ЧО=4;ЧЦ=5; L=en_US", "99,999 -"),
    ] {
        expect_fmt(&mut rt, number, format, expected);
    }
}

#[test]
fn formats_huge_widths_without_numeric_overflow() {
    let mut rt = Runtime::new();
    let number = dec(&mut rt, "54321234567890.0123456789");
    for (format, expected) in [
        (
            "ЧЦ=22;ЧВН=1;ЧГ=10,10;ЧДЦ=40; L=en_US",
            ".9999999999999999999999",
        ),
        (
            "ЧЦ=32;ЧВН=1;ЧГ=10,10;ЧДЦ=40; L=en_US",
            ".99999999999999999999999999999999",
        ),
        (
            "ЧЦ=42;ЧВН=1;ЧГ=10,10;ЧДЦ=40; L=en_US",
            "99.9999999999999999999999999999999999999999",
        ),
        (
            "ЧЦ=52;ЧВН=1;ЧГ=10,10;ЧДЦ=40; L=en_US",
            "99,9999999999.9999999999999999999999999999999999999999",
        ),
        (
            "ЧЦ=112;ЧВН=1;ЧГ=10,10;ЧДЦ=40; L=en_US",
            "00,0000000000,0000000000,0000000000,0000000000,0000000000,0000005432,1234567890.0123456789000000000000000000000000000000",
        ),
    ] {
        expect_fmt(&mut rt, number, format, expected);
    }
}

#[test]
fn formats_empty_dates_and_empty_date_presentation() {
    let mut rt = Runtime::new();
    let empty_text = s(&mut rt, "00010101");
    let literal_empty = rt
        .call_builtin("Дата", &[empty_text])
        .expect("Дата(00010101)");
    for value in [Value::empty_date(), literal_empty] {
        expect_fmt(&mut rt, value, "ЧГ=0", "");
        expect_fmt(&mut rt, value, "ДП=--", "--");
        expect_fmt(&mut rt, value, "ДП='--'", "--");
    }
}

#[test]
fn formats_localized_date_time_and_long_date() {
    let mut rt = Runtime::new();
    let first = date(&mut rt, [2014, 2, 7, 12, 25, 17]);
    let second = date(&mut rt, [2014, 12, 17, 12, 25, 17]);
    expect_fmt(&mut rt, first, "ДЛФ=Д; Л=ru_RU", "07.02.2014");
    expect_fmt(&mut rt, second, "ДЛФ=Д; Л=ru_RU", "17.12.2014");

    let first_time = date(&mut rt, [2014, 2, 7, 2, 25, 17]);
    let second_time = date(&mut rt, [2014, 12, 17, 2, 25, 17]);
    expect_fmt(&mut rt, first_time, "ДЛФ=ДВ; Л=ru_RU", "07.02.2014 2:25:17");
    expect_fmt(
        &mut rt,
        second_time,
        "ДЛФ=ДВ; Л=ru_RU",
        "17.12.2014 2:25:17",
    );
    expect_fmt(&mut rt, first_time, "ДЛФ=В; Л=ru_RU", "2:25:17");
    expect_fmt(&mut rt, first_time, "ДЛФ=ДД; Л=ru_RU", "7 февраля 2014 г.");
    expect_fmt(
        &mut rt,
        first_time,
        "ДЛФ=ДДВ; Л=ru_RU",
        "7 февраля 2014 г. 2:25:17",
    );
}

#[test]
fn formats_arbitrary_date_patterns_and_month_names() {
    let mut rt = Runtime::new();
    let first = date(&mut rt, [2014, 2, 7, 2, 8, 5]);
    let second = date(&mut rt, [2014, 12, 17, 2, 8, 5]);
    for (value, format, expected) in [
        (first, "ДФ=чч:мм:сс", "02:08:05"),
        (first, "ДФ='чч:мм:сс'", "02:08:05"),
        (first, "ДФ=ч:м:с", "2:8:5"),
        (first, "ДФ=*ч-м-с*", "*2-8-5*"),
        (first, "ДФ='дд-ММ-гг/чч мм сс'", "07-02-14/02 08 05"),
        (first, "ДФ='д-М-гг'", "7-2-14"),
        (second, "ДФ='д-М-гг'", "17-12-14"),
        (first, "ДФ='д-МММ-гггг'; Л=en_US", "7-Feb-2014"),
        (second, "ДФ='д-МММ-гггг'; Л=en_US", "17-Dec-2014"),
        (first, "ДФ='дд-ММММ-гггг'; Л=en_US", "07-February-2014"),
        (first, "ДФ='дд ММММ гггг'; Л=en_US", "07 February 2014"),
        (second, "ДФ='дд-ММММ-гггг'; Л=en_US", "17-December-2014"),
        (second, "ДФ='дд ММММ гггг'; Л=en_US", "17 December 2014"),
        (first, "ДФ=ггггММддЧЧммсс", "20140207020805"),
    ] {
        expect_fmt(&mut rt, value, format, expected);
    }
}

#[test]
fn formats_date_fractional_second_placeholders() {
    let mut rt = Runtime::new();
    let value = date(&mut rt, [2014, 2, 7, 2, 8, 5]);
    expect_fmt(&mut rt, value, "ДФ=сс", "05");
    expect_fmt(&mut rt, value, "ДФ=сс.", "05.");
    for count in 1..=6 {
        let format = format!("ДФ=сс.{}", "р".repeat(count));
        let expected = format!("05.{}", "0".repeat(count));
        let formatted = fmt(&mut rt, value, &format);
        assert_eq!(formatted, expected, "format {format:?}");
        let formatted_value = s(&mut rt, &formatted);
        let parsed = rt
            .call_builtin("Число", &[formatted_value])
            .unwrap_or_else(|error| panic!("Число({formatted:?}): {error}"));
        assert_eq!(value_to_string(&rt.heap, parsed).unwrap(), "5");
    }
}

#[test]
fn format_handles_strings_empty_values_and_malformed_patterns() {
    let mut rt = Runtime::new();
    let text = s(&mut rt, "исходная");
    expect_fmt(&mut rt, text, "ЧЦ=5", "исходная");
    for value in [Value::undefined(), Value::null(), Value::omitted()] {
        expect_fmt(&mut rt, value, "ЧЦ=5", "");
        expect_fmt(&mut rt, value, "", "");
    }

    // Malformed patterns must not panic.
    for format in [
        "ЧЦ=abc; ЧДЦ=; ЧГ='unclosed",
        "=",
        ";;;",
        "ЧЦ=999999999999999999999999999",
    ] {
        let format_value = s(&mut rt, format);
        let result = rt.call_builtin("Формат", &[Value::int(42), format_value]);
        assert!(result.is_ok(), "format {format:?}: {result:?}");
    }

    let defaulted = rt
        .call_builtin("Формат", &[Value::int(42)])
        .expect("Формат(value)");
    assert_eq!(value_to_string(&rt.heap, defaulted).unwrap(), "42");
}

#[test]
fn format_and_qualifiers_reject_unbounded_digit_limits() {
    let mut rt = Runtime::new();
    for format in ["ЧДЦ=999999999999", "ЧЦ=999999999999"] {
        let format_value = s(&mut rt, format);
        let result = rt.call_builtin("Формат", &[Value::int(42), format_value]);
        assert!(
            result.is_err(),
            "format {format:?} must be rejected: {result:?}"
        );
    }
    let result = rt.new_object("КвалификаторыСтроки", &[Value::int(4_000_000_000)]);
    assert!(
        result.is_err(),
        "huge string qualifier length must be rejected"
    );
    let result = rt.new_object("КвалификаторыЧисла", &[Value::int(4_000_000_000)]);
    assert!(
        result.is_err(),
        "huge number qualifier digits must be rejected"
    );
}
