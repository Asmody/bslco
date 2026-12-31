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

fn string_call(rt: &mut Runtime, name: &str, args: &[Value]) -> String {
    let result = call(rt, name, args).unwrap_or_else(|error| panic!("{name} failed: {error}"));
    text(rt, result)
}

fn bool_call(rt: &mut Runtime, name: &str, args: &[Value]) -> bool {
    call(rt, name, args)
        .unwrap_or_else(|error| panic!("{name} failed: {error}"))
        .as_bool()
        .unwrap_or_else(|| panic!("{name} did not return Bool"))
}

fn int_call(rt: &mut Runtime, name: &str, args: &[Value]) -> i64 {
    call(rt, name, args)
        .unwrap_or_else(|error| panic!("{name} failed: {error}"))
        .as_int()
        .unwrap_or_else(|| panic!("{name} did not return Int"))
}

fn count(rt: &mut Runtime, array: Value) -> i64 {
    rt.call_method(array, "Количество", &[])
        .expect("Количество")
        .as_int()
        .expect("Количество must be Int")
}

fn array_texts(rt: &mut Runtime, array: Value) -> Vec<String> {
    let length = count(rt, array);
    (0..length)
        .map(|index| {
            let item = rt
                .index_get(array, Value::int(index))
                .unwrap_or_else(|error| panic!("index {index} failed: {error}"));
            text(rt, item)
        })
        .collect()
}

fn assert_bsl_error(result: Result<Value, RuntimeError>, context: &str) {
    match result {
        Err(RuntimeError::Bsl(_)) => {}
        other => panic!("expected Bsl error for {context}, got {other:?}"),
    }
}

fn assert_bsl_contains(result: Result<Value, RuntimeError>, expected: &str) {
    match result {
        Err(RuntimeError::Bsl(message)) => {
            assert!(
                message.contains(expected),
                "error message {message:?} does not contain {expected:?}"
            );
        }
        other => panic!("expected Bsl error containing {expected:?}, got {other:?}"),
    }
}

#[test]
fn str_starts_with_and_ends_with_match_reference_cases() {
    let mut rt = Runtime::new();

    let haystack = s(&mut rt, "Проверка");
    let prefix = s(&mut rt, "Пров");
    let suffix = s(&mut rt, "верка");
    let missing = s(&mut rt, "Тест");
    let one = s(&mut rt, "1");

    assert!(bool_call(&mut rt, "СтрНачинаетсяС", &[haystack, prefix]));
    assert!(bool_call(&mut rt, "StrStartsWith", &[haystack, prefix]));
    assert!(bool_call(&mut rt, "strstartswith", &[haystack, prefix]));
    assert!(!bool_call(&mut rt, "СтрНачинаетсяС", &[haystack, missing]));
    assert!(bool_call(&mut rt, "СТРНАЧИНАЕТСЯС", &[haystack, prefix]));

    assert!(bool_call(
        &mut rt,
        "СтрЗаканчиваетсяНа",
        &[haystack, suffix]
    ));
    assert!(bool_call(&mut rt, "StrEndsWith", &[haystack, suffix]));
    assert!(bool_call(&mut rt, "strendswith", &[haystack, suffix]));
    assert!(!bool_call(
        &mut rt,
        "СтрЗаканчиваетсяНа",
        &[haystack, missing]
    ));

    let empty = s(&mut rt, "");
    let empty_haystack = s(&mut rt, "");
    assert!(!bool_call(
        &mut rt,
        "СтрНачинаетсяС",
        &[empty_haystack, one]
    ));
    assert!(!bool_call(
        &mut rt,
        "СтрЗаканчиваетсяНа",
        &[empty_haystack, one]
    ));
    assert_bsl_contains(
        call(&mut rt, "СтрНачинаетсяС", &[haystack, empty]),
        "Недопустимое значение параметра",
    );
    assert_bsl_contains(
        call(&mut rt, "СтрЗаканчиваетсяНа", &[haystack, empty]),
        "Недопустимое значение параметра",
    );
}

#[test]
fn str_starts_with_and_ends_with_undefined_or_null_haystack_is_false() {
    let mut rt = Runtime::new();
    let one = s(&mut rt, "1");
    let empty = s(&mut rt, "");

    for name in ["СтрНачинаетсяС", "СтрЗаканчиваетсяНа"] {
        assert!(!bool_call(&mut rt, name, &[Value::undefined(), one]));
        assert!(!bool_call(&mut rt, name, &[Value::null(), one]));
        assert!(!bool_call(&mut rt, name, &[Value::undefined(), empty]));
        assert!(!bool_call(&mut rt, name, &[Value::null(), empty]));
    }
}

#[test]
fn str_split_matches_reference_cases() {
    let mut rt = Runtime::new();
    let source = s(&mut rt, "0,1,2,3,4,5");
    let separator = s(&mut rt, ",");
    let result = call(&mut rt, "СтрРазделить", &[source, separator]).expect("СтрРазделить");
    assert_eq!(count(&mut rt, result), 6);
    assert_eq!(
        array_texts(&mut rt, result),
        vec!["0", "1", "2", "3", "4", "5"]
    );

    let result = call(&mut rt, "StrSplit", &[source, separator]).expect("StrSplit");
    assert_eq!(count(&mut rt, result), 6);

    let empty = s(&mut rt, "");
    let result = call(&mut rt, "СтрРазделить", &[empty, separator]).expect("empty source");
    assert_eq!(count(&mut rt, result), 1);
    assert_eq!(array_texts(&mut rt, result), vec![""]);

    let result = call(
        &mut rt,
        "СтрРазделить",
        &[empty, separator, Value::bool(false)],
    )
    .expect("no empties");
    assert_eq!(count(&mut rt, result), 0);

    let empty_separator = s(&mut rt, "");
    let result =
        call(&mut rt, "СтрРазделить", &[source, empty_separator]).expect("empty separator");
    assert_eq!(count(&mut rt, result), 1);
    assert_eq!(array_texts(&mut rt, result), vec!["0,1,2,3,4,5"]);

    let dense = s(&mut rt, "0,1,2,,4,5");
    let result = call(
        &mut rt,
        "СтрРазделить",
        &[dense, separator, Value::bool(false)],
    )
    .expect("skip empty pieces");
    assert_eq!(count(&mut rt, result), 5);
    assert_eq!(array_texts(&mut rt, result), vec!["0", "1", "2", "4", "5"]);

    let result = call(
        &mut rt,
        "СтрРазделить",
        &[dense, separator, Value::bool(true)],
    )
    .expect("keep empty pieces");
    assert_eq!(count(&mut rt, result), 6);
    assert_eq!(
        array_texts(&mut rt, result),
        vec!["0", "1", "2", "", "4", "5"]
    );

    let result = call(&mut rt, "СтрРазделить", &[dense, separator]).expect("default keeps empty");
    assert_eq!(count(&mut rt, result), 6);
}

#[test]
fn str_split_treats_undefined_and_omitted_as_empty_strings() {
    let mut rt = Runtime::new();

    let result = call(
        &mut rt,
        "СтрРазделить",
        &[Value::undefined(), Value::undefined()],
    )
    .expect("undefined args");
    assert_eq!(count(&mut rt, result), 1);
    assert_eq!(array_texts(&mut rt, result), vec![""]);

    let result = call(
        &mut rt,
        "СтрРазделить",
        &[Value::omitted(), Value::omitted()],
    )
    .expect("omitted args");
    assert_eq!(count(&mut rt, result), 1);
    assert_eq!(array_texts(&mut rt, result), vec![""]);

    let separator = s(&mut rt, ",");
    let result =
        call(&mut rt, "СтрРазделить", &[Value::undefined(), separator]).expect("undefined source");
    assert_eq!(count(&mut rt, result), 1);

    let result = call(
        &mut rt,
        "СтрРазделить",
        &[Value::undefined(), separator, Value::bool(false)],
    )
    .expect("undefined source no empties");
    assert_eq!(count(&mut rt, result), 0);
}

#[test]
fn str_split_handles_multichar_separator() {
    let mut rt = Runtime::new();
    let source = s(&mut rt, "a--b----c");
    let separator = s(&mut rt, "--");
    let result = call(&mut rt, "СтрРазделить", &[source, separator]).expect("split");

    assert_eq!(array_texts(&mut rt, result), vec!["a", "b", "", "c"]);
}

#[test]
fn str_template_matches_reference_cases() {
    let mut rt = Runtime::new();

    let template = s(&mut rt, "%1 %2 %3 %4 %5 %6 %7 %8 %9 %10");
    let result = call(&mut rt, "СтрШаблон", &[template]).expect("empty placeholders");
    assert_eq!(text(&rt, result), " ".repeat(9));

    let template = s(&mut rt, "Привет, %2, я %1!");
    let first = s(&mut rt, "OneScript");
    let second = s(&mut rt, "%username%");
    let result = call(&mut rt, "СтрШаблон", &[template, first, second]).expect("replacement");
    assert_eq!(text(&rt, result), "Привет, %username%, я OneScript!");

    let template = s(&mut rt, "тест %%1 тест");
    let result = call(&mut rt, "СтрШаблон", &[template]).expect("escape");
    assert_eq!(text(&rt, result), "тест %1 тест");

    let template = s(&mut rt, "тест %(1)0");
    let equals = s(&mut rt, "=");
    let result = call(&mut rt, "СтрШаблон", &[template, equals]).expect("parenthesized number");
    assert_eq!(text(&rt, result), "тест =0");

    let template = s(&mut rt, "%10");
    let mut args = vec![template];
    for value in 1..=10 {
        args.push(Value::int(value));
    }
    let result = call(&mut rt, "СтрШаблон", &args).expect("tenth placeholder");
    assert_eq!(text(&rt, result), "10");

    let template = s(&mut rt, "тест %1 тест");
    let result = call(&mut rt, "стршаблон", &[template, Value::int(7)]).expect("lowercase name");
    assert_eq!(text(&rt, result), "тест 7 тест");
}

#[test]
fn str_template_handles_omitted_and_undefined_parameters() {
    let mut rt = Runtime::new();

    let template = s(&mut rt, "тест %1 тест %2 тест %3");
    let one = s(&mut rt, "1");
    let three = s(&mut rt, "3");
    let result = call(
        &mut rt,
        "СтрШаблон",
        &[template, one, Value::omitted(), three],
    )
    .expect("omitted middle");
    assert_eq!(text(&rt, result), "тест 1 тест  тест 3");

    let template = s(&mut rt, "тест %1 тест %2");
    let two = s(&mut rt, "2");
    let result = call(
        &mut rt,
        "СтрШаблон",
        &[template, Value::omitted(), two, Value::omitted()],
    )
    .expect("omitted first and trailing");
    assert_eq!(text(&rt, result), "тест  тест 2");

    let template = s(&mut rt, "тест %1 тест %2 тест %3 тест %4");
    let three = s(&mut rt, "3");
    let result = call(
        &mut rt,
        "СтрШаблон",
        &[
            template,
            Value::undefined(),
            Value::omitted(),
            three,
            Value::omitted(),
            Value::omitted(),
            Value::omitted(),
        ],
    )
    .expect("undefined and omitted extras");
    assert_eq!(text(&rt, result), "тест  тест  тест 3 тест ");

    let template = s(&mut rt, "тест %1 тест %2 тест %3");
    let value = s(&mut rt, "Значение");
    let result = call(
        &mut rt,
        "СтрШаблон",
        &[
            template,
            Value::undefined(),
            value,
            Value::undefined(),
            Value::undefined(),
            Value::undefined(),
            Value::undefined(),
        ],
    )
    .expect("undefined variables");
    assert_eq!(text(&rt, result), "тест  тест Значение тест ");

    let omitted = call(&mut rt, "СтрШаблон", &[Value::omitted(), Value::omitted()])
        .expect("empty template and omitted param");
    assert_eq!(text(&rt, omitted), "");
}

#[test]
fn str_template_rejects_invalid_placeholders_and_extra_parameters() {
    let mut rt = Runtime::new();

    for invalid in [
        "тест % тест",
        "тест %0 тест",
        "тест %11 тест",
        "тест %(11)0",
        "тест %",
        "тест %(1",
        "тест %()",
        "100%",
    ] {
        let template = s(&mut rt, invalid);
        assert_bsl_error(
            call(&mut rt, "СтрШаблон", &[template]),
            &format!("invalid template {invalid:?}"),
        );
    }

    let template = s(&mut rt, "тест %1 тест");
    assert_bsl_error(
        call(
            &mut rt,
            "СтрШаблон",
            &[template, Value::int(1), Value::int(2)],
        ),
        "extra parameter",
    );

    assert_bsl_error(
        call(&mut rt, "СтрШаблон", &[Value::omitted(), Value::int(1)]),
        "extra parameter with empty template",
    );
}

#[test]
fn str_join_matches_reference_cases() {
    let mut rt = Runtime::new();
    let items = vec![s(&mut rt, "Один"), s(&mut rt, "Два"), s(&mut rt, "Три")];
    let array = rt.alloc_array(items);

    let result = call(&mut rt, "СтрСоединить", &[array]).expect("join without separator");
    assert_eq!(text(&rt, result), "ОдинДваТри");

    let separator = s(&mut rt, ", ");
    let result = call(&mut rt, "СтрСоединить", &[array, separator]).expect("join with separator");
    assert_eq!(text(&rt, result), "Один, Два, Три");

    let result =
        call(&mut rt, "СтрСоединить", &[array, Value::undefined()]).expect("undefined separator");
    assert_eq!(text(&rt, result), "ОдинДваТри");
}

#[test]
fn str_join_converts_elements_and_skips_undefined() {
    let mut rt = Runtime::new();
    let x = s(&mut rt, "x");
    let array = rt.alloc_array(vec![
        Value::int(1),
        Value::bool(true),
        Value::undefined(),
        Value::omitted(),
        x,
    ]);
    let separator = s(&mut rt, "|");
    let result = call(&mut rt, "СтрСоединить", &[array, separator]).expect("join");
    assert_eq!(text(&rt, result), "1|Да|||x");

    let empty = rt.alloc_array(Vec::new());
    let result = call(&mut rt, "СтрСоединить", &[empty]).expect("empty array");
    assert_eq!(text(&rt, result), "");
}

#[test]
fn str_find_matches_reference_cases() {
    let mut rt = Runtime::new();
    let haystack = s(&mut rt, "Один,Два,Три");
    let comma = s(&mut rt, ",");
    let percent = s(&mut rt, "%");

    assert_eq!(int_call(&mut rt, "СтрНайти", &[haystack, comma]), 5);
    assert_eq!(int_call(&mut rt, "СтрНайти", &[haystack, percent]), 0);

    let abc = s(&mut rt, "abc");
    let a = s(&mut rt, "a");
    assert_eq!(int_call(&mut rt, "СтрНайти", &[abc, a]), 1);

    let numbers = s(&mut rt, "1,2,3");
    assert_eq!(
        int_call(
            &mut rt,
            "СтрНайти",
            &[numbers, comma, Value::omitted(), Value::int(3)]
        ),
        4
    );

    assert_eq!(
        int_call(
            &mut rt,
            "СтрНайти",
            &[
                haystack,
                comma,
                Value::omitted(),
                Value::omitted(),
                Value::int(2)
            ]
        ),
        9
    );
    assert_eq!(
        int_call(
            &mut rt,
            "СтрНайти",
            &[
                haystack,
                comma,
                Value::int(0),
                Value::omitted(),
                Value::int(2)
            ]
        ),
        9
    );
    assert_eq!(
        int_call(
            &mut rt,
            "СтрНайти",
            &[
                haystack,
                comma,
                Value::int(1),
                Value::omitted(),
                Value::int(2)
            ]
        ),
        5
    );
    assert_eq!(
        int_call(&mut rt, "СтрНайти", &[haystack, comma, Value::int(1)]),
        9
    );

    let trailing = s(&mut rt, "Один,Два,Три,");
    assert_eq!(
        int_call(
            &mut rt,
            "СтрНайти",
            &[
                trailing,
                comma,
                Value::int(1),
                Value::int(12),
                Value::int(2)
            ]
        ),
        5
    );
}

#[test]
fn str_find_handles_empty_strings_and_limits() {
    let mut rt = Runtime::new();
    let empty = s(&mut rt, "");
    let comma = s(&mut rt, ",");
    let trailing = s(&mut rt, "Один,Два,Три,");

    assert_eq!(int_call(&mut rt, "СтрНайти", &[empty, comma]), 0);
    assert_eq!(int_call(&mut rt, "СтрНайти", &[trailing, empty]), 1);
    assert_eq!(
        int_call(&mut rt, "СтрНайти", &[Value::omitted(), Value::omitted()]),
        1
    );

    let numbers = s(&mut rt, "1,2,3");
    assert_eq!(
        int_call(
            &mut rt,
            "СтрНайти",
            &[numbers, comma, Value::omitted(), Value::int(6)]
        ),
        0
    );
    assert_eq!(
        int_call(
            &mut rt,
            "СтрНайти",
            &[
                numbers,
                comma,
                Value::omitted(),
                Value::omitted(),
                Value::int(3)
            ]
        ),
        0
    );

    assert_bsl_error(
        call(
            &mut rt,
            "СтрНайти",
            &[numbers, comma, Value::omitted(), Value::int(999)],
        ),
        "start beyond length+1",
    );
    assert_bsl_error(
        call(
            &mut rt,
            "СтрНайти",
            &[numbers, comma, Value::omitted(), Value::int(0)],
        ),
        "start zero",
    );
    assert_bsl_error(
        call(
            &mut rt,
            "СтрНайти",
            &[numbers, comma, Value::omitted(), Value::int(7)],
        ),
        "start beyond length+1",
    );
    assert_bsl_error(
        call(
            &mut rt,
            "СтрНайти",
            &[
                numbers,
                comma,
                Value::omitted(),
                Value::omitted(),
                Value::int(0),
            ],
        ),
        "zero occurrence",
    );
    assert_bsl_error(
        call(&mut rt, "СтрНайти", &[numbers, comma, Value::int(2)]),
        "invalid direction",
    );
    assert_eq!(
        int_call(
            &mut rt,
            "СтрНайти",
            &[
                numbers,
                comma,
                Value::omitted(),
                Value::omitted(),
                Value::int(-2),
            ]
        ),
        0
    );
}

#[test]
fn str_find_and_find_alias_use_utf16_positions() {
    let mut rt = Runtime::new();
    let text_value = s(&mut rt, "a😀b");
    let emoji = s(&mut rt, "😀");
    let b = s(&mut rt, "b");

    assert_eq!(int_call(&mut rt, "СтрНайти", &[text_value, b]), 4);
    assert_eq!(int_call(&mut rt, "СтрНайти", &[text_value, emoji]), 2);
    assert_eq!(int_call(&mut rt, "Найти", &[text_value, b]), 4);
    assert_eq!(int_call(&mut rt, "найти", &[text_value, emoji]), 2);

    let haystack = s(&mut rt, "Один,Два,Три");
    let comma = s(&mut rt, ",");
    assert_eq!(int_call(&mut rt, "Найти", &[haystack, comma]), 5);
    let percent = s(&mut rt, "%");
    assert_eq!(int_call(&mut rt, "Найти", &[haystack, percent]), 0);
}

#[test]
fn substring_matches_reference_boundary_cases() {
    let mut rt = Runtime::new();
    let source = s(&mut rt, "Привет");

    for (pos, len, expected) in [(1, 6, "Привет"), (1, 5, "Приве"), (5, 4, "ет"), (6, 1, "т")]
    {
        let result = call(&mut rt, "Сред", &[source, Value::int(pos), Value::int(len)])
            .unwrap_or_else(|error| panic!("Сред({pos},{len}) failed: {error}"));
        assert_eq!(text(&rt, result), expected);
    }

    let empty_result =
        call(&mut rt, "Сред", &[source, Value::int(2), Value::int(0)]).expect("zero length");
    assert_eq!(text(&rt, empty_result), "");

    let clamped =
        call(&mut rt, "Сред", &[source, Value::int(2), Value::int(100)]).expect("clamped length");
    assert_eq!(text(&rt, clamped), "ривет");
}

#[test]
fn substring_uses_utf16_and_rejects_invalid_position() {
    let mut rt = Runtime::new();
    let source = s(&mut rt, "a😀b");

    let first_three = call(&mut rt, "Сред", &[source, Value::int(1), Value::int(3)])
        .expect("surrogate pair slice");
    assert_eq!(text(&rt, first_three), "a😀");
    let last = call(&mut rt, "Сред", &[source, Value::int(4), Value::int(1)])
        .expect("after surrogate pair");
    assert_eq!(text(&rt, last), "b");

    let source = s(&mut rt, "Привет");
    assert_bsl_error(
        call(&mut rt, "Сред", &[source, Value::int(0), Value::int(1)]),
        "position zero",
    );
    assert_bsl_error(
        call(&mut rt, "Сред", &[source, Value::int(-1), Value::int(1)]),
        "negative position",
    );
    assert_bsl_error(
        call(&mut rt, "Сред", &[source, Value::int(7), Value::int(1)]),
        "position beyond end",
    );
}

#[test]
fn nstr_matches_reference_cases() {
    let mut rt = Runtime::new();
    let template = s(&mut rt, "ru = 'Строка1'; en = 'Строка2'");

    let ru = s(&mut rt, "ru");
    let en = s(&mut rt, "en");
    let unknown = s(&mut rt, "unkn");

    assert_eq!(string_call(&mut rt, "НСтр", &[template, ru]), "Строка1");
    assert_eq!(string_call(&mut rt, "НСтр", &[template, en]), "Строка2");
    assert_eq!(string_call(&mut rt, "НСтр", &[template, unknown]), "");
    assert_eq!(string_call(&mut rt, "НСтр", &[template]), "Строка1");
    assert_eq!(
        string_call(&mut rt, "НСтр", &[template, Value::undefined()]),
        "Строка1"
    );
    assert_eq!(
        string_call(&mut rt, "НСтр", &[template, Value::omitted()]),
        "Строка1"
    );

    let upper = s(&mut rt, "EN");
    assert_eq!(string_call(&mut rt, "нстр", &[template, upper]), "Строка2");
}

#[test]
fn nstr_handles_spacing_escapes_and_empty_template() {
    let mut rt = Runtime::new();
    let template = s(&mut rt, "ru = 'Стр''ока1'\n;  en = 'Строка2' ; ");
    let ru = s(&mut rt, "ru");
    let en = s(&mut rt, "en");

    assert_eq!(string_call(&mut rt, "НСтр", &[template, ru]), "Стр'ока1");
    assert_eq!(string_call(&mut rt, "НСтр", &[template, en]), "Строка2");

    let empty = s(&mut rt, "");
    assert_eq!(string_call(&mut rt, "НСтр", &[empty]), "");
    assert_eq!(string_call(&mut rt, "НСтр", &[Value::undefined()]), "");
}

#[test]
fn string_builtins_deref_reference_arguments() {
    let mut rt = Runtime::new();
    let haystack_value = s(&mut rt, "Проверка");
    let prefix_value = s(&mut rt, "Пров");
    let haystack = Value::ref_value(rt.make_ref_cell(haystack_value));
    let prefix = Value::ref_value(rt.make_ref_cell(prefix_value));

    assert!(bool_call(&mut rt, "СтрНачинаетсяС", &[haystack, prefix]));
}

#[test]
fn left_matches_reference_cases_and_utf16_units() {
    let mut rt = Runtime::new();
    let source = s(&mut rt, "Привет");

    assert_eq!(string_call(&mut rt, "Лев", &[source, Value::int(3)]), "При");
    assert_eq!(string_call(&mut rt, "Left", &[source, Value::int(1)]), "П");
    assert_eq!(
        string_call(&mut rt, "Лев", &[source, Value::int(100)]),
        "Привет"
    );
    assert_eq!(string_call(&mut rt, "Лев", &[source, Value::int(0)]), "");
    assert_eq!(string_call(&mut rt, "леВ", &[source, Value::int(-5)]), "");

    let emoji = s(&mut rt, "a😀b");
    assert_eq!(string_call(&mut rt, "Лев", &[emoji, Value::int(3)]), "a😀");

    assert_eq!(
        string_call(&mut rt, "Лев", &[Value::undefined(), Value::int(2)]),
        ""
    );
    assert_eq!(
        string_call(&mut rt, "Лев", &[Value::null(), Value::int(2)]),
        ""
    );
    assert_eq!(
        string_call(&mut rt, "Лев", &[source, Value::undefined()]),
        ""
    );
    let bad_length = s(&mut rt, "2");
    assert_bsl_error(
        call(&mut rt, "Лев", &[source, bad_length]),
        "non-integer length",
    );
}

#[test]
fn replace_all_matches_reference_cases() {
    let mut rt = Runtime::new();
    let source = s(&mut rt, "a\"b\"c");
    let quote = s(&mut rt, "\"");
    let doubled = s(&mut rt, "\"\"");

    assert_eq!(
        string_call(&mut rt, "СтрЗаменить", &[source, quote, doubled]),
        "a\"\"b\"\"c"
    );

    let repeated = s(&mut rt, "aaaa");
    let pair = s(&mut rt, "aa");
    let one = s(&mut rt, "b");
    assert_eq!(
        string_call(&mut rt, "СтрЗаменить", &[repeated, pair, one]),
        "bb"
    );

    let empty = s(&mut rt, "");
    assert_eq!(
        string_call(&mut rt, "СтрЗаменить", &[source, empty, one]),
        "a\"b\"c"
    );
    assert_eq!(
        string_call(&mut rt, "СтрЗаменить", &[empty, quote, doubled]),
        ""
    );
    assert_eq!(
        string_call(
            &mut rt,
            "СтрЗаменить",
            &[Value::undefined(), quote, doubled]
        ),
        ""
    );

    let emoji_source = s(&mut rt, "😀x😀");
    let emoji = s(&mut rt, "😀");
    assert_eq!(
        string_call(&mut rt, "СтрЗаменить", &[emoji_source, emoji, one]),
        "bxb"
    );
}

#[test]
fn symbols_structure_exposes_aliases_and_report_is_noop() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let symbols = rt.global_property("Символы").expect("Символы");
    let chars = rt.global_property("Chars").expect("Chars");
    assert_eq!(symbols, chars);

    for (field, expected) in [
        ("ПС", "\n"),
        ("LF", "\n"),
        ("ВК", "\r"),
        ("CR", "\r"),
        ("Таб", "\t"),
        ("Tab", "\t"),
        ("пс", "\n"),
    ] {
        let value = rt.member_get(symbols, field).expect(field);
        assert_eq!(value_to_string(&rt.heap, value).unwrap(), expected);
    }

    let text = s(&mut rt, "тест");
    let status = s(&mut rt, "статус");
    assert_eq!(
        call(&mut rt, "Сообщить", &[text]).unwrap().tag(),
        ValueTag::Undefined
    );
    assert_eq!(
        call(&mut rt, "Сообщить", &[text, status]).unwrap().tag(),
        ValueTag::Undefined
    );
    assert_eq!(rt.output(), "тест\nтест\n");
    assert_eq!(rt.take_output(), "тест\nтест\n");
    assert!(matches!(
        call(&mut rt, "Сообщить", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        call(&mut rt, "Сообщить", &[text, status, text]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert_eq!(rt.output(), "");
}

#[test]
fn mid_accepts_omitted_length_and_title_case_compare_match_onescript() {
    let mut rt = Runtime::new();
    let source = s(&mut rt, "Привет");

    assert_eq!(
        string_call(&mut rt, "Сред", &[source, Value::int(3)]),
        "ивет"
    );
    assert_eq!(
        string_call(&mut rt, "Mid", &[source, Value::int(3), Value::omitted()]),
        "ивет"
    );
    assert_eq!(
        string_call(&mut rt, "Сред", &[source, Value::int(3), Value::int(2)]),
        "ив"
    );

    let mixed = s(&mut rt, "шЛА Маша по шоссе(и) Сосала \"\"Сушку\"\"");
    assert_eq!(
        string_call(&mut rt, "ТРег", &[mixed]),
        "Шла Маша По Шоссе(И) Сосала \"\"Сушку\"\""
    );

    let first = s(&mut rt, "Привет");
    let second = s(&mut rt, "прИвет");
    let apple = s(&mut rt, "Яблоко");
    assert_eq!(int_call(&mut rt, "СтрСравнить", &[first, second]), 0);
    assert_eq!(int_call(&mut rt, "СтрСравнить", &[first, apple]), -1);
    assert_eq!(int_call(&mut rt, "StrCompare", &[apple, first]), 1);

    let obj = Value::int(1);
    assert_eq!(
        call(&mut rt, "ОсвободитьОбъект", &[obj]).unwrap().tag(),
        ValueTag::Undefined
    );
    assert_eq!(
        call(&mut rt, "ВыполнитьСборкуМусора", &[]).unwrap().tag(),
        ValueTag::Undefined
    );
}
