use bsl_runtime::*;

fn new_reader(rt: &mut Runtime) -> Value {
    rt.new_object("ЧтениеJSON", &[]).expect("new ЧтениеJSON")
}

fn set_source(rt: &mut Runtime, reader: Value, source: &str) {
    let text = rt.alloc_string(source);
    rt.call_method(reader, "УстановитьСтроку", &[text])
        .expect("УстановитьСтроку");
}

fn parse_result(rt: &mut Runtime, source: &str) -> Result<Value, RuntimeError> {
    let reader = new_reader(rt);
    set_source(rt, reader, source);
    rt.call_builtin("ПрочитатьJSON", &[reader])
}

fn parse(rt: &mut Runtime, source: &str) -> Value {
    let reader = new_reader(rt);
    set_source(rt, reader, source);
    let value = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("ПрочитатьJSON");
    rt.call_method(reader, "Закрыть", &[]).expect("Закрыть");
    value
}

fn parse_as_map(rt: &mut Runtime, source: &str) -> Value {
    let reader = new_reader(rt);
    set_source(rt, reader, source);
    let value = rt
        .call_builtin("ПрочитатьJSON", &[reader, Value::bool(true)])
        .expect("ПрочитатьJSON");
    rt.call_method(reader, "Закрыть", &[]).expect("Закрыть");
    value
}

fn expect_bsl_error(result: Result<Value, RuntimeError>, context: &str) {
    match result {
        Err(RuntimeError::Bsl(_)) | Err(RuntimeError::InvalidOperand(_)) => {}
        other => panic!("expected BSL error for {context}, got {other:?}"),
    }
}

fn expect_string(rt: &Runtime, value: Value) -> String {
    assert_eq!(value.tag(), ValueTag::Str, "expected String value");
    value_to_string(&rt.heap, value).expect("string conversion")
}

fn expect_int(value: Value) -> i64 {
    value.as_int().unwrap_or_else(|| panic!("expected Int, got {value:?}"))
}

fn expect_bool(value: Value) -> bool {
    value.as_bool().unwrap_or_else(|| panic!("expected Bool, got {value:?}"))
}

fn type_label(rt: &Runtime, value: Value) -> String {
    type_name(&rt.heap, value)
}

fn collection_count(rt: &mut Runtime, value: Value) -> i64 {
    let count = rt
        .call_method(value, "Количество", &[])
        .expect("Количество");
    expect_int(count)
}

fn array_item(rt: &mut Runtime, value: Value, index: i64) -> Value {
    rt.index_get(value, Value::int(index))
        .unwrap_or_else(|error| panic!("array index {index}: {error}"))
}

fn map_item(rt: &mut Runtime, value: Value, key: &str) -> Value {
    let key_value = rt.alloc_string(key);
    rt.index_get(value, key_value)
        .unwrap_or_else(|error| panic!("map key {key}: {error}"))
}

fn structure_field(rt: &mut Runtime, value: Value, name: &str) -> Value {
    rt.member_get(value, name)
        .unwrap_or_else(|error| panic!("structure field {name}: {error}"))
}

#[test]
fn parses_array_of_integers() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, "[123,456,789]");

    assert_eq!(type_label(&rt, value), "Массив");
    assert_eq!(collection_count(&mut rt, value), 3);
    assert_eq!(expect_int(array_item(&mut rt, value, 1)), 456);
}

#[test]
fn parses_object_as_structure() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, r#"{"Поле1":123,"Поле2":456}"#);

    assert_eq!(type_label(&rt, value), "Структура");
    assert_eq!(collection_count(&mut rt, value), 2);
    let field = structure_field(&mut rt, value, "Поле2");
    assert_eq!(expect_int(field), 456);
}

#[test]
fn parses_object_as_map_when_requested() {
    let mut rt = Runtime::new();
    let value = parse_as_map(&mut rt, r#"{"Поле1":123,"Поле2":456}"#);

    assert_eq!(type_label(&rt, value), "Соответствие");
    assert_eq!(collection_count(&mut rt, value), 2);
    let field = map_item(&mut rt, value, "Поле2");
    assert_eq!(expect_int(field), 456);
}

#[test]
fn parses_number_as_int() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, "321");

    assert_eq!(value.tag(), ValueTag::Int);
    assert_eq!(type_label(&rt, value), "Число");
    assert_eq!(expect_int(value), 321);
}

#[test]
fn parses_string_value() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, r#""абв""#);

    assert_eq!(type_label(&rt, value), "Строка");
    assert_eq!(expect_string(&rt, value), "абв");
}

#[test]
fn parses_empty_array() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, "[]");

    assert_eq!(type_label(&rt, value), "Массив");
    assert_eq!(collection_count(&mut rt, value), 0);
}

#[test]
fn parses_empty_structure() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, "{}");

    assert_eq!(type_label(&rt, value), "Структура");
    assert_eq!(collection_count(&mut rt, value), 0);
}

#[test]
fn parses_empty_map() {
    let mut rt = Runtime::new();
    let value = parse_as_map(&mut rt, "{}");

    assert_eq!(type_label(&rt, value), "Соответствие");
    assert_eq!(collection_count(&mut rt, value), 0);
}

#[test]
fn parses_nested_arrays_and_objects() {
    let mut rt = Runtime::new();
    let source = r#"[[123,456],789,[-3,-2,"-0"],{"Ф":["Ы",222]}]"#;
    let value = parse(&mut rt, source);

    assert_eq!(type_label(&rt, value), "Массив");
    assert_eq!(collection_count(&mut rt, value), 4);
    let second = array_item(&mut rt, value, 1);
    assert_eq!(type_label(&rt, second), "Число");
    assert_eq!(expect_int(second), 789);
    let third = array_item(&mut rt, value, 2);
    assert_eq!(type_label(&rt, third), "Массив");
    assert_eq!(collection_count(&mut rt, third), 3);
    let third_item = array_item(&mut rt, third, 2);
    assert_eq!(expect_string(&rt, third_item), "-0");
    let fourth = array_item(&mut rt, value, 3);
    assert_eq!(type_label(&rt, fourth), "Структура");
}

#[test]
fn skips_line_comment_at_end_of_array() {
    let mut rt = Runtime::new();
    let source = "[\n    {\n        \"NAME\": \"n1\",\n        \"Method\": \"m1\",\n        \"PATH\": \"p1\"\n    },\n    {\n        \"NAME\": \"n2\",\n        //\"Method\": \"m2\",\n        \"PATH\": \"p2\"\n    }\n//},\n//{\n//    \"NAME\": \"\",\n]";
    let value = parse(&mut rt, source);

    assert_eq!(collection_count(&mut rt, value), 2);
    let second = array_item(&mut rt, value, 1);
    let path = structure_field(&mut rt, second, "PATH");
    assert_eq!(expect_string(&rt, path), "p2");
}

#[test]
fn skips_line_comment_inside_structure() {
    let mut rt = Runtime::new();
    let source = "{\n  \"test\": //fail\n  \"pass\"\n}";
    let value = parse(&mut rt, source);

    let field = structure_field(&mut rt, value, "test");
    assert_eq!(expect_string(&rt, field), "pass");
}

#[test]
fn skips_line_comment_at_start_of_array() {
    let mut rt = Runtime::new();
    let source = "[// !!!\n\"fail\",\"pass\"]\n";
    let value = parse(&mut rt, source);

    let second = array_item(&mut rt, value, 1);
    assert_eq!(expect_string(&rt, second), "pass");
}

#[test]
fn skips_block_comment_inside_structure() {
    let mut rt = Runtime::new();
    let source = "{\n  \"test\": /*fail\n  \"??\"*/ \"ok\"\n}";
    let value = parse(&mut rt, source);

    let field = structure_field(&mut rt, value, "test");
    assert_eq!(expect_string(&rt, field), "ok");
}

#[test]
fn skips_block_comment_inside_array() {
    let mut rt = Runtime::new();
    let source = "[\n  \"test\", /*fail\n  \"??\"*/ \"ok\"\n]";
    let value = parse(&mut rt, source);

    let second = array_item(&mut rt, value, 1);
    assert_eq!(expect_string(&rt, second), "ok");
}

#[test]
fn continues_reading_multiple_top_level_values() {
    let mut rt = Runtime::new();
    let reader = new_reader(&mut rt);
    let source = r#"[123,456] {"аб":"вг","де":"жз","ик":"лм"}"#;
    set_source(&mut rt, reader, source);

    let first = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("first value");
    let second = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("second value");
    rt.call_method(reader, "Закрыть", &[]).expect("Закрыть");

    assert_eq!(type_label(&rt, first), "Массив");
    assert_eq!(collection_count(&mut rt, first), 2);
    assert_eq!(type_label(&rt, second), "Структура");
    assert_eq!(collection_count(&mut rt, second), 3);
}

#[test]
fn continues_reading_and_switches_object_mode() {
    let mut rt = Runtime::new();
    let reader = new_reader(&mut rt);
    let source = r#"{"аб":"вг","де":"жз"} {"ик":"лм"}"#;
    set_source(&mut rt, reader, source);

    let first = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("first value");
    let second = rt
        .call_builtin("ПрочитатьJSON", &[reader, Value::bool(true)])
        .expect("second value");
    rt.call_method(reader, "Закрыть", &[]).expect("Закрыть");

    assert_eq!(type_label(&rt, first), "Структура");
    assert_eq!(collection_count(&mut rt, first), 2);
    assert_eq!(type_label(&rt, second), "Соответствие");
    assert_eq!(collection_count(&mut rt, second), 1);
    let value = map_item(&mut rt, second, "ик");
    assert_eq!(expect_string(&rt, value), "лм");
}

#[test]
fn skips_comments_and_whitespace_between_top_level_values() {
    let mut rt = Runtime::new();
    let reader = new_reader(&mut rt);
    set_source(&mut rt, reader, "/* lead */ 1 // between\n /* mid */ 2");

    let first = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("first value");
    let second = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("second value");
    expect_bsl_error(
        rt.call_builtin("ПрочитатьJSON", &[reader]),
        "read after last value",
    );

    assert_eq!(expect_int(first), 1);
    assert_eq!(expect_int(second), 2);
}

#[test]
fn rejects_undefined_literal() {
    let mut rt = Runtime::new();
    expect_bsl_error(parse_result(&mut rt, "[123,undefined,456]"), "undefined");
}

#[test]
fn rejects_unclosed_array() {
    let mut rt = Runtime::new();
    expect_bsl_error(parse_result(&mut rt, "[[[123,456]]"), "unclosed array");
}

#[test]
fn rejects_unclosed_object() {
    let mut rt = Runtime::new();
    expect_bsl_error(parse_result(&mut rt, r#"{"aбв":456"#), "unclosed object");
}

#[test]
fn rejects_unclosed_nested_array() {
    let mut rt = Runtime::new();
    expect_bsl_error(
        parse_result(&mut rt, r#"{"aбв":[456,789}"#),
        "unclosed nested array",
    );
}

#[test]
fn rejects_unclosed_nested_object() {
    let mut rt = Runtime::new();
    expect_bsl_error(
        parse_result(&mut rt, r#"[{"aбв":456]"#),
        "unclosed nested object",
    );
}

#[test]
fn rejects_missing_property_value() {
    let mut rt = Runtime::new();
    expect_bsl_error(parse_result(&mut rt, r#"{"aбв":}"#), "missing value");
}

#[test]
fn rejects_unclosed_block_comment() {
    let mut rt = Runtime::new();
    expect_bsl_error(
        parse_result(&mut rt, "[123,456 /*]"),
        "unclosed block comment",
    );
}

#[test]
fn rejects_invalid_structure_key() {
    let mut rt = Runtime::new();
    expect_bsl_error(
        parse_result(&mut rt, r#"{"123":"456"}"#),
        "invalid structure key",
    );
    expect_bsl_error(
        parse_result(&mut rt, r#"{"9bad":1}"#),
        "invalid structure key starting with digit",
    );
    expect_bsl_error(
        parse_result(&mut rt, r#"{"bad-key":1}"#),
        "invalid structure key with hyphen",
    );
}

#[test]
fn accepts_valid_structure_keys_with_unicode() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, r#"{"_ok":1,"Имя":2}"#);

    assert_eq!(type_label(&rt, value), "Структура");
    assert_eq!(expect_int(structure_field(&mut rt, value, "_ok")), 1);
    assert_eq!(expect_int(structure_field(&mut rt, value, "Имя")), 2);
}

#[test]
fn accepts_arbitrary_key_in_map_mode() {
    let mut rt = Runtime::new();
    let value = parse_as_map(&mut rt, r#"{"%/$!":"456"}"#);

    let field = map_item(&mut rt, value, "%/$!");
    assert_eq!(expect_string(&rt, field), "456");
}

#[test]
fn rejects_empty_element_inside_array() {
    let mut rt = Runtime::new();
    expect_bsl_error(parse_result(&mut rt, "[123,,456]"), "empty array element");
}

#[test]
fn rejects_empty_element_at_end_of_array() {
    let mut rt = Runtime::new();
    expect_bsl_error(
        parse_result(&mut rt, "[123,456,,]"),
        "trailing empty array element",
    );
}

#[test]
fn rejects_empty_property_value() {
    let mut rt = Runtime::new();
    expect_bsl_error(
        parse_result(&mut rt, r#"{"аб": , "еж":"кл"}"#),
        "empty property value",
    );
}

#[test]
fn allows_trailing_comma_in_array() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, "[123,456,789,]");

    assert_eq!(collection_count(&mut rt, value), 3);
    let last = array_item(&mut rt, value, 2);
    assert_eq!(expect_int(last), 789);
}

#[test]
fn allows_trailing_comma_in_object() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, r#"{"аб":"гд","еж":"кл",}"#);

    assert_eq!(collection_count(&mut rt, value), 2);
    let field = structure_field(&mut rt, value, "еж");
    assert_eq!(expect_string(&rt, field), "кл");
}

#[test]
fn decodes_string_escapes_and_surrogate_pairs() {
    let mut rt = Runtime::new();
    let source = r#""\"\\\/\b\f\n\r\t\u0416\uD83D\uDE00""#;
    let value = parse(&mut rt, source);

    let decoded = expect_string(&rt, value);
    let expected = "\"\\/\u{0008}\u{000C}\n\r\tЖ😀";
    assert_eq!(decoded, expected);
    assert_eq!(decoded.encode_utf16().count(), 11);
}

#[test]
fn parses_booleans_and_null_as_undefined() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, "[true,false,null]");

    assert!(expect_bool(array_item(&mut rt, value, 0)));
    assert!(!expect_bool(array_item(&mut rt, value, 1)));
    let null_value = array_item(&mut rt, value, 2);
    assert_eq!(null_value.tag(), ValueTag::Undefined);
    assert_eq!(type_label(&rt, null_value), "Неопределено");
}

#[test]
fn parses_decimal_and_exponent_numbers() {
    let mut rt = Runtime::new();
    let source = "[1.25,-0.5,1e3,2E-1,9223372036854775808,1.0]";
    let value = parse(&mut rt, source);

    let first = array_item(&mut rt, value, 0);
    assert_eq!(first.tag(), ValueTag::Decimal);
    assert_eq!(value_to_string(&rt.heap, first).unwrap(), "1.25");
    let second = array_item(&mut rt, value, 1);
    assert_eq!(second.tag(), ValueTag::Decimal);
    assert_eq!(value_to_string(&rt.heap, second).unwrap(), "-0.5");
    let exponent = array_item(&mut rt, value, 2);
    assert_eq!(exponent.tag(), ValueTag::Decimal);
    assert!(values_equal(&rt.heap, exponent, Value::int(1000)).unwrap());
    let small_exponent = array_item(&mut rt, value, 3);
    assert_eq!(value_to_string(&rt.heap, small_exponent).unwrap(), "0.2");
    let big_integer = array_item(&mut rt, value, 4);
    assert_eq!(big_integer.tag(), ValueTag::Decimal);
    assert_eq!(
        value_to_string(&rt.heap, big_integer).unwrap(),
        "9223372036854775808"
    );
    let integral_decimal = array_item(&mut rt, value, 5);
    assert_eq!(integral_decimal.tag(), ValueTag::Decimal);
    assert!(values_equal(&rt.heap, integral_decimal, Value::int(1)).unwrap());
}

#[test]
fn parses_i64_boundary_integers_as_int() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, "[-9223372036854775808, 9223372036854775807]");

    assert_eq!(expect_int(array_item(&mut rt, value, 0)), i64::MIN);
    assert_eq!(expect_int(array_item(&mut rt, value, 1)), i64::MAX);
}

#[test]
fn parses_nested_objects_as_maps_in_map_mode() {
    let mut rt = Runtime::new();
    let value = parse_as_map(&mut rt, r#"{"a":{"b":1}}"#);

    assert_eq!(type_label(&rt, value), "Соответствие");
    let inner = map_item(&mut rt, value, "a");
    assert_eq!(type_label(&rt, inner), "Соответствие");
    let b = map_item(&mut rt, inner, "b");
    assert_eq!(expect_int(b), 1);
}

#[test]
fn reports_reader_type_name_and_object_identity() {
    let mut rt = Runtime::new();
    let reader = new_reader(&mut rt);
    let other = new_reader(&mut rt);

    assert_eq!(type_name(&rt.heap, reader), "ЧтениеJSON");
    assert_eq!(value_to_string(&rt.heap, reader).unwrap(), "ЧтениеJSON");
    let type_value = rt.type_of(reader);
    let expected = rt.new_type("ЧтениеJSON");
    assert!(values_equal(&rt.heap, type_value, expected).unwrap());
    assert!(values_equal(&rt.heap, reader, reader).unwrap());
    assert!(!values_equal(&rt.heap, reader, other).unwrap());
}

#[test]
fn reader_methods_are_exposed_through_member_get() {
    let mut rt = Runtime::new();
    let reader = new_reader(&mut rt);

    let method = rt
        .member_get(reader, "УстановитьСтроку")
        .expect("УстановитьСтроку member");
    let object_id = method.as_obj().expect("bound method object");
    match rt.heap.get(object_id).expect("bound method heap object") {
        HeapObject::BoundMethod { receiver, name } => {
            assert!(values_equal(&rt.heap, *receiver, reader).unwrap());
            assert_eq!(name, "УстановитьСтроку");
        }
        other => panic!("expected BoundMethod, got {other:?}"),
    }
    rt.member_get(reader, "Закрыть").expect("Закрыть member");
    match rt.member_get(reader, "НеизвестныйМетод") {
        Err(RuntimeError::UnknownMember(name)) => assert_eq!(name, "НеизвестныйМетод"),
        other => panic!("expected UnknownMember, got {other:?}"),
    }
}

#[test]
fn reader_rejects_empty_source_and_read_after_close() {
    let mut rt = Runtime::new();
    let reader = new_reader(&mut rt);

    expect_bsl_error(
        rt.call_builtin("ПрочитатьJSON", &[reader]),
        "read from fresh reader",
    );

    set_source(&mut rt, reader, "[1]");
    rt.call_builtin("ПрочитатьJSON", &[reader])
        .expect("read before close");
    rt.call_method(reader, "Закрыть", &[]).expect("close");
    expect_bsl_error(
        rt.call_builtin("ПрочитатьJSON", &[reader]),
        "read after close",
    );
    rt.call_method(reader, "Закрыть", &[]).expect("close twice");

    set_source(&mut rt, reader, "true");
    let value = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("read after reopening with source");
    assert!(expect_bool(value));
}

#[test]
fn set_source_accepts_undefined_and_resets_position() {
    let mut rt = Runtime::new();
    let reader = new_reader(&mut rt);
    set_source(&mut rt, reader, "1 2");
    let first = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("first value");
    assert_eq!(expect_int(first), 1);

    let undefined = Value::undefined();
    rt.call_method(reader, "УстановитьСтроку", &[undefined])
        .expect("УстановитьСтроку(Undefined) resets source");
    expect_bsl_error(
        rt.call_builtin("ПрочитатьJSON", &[reader]),
        "read after undefined source",
    );

    set_source(&mut rt, reader, "3");
    let value = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("value after new source");
    assert_eq!(expect_int(value), 3);
}

#[test]
fn reader_validates_methods_and_arguments() {
    let mut rt = Runtime::new();
    let reader = new_reader(&mut rt);

    let number = Value::int(1);
    let result = rt.call_method(reader, "УстановитьСтроку", &[number]);
    expect_bsl_error(result, "УстановитьСтроку non-string");

    let result = rt.call_method(reader, "НеизвестныйМетод", &[]);
    assert!(matches!(result, Err(RuntimeError::UnknownMethod(_))));

    let result = rt.call_builtin("ПрочитатьJSON", &[number]);
    expect_bsl_error(result, "ПрочитатьJSON non-reader");

    let result = rt.call_builtin("ПрочитатьJSON", &[]);
    expect_bsl_error(result, "ПрочитатьJSON without reader");

    let source = rt.alloc_string("1");
    let result = rt.call_method(reader, "УстановитьСтроку", &[source, source]);
    expect_bsl_error(result, "УстановитьСтроку extra argument");
}

#[test]
fn reader_survives_gc_as_heap_root() {
    let mut rt = Runtime::new();
    let reader = new_reader(&mut rt);
    set_source(&mut rt, reader, r#"{"ключ":[1,2,3]}"#);

    let roots = vec![reader];
    rt.heap.collect(&roots);

    let value = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("read after gc");
    assert_eq!(type_label(&rt, value), "Структура");
    let list = structure_field(&mut rt, value, "ключ");
    assert_eq!(collection_count(&mut rt, list), 3);
}

#[test]
fn rejects_malformed_json_tokens_without_panicking() {
    let mut rt = Runtime::new();
    let cases = [
        "[01]",
        "[1.]",
        "[+1]",
        "[.5]",
        r#"["unterminated]"#,
        r#"["\q"]"#,
        r#"{"a" 1}"#,
        r#"{"a":1 "b":2}"#,
        "[1 2]",
        "[tru]",
        "nul",
    ];
    for case in cases {
        expect_bsl_error(parse_result(&mut rt, case), case);
    }
}

#[test]
fn continues_reading_comma_separated_top_level_values() {
    let mut rt = Runtime::new();

    let reader = new_reader(&mut rt);
    set_source(&mut rt, reader, r#"[1,2], /* gap */ {"а":3}, 4"#);
    let first = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("first value");
    let second = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("second value");
    let third = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("third value");
    expect_bsl_error(
        rt.call_builtin("ПрочитатьJSON", &[reader]),
        "read after comma-separated stream",
    );
    rt.call_method(reader, "Закрыть", &[]).expect("Закрыть");

    assert_eq!(type_label(&rt, first), "Массив");
    assert_eq!(collection_count(&mut rt, first), 2);
    assert_eq!(type_label(&rt, second), "Структура");
    assert_eq!(expect_int(structure_field(&mut rt, second, "а")), 3);
    assert_eq!(expect_int(third), 4);

    let objects_reader = new_reader(&mut rt);
    set_source(&mut rt, objects_reader, r#"{"а":1},{"б":2}"#);
    let first = rt
        .call_builtin("ПрочитатьJSON", &[objects_reader])
        .expect("first object");
    let second = rt
        .call_builtin("ПрочитатьJSON", &[objects_reader, Value::bool(true)])
        .expect("second object as map");
    rt.call_method(objects_reader, "Закрыть", &[]).expect("Закрыть");

    assert_eq!(type_label(&rt, first), "Структура");
    assert_eq!(collection_count(&mut rt, first), 1);
    assert_eq!(type_label(&rt, second), "Соответствие");
    assert_eq!(collection_count(&mut rt, second), 1);
    assert_eq!(expect_int(map_item(&mut rt, second, "б")), 2);
}

#[test]
fn rejects_leading_and_trailing_top_level_commas() {
    let mut rt = Runtime::new();

    for source in [",1", "/* lead */, 1", ",", " ", ""] {
        expect_bsl_error(parse_result(&mut rt, source), source);
    }

    let reader = new_reader(&mut rt);
    set_source(&mut rt, reader, "1,");
    let first = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("first value before trailing comma");
    assert_eq!(expect_int(first), 1);
    expect_bsl_error(
        rt.call_builtin("ПрочитатьJSON", &[reader]),
        "trailing comma at EOF",
    );
    rt.call_method(reader, "Закрыть", &[]).expect("Закрыть");

    let reader = new_reader(&mut rt);
    set_source(&mut rt, reader, "1,,2");
    let first = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("first value before double comma");
    assert_eq!(expect_int(first), 1);
    expect_bsl_error(
        rt.call_builtin("ПрочитатьJSON", &[reader]),
        "double comma between top-level values",
    );
    rt.call_method(reader, "Закрыть", &[]).expect("Закрыть");

    let reader = new_reader(&mut rt);
    set_source(&mut rt, reader, "1, /* trailing */");
    let first = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("first value before trailing comment");
    assert_eq!(expect_int(first), 1);
    expect_bsl_error(
        rt.call_builtin("ПрочитатьJSON", &[reader]),
        "trailing comma before comment at EOF",
    );
    rt.call_method(reader, "Закрыть", &[]).expect("Закрыть");
}

#[test]
fn rejects_excessively_deep_json_without_stack_overflow() {
    let mut rt = Runtime::new();

    let depth = 50_000;
    let mut array_source = String::with_capacity(depth * 2);
    for _ in 0..depth {
        array_source.push('[');
    }
    for _ in 0..depth {
        array_source.push(']');
    }
    expect_bsl_error(
        parse_result(&mut rt, &array_source),
        "deeply nested array",
    );

    let object_source = format!("{}1{}", r#"{"a":"#.repeat(1000), "}".repeat(1000));
    expect_bsl_error(
        parse_result(&mut rt, &object_source),
        "deeply nested object",
    );
}

#[test]
fn handles_malformed_truncated_and_lone_surrogate_escapes_without_panicking() {
    let mut rt = Runtime::new();

    for case in [
        r#""\u""#,
        r#""\u1""#,
        r#""\u12""#,
        r#""\u123""#,
        r#""\u12G4""#,
        r#""\uD800\u""#,
        r#""\uD800\u12""#,
        r#""\uD800\u12G4""#,
    ] {
        expect_bsl_error(parse_result(&mut rt, case), case);
    }

    for (literal, expected_unit) in [
        (r#""\uD800""#, 0xD800u16),
        (r#""\uDC00""#, 0xDC00u16),
    ] {
        let value = parse_result(&mut rt, literal)
            .unwrap_or_else(|error| panic!("{literal}: {error}"));
        assert_eq!(value.tag(), ValueTag::Str, "{literal}");
        let id = value.heap_obj().expect("string heap handle");
        match rt.heap.get(id).expect("string heap object") {
            HeapObject::String(units) => assert_eq!(units, &vec![expected_unit], "{literal}"),
            other => panic!("expected String for {literal}, got {other:?}"),
        }
    }
}

#[test]
fn duplicate_json_object_keys_use_last_value() {
    let mut rt = Runtime::new();
    let value = parse(&mut rt, r#"{"А":1,"А":2,"а":3}"#);

    assert_eq!(type_label(&rt, value), "Структура");
    assert_eq!(collection_count(&mut rt, value), 1);
    assert_eq!(expect_int(structure_field(&mut rt, value, "А")), 3);
}
