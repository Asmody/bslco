use bsl_runtime::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

fn dec(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_decimal(Decimal::parse(text).unwrap())
}

fn text(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

fn eq(rt: &Runtime, a: Value, b: Value) -> bool {
    values_equal(&rt.heap, a, b).expect("values_equal")
}

fn count(rt: &mut Runtime, array: Value) -> i64 {
    rt.call_method(array, "Количество", &[])
        .expect("Количество")
        .as_int()
        .expect("count is int")
}

fn type_label(rt: &Runtime, value: Value) -> String {
    let id = value.as_obj().expect("type value is object");
    match rt.heap.get(id).expect("type heap object") {
        HeapObject::Type { name } => name.clone(),
        other => panic!("expected Type, got {other:?}"),
    }
}

fn uuid_bytes(rt: &Runtime, value: Value) -> [u8; 16] {
    let id = value.as_obj().expect("uuid is object");
    match rt.heap.get(id).expect("uuid heap object") {
        HeapObject::Uuid { bytes } => *bytes,
        other => panic!("expected Uuid, got {other:?}"),
    }
}

fn assert_type_of(rt: &mut Runtime, value: Value, canonical: &str) {
    let actual = rt.type_of(value);
    assert_eq!(type_name(&rt.heap, actual), "Тип");
    assert_eq!(type_label(rt, actual), canonical);
    let expected = rt.new_type(canonical);
    assert!(eq(rt, actual, expected), "type_of value mismatch for {canonical}");
}

#[test]
fn bsl_error_displays_payload_verbatim() {
    assert_eq!(
        RuntimeError::Bsl("Точное сообщение ошибки".to_string()).to_string(),
        "Точное сообщение ошибки"
    );
    assert_eq!(
        RuntimeError::DivisionByZero.to_string(),
        "Деление на ноль"
    );
}

#[test]
fn array_indexing_methods_are_zero_based_and_strings_stay_one_based() {
    let mut rt = Runtime::new();
    let array = rt.alloc_array(vec![Value::int(10), Value::int(20), Value::int(30)]);
    assert_eq!(rt.index_get(array, Value::int(0)).unwrap(), Value::int(10));
    assert_eq!(rt.index_get(array, Value::int(1)).unwrap(), Value::int(20));
    assert_eq!(rt.index_get(array, Value::int(2)).unwrap(), Value::int(30));
    assert!(matches!(
        rt.index_get(array, Value::int(3)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    assert!(matches!(
        rt.index_get(array, Value::int(-1)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    let two_decimal = dec(&mut rt, "2.0");
    assert_eq!(rt.index_get(array, two_decimal).unwrap(), Value::int(30));
    let fractional = dec(&mut rt, "1.5");
    assert!(matches!(
        rt.index_get(array, fractional),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    let index_text = rt.alloc_string("1");
    assert!(matches!(
        rt.index_get(array, index_text),
        Err(RuntimeError::TypeMismatch { .. })
    ));

    rt.index_set(array, Value::int(0), Value::int(11)).unwrap();
    assert_eq!(rt.index_get(array, Value::int(0)).unwrap(), Value::int(11));
    assert!(matches!(
        rt.index_set(array, Value::int(3), Value::int(1)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));

    // ВГраница is len - 1, empty is -1.
    assert_eq!(
        rt.call_method(array, "ВГраница", &[]).unwrap(),
        Value::int(2)
    );
    let empty = rt.new_object("Массив", &[]).unwrap();
    assert_eq!(
        rt.call_method(empty, "ВГраница", &[]).unwrap(),
        Value::int(-1)
    );
    assert_eq!(count(&mut rt, empty), 0);

    // Найти returns zero-based index or Undefined.
    assert_eq!(
        rt.call_method(array, "Найти", &[Value::int(20)]).unwrap(),
        Value::int(1)
    );
    assert_eq!(
        rt.call_method(array, "Найти", &[Value::int(11)]).unwrap(),
        Value::int(0)
    );
    assert_eq!(
        rt.call_method(array, "Найти", &[Value::int(99)]).unwrap(),
        Value::undefined()
    );
    let one_text = rt.alloc_string("один");
    let two_text = rt.alloc_string("два");
    let string_array = rt.alloc_array(vec![one_text, two_text]);
    let needle = rt.alloc_string("два");
    assert_eq!(
        rt.call_method(string_array, "Найти", &[needle]).unwrap(),
        Value::int(1)
    );

    // Вставить accepts 0..=len; Удалить returns the removed item.
    let list = rt.alloc_array(vec![Value::int(1), Value::int(2), Value::int(3)]);
    rt.call_method(list, "Вставить", &[Value::int(0), Value::int(0)])
        .unwrap();
    rt.call_method(list, "Вставить", &[Value::int(4), Value::int(4)])
        .unwrap();
    assert_eq!(count(&mut rt, list), 5);
    assert_eq!(rt.index_get(list, Value::int(0)).unwrap(), Value::int(0));
    assert_eq!(rt.index_get(list, Value::int(4)).unwrap(), Value::int(4));
    assert!(matches!(
        rt.call_method(list, "Вставить", &[Value::int(-1), Value::int(0)]),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    assert!(matches!(
        rt.call_method(list, "Вставить", &[Value::int(6), Value::int(0)]),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    let removed = rt.call_method(list, "Удалить", &[Value::int(2)]).unwrap();
    assert_eq!(removed, Value::int(2));
    assert_eq!(count(&mut rt, list), 4);
    assert_eq!(rt.index_get(list, Value::int(2)).unwrap(), Value::int(3));
    let removed_first = rt.call_method(list, "Удалить", &[Value::int(0)]).unwrap();
    assert_eq!(removed_first, Value::int(0));
    assert_eq!(rt.index_get(list, Value::int(0)).unwrap(), Value::int(1));
    assert!(matches!(
        rt.call_method(list, "Удалить", &[Value::int(99)]),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));

    // Copy is independent; clear resets bounds.
    let copy = rt.call_method(list, "Скопировать", &[]).unwrap();
    assert_ne!(copy, list);
    assert_eq!(count(&mut rt, copy), count(&mut rt, list));
    rt.call_method(copy, "Добавить", &[Value::int(100)]).unwrap();
    assert_eq!(count(&mut rt, copy), count(&mut rt, list) + 1);
    rt.index_set(list, Value::int(0), Value::int(50)).unwrap();
    assert_eq!(rt.index_get(copy, Value::int(0)).unwrap(), Value::int(1));

    rt.call_method(list, "Очистить", &[]).unwrap();
    assert_eq!(count(&mut rt, list), 0);
    assert_eq!(
        rt.call_method(list, "ВГраница", &[]).unwrap(),
        Value::int(-1)
    );
    assert!(matches!(
        rt.index_get(list, Value::int(0)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    assert_eq!(
        rt.call_method(list, "Найти", &[Value::int(1)]).unwrap(),
        Value::undefined()
    );

    // String indexing remains 1-based.
    let greeting = rt.alloc_string("абв");
    let first_char = rt.index_get(greeting, Value::int(1)).unwrap();
    assert_eq!(text(&rt, first_char), "а");
    let third_char = rt.index_get(greeting, Value::int(3)).unwrap();
    assert_eq!(text(&rt, third_char), "в");
    assert!(matches!(
        rt.index_get(greeting, Value::int(0)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
}

#[test]
fn multidimensional_array_constructor_has_distinct_nested_arrays_and_copy() {
    let mut rt = Runtime::new();

    let empty = rt.new_object("Массив", &[]).unwrap();
    assert_eq!(count(&mut rt, empty), 0);

    let single = rt.new_object("Массив", &[Value::int(3)]).unwrap();
    assert_eq!(count(&mut rt, single), 3);
    assert_eq!(
        rt.call_method(single, "ВГраница", &[]).unwrap(),
        Value::int(2)
    );
    for index in 0..3 {
        assert_eq!(
            rt.index_get(single, Value::int(index)).unwrap(),
            Value::undefined()
        );
    }
    let two_integral = dec(&mut rt, "2.0");
    let decimal_dimension = rt.new_object("Массив", &[two_integral]).unwrap();
    assert_eq!(count(&mut rt, decimal_dimension), 2);

    let multidim = rt
        .new_object(
            "Массив",
            &[Value::int(2), Value::int(3), Value::int(4)],
        )
        .unwrap();
    assert_eq!(count(&mut rt, multidim), 2);
    let first = rt.index_get(multidim, Value::int(0)).unwrap();
    let second = rt.index_get(multidim, Value::int(1)).unwrap();
    assert_ne!(first, second);
    assert_eq!(count(&mut rt, first), 3);
    assert_eq!(count(&mut rt, second), 3);

    let first_zero = rt.index_get(first, Value::int(0)).unwrap();
    let first_one = rt.index_get(first, Value::int(1)).unwrap();
    let second_zero = rt.index_get(second, Value::int(0)).unwrap();
    assert_ne!(first_zero, first_one);
    assert_ne!(first_zero, second_zero);
    assert_eq!(count(&mut rt, first_zero), 4);
    assert_eq!(count(&mut rt, first_one), 4);

    // Writing through one leaf must not affect other rows/slices.
    rt.index_set(first_one, Value::int(2), Value::int(77))
        .unwrap();
    assert_eq!(
        rt.index_get(first_one, Value::int(2)).unwrap(),
        Value::int(77)
    );
    assert_eq!(
        rt.index_get(first_zero, Value::int(2)).unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.index_get(second_zero, Value::int(2)).unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.index_get(multidim, Value::int(0)).unwrap(),
        first
    );
    assert_eq!(
        rt.index_get(second, Value::int(0)).unwrap(),
        second_zero
    );

    // Dimension errors mention the 1-based argument number.
    fn assert_dimension_error(result: Result<Value, RuntimeError>, number: usize) {
        match result {
            Err(RuntimeError::Bsl(message)) => {
                assert!(
                    message.contains(&format!("Неверное значение аргумента номер {number}")),
                    "unexpected message: {message}"
                );
            }
            other => panic!("expected Bsl error for arg {number}, got {other:?}"),
        }
    }
    assert_dimension_error(
        rt.new_object(
            "Массив",
            &[Value::int(-1), Value::int(-2), Value::int(-3)],
        ),
        1,
    );
    assert_dimension_error(
        rt.new_object("Массив", &[Value::int(2), Value::int(-4)]),
        2,
    );
    assert_dimension_error(rt.new_object("Массив", &[Value::int(0)]), 1);
    assert_dimension_error(
        rt.new_object("Массив", &[Value::int(2), Value::int(0)]),
        2,
    );
    assert_dimension_error(
        rt.new_object("Массив", &[Value::int(0), Value::int(0)]),
        1,
    );
    let zero_decimal = dec(&mut rt, "0.0");
    assert_dimension_error(rt.new_object("Массив", &[zero_decimal]), 1);
    let fractional_dimension = dec(&mut rt, "2.5");
    assert_dimension_error(
        rt.new_object("Массив", &[fractional_dimension]),
        1,
    );
    let bad_text = rt.alloc_string("x");
    assert_dimension_error(
        rt.new_object("Массив", &[Value::int(2), bad_text]),
        2,
    );
    assert_dimension_error(rt.new_object("Массив", &[Value::null()]), 1);
    assert_dimension_error(
        rt.new_object("Массив", &[Value::undefined()]),
        1,
    );

    // Новый Массив(Array) makes an independent snapshot copy.
    let source = rt.alloc_array(vec![Value::int(1), Value::int(2)]);
    let copy = rt.new_object("Массив", &[source]).unwrap();
    assert_ne!(copy, source);
    assert_eq!(count(&mut rt, copy), 2);
    assert_eq!(rt.index_get(copy, Value::int(1)).unwrap(), Value::int(2));
    rt.index_set(source, Value::int(0), Value::int(9)).unwrap();
    rt.call_method(source, "Добавить", &[Value::int(3)]).unwrap();
    assert_eq!(rt.index_get(copy, Value::int(0)).unwrap(), Value::int(1));
    assert_eq!(count(&mut rt, copy), 2);
    rt.call_method(copy, "Добавить", &[Value::int(4)]).unwrap();
    assert_eq!(count(&mut rt, source), 3);
}

#[test]
fn type_values_aliases_script_and_uuid() {
    let mut rt = Runtime::new();

    let boolean_name = rt.alloc_string("Булево");
    let boolean_type = rt.call_builtin("Тип", &[boolean_name]).unwrap();
    assert_eq!(type_name(&rt.heap, boolean_type), "Тип");
    assert_eq!(type_label(&rt, boolean_type), "Булево");
    assert_eq!(text(&rt, boolean_type), "Булево");

    let from_true = rt.call_builtin("ТипЗнч", &[Value::bool(true)]).unwrap();
    assert_eq!(type_name(&rt.heap, from_true), "Тип");
    assert_eq!(type_label(&rt, from_true), "Булево");
    assert!(eq(&rt, from_true, boolean_type));
    let from_false = rt.call_builtin("ТипЗнч", &[Value::bool(false)]).unwrap();
    assert!(eq(&rt, from_false, boolean_type));

    for (alias, canonical) in [
        ("String", "Строка"),
        ("строка", "Строка"),
        ("Number", "Число"),
        ("число", "Число"),
        ("Boolean", "Булево"),
        ("Date", "Дата"),
        ("Undefined", "Неопределено"),
    ] {
        let alias_type = rt.new_type(alias);
        assert_eq!(type_label(&rt, alias_type), canonical, "alias {alias}");
        assert_eq!(text(&rt, alias_type), canonical, "text for {alias}");
        let canonical_type = rt.new_type(canonical);
        assert!(eq(&rt, alias_type, canonical_type));
        let alias_value = rt.alloc_string(alias);
        let builtin_type = rt.call_builtin("Тип", &[alias_value]).unwrap();
        assert!(eq(&rt, builtin_type, alias_type), "Тип({alias})");
    }
    let string_type_value = rt.new_type("Строка");
    let boolean_type_value = rt.new_type("Булево");
    assert!(!eq(&rt, string_type_value, boolean_type_value));

    assert_type_of(&mut rt, Value::int(1), "Число");
    let int_type = rt.type_of(Value::int(1));
    assert_eq!(type_name(&rt.heap, int_type), "Тип");
    assert_eq!(type_label(&rt, int_type), "Число");
    let number_type = rt.new_type("Number");
    assert!(eq(&rt, int_type, number_type));
    let decimal_value = dec(&mut rt, "1.5");
    assert_type_of(&mut rt, decimal_value, "Число");
    let string_value = rt.alloc_string("x");
    assert_type_of(&mut rt, string_value, "Строка");
    let array = rt.alloc_array(vec![]);
    assert_type_of(&mut rt, array, "Массив");
    let structure = rt.alloc_structure();
    assert_type_of(&mut rt, structure, "Структура");
    let map = rt.alloc_map();
    assert_type_of(&mut rt, map, "Соответствие");
    assert_type_of(&mut rt, Value::null(), "Null");
    assert_type_of(&mut rt, Value::undefined(), "Неопределено");
    assert_type_of(&mut rt, Value::date(0), "Дата");
    assert_type_of(&mut rt, Value::empty_date(), "Дата");
    assert_type_of(&mut rt, boolean_type, "Тип");

    // Строка(Type) returns the canonical name for any source value.
    let string_type = rt.new_type("String");
    let string_type_text = rt.call_builtin("Строка", &[string_type]).unwrap();
    assert_eq!(text(&rt, string_type_text), "Строка");

    // Type values compare by canonical name when used as Map keys.
    let type_map = rt.alloc_map();
    let string_type_key = rt.new_type("String");
    rt.call_method(type_map, "Вставить", &[string_type_key, Value::int(1)])
        .unwrap();
    let string_type_lookup = rt.new_type("Строка");
    assert_eq!(
        rt.call_method(type_map, "Получить", &[string_type_lookup])
            .unwrap(),
        Value::int(1)
    );
    assert_eq!(count(&mut rt, type_map), 1);

    // Script objects come from ЗагрузитьСценарийИзСтроки.
    let source_text = rt.alloc_string("Перем Привет;");
    let script = rt
        .call_builtin("ЗагрузитьСценарийИзСтроки", &[source_text])
        .unwrap();
    assert_eq!(type_name(&rt.heap, script), "Сценарий");
    assert_eq!(text(&rt, script), "Сценарий");
    assert_type_of(&mut rt, script, "Сценарий");
    let another_script = rt
        .call_builtin("ЗагрузитьСценарийИзСтроки", &[source_text])
        .unwrap();
    assert!(!eq(&rt, script, another_script));
    match rt.heap.get(script.as_obj().unwrap()).unwrap() {
        HeapObject::Script { source } => assert_eq!(source, "Перем Привет;"),
        other => panic!("expected Script, got {other:?}"),
    }

    // UUID values are unique and use their own heap variant.
    let mut seen = HashSet::new();
    for _ in 0..64 {
        let uuid = rt.new_uuid();
        assert_eq!(type_name(&rt.heap, uuid), "УникальныйИдентификатор");
        assert_type_of(&mut rt, uuid, "УникальныйИдентификатор");
        let bytes = uuid_bytes(&rt, uuid);
        assert!(seen.insert(bytes), "uuid bytes must be unique");
        let expected = format!(
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        );
        assert_eq!(text(&rt, uuid), expected);
    }
    let first_uuid = rt.new_uuid();
    let second_uuid = rt.new_uuid();
    assert!(!eq(&rt, first_uuid, second_uuid));
    assert!(eq(&rt, first_uuid, first_uuid));
    let constructed = rt
        .new_object("УникальныйИдентификатор", &[])
        .unwrap();
    assert_eq!(
        type_name(&rt.heap, constructed),
        "УникальныйИдентификатор"
    );
    assert_ne!(uuid_bytes(&rt, constructed), uuid_bytes(&rt, first_uuid));

    let uuid_map = rt.alloc_map();
    rt.call_method(uuid_map, "Вставить", &[first_uuid, Value::int(10)])
        .unwrap();
    assert_eq!(
        rt.call_method(uuid_map, "Получить", &[first_uuid]).unwrap(),
        Value::int(10)
    );
    assert_eq!(
        rt.call_method(uuid_map, "Получить", &[second_uuid]).unwrap(),
        Value::undefined()
    );
}

#[test]
fn named_globals_are_case_insensitive_and_install_standard_globals() {
    let mut rt = Runtime::new();
    assert!(rt.named_globals_snapshot().is_empty());
    assert!(matches!(
        rt.global_property("Курс"),
        Err(RuntimeError::UnknownMember(_))
    ));
    rt.set_named_global("Курс", Value::int(42));
    assert_eq!(rt.global_property("Курс").unwrap(), Value::int(42));
    assert_eq!(rt.global_property("курс").unwrap(), Value::int(42));
    assert_eq!(rt.global_property("КУРС").unwrap(), Value::int(42));
    assert!(rt.named_global_roots().contains(&Value::int(42)));

    rt.install_standard_globals();
    let direction = rt.global_property("НаправлениеПоиска").unwrap();
    assert_eq!(type_name(&rt.heap, direction), "Структура");
    assert_eq!(rt.member_get(direction, "СНачала").unwrap(), Value::int(0));
    assert_eq!(rt.member_get(direction, "СКонца").unwrap(), Value::int(1));
    assert_eq!(
        rt.member_get(direction, "сконца").unwrap(),
        Value::int(1)
    );
    let direction_id = direction.as_obj().unwrap();
    match rt.heap.get(direction_id).unwrap() {
        HeapObject::Structure(fields) => {
            assert!(
                fields
                    .iter()
                    .any(|(name, value)| name == "СНачала" && *value == Value::int(0)),
                "fields: {fields:?}"
            );
            assert!(
                fields
                    .iter()
                    .any(|(name, value)| name == "СКонца" && *value == Value::int(1)),
                "fields: {fields:?}"
            );
        }
        other => panic!("expected Structure, got {other:?}"),
    }
    let roots = rt.named_global_roots();
    assert!(roots.contains(&direction));
    assert!(roots.contains(&Value::int(42)));
    assert!(matches!(
        rt.global_property("НетТакогоСвойства"),
        Err(RuntimeError::UnknownMember(_))
    ));
}

#[test]
fn named_global_accessors_are_case_insensitive_and_removable() {
    let mut rt = Runtime::new();
    rt.set_named_global("Курс", Value::int(42));
    assert_eq!(rt.named_global("кУрС"), Some(Value::int(42)));
    assert_eq!(rt.remove_named_global("КУРС"), Some(Value::int(42)));
    assert_eq!(rt.named_global("курс"), None);
    assert!(rt.named_globals_snapshot().is_empty());
    rt.set_named_global("Б", Value::int(2));
    rt.set_named_global("А", Value::int(1));
    let snapshot = rt.named_globals_snapshot();
    assert_eq!(snapshot[0].0, "а");
    assert_eq!(snapshot[1].0, "б");
}

#[test]
fn collection_methods_and_builtins_dereference_ref_arguments() {
    let mut rt = Runtime::new();

    // Array methods.
    let array = rt.alloc_array(vec![]);
    let seven_ref = Value::ref_value(rt.make_ref_cell(Value::int(7)));
    rt.call_method(array, "Добавить", &[seven_ref]).unwrap();
    assert_eq!(rt.index_get(array, Value::int(0)).unwrap(), Value::int(7));
    let needle_ref = Value::ref_value(rt.make_ref_cell(Value::int(7)));
    assert_eq!(
        rt.call_method(array, "Найти", &[needle_ref]).unwrap(),
        Value::int(0)
    );
    let zero_ref = Value::ref_value(rt.make_ref_cell(Value::int(0)));
    let nine_ref = Value::ref_value(rt.make_ref_cell(Value::int(9)));
    rt.call_method(array, "Вставить", &[zero_ref, nine_ref])
        .unwrap();
    assert_eq!(rt.index_get(array, Value::int(0)).unwrap(), Value::int(9));
    assert_eq!(rt.index_get(array, Value::int(1)).unwrap(), Value::int(7));
    let remove_index_ref = Value::ref_value(rt.make_ref_cell(Value::int(0)));
    assert_eq!(
        rt.call_method(array, "Удалить", &[remove_index_ref]).unwrap(),
        Value::int(9)
    );

    // Map methods.
    let map = rt.alloc_map();
    let map_key = rt.alloc_string("Ключ");
    let key_ref = Value::ref_value(rt.make_ref_cell(map_key));
    let value_ref = Value::ref_value(rt.make_ref_cell(Value::int(5)));
    rt.call_method(map, "Вставить", &[key_ref, value_ref])
        .unwrap();
    let lookup_key = rt.alloc_string("Ключ");
    let lookup_ref = Value::ref_value(rt.make_ref_cell(lookup_key));
    assert_eq!(
        rt.call_method(map, "Получить", &[lookup_ref]).unwrap(),
        Value::int(5)
    );
    rt.call_method(map, "Удалить", &[key_ref]).unwrap();
    assert_eq!(count(&mut rt, map), 0);

    // Structure methods: out parameter is raw Value::Ref and receives the value or Undefined.
    let structure = rt.alloc_structure();
    let field_value = rt.alloc_string("Значение1");
    rt.member_set(structure, "Ключ1", field_value).unwrap();
    let field_key = rt.alloc_string("ключ1");
    let field_key_ref = Value::ref_value(rt.make_ref_cell(field_key));
    assert_eq!(
        rt.call_method(structure, "Свойство", &[field_key_ref]).unwrap(),
        Value::bool(true)
    );
    let missing_key = rt.alloc_string("Нет");
    let missing_key_ref = Value::ref_value(rt.make_ref_cell(missing_key));
    assert_eq!(
        rt.call_method(structure, "Свойство", &[missing_key_ref])
            .unwrap(),
        Value::bool(false)
    );
    let out_ref = Value::ref_value(rt.make_ref_cell(Value::undefined()));
    assert_eq!(
        rt.call_method(structure, "Свойство", &[field_key_ref, out_ref])
            .unwrap(),
        Value::bool(true)
    );
    let read_out = rt.ref_get(out_ref).unwrap();
    assert!(eq(&rt, read_out, field_value));
    let missing_out_ref = Value::ref_value(rt.make_ref_cell(Value::int(123)));
    assert_eq!(
        rt.call_method(
            structure,
            "Свойство",
            &[missing_key_ref, missing_out_ref]
        )
        .unwrap(),
        Value::bool(false)
    );
    assert_eq!(rt.ref_get(missing_out_ref).unwrap(), Value::undefined());

    let struct_value = rt.alloc_string("Поле2");
    let struct_key_ref = Value::ref_value(rt.make_ref_cell(struct_value));
    let struct_val_ref = Value::ref_value(rt.make_ref_cell(Value::int(10)));
    rt.call_method(structure, "Вставить", &[struct_key_ref, struct_val_ref])
        .unwrap();
    assert_eq!(rt.member_get(structure, "Поле2").unwrap(), Value::int(10));
    rt.call_method(structure, "Удалить", &[struct_key_ref]).unwrap();
    assert!(matches!(
        rt.member_get(structure, "Поле2"),
        Err(RuntimeError::UnknownMember(_))
    ));

    // Builtins dereference all reference arguments before dispatch.
    let ref42 = Value::ref_value(rt.make_ref_cell(Value::int(42)));
    let ref42_text = rt.call_builtin("Строка", &[ref42]).unwrap();
    assert_eq!(text(&rt, ref42_text), "42");
    let int_type = rt.call_builtin("ТипЗнч", &[ref42]).unwrap();
    assert_eq!(type_name(&rt.heap, int_type), "Тип");
    assert_eq!(type_label(&rt, int_type), "Число");
    let string_value = rt.alloc_string("Строка");
    let string_ref = Value::ref_value(rt.make_ref_cell(string_value));
    let named_type = rt.call_builtin("Тип", &[string_ref]).unwrap();
    assert_eq!(type_label(&rt, named_type), "Строка");
    let number_text = rt.alloc_string("12");
    let number_ref = Value::ref_value(rt.make_ref_cell(number_text));
    assert_eq!(
        rt.call_builtin("Число", &[number_ref]).unwrap(),
        Value::int(12)
    );
    let source_text = rt.alloc_string("Перем А;");
    let source_ref = Value::ref_value(rt.make_ref_cell(source_text));
    let script = rt
        .call_builtin("ЗагрузитьСценарийИзСтроки", &[source_ref])
        .unwrap();
    assert_eq!(type_name(&rt.heap, script), "Сценарий");
    let len_text = rt.alloc_string("abc");
    let len_ref = Value::ref_value(rt.make_ref_cell(len_text));
    assert_eq!(
        rt.call_builtin("СтрДлина", &[len_ref]).unwrap(),
        Value::int(3)
    );

    // Runtime fallbacks for error info builtins return empty defaults.
    let empty_description = rt.call_builtin("ОписаниеОшибки", &[]).unwrap();
    assert_eq!(text(&rt, empty_description), "");
    let info = rt.call_builtin("ИнформацияОбОшибке", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, info), "ИнформацияОбОшибке");
    let info_description = rt.member_get(info, "Описание").unwrap();
    assert_eq!(text(&rt, info_description), "");
}

struct RefHost {
    seen: Rc<RefCell<Vec<String>>>,
}

impl HostObject for RefHost {
    fn type_name(&self) -> &str {
        "ХостСсылок"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        heap: &mut Heap,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let rendered = args
            .iter()
            .map(|arg| value_to_string(heap, *arg).unwrap_or_else(|_| "?".to_string()))
            .collect::<Vec<_>>()
            .join(",");
        self.seen.borrow_mut().push(format!("{name}({rendered})"));
        match name.to_lowercase().as_str() {
            "эхо" => Ok(args.first().copied().unwrap_or(Value::undefined())),
            "сумма" => {
                let mut sum = 0i64;
                for arg in args {
                    let value = arg.as_int().ok_or_else(|| RuntimeError::TypeMismatch {
                        expected: "Число",
                        actual: type_name(heap, *arg),
                    })?;
                    sum += value;
                }
                Ok(Value::int(sum))
            }
            _ => Err(RuntimeError::Host(format!("Неизвестный метод {name}"))),
        }
    }
}

struct RootHost {
    root: Value,
}

impl HostObject for RootHost {
    fn type_name(&self) -> &str {
        "КорневойХост"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if name.to_lowercase() == "получить" {
            Ok(self.root)
        } else {
            Err(RuntimeError::Host(format!("Неизвестный метод {name}")))
        }
    }

    fn roots(&self, out: &mut Vec<Value>) {
        out.push(self.root);
    }
}

struct SpawnedHost;

impl HostObject for SpawnedHost {
    fn type_name(&self) -> &str {
        "ПорождённыйХост"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if name.to_lowercase() == "значение" {
            Ok(Value::int(99))
        } else {
            Err(RuntimeError::Host(format!("Неизвестный метод {name}")))
        }
    }
}

struct SpawningHost {
    pending: Option<Box<dyn HostObject>>,
}

impl HostObject for SpawningHost {
    fn type_name(&self) -> &str {
        "Породитель"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _args: &[Value],
    ) -> Result<Value, RuntimeError> {
        match name.to_lowercase().as_str() {
            "породить" => {
                self.pending = Some(Box::new(SpawnedHost));
                Ok(Value::undefined())
            }
            "обычный" => Ok(Value::int(5)),
            _ => Err(RuntimeError::Host(format!("Неизвестный метод {name}"))),
        }
    }

    fn take_spawned_host(&mut self) -> Option<Box<dyn HostObject>> {
        self.pending.take()
    }
}

#[test]
fn host_objects_deref_args_provide_roots_and_spawn_new_hosts() {
    let mut rt = Runtime::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let host = rt.add_host(Box::new(RefHost {
        seen: Rc::clone(&seen),
    }));
    let arg_text = rt.alloc_string("значение");
    let arg_ref = Value::ref_value(rt.make_ref_cell(arg_text));
    let echoed = rt.call_method(host, "Эхо", &[arg_ref]).unwrap();
    assert_eq!(text(&rt, echoed), "значение");
    let two_ref = Value::ref_value(rt.make_ref_cell(Value::int(2)));
    let three_ref = Value::ref_value(rt.make_ref_cell(Value::int(3)));
    assert_eq!(
        rt.call_method(host, "Сумма", &[two_ref, three_ref]).unwrap(),
        Value::int(5)
    );
    assert_eq!(
        seen.borrow().as_slice(),
        &["Эхо(значение)".to_string(), "Сумма(2,3)".to_string()]
    );

    // Host roots are exposed for GC and keep host-owned values alive.
    let root_value = rt.alloc_array(vec![Value::int(7)]);
    let rooted_host = rt.add_host(Box::new(RootHost { root: root_value }));
    let roots = rt.host_roots();
    assert!(roots.contains(&root_value));
    let mut collect_roots = vec![rooted_host];
    collect_roots.extend(rt.host_roots());
    rt.heap.collect(&collect_roots);
    assert!(rt.heap.get(root_value.as_obj().unwrap()).is_ok());

    // A host method can request a spawned host; runtime returns the new host value.
    let spawner = rt.add_host(Box::new(SpawningHost { pending: None }));
    assert_eq!(
        rt.call_method(spawner, "Обычный", &[]).unwrap(),
        Value::int(5)
    );
    let spawned = rt.call_method(spawner, "Породить", &[]).unwrap();
    assert_ne!(spawned, spawner);
    assert_eq!(type_name(&rt.heap, spawned), "ПорождённыйХост");
    let spawned_id = match rt.heap.get(spawned.as_obj().unwrap()).unwrap() {
        HeapObject::Host { id, .. } => *id,
        other => panic!("expected Host, got {other:?}"),
    };
    assert_eq!(rt.host_type_name(spawned_id), Some("ПорождённыйХост"));
    assert_eq!(
        rt.call_method(spawned, "Значение", &[]).unwrap(),
        Value::int(99)
    );
    // Second spawn creates another distinct host.
    let second_spawn = rt.call_method(spawner, "Породить", &[]).unwrap();
    assert_ne!(second_spawn, spawned);
    assert_eq!(type_name(&rt.heap, second_spawn), "ПорождённыйХост");
}

#[test]
fn mixed_string_number_add_concatenates_utf16() {
    let mut rt = Runtime::new();
    let left_text = rt.alloc_string("Значение");
    let mixed = rt.binary(BinOp::Add, left_text, Value::int(1)).unwrap();
    assert_eq!(text(&rt, mixed), "Значение1");
    let mixed_left = rt.binary(BinOp::Add, Value::int(7), left_text).unwrap();
    assert_eq!(text(&rt, mixed_left), "7Значение");
    let half = dec(&mut rt, "1.5");
    let with_decimal = rt.binary(BinOp::Add, left_text, half).unwrap();
    assert_eq!(text(&rt, with_decimal), "Значение1.5");
    let with_bool = rt.binary(BinOp::Add, left_text, Value::bool(true)).unwrap();
    assert_eq!(text(&rt, with_bool), "ЗначениеДа");
    let with_undefined = rt
        .binary(BinOp::Add, left_text, Value::undefined())
        .unwrap();
    assert_eq!(text(&rt, with_undefined), "Значение");
    let with_null = rt.binary(BinOp::Add, left_text, Value::null()).unwrap();
    assert_eq!(text(&rt, with_null), "ЗначениеNull");
    let emoji = rt.alloc_string("😀");
    let emoji_sum = rt.binary(BinOp::Add, emoji, Value::int(1)).unwrap();
    assert_eq!(text(&rt, emoji_sum), "😀1");
    let units = rt
        .heap
        .get(emoji_sum.heap_obj().unwrap())
        .map(|object| match object {
            HeapObject::String(units) => units.len(),
            other => panic!("expected String, got {other:?}"),
        })
        .unwrap();
    assert_eq!(units, 3);
    assert_eq!(
        rt.binary(BinOp::Add, Value::int(2), Value::int(3)).unwrap(),
        Value::int(5)
    );
    assert!(matches!(
        rt.binary(BinOp::Add, Value::int(1), Value::bool(true)),
        Err(RuntimeError::TypeMismatch { .. })
    ));
}

#[test]
fn array_constructor_rejects_huge_and_excessive_dimensions_without_panicking() {
    let mut rt = Runtime::new();

    fn assert_invalid_dimension(result: Result<Value, RuntimeError>, number: usize) {
        match result {
            Err(RuntimeError::Bsl(message)) => assert!(
                message.contains(&format!("Неверное значение аргумента номер {number}")),
                "unexpected message: {message}"
            ),
            other => panic!("expected Bsl dimension error for arg {number}, got {other:?}"),
        }
    }

    assert_invalid_dimension(rt.new_object("Массив", &[Value::int(i64::MAX)]), 1);
    assert_invalid_dimension(
        rt.new_object("Массив", &[Value::int(i64::MAX), Value::int(2)]),
        1,
    );
    assert_invalid_dimension(
        rt.new_object("Массив", &[Value::int(2), Value::int(i64::MAX)]),
        2,
    );
    assert_invalid_dimension(
        rt.new_object("Массив", &[Value::int(1_000_000), Value::int(2)]),
        2,
    );

    let excessive_dimensions = vec![Value::int(1); 128];
    assert_invalid_dimension(rt.new_object("Массив", &excessive_dimensions), 33);
}
