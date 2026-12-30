use bsl_runtime::*;

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn call(rt: &mut Runtime, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
    rt.call_builtin(name, args)
}

fn text(rt: &Runtime, value: Value) -> String {
    assert_eq!(value.tag(), ValueTag::Str, "expected String value");
    value_to_string(&rt.heap, value).expect("string conversion")
}

fn int_call(rt: &mut Runtime, name: &str, args: &[Value]) -> i64 {
    call(rt, name, args)
        .unwrap_or_else(|error| panic!("{name} failed: {error}"))
        .as_int()
        .unwrap_or_else(|| panic!("{name} did not return Int"))
}

#[test]
fn occurrence_count_matches_reference_and_is_non_overlapping() {
    let mut rt = Runtime::new();

    let text_value = s(&mut rt, "Здесь был Ежик. Ежик любит грибы, Я Ежик!!!");
    let absent = s(&mut rt, "колбаса");
    let occurrence = s(&mut rt, "Ежик");
    assert_eq!(
        int_call(&mut rt, "СтрЧислоВхождений", &[text_value, absent]),
        0
    );
    assert_eq!(
        int_call(&mut rt, "СтрЧислоВхождений", &[text_value, occurrence]),
        3
    );

    let aaa = s(&mut rt, "ааа");
    let aa = s(&mut rt, "аа");
    assert_eq!(int_call(&mut rt, "СтрЧислоВхождений", &[aaa, aa]), 1);
    let aaaa = s(&mut rt, "аааа");
    assert_eq!(int_call(&mut rt, "СтрЧислоВхождений", &[aaaa, aa]), 2);

    // Empty search string has no occurrences.
    let empty = s(&mut rt, "");
    assert_eq!(
        int_call(&mut rt, "СтрЧислоВхождений", &[text_value, empty]),
        0
    );
    assert_eq!(
        int_call(&mut rt, "СтрЧислоВхождений", &[empty, occurrence]),
        0
    );
}

#[test]
fn line_count_and_line_retrieval_match_reference() {
    let mut rt = Runtime::new();

    let single = s(&mut rt, "Это одна строка");
    assert_eq!(int_call(&mut rt, "СтрЧислоСтрок", &[single]), 1);

    let multiline = s(
        &mut rt,
        "Это одна строка
Это две строки
И даже три строки",
    );
    assert_eq!(int_call(&mut rt, "СтрЧислоСтрок", &[multiline]), 3);
    for (line, expected) in [
        (1, "Это одна строка"),
        (2, "Это две строки"),
        (3, "И даже три строки"),
    ] {
        let result = call(&mut rt, "СтрПолучитьСтроку", &[multiline, Value::int(line)]).unwrap();
        assert_eq!(text(&rt, result), expected, "line {line}");
    }

    // Empty string is one empty line; out-of-range lines are empty strings.
    let empty = s(&mut rt, "");
    assert_eq!(int_call(&mut rt, "СтрЧислоСтрок", &[empty]), 1);
    let first = call(&mut rt, "СтрПолучитьСтроку", &[empty, Value::int(1)]).unwrap();
    assert_eq!(text(&rt, first), "");
    let beyond = call(&mut rt, "СтрПолучитьСтроку", &[single, Value::int(2)]).unwrap();
    assert_eq!(text(&rt, beyond), "");

    // Leading and trailing line breaks and CRLF/CR endings.
    let with_breaks = s(&mut rt, "первая\r\nвторая\rтретья\n");
    assert_eq!(int_call(&mut rt, "СтрЧислоСтрок", &[with_breaks]), 4);
    for (line, expected) in [(1, "первая"), (2, "вторая"), (3, "третья"), (4, "")]
    {
        let result = call(
            &mut rt,
            "СтрПолучитьСтроку",
            &[with_breaks, Value::int(line)],
        )
        .unwrap();
        assert_eq!(text(&rt, result), expected, "line {line}");
    }

    // StrGetLine reference layout: leading newline and empty lines.
    let data = s(&mut rt, "\nСтр2\nСтр3\nСтр4\n\nСтр6\nСтр7\nСтр8\n\nСтр10");
    assert_eq!(int_call(&mut rt, "СтрЧислоСтрок", &[data]), 10);
    for (line, expected) in [(1, ""), (2, "Стр2"), (5, ""), (10, "Стр10")] {
        let result = call(&mut rt, "СтрПолучитьСтроку", &[data, Value::int(line)]).unwrap();
        assert_eq!(text(&rt, result), expected, "StrGetLine line {line}");
    }
}

#[test]
fn code_symbol_handles_defaults_and_out_of_range_positions() {
    let mut rt = Runtime::new();
    let text_value = s(&mut rt, "АБВ");

    assert_eq!(int_call(&mut rt, "КодСимвола", &[text_value]), 1040);
    assert_eq!(
        int_call(&mut rt, "КодСимвола", &[text_value, Value::int(1)]),
        1040
    );
    assert_eq!(
        int_call(&mut rt, "КодСимвола", &[text_value, Value::int(2)]),
        1041
    );
    assert_eq!(
        int_call(&mut rt, "КодСимвола", &[text_value, Value::int(3)]),
        1042
    );

    for position in [0, -3, 7] {
        assert_eq!(
            int_call(&mut rt, "КодСимвола", &[text_value, Value::int(position)]),
            -1,
            "position {position}"
        );
    }

    let empty = s(&mut rt, "");
    assert_eq!(int_call(&mut rt, "КодСимвола", &[empty]), -1);
    for position in [0, -1, 1] {
        assert_eq!(
            int_call(&mut rt, "КодСимвола", &[empty, Value::int(position)]),
            -1,
            "empty string position {position}"
        );
    }

    // Missing/omitted optional position defaults to 1.
    let omitted = call(&mut rt, "КодСимвола", &[text_value, Value::omitted()]).unwrap();
    assert_eq!(omitted.as_int(), Some(1040));
}

#[test]
fn symbol_code_range_matches_oracle() {
    let mut rt = Runtime::new();

    let letter = call(&mut rt, "Символ", &[Value::int(1040)]).unwrap();
    assert_eq!(text(&rt, letter), "А");
    let nul = call(&mut rt, "Символ", &[Value::int(0)]).unwrap();
    assert_eq!(text(&rt, nul), "\0");

    for code in [-1, -2, 65859] {
        let result = call(&mut rt, "Символ", &[Value::int(code)]).unwrap();
        assert_eq!(result.tag(), ValueTag::Str, "code {code}");
        assert_eq!(text(&rt, result), "", "code {code}");
    }

    let huge_decimal = rt.alloc_decimal(Decimal::parse("999999999999999999999999999").unwrap());
    let result = call(&mut rt, "Символ", &[huge_decimal]).unwrap();
    assert_eq!(text(&rt, result), "");

    assert!(call(&mut rt, "Символ", &[]).is_err());
}

#[test]
fn str_find_coerces_numeric_needle_and_haystack() {
    let mut rt = Runtime::new();

    let description = s(
        &mut rt,
        "Ошибка при выполнении запроса 405 Method Not Allowed",
    );
    let result = int_call(&mut rt, "СтрНайти", &[description, Value::int(405)]);
    assert!(result > 0, "numeric needle should be coerced to string");

    let haystack = s(&mut rt, "строка 12345 конец");
    assert_eq!(
        int_call(&mut rt, "СтрНайти", &[haystack, Value::int(2345)]),
        9
    );
    assert_eq!(int_call(&mut rt, "Найти", &[haystack, Value::int(2345)]), 9);

    // Numeric haystack is converted using canonical numeric text.
    let numeric_haystack = Value::int(12345);
    let needle = s(&mut rt, "345");
    assert_eq!(
        int_call(&mut rt, "СтрНайти", &[numeric_haystack, needle]),
        3
    );

    let decimal_haystack = rt.alloc_decimal(Decimal::parse("123.45").unwrap());
    let decimal_needle = rt.alloc_decimal(Decimal::parse("3.4").unwrap());
    assert_eq!(
        int_call(&mut rt, "СтрНайти", &[decimal_haystack, decimal_needle]),
        3
    );

    // Omitted/undefined semantics and numeric direction remain unchanged.
    let numbers = s(&mut rt, "1,2,3");
    let comma = s(&mut rt, ",");
    assert_eq!(
        int_call(&mut rt, "СтрНайти", &[numbers, comma, Value::int(1)]),
        4
    );
    assert_eq!(
        int_call(
            &mut rt,
            "СтрНайти",
            &[
                numbers,
                comma,
                Value::int(1),
                Value::omitted(),
                Value::int(2)
            ]
        ),
        2
    );
    assert_eq!(
        int_call(&mut rt, "СтрНайти", &[Value::omitted(), Value::omitted()]),
        1
    );
}
