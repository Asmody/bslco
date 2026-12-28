use bsl_runtime::regex::{Regex, RegexFlags};
use bsl_runtime::*;

fn units(text: &str) -> Vec<u16> {
    encode_utf16(text)
}

fn text(units: &[u16]) -> String {
    decode_utf16(units)
}

#[test]
fn engine_matches_digits_and_captures_with_absolute_utf16_offsets() {
    let flags = RegexFlags::default();
    assert!(flags.ignore_case);
    assert!(flags.multiline);

    let regex = Regex::compile(r"\d\d").expect("compile digits");
    assert!(regex.is_match(&units("15"), flags).unwrap());
    assert!(!regex.is_match(&units("q"), flags).unwrap());

    let regex = Regex::compile(r"(\d)(\d\d)").expect("compile groups");
    let matches = regex.find_all(&units("s456"), flags).unwrap();
    assert_eq!(matches.len(), 1);
    let matched = &matches[0];
    assert_eq!(text(&matched.units), "456");
    assert_eq!((matched.start, matched.length), (1, 3));
    assert_eq!(matched.groups.len(), 3);
    assert_eq!(matched.groups[0].name, "0");
    assert_eq!(text(&matched.groups[0].units), "456");
    assert_eq!(
        (matched.groups[0].start, matched.groups[0].length),
        (1, 3)
    );
    assert_eq!(matched.groups[1].name, "1");
    assert_eq!(text(&matched.groups[1].units), "4");
    assert_eq!(
        (matched.groups[1].start, matched.groups[1].length),
        (1, 1)
    );
    assert_eq!(matched.groups[2].name, "2");
    assert_eq!(text(&matched.groups[2].units), "56");
    assert_eq!(
        (matched.groups[2].start, matched.groups[2].length),
        (2, 2)
    );

    // UTF-16 offsets count surrogate pairs as two code units.
    let regex = Regex::compile("(\\d)").unwrap();
    let matches = regex.find_all(&units("😀x1"), flags).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].start, 3);
    assert_eq!(matches[0].groups[1].start, 3);
    assert_eq!(text(&matches[0].groups[1].units), "1");

    let regex = Regex::compile_utf16(&units("😀(\\d)")).expect("compile utf16 pattern");
    let matches = regex.find_all(&units("x😀7"), flags).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!((matches[0].start, matches[0].length), (1, 3));
    assert_eq!(matches[0].groups[1].start, 3);
    assert_eq!(text(&matches[0].groups[1].units), "7");
}

#[test]
fn engine_numbers_unnamed_groups_before_named_groups_in_appearance_order() {
    let regex = Regex::compile("(\\d)(?<myname>\\d)(\\d)").expect("compile mixed groups");
    let matches = regex
        .find_all(&units("s123456"), RegexFlags::default())
        .unwrap();
    assert_eq!(matches.len(), 2);

    let expected: [&[(&str, &str, usize, usize)]; 2] = [
        &[
            ("123", "0", 1, 3),
            ("1", "1", 1, 1),
            ("3", "2", 3, 1),
            ("2", "myname", 2, 1),
        ],
        &[
            ("456", "0", 4, 3),
            ("4", "1", 4, 1),
            ("6", "2", 6, 1),
            ("5", "myname", 5, 1),
        ],
    ];
    for (matched, expectation) in matches.iter().zip(expected.iter()) {
        assert_eq!(matched.groups.len(), expectation.len());
        for (group, &(value, name, start, length)) in
            matched.groups.iter().zip(expectation.iter())
        {
            assert_eq!(text(&group.units), value);
            assert_eq!(group.name, name);
            assert_eq!((group.start, group.length), (start, length));
        }
    }
}

#[test]
fn engine_flags_control_ignore_case_and_multiline() {
    let regex = Regex::compile("^S").unwrap();
    let input = units("S\ns");
    let matches = regex.find_all(&input, RegexFlags::default()).unwrap();
    assert_eq!(matches.len(), 2);
    assert_eq!((matches[0].start, matches[0].length), (0, 1));
    assert_eq!((matches[1].start, matches[1].length), (2, 1));

    let multiline_off = RegexFlags {
        ignore_case: true,
        multiline: false,
    };
    let matches = regex.find_all(&input, multiline_off).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].start, 0);

    let regex = Regex::compile("S").unwrap();
    assert!(regex.is_match(&units("s"), RegexFlags::default()).unwrap());
    assert!(!regex
        .is_match(
            &units("s"),
            RegexFlags {
                ignore_case: false,
                multiline: true,
            },
        )
        .unwrap());

    let regex = Regex::compile("привет").unwrap();
    assert!(regex
        .is_match(&units("ПРИВЕТ"), RegexFlags::default())
        .unwrap());
    assert!(!regex
        .is_match(
            &units("ПРИВЕТ"),
            RegexFlags {
                ignore_case: false,
                multiline: true,
            },
        )
        .unwrap());
}

#[test]
fn engine_supports_classes_alternation_quantifiers_escapes_and_dot() {
    let flags = RegexFlags::default();

    let regex = Regex::compile("[a-c]+").unwrap();
    let matched = regex.find(&units("xxabcay"), flags).unwrap().unwrap();
    assert_eq!(text(&matched.units), "abca");
    assert_eq!((matched.start, matched.length), (2, 4));

    let regex = Regex::compile("[^0-9]+").unwrap();
    let matched = regex.find(&units("12abc34"), flags).unwrap().unwrap();
    assert_eq!(text(&matched.units), "abc");

    let regex = Regex::compile("cat|dog").unwrap();
    let matched = regex.find(&units("hotdog"), flags).unwrap().unwrap();
    assert_eq!(text(&matched.units), "dog");
    assert_eq!(matched.start, 3);

    let regex = Regex::compile("a{2,3}").unwrap();
    let matched = regex.find(&units("aaaa"), flags).unwrap().unwrap();
    assert_eq!(text(&matched.units), "aaa");
    let matched = regex.find(&units("caa"), flags).unwrap().unwrap();
    assert_eq!(text(&matched.units), "aa");
    assert_eq!(matched.start, 1);

    let regex = Regex::compile("\\d{2,}").unwrap();
    let matched = regex.find(&units("x12345y"), flags).unwrap().unwrap();
    assert_eq!(text(&matched.units), "12345");

    let regex = Regex::compile("\\.\\*\\+").unwrap();
    let matched = regex.find(&units("x.*+y"), flags).unwrap().unwrap();
    assert_eq!(text(&matched.units), ".*+");
    assert_eq!(matched.start, 1);

    let regex = Regex::compile("a.c").unwrap();
    assert!(!regex.is_match(&units("a\nc"), flags).unwrap());
    assert!(regex.is_match(&units("abc"), flags).unwrap());

    let regex = Regex::compile("\\w+").unwrap();
    let matched = regex.find(&units("!привет_1?"), flags).unwrap().unwrap();
    assert_eq!(text(&matched.units), "привет_1");

    let regex = Regex::compile("(?:ab)+").unwrap();
    let matched = regex.find(&units("xabababz"), flags).unwrap().unwrap();
    assert_eq!(text(&matched.units), "ababab");
    assert_eq!(matched.groups.len(), 1);
}

#[test]
fn engine_find_all_handles_zero_length_matches_and_split_replace() {
    let flags = RegexFlags::default();

    let regex = Regex::compile("x*").unwrap();
    let matches = regex.find_all(&units("ab"), flags).unwrap();
    let ranges: Vec<(usize, usize)> = matches
        .iter()
        .map(|matched| (matched.start, matched.length))
        .collect();
    assert_eq!(ranges, vec![(0, 0), (1, 0), (2, 0)]);

    let regex = Regex::compile("\\d*").unwrap();
    let matches = regex.find_all(&units("12a3"), flags).unwrap();
    let values: Vec<String> = matches
        .iter()
        .map(|matched| text(&matched.units))
        .collect();
    assert_eq!(values, vec!["12", "", "3", ""]);

    let regex = Regex::compile("\\s").unwrap();
    let parts = regex.split(&units("4 5"), flags).unwrap();
    assert_eq!(
        parts.iter().map(|part| text(part)).collect::<Vec<_>>(),
        vec!["4", "5"]
    );

    let regex = Regex::compile("(\\s)").unwrap();
    let parts = regex.split(&units("4 5"), flags).unwrap();
    assert_eq!(
        parts.iter().map(|part| text(part)).collect::<Vec<_>>(),
        vec!["4", "5"]
    );

    let regex = Regex::compile(",").unwrap();
    let parts = regex.split(&units("a,b,"), flags).unwrap();
    assert_eq!(
        parts.iter().map(|part| text(part)).collect::<Vec<_>>(),
        vec!["a", "b", ""]
    );
    let parts = regex.split(&units("abc"), flags).unwrap();
    assert_eq!(
        parts.iter().map(|part| text(part)).collect::<Vec<_>>(),
        vec!["abc"]
    );

    let regex = Regex::compile("(\\d)(\\d)(\\d)").unwrap();
    let replaced = regex
        .replace_all(&units("456"), &units("$3$2$1"), flags)
        .unwrap();
    assert_eq!(text(&replaced), "654");

    let regex = Regex::compile("(\\d)(?<x>\\d)").unwrap();
    let replaced = regex
        .replace_all(&units("12"), &units("${x}-$1-$$-$0"), flags)
        .unwrap();
    assert_eq!(text(&replaced), "2-1-$-12");

    let regex = Regex::compile("\\d").unwrap();
    let replaced = regex
        .replace_all(&units("a1b2"), &units("$0$0"), flags)
        .unwrap();
    assert_eq!(text(&replaced), "a11b22");
}

#[test]
fn engine_rejects_malformed_patterns_without_panicking() {
    for pattern in [
        "(", ")", "[", "[a-", "*a", "a**", "(?<name>a", "(?<1bad>a)", "(?=a)", "\\", "a{3,2}",
        "[z-a]",
    ] {
        match Regex::compile(pattern) {
            Err(RuntimeError::Bsl(_)) | Err(RuntimeError::InvalidOperand(_)) => {}
            other => panic!("expected BSL error for {pattern:?}, got {other:?}"),
        }
    }
}

fn new_pattern(rt: &mut Runtime, pattern: &str) -> Value {
    let pattern = rt.alloc_string(pattern);
    rt.new_object("РегулярноеВыражение", &[pattern])
        .unwrap_or_else(|error| panic!("Новый РегулярноеВыражение: {error}"))
}

fn as_text(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

fn as_int(value: Value) -> i64 {
    value
        .as_int()
        .unwrap_or_else(|| panic!("expected Int, got {value:?}"))
}

fn as_bool(value: Value) -> bool {
    value
        .as_bool()
        .unwrap_or_else(|| panic!("expected Bool, got {value:?}"))
}

fn member(rt: &mut Runtime, value: Value, name: &str) -> Value {
    rt.member_get(value, name)
        .unwrap_or_else(|error| panic!("member_get {name}: {error}"))
}

fn member_text(rt: &mut Runtime, value: Value, name: &str) -> String {
    let property = member(rt, value, name);
    as_text(rt, property)
}

fn member_int(rt: &mut Runtime, value: Value, name: &str) -> i64 {
    as_int(member(rt, value, name))
}

fn member_bool(rt: &mut Runtime, value: Value, name: &str) -> bool {
    as_bool(member(rt, value, name))
}

fn call(rt: &mut Runtime, value: Value, name: &str, args: &[Value]) -> Value {
    rt.call_method(value, name, args)
        .unwrap_or_else(|error| panic!("call_method {name}: {error}"))
}

fn call_int(rt: &mut Runtime, value: Value, name: &str, args: &[Value]) -> i64 {
    as_int(call(rt, value, name, args))
}

fn call_bool(rt: &mut Runtime, value: Value, name: &str, args: &[Value]) -> bool {
    as_bool(call(rt, value, name, args))
}

fn indexed(rt: &mut Runtime, value: Value, index: i64) -> Value {
    rt.index_get(value, Value::int(index))
        .unwrap_or_else(|error| panic!("index_get {index}: {error}"))
}

fn index_text(rt: &mut Runtime, value: Value, index: i64) -> String {
    let item = indexed(rt, value, index);
    as_text(rt, item)
}

fn matches_of(rt: &mut Runtime, regex: Value, input: &str) -> Value {
    let input = rt.alloc_string(input);
    call(rt, regex, "НайтиСовпадения", &[input])
}

#[test]
fn pattern_object_defaults_and_type_names() {
    let mut rt = Runtime::new();
    let pattern = new_pattern(&mut rt, "a");
    assert_eq!(type_name(&rt.heap, pattern), "РегулярноеВыражение");
    assert_eq!(as_text(&rt, pattern), "РегулярноеВыражение");
    let type_value = rt.type_of(pattern);
    assert_eq!(as_text(&rt, type_value), "РегулярноеВыражение");

    assert!(member_bool(&mut rt, pattern, "ИгнорироватьРегистр"));
    assert!(member_bool(&mut rt, pattern, "Многострочный"));
    rt.member_set(pattern, "ИгнорироватьРегистр", Value::bool(false))
        .expect("set ИгнорироватьРегистр");
    assert!(!member_bool(&mut rt, pattern, "ИгнорироватьРегистр"));
    assert!(!member_bool(&mut rt, pattern, "игнорироватьрегистр"));
    rt.member_set(pattern, "Многострочный", Value::bool(false))
        .expect("set Многострочный");
    assert!(!member_bool(&mut rt, pattern, "Многострочный"));

    let alias_pattern = rt.alloc_string("b");
    let alias = rt
        .new_object("regex", &[alias_pattern])
        .expect("Новый regex alias");
    assert_eq!(type_name(&rt.heap, alias), "РегулярноеВыражение");

    assert!(matches!(
        rt.new_object("РегулярноеВыражение", &[]),
        Err(RuntimeError::Bsl(_))
    ));
    assert!(matches!(
        rt.new_object("РегулярноеВыражение", &[Value::int(5)]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    let good = rt.alloc_string("a");
    assert!(matches!(
        rt.new_object("РегулярноеВыражение", &[good, good]),
        Err(RuntimeError::Bsl(_))
    ));
    let bad = rt.alloc_string("(");
    assert!(matches!(
        rt.new_object("РегулярноеВыражение", &[bad]),
        Err(RuntimeError::Bsl(_)) | Err(RuntimeError::InvalidOperand(_))
    ));
}

#[test]
fn pattern_methods_construct_regex_result_objects() {
    let mut rt = Runtime::new();
    let pattern = new_pattern(&mut rt, "\\d\\d");
    let input = rt.alloc_string("15");
    assert!(call_bool(&mut rt, pattern, "Совпадает", &[input]));
    let other = rt.alloc_string("q");
    assert!(!call_bool(&mut rt, pattern, "Совпадает", &[other]));

    let pattern = new_pattern(&mut rt, "(\\d)(\\d\\d)");
    let collection = matches_of(&mut rt, pattern, "s456");
    assert_eq!(
        type_name(&rt.heap, collection),
        "КоллекцияСовпаденийРегулярногоВыражения"
    );
    assert_eq!(
        as_text(&rt, collection),
        "КоллекцияСовпаденийРегулярногоВыражения"
    );
    assert_eq!(call_int(&mut rt, collection, "Количество", &[]), 1);

    let matched = indexed(&mut rt, collection, 0);
    assert_eq!(
        type_name(&rt.heap, matched),
        "СовпадениеРегулярногоВыражения"
    );
    assert_eq!(as_text(&rt, matched), "СовпадениеРегулярногоВыражения");
    assert_eq!(member_text(&mut rt, matched, "Значение"), "456");
    assert_eq!(member_int(&mut rt, matched, "Длина"), 3);
    assert_eq!(member_int(&mut rt, matched, "Индекс"), 1);
    let value_one = member(&mut rt, matched, "Значение");
    let value_two = member(&mut rt, matched, "Значение");
    assert_ne!(value_one.heap_obj(), value_two.heap_obj());

    let groups = member(&mut rt, matched, "Группы");
    assert_eq!(
        type_name(&rt.heap, groups),
        "КоллекцияГруппРегулярногоВыражения"
    );
    assert_eq!(
        as_text(&rt, groups),
        "КоллекцияГруппРегулярногоВыражения"
    );
    assert_eq!(call_int(&mut rt, groups, "Количество", &[]), 3);

    let group_one = indexed(&mut rt, groups, 1);
    assert_eq!(
        type_name(&rt.heap, group_one),
        "ГруппаРегулярногоВыражения"
    );
    assert_eq!(as_text(&rt, group_one), "ГруппаРегулярногоВыражения");
    assert_eq!(member_text(&mut rt, group_one, "Значение"), "4");
    assert_eq!(member_int(&mut rt, group_one, "Длина"), 1);
    assert_eq!(member_int(&mut rt, group_one, "Индекс"), 1);
    assert_eq!(member_text(&mut rt, group_one, "Имя"), "1");
    let group_two = indexed(&mut rt, groups, 2);
    assert_eq!(member_text(&mut rt, group_two, "Значение"), "56");
    assert_eq!(member_int(&mut rt, group_two, "Длина"), 2);
    assert_eq!(member_int(&mut rt, group_two, "Индекс"), 2);

    let pattern = new_pattern(&mut rt, "\\s");
    let input = rt.alloc_string("4 5");
    let parts = call(&mut rt, pattern, "Разделить", &[input]);
    assert_eq!(type_name(&rt.heap, parts), "Массив");
    assert_eq!(call_int(&mut rt, parts, "Количество", &[]), 2);
    assert_eq!(index_text(&mut rt, parts, 0), "4");
    assert_eq!(index_text(&mut rt, parts, 1), "5");

    let pattern = new_pattern(&mut rt, "(\\d)(\\d)(\\d)");
    let input = rt.alloc_string("456");
    let replacement = rt.alloc_string("$3$2$1");
    let replaced = call(&mut rt, pattern, "Заменить", &[input, replacement]);
    assert_eq!(type_name(&rt.heap, replaced), "Строка");
    assert_eq!(as_text(&rt, replaced), "654");

    let pattern = new_pattern(&mut rt, "\\d");
    let collection = matches_of(&mut rt, pattern, "1");
    match rt.index_get(collection, Value::int(1)) {
        Err(RuntimeError::IndexOutOfBounds(_)) => {}
        other => panic!("expected IndexOutOfBounds, got {other:?}"),
    }
    match rt.index_get(collection, Value::int(-1)) {
        Err(RuntimeError::IndexOutOfBounds(_)) => {}
        other => panic!("expected IndexOutOfBounds, got {other:?}"),
    }
    let string_index = rt.alloc_string("0");
    match rt.index_get(collection, string_index) {
        Err(RuntimeError::TypeMismatch { .. }) => {}
        other => panic!("expected TypeMismatch for string index, got {other:?}"),
    }
    let matched = indexed(&mut rt, collection, 0);
    let groups = member(&mut rt, matched, "Группы");
    assert_eq!(call_int(&mut rt, groups, "Количество", &[]), 1);
    match rt.index_get(groups, Value::int(1)) {
        Err(RuntimeError::IndexOutOfBounds(_)) => {}
        other => panic!("expected IndexOutOfBounds for group, got {other:?}"),
    }

    // Read-only collections and properties reject mutation.
    assert!(rt.index_set(collection, Value::int(0), Value::int(1)).is_err());
    assert!(rt.index_set(groups, Value::int(0), Value::int(1)).is_err());
    assert!(rt.member_set(matched, "Индекс", Value::int(0)).is_err());
    assert!(rt.member_set(group_one, "Значение", Value::int(0)).is_err());
    assert!(rt.member_get(matched, "Нет").is_err());
    assert!(rt.member_get(group_one, "Нет").is_err());
    assert!(rt.call_method(pattern, "Нет", &[]).is_err());
    assert!(rt.call_method(collection, "Нет", &[]).is_err());
}

#[test]
fn named_groups_index_lookup_and_fresh_objects() {
    let mut rt = Runtime::new();
    let pattern = new_pattern(&mut rt, "(\\d)(?<myname>\\d)(\\d)");
    let collection = matches_of(&mut rt, pattern, "s123456");
    assert_eq!(call_int(&mut rt, collection, "Количество", &[]), 2);

    let matched = indexed(&mut rt, collection, 1);
    let groups = member(&mut rt, matched, "Группы");
    assert_eq!(call_int(&mut rt, groups, "Количество", &[]), 4);
    let group_three = indexed(&mut rt, groups, 3);
    assert_eq!(member_text(&mut rt, group_three, "Имя"), "myname");
    assert_eq!(member_text(&mut rt, group_three, "Значение"), "5");
    assert_eq!(member_int(&mut rt, group_three, "Индекс"), 5);
    assert_eq!(member_int(&mut rt, group_three, "Длина"), 1);

    let name = rt.alloc_string("myname");
    let by_name = call(&mut rt, groups, "ПоИмени", &[name]);
    assert_eq!(
        type_name(&rt.heap, by_name),
        "ГруппаРегулярногоВыражения"
    );
    assert_ne!(
        group_three.as_obj(),
        by_name.as_obj(),
        "ПоИмени returns a fresh group object"
    );
    assert_eq!(member_text(&mut rt, by_name, "Значение"), "5");
    assert_eq!(member_int(&mut rt, by_name, "Индекс"), 5);
    assert_eq!(member_int(&mut rt, by_name, "Длина"), 1);
    assert_eq!(member_text(&mut rt, by_name, "Имя"), "myname");

    let upper = rt.alloc_string("MYNAME");
    let by_upper = call(&mut rt, groups, "ПоИмени", &[upper]);
    assert_eq!(member_text(&mut rt, by_upper, "Значение"), "5");

    let group_three_again = indexed(&mut rt, groups, 3);
    assert_ne!(group_three.as_obj(), group_three_again.as_obj());
    let groups_again = member(&mut rt, matched, "Группы");
    assert_ne!(groups.as_obj(), groups_again.as_obj());

    let missing = rt.alloc_string("unknown");
    assert!(rt.call_method(groups, "ПоИмени", &[missing]).is_err());

    let pattern = new_pattern(&mut rt, "(\\d)(\\d)(\\d)");
    let collection = matches_of(&mut rt, pattern, "s123456");
    let matched = indexed(&mut rt, collection, 0);
    let groups = member(&mut rt, matched, "Группы");
    for index in 0..4 {
        let group = indexed(&mut rt, groups, index);
        assert_eq!(
            member_text(&mut rt, group, "Имя"),
            index.to_string()
        );
    }
}

#[test]
fn pattern_flags_affect_subsequent_calls() {
    let mut rt = Runtime::new();
    let pattern = new_pattern(&mut rt, "S");
    let lower = rt.alloc_string("s");
    assert!(call_bool(&mut rt, pattern, "Совпадает", &[lower]));
    rt.member_set(pattern, "ИгнорироватьРегистр", Value::bool(false))
        .unwrap();
    assert!(!member_bool(&mut rt, pattern, "ИгнорироватьРегистр"));
    assert!(!call_bool(&mut rt, pattern, "Совпадает", &[lower]));
    rt.member_set(pattern, "ИгнорироватьРегистр", Value::bool(true))
        .unwrap();
    assert!(call_bool(&mut rt, pattern, "Совпадает", &[lower]));

    let pattern = new_pattern(&mut rt, "^S");
    let input = rt.alloc_string("S\ns");
    let collection = call(&mut rt, pattern, "НайтиСовпадения", &[input]);
    assert_eq!(call_int(&mut rt, collection, "Количество", &[]), 2);
    rt.member_set(pattern, "Многострочный", Value::bool(false))
        .unwrap();
    assert!(!member_bool(&mut rt, pattern, "Многострочный"));
    let collection = call(&mut rt, pattern, "НайтиСовпадения", &[input]);
    assert_eq!(call_int(&mut rt, collection, "Количество", &[]), 1);
    rt.member_set(pattern, "Многострочный", Value::bool(true))
        .unwrap();
    let collection = call(&mut rt, pattern, "НайтиСовпадения", &[input]);
    assert_eq!(call_int(&mut rt, collection, "Количество", &[]), 2);

    assert!(rt
        .member_set(pattern, "Многострочный", Value::int(1))
        .is_err());
    assert!(rt.member_get(pattern, "НетТакогоСвойства").is_err());
    assert!(rt
        .member_set(pattern, "НетТакогоСвойства", Value::bool(true))
        .is_err());
}

#[test]
fn collections_iterate_into_single_objects_and_support_break() {
    let mut rt = Runtime::new();
    let pattern = new_pattern(&mut rt, "(\\d)(?<myname>\\d)(\\d)");
    let collection = matches_of(&mut rt, pattern, "s123456");

    let iterator = rt.alloc_iterator(collection).expect("match iterator");
    let (first, done) = rt.iterator_next(iterator).expect("first match");
    assert!(!done);
    assert_eq!(
        type_name(&rt.heap, first),
        "СовпадениеРегулярногоВыражения"
    );
    assert_eq!(member_text(&mut rt, first, "Значение"), "123");
    rt.iterator_close(iterator).expect("close match iterator");
    let (_, done) = rt.iterator_next(iterator).expect("after close");
    assert!(done);

    let first_match = indexed(&mut rt, collection, 0);
    let groups = member(&mut rt, first_match, "Группы");
    let iterator = rt.alloc_iterator(groups).expect("group iterator");
    let (group, done) = rt.iterator_next(iterator).expect("group 0");
    assert!(!done);
    assert_eq!(
        type_name(&rt.heap, group),
        "ГруппаРегулярногоВыражения"
    );
    assert_eq!(member_text(&mut rt, group, "Значение"), "123");
    let (group, _) = rt.iterator_next(iterator).expect("group 1");
    assert_eq!(member_text(&mut rt, group, "Имя"), "1");
    let (group, _) = rt.iterator_next(iterator).expect("group 2");
    assert_eq!(member_text(&mut rt, group, "Имя"), "2");
    let (group, _) = rt.iterator_next(iterator).expect("group 3");
    assert_eq!(member_text(&mut rt, group, "Имя"), "myname");
    let (_, done) = rt.iterator_next(iterator).expect("exhausted");
    assert!(done);
}

#[test]
fn regex_heap_objects_are_leaf_safe_across_collections() {
    let mut rt = Runtime::new();
    let pattern = new_pattern(&mut rt, "(\\d)(?<myname>\\d)(\\d)");
    let collection = matches_of(&mut rt, pattern, "s123456");
    for index in 0..64 {
        let _ = rt.alloc_string(&format!("garbage-{index}"));
    }
    rt.heap.collect(&[pattern, collection]);
    let input = rt.alloc_string("s123456");
    let again = call(&mut rt, pattern, "НайтиСовпадения", &[input]);
    assert_eq!(call_int(&mut rt, again, "Количество", &[]), 2);

    let matched = indexed(&mut rt, collection, 1);
    let groups = member(&mut rt, matched, "Группы");
    assert_eq!(call_int(&mut rt, groups, "Количество", &[]), 4);
    let group = indexed(&mut rt, groups, 3);
    rt.heap.collect(&[group]);
    assert_eq!(member_text(&mut rt, group, "Имя"), "myname");
    assert_eq!(member_text(&mut rt, group, "Значение"), "5");
    assert_eq!(member_int(&mut rt, group, "Индекс"), 5);

    // Match collection survives when its pattern object is not rooted.
    let pattern = new_pattern(&mut rt, "(\\d)(\\d)");
    let collection = matches_of(&mut rt, pattern, "a12b34");
    for index in 0..64 {
        let _ = rt.alloc_string(&format!("garbage2-{index}"));
    }
    rt.heap.collect(&[collection]);
    let matched = indexed(&mut rt, collection, 1);
    assert_eq!(member_text(&mut rt, matched, "Значение"), "34");
    let groups = member(&mut rt, matched, "Группы");
    rt.heap.collect(&[groups]);
    let group = indexed(&mut rt, groups, 2);
    assert_eq!(member_text(&mut rt, group, "Значение"), "4");

    // Match object survives without its collection.
    let pattern = new_pattern(&mut rt, "(\\d)(\\d)");
    let collection = matches_of(&mut rt, pattern, "a12");
    let matched = indexed(&mut rt, collection, 0);
    rt.heap.collect(&[matched]);
    assert_eq!(member_text(&mut rt, matched, "Значение"), "12");
    let groups = member(&mut rt, matched, "Группы");
    assert_eq!(call_int(&mut rt, groups, "Количество", &[]), 3);

    // Pattern object survives on its own.
    let pattern = new_pattern(&mut rt, "a+b");
    for index in 0..64 {
        let _ = rt.alloc_string(&format!("garbage3-{index}"));
    }
    rt.heap.collect(&[pattern]);
    assert!(member_bool(&mut rt, pattern, "ИгнорироватьРегистр"));
    let input = rt.alloc_string("xaaab");
    assert!(call_bool(&mut rt, pattern, "Совпадает", &[input]));
}

#[test]
fn case_builtins_convert_utf16_without_dropping_unicode() {
    let mut rt = Runtime::new();
    let input = rt.alloc_string("HeLLo привет ёЖ 😀");
    let upper = rt.call_builtin("ВРег", &[input]).expect("ВРег");
    assert_eq!(as_text(&rt, upper), "HELLO ПРИВЕТ ЁЖ 😀");
    let lower = rt.call_builtin("НРег", &[upper]).expect("НРег");
    assert_eq!(as_text(&rt, lower), "hello привет ёж 😀");

    let alias_upper = rt.call_builtin("Upper", &[lower]).expect("Upper");
    assert_eq!(as_text(&rt, alias_upper), "HELLO ПРИВЕТ ЁЖ 😀");
    let alias_lower = rt.call_builtin("Lower", &[upper]).expect("Lower");
    assert_eq!(as_text(&rt, alias_lower), "hello привет ёж 😀");

    let empty_upper = rt
        .call_builtin("ВРег", &[Value::undefined()])
        .expect("ВРег undefined");
    assert_eq!(as_text(&rt, empty_upper), "");
    let empty_lower = rt
        .call_builtin("НРег", &[Value::null()])
        .expect("НРег null");
    assert_eq!(as_text(&rt, empty_lower), "");
    assert!(rt.call_builtin("ВРег", &[]).is_err());
    assert!(rt.call_builtin("НРег", &[Value::int(1)]).is_err());
}

fn assert_compile_error(pattern: &str, context: &str) {
    match Regex::compile(pattern) {
        Err(RuntimeError::Bsl(_)) | Err(RuntimeError::InvalidOperand(_)) => {}
        Err(other) => panic!("unexpected error for {context}: {other:?}"),
        Ok(_) => panic!("expected compile error for {context}"),
    }
}

#[test]
fn engine_bounds_compilation_expansion_and_alternation() {
    assert_compile_error("(a{10000}){10000}", "nested repeat expansion");
    let long_alternation = format!("{}a", "a|".repeat(100_000));
    assert_compile_error(&long_alternation, "long alternation");
    let nested = format!("{}a{}", "(".repeat(300), ")".repeat(300));
    assert_compile_error(&nested, "deep nesting");
}

#[test]
fn engine_nullable_repeated_expressions_do_not_loop_forever() {
    let flags = RegexFlags::default();
    for pattern in ["(a*)*", "(a?)*", "(?:)*", "()*", "(a*)+"] {
        let regex = Regex::compile(pattern).expect("compile nullable repeat");
        let matched = regex
            .find(&units("b"), flags)
            .unwrap_or_else(|error| panic!("{pattern} failed: {error}"))
            .unwrap_or_else(|| panic!("{pattern} should match empty"));
        assert_eq!(matched.start, 0, "{pattern} start");
        assert_eq!(matched.length, 0, "{pattern} length");
    }
    let regex = Regex::compile("(a*)*").unwrap();
    let matched = regex.find(&units("aaa"), flags).unwrap().unwrap();
    assert_eq!((matched.start, matched.length), (0, 3));
}

#[test]
fn engine_handles_large_valid_input_and_bounds_pathological_backtracking() {
    let flags = RegexFlags::default();
    let regex = Regex::compile("\\w+").unwrap();
    let large = units(&"a".repeat(667_000));
    let matched = regex
        .find(&large, flags)
        .expect("large find should not fail")
        .expect("large match");
    assert_eq!((matched.start, matched.length), (0, 667_000));
    assert!(regex.is_match(&large, flags).expect("large is_match"));

    let pathological = Regex::compile("(a+)+b").unwrap();
    let input = units(&"a".repeat(30));
    match pathological.find(&input, flags) {
        Err(RuntimeError::Bsl(_)) => {}
        other => panic!("expected bounded complexity error, got {other:?}"),
    }
}

#[test]
fn engine_bounds_capture_backtracking_memory_for_many_groups() {
    let mut pattern = String::from("a");
    for _ in 0..25 {
        pattern = format!("({pattern})");
    }
    pattern.push('*');
    let regex = Regex::compile(&pattern).expect("compile many groups");
    let input = units(&"a".repeat(100_000));
    match regex.find(&input, RegexFlags::default()) {
        Err(RuntimeError::Bsl(_)) => {}
        other => panic!("expected bounded memory/complexity error, got {other:?}"),
    }
}

#[test]
fn engine_replacement_keeps_invalid_group_references_literal() {
    let flags = RegexFlags::default();
    let regex = Regex::compile("(a)").unwrap();
    let replaced = regex.replace_all(&units("a"), &units("$12"), flags).unwrap();
    assert_eq!(text(&replaced), "$12");
    let replaced = regex
        .replace_all(&units("a"), &units("${nope}"), flags)
        .unwrap();
    assert_eq!(text(&replaced), "${nope}");
    let replaced = regex
        .replace_all(&units("a"), &units("$1-$12-${nope}-$$"), flags)
        .unwrap();
    assert_eq!(text(&replaced), "a-$12-${nope}-$");
    let replaced = regex.replace_all(&units("a"), &units("$99"), flags).unwrap();
    assert_eq!(text(&replaced), "$99");
}

#[test]
fn property_access_is_typed_and_scalar_properties_do_not_allocate() {
    let mut rt = Runtime::new();
    let pattern = new_pattern(&mut rt, "a");
    match rt.member_set(pattern, "НетТакого", Value::int(1)) {
        Err(RuntimeError::UnknownMember(_)) => {}
        other => panic!("expected UnknownMember, got {other:?}"),
    }
    match rt.member_set(pattern, "Многострочный", Value::int(1)) {
        Err(RuntimeError::TypeMismatch { .. }) => {}
        other => panic!("expected TypeMismatch, got {other:?}"),
    }
    let collection = matches_of(&mut rt, pattern, "a");
    let matched = indexed(&mut rt, collection, 0);
    let groups = member(&mut rt, matched, "Группы");
    let group = indexed(&mut rt, groups, 0);
    let before = rt.heap.live_count();
    assert_eq!(member_int(&mut rt, matched, "Индекс"), 0);
    assert_eq!(member_int(&mut rt, matched, "Длина"), 1);
    assert_eq!(member_int(&mut rt, group, "Индекс"), 0);
    assert_eq!(member_int(&mut rt, group, "Длина"), 1);
    assert_eq!(
        rt.heap.live_count(),
        before,
        "scalar property access must not allocate"
    );
}

fn call_global(rt: &mut Runtime, name: &str, args: &[Value]) -> Value {
    rt.call_builtin(name, args)
        .unwrap_or_else(|error| panic!("builtin {name}: {error}"))
}

#[test]
fn one_c_regex_global_functions_results_groups_and_flags() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let text_input = rt.alloc_string("xabc ABC abc");
    let pattern = rt.alloc_string("abc");

    let upper_input = rt.alloc_string("ABC");
    let lower_pattern = rt.alloc_string("abc");
    assert!(!as_bool(call_global(
        &mut rt,
        "СтрПодобнаПоРегулярномуВыражению",
        &[upper_input, lower_pattern],
    )));
    assert!(as_bool(call_global(
        &mut rt,
        "СтрПодобнаПоРегулярномуВыражению",
        &[upper_input, lower_pattern, Value::bool(true)],
    )));
    let prefixed = rt.alloc_string("xabc");
    assert!(!as_bool(call_global(
        &mut rt,
        "СтрПодобнаПоРегулярномуВыражению",
        &[prefixed, lower_pattern, Value::bool(true)],
    )));
    let exact = rt.alloc_string("abc");
    assert!(as_bool(call_global(
        &mut rt,
        "СтрПодобнаПоРегулярномуВыражению",
        &[exact, lower_pattern, Value::bool(false), Value::bool(false)],
    )));
    let multiline_input = rt.alloc_string("a\nb");
    let line_pattern = rt.alloc_string("a\n^b");
    assert!(!as_bool(call_global(
        &mut rt,
        "СтрПодобнаПоРегулярномуВыражению",
        &[multiline_input, line_pattern],
    )));
    assert!(as_bool(call_global(
        &mut rt,
        "СтрПодобнаПоРегулярномуВыражению",
        &[
            multiline_input,
            line_pattern,
            Value::bool(false),
            Value::bool(true),
        ],
    )));

    let result = call_global(
        &mut rt,
        "СтрНайтиПоРегулярномуВыражению",
        &[text_input, pattern],
    );
    assert_eq!(
        type_name(&rt.heap, result),
        "РезультатПоискаПоРегулярномуВыражению"
    );
    assert_eq!(as_text(&rt, result), "РезультатПоискаПоРегулярномуВыражению");
    assert_eq!(member_int(&mut rt, result, "НачальнаяПозиция"), 2);
    assert_eq!(member_int(&mut rt, result, "Длина"), 3);
    assert_eq!(member_text(&mut rt, result, "Значение"), "abc");
    let groups = call(&mut rt, result, "ПолучитьГруппы", &[]);
    assert_eq!(call_int(&mut rt, groups, "Количество", &[]), 1);
    let group = indexed(&mut rt, groups, 0);
    assert_eq!(
        type_name(&rt.heap, group),
        "ГруппаРезультатаПоискаПоРегулярномуВыражению"
    );
    assert_eq!(member_int(&mut rt, group, "НачальнаяПозиция"), 2);
    assert_eq!(member_int(&mut rt, group, "Длина"), 3);
    assert_eq!(member_text(&mut rt, group, "Значение"), "abc");

    // Capture groups include group 0 and preserve unmatched-group sentinels.
    let capture_input = rt.alloc_string("b");
    let capture_pattern = rt.alloc_string("(a)?(b)");
    let captured = call_global(
        &mut rt,
        "СтрНайтиПоРегулярномуВыражению",
        &[capture_input, capture_pattern],
    );
    assert_eq!(member_int(&mut rt, captured, "НачальнаяПозиция"), 1);
    let captured_groups = call(&mut rt, captured, "ПолучитьГруппы", &[]);
    assert_eq!(call_int(&mut rt, captured_groups, "Количество", &[]), 3);
    let unmatched = indexed(&mut rt, captured_groups, 1);
    assert_eq!(member_int(&mut rt, unmatched, "НачальнаяПозиция"), 0);
    assert_eq!(member_int(&mut rt, unmatched, "Длина"), 0);
    assert_eq!(member_text(&mut rt, unmatched, "Значение"), "");
    let last = indexed(&mut rt, captured_groups, 2);
    assert_eq!(member_int(&mut rt, last, "НачальнаяПозиция"), 1);
    assert_eq!(member_text(&mut rt, last, "Значение"), "b");

    // No match returns an empty result object, not Undefined.
    let missing_input = rt.alloc_string("zzz");
    let missing = call_global(
        &mut rt,
        "СтрНайтиПоРегулярномуВыражению",
        &[missing_input, pattern],
    );
    assert_eq!(member_int(&mut rt, missing, "НачальнаяПозиция"), 0);
    assert_eq!(member_int(&mut rt, missing, "Длина"), 0);
    assert_eq!(member_text(&mut rt, missing, "Значение"), "");
    let empty_groups = call(&mut rt, missing, "ПолучитьГруппы", &[]);
    assert_eq!(call_int(&mut rt, empty_groups, "Количество", &[]), 0);

    // Case-insensitive search and all matches.
    let all_input = rt.alloc_string("abc ABC abc");
    let all = call_global(
        &mut rt,
        "СтрНайтиВсеПоРегулярномуВыражению",
        &[all_input, pattern, Value::bool(true)],
    );
    assert_eq!(call_int(&mut rt, all, "Количество", &[]), 3);
    let all_second = indexed(&mut rt, all, 1);
    assert_eq!(member_int(&mut rt, all_second, "НачальнаяПозиция"), 5);
    let none = call_global(
        &mut rt,
        "СтрНайтиВсеПоРегулярномуВыражению",
        &[missing_input, pattern],
    );
    assert_eq!(call_int(&mut rt, none, "Количество", &[]), 0);

    // Backward search, start position, occurrence and replacement references.
    let repeated = rt.alloc_string("abc abc abc");
    let direction_property = rt.global_property("НаправлениеПоиска").unwrap();
    let direction = member(&mut rt, direction_property, "СКонца");
    let backward = call_global(
        &mut rt,
        "СтрНайтиПоРегулярномуВыражению",
        &[repeated, pattern, direction],
    );
    assert_eq!(member_int(&mut rt, backward, "НачальнаяПозиция"), 9);
    let second_backward = call_global(
        &mut rt,
        "СтрНайтиПоРегулярномуВыражению",
        &[repeated, pattern, direction, Value::omitted(), Value::int(2)],
    );
    assert_eq!(member_int(&mut rt, second_backward, "НачальнаяПозиция"), 5);
    let second_forward = call_global(
        &mut rt,
        "СтрНайтиПоРегулярномуВыражению",
        &[
            repeated,
            pattern,
            Value::omitted(),
            Value::int(2),
            Value::int(2),
        ],
    );
    assert_eq!(member_int(&mut rt, second_forward, "НачальнаяПозиция"), 9);

    let replace_input = rt.alloc_string("a1b2");
    let replace_pattern = rt.alloc_string(r"([a-z])(\d)");
    let replacement = rt.alloc_string("$2$1-$0");
    let replaced = call_global(
        &mut rt,
        "СтрЗаменитьПоРегулярномуВыражению",
        &[replace_input, replace_pattern, replacement],
    );
    assert_eq!(as_text(&rt, replaced), "1a-a12b-b2");

    assert!(rt
        .call_builtin(
            "СтрНайтиПоРегулярномуВыражению",
            &[repeated, pattern, direction, Value::int(0)],
        )
        .is_err());
    let invalid_input = rt.alloc_string("a");
    let invalid_pattern = rt.alloc_string("(");
    assert!(rt
        .call_builtin(
            "СтрПодобнаПоРегулярномуВыражению",
            &[invalid_input, invalid_pattern],
        )
        .is_err());
}
