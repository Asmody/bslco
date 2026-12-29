use bsl_runtime::*;

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn new_list(rt: &mut Runtime) -> Value {
    rt.new_object("СписокЗначений", &[])
        .expect("Новый СписокЗначений")
}

fn add(rt: &mut Runtime, list: Value, args: &[Value]) -> Value {
    rt.call_method(list, "Добавить", args).expect("Добавить")
}

fn count(rt: &mut Runtime, list: Value) -> i64 {
    rt.call_method(list, "Количество", &[])
        .expect("Количество")
        .as_int()
        .expect("Количество must be Int")
}

fn get(rt: &mut Runtime, list: Value, index: i64) -> Value {
    rt.index_get(list, Value::int(index)).expect("index_get")
}

fn elem_value(rt: &mut Runtime, elem: Value) -> Value {
    rt.member_get(elem, "Значение").expect("Значение")
}

fn elem_presentation(rt: &mut Runtime, elem: Value) -> Value {
    rt.member_get(elem, "Представление").expect("Представление")
}

fn elem_presentation_text(rt: &mut Runtime, elem: Value) -> String {
    let value = elem_presentation(rt, elem);
    value_to_string(&rt.heap, value).expect("presentation text")
}

fn text(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

fn bsl_message(result: Result<Value, RuntimeError>) -> String {
    match result {
        Err(RuntimeError::Bsl(message)) => message,
        other => panic!("expected Bsl error, got {other:?}"),
    }
}

fn assert_bsl(result: Result<Value, RuntimeError>, expected: &str) {
    assert_eq!(bsl_message(result), expected);
}

fn assert_read_only(result: Result<(), RuntimeError>) {
    match result {
        Err(RuntimeError::Bsl(message)) => {
            assert_eq!(
                message,
                "Индексированное значение доступно только для чтения"
            )
        }
        other => panic!("expected read-only Bsl error, got {other:?}"),
    }
}

fn values_snapshot(rt: &mut Runtime, list: Value) -> Vec<Value> {
    let len = count(rt, list);
    let mut out = Vec::new();
    for index in 0..len {
        let elem = get(rt, list, index);
        out.push(elem_value(rt, elem));
    }
    out
}

fn assert_int_order(rt: &mut Runtime, list: Value, expected: &[i64]) {
    let actual = values_snapshot(rt, list);
    assert_eq!(actual.len(), expected.len(), "list length");
    for (index, (value, expected)) in actual.iter().zip(expected.iter()).enumerate() {
        assert!(
            values_equal(&rt.heap, *value, Value::int(*expected)).expect("values_equal"),
            "position {index}: expected {expected}, got {:?}",
            text(rt, *value)
        );
    }
}

fn assert_text_order(rt: &mut Runtime, list: Value, expected: &[&str]) {
    let actual = values_snapshot(rt, list);
    assert_eq!(actual.len(), expected.len(), "list length");
    for (index, (value, expected)) in actual.iter().zip(expected.iter()).enumerate() {
        let actual_text = text(rt, *value);
        assert_eq!(actual_text, *expected, "position {index}");
    }
}

fn type_payload(rt: &Runtime, value: Value) -> String {
    let id = value.as_obj().expect("type value should be object");
    match rt.heap.get(id).expect("type heap object") {
        HeapObject::Type { name } => name.clone(),
        other => panic!("expected Type, got {other:?}"),
    }
}

#[test]
fn scenario_01_create_value_list() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    assert_eq!(type_name(&rt.heap, list), "СписокЗначений");
    let expected = rt.new_type("СписокЗначений");
    let actual = rt.type_of(list);
    assert!(values_equal(&rt.heap, expected, actual).expect("type equality"));
    assert_eq!(text(&rt, list), "");
    assert_eq!(count(&mut rt, list), 0);
}

#[test]
fn scenario_02_add_elements_and_get_element_type() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    let one = s(&mut rt, "Один");
    let two = s(&mut rt, "Два");
    add(&mut rt, list, &[one]);
    add(&mut rt, list, &[two]);
    assert_eq!(count(&mut rt, list), 2);
    let elem = rt
        .call_method(list, "Получить", &[Value::int(0)])
        .expect("Получить");
    assert_eq!(type_name(&rt.heap, elem), "ЭлементСпискаЗначений");
}

#[test]
fn scenario_03_element_properties_and_defaults() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    let p1 = s(&mut rt, "Представление");
    add(&mut rt, list, &[Value::int(1), p1]);
    let p2 = s(&mut rt, "Представление2");
    add(&mut rt, list, &[Value::int(2), p2, Value::bool(true)]);
    let p3 = s(&mut rt, "Представление3");
    let pic = s(&mut rt, "картинка");
    add(&mut rt, list, &[Value::int(3), p3, Value::bool(true), pic]);
    add(&mut rt, list, &[Value::int(1)]);

    let e0 = get(&mut rt, list, 0);
    assert_eq!(elem_value(&mut rt, e0), Value::int(1));
    assert_eq!(elem_presentation_text(&mut rt, e0), "Представление");
    assert_eq!(rt.member_get(e0, "Пометка").unwrap(), Value::bool(false));
    assert_eq!(rt.member_get(e0, "Картинка").unwrap(), Value::undefined());

    let e1 = get(&mut rt, list, 1);
    assert_eq!(elem_value(&mut rt, e1), Value::int(2));
    assert_eq!(elem_presentation_text(&mut rt, e1), "Представление2");
    assert_eq!(rt.member_get(e1, "Пометка").unwrap(), Value::bool(true));

    let e2 = get(&mut rt, list, 2);
    assert_eq!(elem_value(&mut rt, e2), Value::int(3));
    assert_eq!(elem_presentation_text(&mut rt, e2), "Представление3");
    assert_eq!(rt.member_get(e2, "Пометка").unwrap(), Value::bool(true));
    assert_eq!(rt.member_get(e2, "Картинка").unwrap(), pic);

    let e3 = get(&mut rt, list, 3);
    assert_eq!(elem_presentation_text(&mut rt, e3), "");
    let e3_presentation = elem_presentation(&mut rt, e3);
    assert_eq!(type_name(&rt.heap, e3_presentation), "Строка");
}

#[test]
fn scenario_04_write_element_properties() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    let elem = add(&mut rt, list, &[Value::int(1)]);
    rt.member_set(elem, "Значение", Value::int(2)).unwrap();
    let hello = s(&mut rt, "Привет");
    rt.member_set(elem, "Представление", hello).unwrap();
    rt.member_set(elem, "Пометка", Value::bool(true)).unwrap();
    let dashes = s(&mut rt, "---");
    rt.member_set(elem, "Картинка", dashes).unwrap();

    assert_eq!(elem_value(&mut rt, elem), Value::int(2));
    assert_eq!(elem_presentation_text(&mut rt, elem), "Привет");
    assert_eq!(rt.member_get(elem, "Пометка").unwrap(), Value::bool(true));
    assert_eq!(rt.member_get(elem, "Картинка").unwrap(), dashes);
}

#[test]
fn scenario_05_iteration_over_list() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    for value in 1..=4 {
        add(&mut rt, list, &[Value::int(value)]);
    }
    let iterator = rt.alloc_iterator(list).expect("iterator");
    let mut seen = 0;
    loop {
        let (value, done) = rt.iterator_next(iterator).expect("iterator_next");
        if done {
            break;
        }
        assert_eq!(type_name(&rt.heap, value), "ЭлементСпискаЗначений");
        seen += 1;
    }
    assert_eq!(seen, 4);
}

#[test]
fn scenario_06_index_access_and_read_only_assignment() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    add(&mut rt, list, &[Value::int(1)]);
    let elem = get(&mut rt, list, 0);
    assert_eq!(elem_value(&mut rt, elem), Value::int(1));
    assert_read_only(rt.index_set(list, Value::int(0), elem));
}

#[test]
fn scenario_07_list_index_method() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    for value in 1..=4 {
        add(&mut rt, list, &[Value::int(value)]);
    }
    for index in 0..4i64 {
        let elem = get(&mut rt, list, index);
        let found = rt.call_method(list, "Индекс", &[elem]).expect("Индекс");
        assert_eq!(found, Value::int(index));
    }
    let other = new_list(&mut rt);
    let foreign = add(&mut rt, other, &[Value::int(1)]);
    let missing = rt
        .call_method(list, "Индекс", &[foreign])
        .expect("Индекс foreign");
    assert_eq!(missing, Value::int(-1));
}

#[test]
fn scenario_08_insert_method() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    let e3 = rt
        .call_method(list, "Вставить", &[Value::int(0), Value::int(3)])
        .expect("Вставить empty");
    let e1 = rt
        .call_method(list, "Вставить", &[Value::int(0), Value::int(1)])
        .expect("Вставить start");
    let e2 = rt
        .call_method(list, "Вставить", &[Value::int(1), Value::int(2)])
        .expect("Вставить middle");
    let e4 = rt
        .call_method(list, "Вставить", &[Value::int(3), Value::int(4)])
        .expect("Вставить end");

    for (elem, expected) in [(e1, 0), (e2, 1), (e3, 2), (e4, 3)] {
        let index = rt.call_method(list, "Индекс", &[elem]).expect("Индекс");
        assert_eq!(index, Value::int(expected));
    }
    assert_bsl(
        rt.call_method(list, "Вставить", &[Value::int(10), Value::int(9)]),
        "Значение индекса выходит за пределы диапазона",
    );
}

#[test]
fn scenario_17_get_method_range_error() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    let one = s(&mut rt, "Один");
    let two = s(&mut rt, "Два");
    add(&mut rt, list, &[one]);
    add(&mut rt, list, &[two]);
    assert_bsl(
        rt.call_method(list, "Получить", &[Value::int(10)]),
        "Значение индекса выходит за пределы диапазона",
    );
}

#[test]
fn scenario_15_remove_method() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    for value in 1..=5 {
        add(&mut rt, list, &[Value::int(value)]);
    }
    let e1 = get(&mut rt, list, 0);
    let e2 = get(&mut rt, list, 1);
    let e4 = get(&mut rt, list, 3);
    let e5 = get(&mut rt, list, 4);

    rt.call_method(list, "Удалить", &[Value::int(1)]).unwrap();
    assert_eq!(count(&mut rt, list), 4);
    assert_eq!(
        rt.call_method(list, "Индекс", &[e2]).unwrap(),
        Value::int(-1)
    );
    assert_eq!(
        rt.call_method(list, "Индекс", &[e4]).unwrap(),
        Value::int(2)
    );

    rt.call_method(list, "Удалить", &[e1]).unwrap();
    assert_eq!(count(&mut rt, list), 3);
    assert_eq!(
        rt.call_method(list, "Индекс", &[e1]).unwrap(),
        Value::int(-1)
    );
    assert_eq!(
        rt.call_method(list, "Индекс", &[e4]).unwrap(),
        Value::int(1)
    );

    let one_text = s(&mut rt, "1");
    rt.call_method(list, "Удалить", &[one_text]).unwrap();
    assert_eq!(count(&mut rt, list), 2);
    assert_eq!(
        rt.call_method(list, "Индекс", &[e4]).unwrap(),
        Value::int(-1)
    );
    assert_eq!(
        rt.call_method(list, "Индекс", &[e5]).unwrap(),
        Value::int(1)
    );

    assert_bsl(
        rt.call_method(list, "Удалить", &[Value::int(10)]),
        "Значение индекса выходит за пределы диапазона",
    );
    let other = new_list(&mut rt);
    let foreign = add(&mut rt, other, &[Value::int(1)]);
    assert_bsl(
        rt.call_method(list, "Удалить", &[foreign]),
        "Элемент не принадлежит списку значений",
    );
    let bad = s(&mut rt, "ё");
    assert_bsl(
        rt.call_method(list, "Удалить", &[bad]),
        "Неверный тип аргумента",
    );
}

fn assert_order_ints(rt: &mut Runtime, list: Value, expected: &[i64]) {
    assert_int_order(rt, list, expected);
}

#[test]
fn scenario_09_move_method() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    for value in 1..=5 {
        add(&mut rt, list, &[Value::int(value)]);
    }
    let c1 = get(&mut rt, list, 0);
    let c2 = get(&mut rt, list, 1);

    rt.call_method(list, "Сдвинуть", &[c2, Value::int(-1)])
        .unwrap();
    assert_order_ints(&mut rt, list, &[2, 1, 3, 4, 5]);

    rt.call_method(list, "Сдвинуть", &[c1, Value::int(2)])
        .unwrap();
    assert_order_ints(&mut rt, list, &[2, 3, 4, 1, 5]);

    rt.call_method(list, "Сдвинуть", &[Value::int(3), Value::int(-2)])
        .unwrap();
    assert_order_ints(&mut rt, list, &[2, 1, 3, 4, 5]);

    rt.call_method(list, "Сдвинуть", &[Value::int(1), Value::int(2)])
        .unwrap();
    assert_order_ints(&mut rt, list, &[2, 3, 4, 1, 5]);

    let two_text = s(&mut rt, "2");
    rt.call_method(list, "Сдвинуть", &[two_text, Value::int(2)])
        .unwrap();
    assert_order_ints(&mut rt, list, &[2, 3, 1, 5, 4]);

    let one_text = s(&mut rt, "1");
    let two_text2 = s(&mut rt, "2");
    rt.call_method(list, "Сдвинуть", &[one_text, two_text2])
        .unwrap();
    assert_order_ints(&mut rt, list, &[2, 1, 5, 3, 4]);

    rt.call_method(list, "Сдвинуть", &[Value::int(0), Value::int(4)])
        .unwrap();
    assert_order_ints(&mut rt, list, &[1, 5, 3, 4, 2]);

    rt.call_method(list, "Сдвинуть", &[Value::int(4), Value::int(-4)])
        .unwrap();
    assert_order_ints(&mut rt, list, &[2, 1, 5, 3, 4]);

    assert_bsl(
        rt.call_method(list, "Сдвинуть", &[Value::int(0), Value::int(5)]),
        "Неверное значение аргумента номер 2",
    );
    assert_bsl(
        rt.call_method(list, "Сдвинуть", &[Value::int(1), Value::int(-3)]),
        "Неверное значение аргумента номер 2",
    );
    assert_bsl(
        rt.call_method(list, "Сдвинуть", &[Value::int(10), Value::int(2)]),
        "Значение индекса выходит за пределы диапазона",
    );
    let other = new_list(&mut rt);
    let foreign = add(&mut rt, other, &[Value::int(1)]);
    assert_bsl(
        rt.call_method(list, "Сдвинуть", &[foreign, Value::int(2)]),
        "Элемент не принадлежит списку значений",
    );
    let bad = s(&mut rt, "ё");
    assert_bsl(
        rt.call_method(list, "Сдвинуть", &[bad, Value::int(2)]),
        "Неверный тип аргумента",
    );
}

#[test]
fn scenario_10_sort_by_value() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let direction = rt.global_property("НаправлениеСортировки").unwrap();
    let descending = rt.member_get(direction, "Убыв").unwrap();
    let ascending = rt.member_get(direction, "Возр").unwrap();

    let list = new_list(&mut rt);
    for value in [4, 3, 2, 1] {
        add(&mut rt, list, &[Value::int(value)]);
    }
    rt.call_method(list, "СортироватьПоЗначению", &[]).unwrap();
    assert_int_order(&mut rt, list, &[1, 2, 3, 4]);

    rt.call_method(list, "СортироватьПоЗначению", &[descending])
        .unwrap();
    assert_int_order(&mut rt, list, &[4, 3, 2, 1]);

    rt.call_method(list, "СортироватьПоЗначению", &[ascending])
        .unwrap();
    assert_int_order(&mut rt, list, &[1, 2, 3, 4]);

    let strings = new_list(&mut rt);
    let a = s(&mut rt, "аааааб");
    let b = s(&mut rt, "аааааа");
    let c = s(&mut rt, "Бааааа");
    add(&mut rt, strings, &[a]);
    add(&mut rt, strings, &[b]);
    add(&mut rt, strings, &[c]);
    rt.call_method(strings, "СортироватьПоЗначению", &[])
        .unwrap();
    assert_text_order(&mut rt, strings, &["аааааа", "аааааб", "Бааааа"]);
}

#[test]
fn scenario_11_sort_by_presentation() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let direction = rt.global_property("НаправлениеСортировки").unwrap();
    let descending = rt.member_get(direction, "Убыв").unwrap();
    let ascending = rt.member_get(direction, "Возр").unwrap();

    let list = new_list(&mut rt);
    let p14 = s(&mut rt, "14");
    let p3 = s(&mut rt, "3");
    let p2 = s(&mut rt, "2");
    let p1 = s(&mut rt, "1");
    add(&mut rt, list, &[Value::int(4), p14]);
    add(&mut rt, list, &[Value::int(3), p3]);
    add(&mut rt, list, &[Value::int(2), p2]);
    add(&mut rt, list, &[Value::int(1), p1]);

    rt.call_method(list, "СортироватьПоПредставлению", &[])
        .unwrap();
    assert_int_order(&mut rt, list, &[1, 4, 2, 3]);

    rt.call_method(list, "СортироватьПоПредставлению", &[descending])
        .unwrap();
    assert_int_order(&mut rt, list, &[3, 2, 4, 1]);

    rt.call_method(list, "СортироватьПоПредставлению", &[ascending])
        .unwrap();
    assert_int_order(&mut rt, list, &[1, 4, 2, 3]);
}

#[test]
fn scenario_12_sort_mixed_types() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    let type_string = rt.new_type("Строка");
    let str2 = s(&mut rt, "Стр2");
    let str_yer = s(&mut rt, "СтрЪ");
    let structure = rt.new_object("Структура", &[]).unwrap();
    let array = rt.new_object("Массив", &[]).unwrap();
    let type_bool = rt.new_type("Булево");
    let type_array = rt.new_type("Массив");
    let type_xml = rt.new_type("ЗаписьXML");
    let json_reader = rt.new_object("ЧтениеJSON", &[]).unwrap();
    let xml_writer = rt.new_object("ЗаписьXML", &[]).unwrap();

    add(&mut rt, list, &[type_string]);
    add(&mut rt, list, &[str2]);
    add(&mut rt, list, &[str_yer]);
    add(&mut rt, list, &[]);
    add(&mut rt, list, &[structure]);
    add(&mut rt, list, &[array]);
    add(&mut rt, list, &[Value::null()]);
    add(&mut rt, list, &[type_bool]);
    add(&mut rt, list, &[type_array]);
    add(&mut rt, list, &[type_xml]);
    add(&mut rt, list, &[json_reader]);
    add(&mut rt, list, &[xml_writer]);

    rt.call_method(list, "СортироватьПоЗначению", &[]).unwrap();
    let values = values_snapshot(&mut rt, list);
    assert_eq!(values.len(), 12);
    assert_eq!(values[0], Value::undefined());
    assert_eq!(values[1], Value::null());
    assert_eq!(text(&rt, values[2]), "Стр2");
    assert_eq!(text(&rt, values[3]), "СтрЪ");
    assert_eq!(type_name(&rt.heap, values[4]), "ЗаписьXML");
    assert_eq!(type_name(&rt.heap, values[5]), "Массив");
    assert_eq!(type_name(&rt.heap, values[6]), "Структура");
    assert_eq!(type_name(&rt.heap, values[7]), "ЧтениеJSON");
    assert_eq!(type_payload(&rt, values[8]), "Булево");
    assert_eq!(type_payload(&rt, values[9]), "ЗаписьXML");
    assert_eq!(type_payload(&rt, values[10]), "Массив");
    assert_eq!(type_payload(&rt, values[11]), "Строка");
    assert!(values_equal(&rt.heap, values[8], type_bool).unwrap());
    assert!(values_equal(&rt.heap, values[9], type_xml).unwrap());
    assert!(values_equal(&rt.heap, values[10], type_array).unwrap());
    assert!(values_equal(&rt.heap, values[11], type_string).unwrap());
}

#[test]
fn scenario_13_sort_unorderable_undefined_duplicates() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    add(&mut rt, list, &[Value::undefined()]);
    add(&mut rt, list, &[Value::undefined()]);
    rt.call_method(list, "СортироватьПоЗначению", &[]).unwrap();
    let values = values_snapshot(&mut rt, list);
    assert_eq!(values, vec![Value::undefined(), Value::undefined()]);
}

#[test]
fn scenario_14_find_by_value() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    let decimal_a = rt.alloc_decimal(Decimal::parse("1.2").unwrap());
    let e0 = add(&mut rt, list, &[decimal_a]);
    let str_abc = s(&mut rt, "абв");
    let e1 = add(&mut rt, list, &[str_abc]);
    let date = Value::date(1_470_000_000);
    let e2 = add(&mut rt, list, &[date]);
    let e3 = add(&mut rt, list, &[Value::bool(true)]);
    let e4 = add(&mut rt, list, &[Value::null()]);
    let e5 = add(&mut rt, list, &[Value::undefined()]);

    let decimal_b = rt.alloc_decimal(Decimal::parse("1.2").unwrap());
    let found = |rt: &mut Runtime, needle: Value| {
        rt.call_method(list, "НайтиПоЗначению", &[needle])
            .expect("НайтиПоЗначению")
    };
    assert_eq!(found(&mut rt, decimal_b), e0);
    let s_abc = s(&mut rt, "абв");
    assert_eq!(found(&mut rt, s_abc), e1);
    let s_upper = s(&mut rt, "АБВ");
    assert_eq!(found(&mut rt, s_upper), Value::undefined());
    assert_eq!(found(&mut rt, date), e2);
    assert_eq!(found(&mut rt, Value::bool(true)), e3);
    assert_eq!(found(&mut rt, Value::null()), e4);
    assert_eq!(found(&mut rt, Value::undefined()), e5);
}

#[test]
fn scenario_16_element_to_string() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    add(&mut rt, list, &[Value::int(0)]);
    let empty = s(&mut rt, "");
    add(&mut rt, list, &[Value::int(1), empty]);
    add(&mut rt, list, &[Value::int(2), Value::undefined()]);
    let space = s(&mut rt, " ");
    add(&mut rt, list, &[Value::int(3), space]);
    add(&mut rt, list, &[Value::undefined()]);
    let neopr = s(&mut rt, "(неопр.)");
    add(&mut rt, list, &[Value::undefined(), neopr]);
    add(&mut rt, list, &[Value::null()]);
    let null_text = s(&mut rt, "(null)");
    add(&mut rt, list, &[Value::null(), null_text]);

    let cases = [
        (0i64, "0", ""),
        (1, "1", ""),
        (2, "2", ""),
        (3, " ", " "),
        (4, "<Пустое значение>", ""),
        (5, "(неопр.)", "(неопр.)"),
        (6, "<Пустое значение>", ""),
        (7, "(null)", "(null)"),
    ];
    for (index, expected_text, expected_presentation) in cases {
        let elem = get(&mut rt, list, index);
        assert_eq!(text(&rt, elem), expected_text, "index {index}");
        assert_eq!(
            elem_presentation_text(&mut rt, elem),
            expected_presentation,
            "index {index}"
        );
    }
}

fn number_two_digits_description(rt: &mut Runtime) -> Value {
    let number_type = s(rt, "Число");
    let qualifiers = rt
        .new_object("КвалификаторыЧисла", &[Value::int(2)])
        .expect("КвалификаторыЧисла");
    rt.new_object("ОписаниеТипов", &[number_type, qualifiers])
        .expect("ОписаниеТипов")
}

#[test]
fn scenario_18_type_description_property_coercion() {
    let mut rt = Runtime::new();
    let description = number_two_digits_description(&mut rt);
    let list = new_list(&mut rt);
    rt.member_set(list, "ТипЗначения", description).unwrap();
    add(&mut rt, list, &[Value::int(12)]);
    add(&mut rt, list, &[Value::int(22)]);
    add(&mut rt, list, &[Value::int(122)]);
    let text_23 = s(&mut rt, "23");
    add(&mut rt, list, &[text_23]);
    let text_bad = s(&mut rt, "*3");
    add(&mut rt, list, &[text_bad]);

    let values = values_snapshot(&mut rt, list);
    assert!(values_equal(&rt.heap, values[0], Value::int(12)).unwrap());
    assert!(values_equal(&rt.heap, values[1], Value::int(22)).unwrap());
    assert!(values_equal(&rt.heap, values[2], Value::int(99)).unwrap());
    assert_eq!(type_name(&rt.heap, values[3]), "Число");
    assert!(values_equal(&rt.heap, values[3], Value::int(23)).unwrap());
    assert!(values_equal(&rt.heap, values[4], Value::int(0)).unwrap());
}

fn allowed_list(rt: &mut Runtime) -> Value {
    let allowed = new_list(rt);
    add(rt, allowed, &[Value::int(11)]);
    add(rt, allowed, &[Value::int(12)]);
    add(rt, allowed, &[Value::int(99)]);
    allowed
}

#[test]
fn scenario_19_available_values_without_type_description() {
    let mut rt = Runtime::new();
    let allowed = allowed_list(&mut rt);
    let list = new_list(&mut rt);
    rt.member_set(list, "ДоступныеЗначения", allowed).unwrap();
    add(&mut rt, list, &[Value::int(12)]);
    add(&mut rt, list, &[Value::int(22)]);
    let text_11 = s(&mut rt, "11");
    add(&mut rt, list, &[text_11]);

    let values = values_snapshot(&mut rt, list);
    assert_eq!(type_name(&rt.heap, values[0]), "Число");
    assert!(values_equal(&rt.heap, values[0], Value::int(12)).unwrap());
    assert_eq!(values[1], Value::undefined());
    assert_eq!(values[2], Value::undefined());
}

#[test]
fn scenario_20_available_values_with_type_description() {
    let mut rt = Runtime::new();
    let allowed = allowed_list(&mut rt);
    let description = number_two_digits_description(&mut rt);
    let list = new_list(&mut rt);
    rt.member_set(list, "ТипЗначения", description).unwrap();
    rt.member_set(list, "ДоступныеЗначения", allowed).unwrap();
    add(&mut rt, list, &[Value::int(12)]);
    add(&mut rt, list, &[Value::int(22)]);
    let text_11 = s(&mut rt, "11");
    add(&mut rt, list, &[text_11]);
    add(&mut rt, list, &[Value::int(123)]);

    let values = values_snapshot(&mut rt, list);
    assert_eq!(type_name(&rt.heap, values[0]), "Число");
    assert!(values_equal(&rt.heap, values[0], Value::int(12)).unwrap());
    assert!(values_equal(&rt.heap, values[1], Value::int(0)).unwrap());
    assert_eq!(type_name(&rt.heap, values[2]), "Число");
    assert!(values_equal(&rt.heap, values[2], Value::int(11)).unwrap());
    assert!(values_equal(&rt.heap, values[3], Value::int(99)).unwrap());
}

#[test]
fn scenario_21_list_to_string() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    add(&mut rt, list, &[Value::int(11)]);
    let dvenadcat = s(&mut rt, "двенадцать");
    add(&mut rt, list, &[Value::int(12), dvenadcat]);
    let abc = s(&mut rt, "абв");
    add(&mut rt, list, &[abc]);
    let fyv = s(&mut rt, "фыв");
    let empty = s(&mut rt, "");
    add(&mut rt, list, &[fyv, empty]);
    let probel = s(&mut rt, "пробел");
    let space = s(&mut rt, " ");
    add(&mut rt, list, &[probel, space]);
    let ytsu = s(&mut rt, "йцу");
    let ytsu_excl = s(&mut rt, "Йцу!");
    add(&mut rt, list, &[ytsu, ytsu_excl]);
    add(&mut rt, list, &[Value::undefined()]);
    let neopr = s(&mut rt, "(неопр.)");
    add(&mut rt, list, &[Value::undefined(), neopr]);

    assert_eq!(
        text(&rt, list),
        "11; двенадцать; абв; фыв;  ; Йцу!; <Пустое значение>; (неопр.)"
    );
}

#[test]
fn scenario_22_element_identifier() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    add(&mut rt, list, &[Value::int(1)]);
    add(&mut rt, list, &[Value::int(-2)]);
    add(&mut rt, list, &[Value::int(3)]);
    add(&mut rt, list, &[Value::int(-4)]);
    rt.call_method(list, "Удалить", &[Value::int(2)]).unwrap();
    add(&mut rt, list, &[Value::int(0)]);
    rt.call_method(list, "СортироватьПоЗначению", &[]).unwrap();

    let check = |rt: &mut Runtime, index: i64, expected_value: i64, expected_id: i64| {
        let elem = get(rt, list, index);
        let actual_value = elem_value(rt, elem);
        assert!(values_equal(&rt.heap, actual_value, Value::int(expected_value)).unwrap());
        let identifier = rt
            .call_method(elem, "ПолучитьИдентификатор", &[])
            .expect("ПолучитьИдентификатор");
        assert_eq!(identifier, Value::int(expected_id));
    };
    check(&mut rt, 0, -4, 3);
    check(&mut rt, 1, -2, 1);
    check(&mut rt, 2, 0, 4);
    check(&mut rt, 3, 1, 0);
}

#[test]
fn scenario_23_load_values_with_coercion() {
    let mut rt = Runtime::new();
    let description = number_two_digits_description(&mut rt);
    let list = new_list(&mut rt);
    rt.member_set(list, "ТипЗначения", description).unwrap();
    add(&mut rt, list, &[Value::int(1)]);
    let array = rt.alloc_array(vec![Value::int(12), Value::int(123)]);
    rt.call_method(list, "ЗагрузитьЗначения", &[array]).unwrap();
    assert_eq!(count(&mut rt, list), 2);
    let values = values_snapshot(&mut rt, list);
    assert!(values_equal(&rt.heap, values[0], Value::int(12)).unwrap());
    assert!(values_equal(&rt.heap, values[1], Value::int(99)).unwrap());

    let dumped = rt
        .call_method(list, "ВыгрузитьЗначения", &[])
        .expect("ВыгрузитьЗначения");
    let id = dumped.as_obj().expect("array object");
    match rt.heap.get(id).unwrap() {
        HeapObject::Array(items) => {
            assert_eq!(items.len(), 2);
            assert!(values_equal(&rt.heap, items[0], Value::int(12)).unwrap());
            assert!(values_equal(&rt.heap, items[1], Value::int(99)).unwrap());
        }
        other => panic!("expected Array, got {other:?}"),
    }
}

#[test]
fn type_labels_qualifiers_and_xml_stub() {
    let mut rt = Runtime::new();
    let number_qualifiers = rt
        .new_object("КвалификаторыЧисла", &[Value::int(2)])
        .unwrap();
    assert_eq!(type_name(&rt.heap, number_qualifiers), "КвалификаторыЧисла");
    assert_eq!(text(&rt, number_qualifiers), "КвалификаторыЧисла");
    assert_eq!(
        rt.member_get(number_qualifiers, "Разрядность").unwrap(),
        Value::int(2)
    );
    assert_eq!(
        rt.member_get(number_qualifiers, "РазрядностьДробнойЧасти")
            .unwrap(),
        Value::int(0)
    );
    assert_ne!(
        rt.member_get(number_qualifiers, "ДопустимыйЗнак").unwrap(),
        Value::undefined()
    );

    let string_qualifiers = rt
        .new_object("КвалификаторыСтроки", &[Value::int(10)])
        .unwrap();
    assert_eq!(
        type_name(&rt.heap, string_qualifiers),
        "КвалификаторыСтроки"
    );
    assert_eq!(text(&rt, string_qualifiers), "КвалификаторыСтроки");
    assert_eq!(
        rt.member_get(string_qualifiers, "Длина").unwrap(),
        Value::int(10)
    );

    let date_qualifiers = rt.new_object("КвалификаторыДаты", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, date_qualifiers), "КвалификаторыДаты");
    assert_eq!(text(&rt, date_qualifiers), "КвалификаторыДаты");

    let number_type = s(&mut rt, "Число");
    let description = rt
        .new_object(
            "ОписаниеТипов",
            &[number_type, number_qualifiers, string_qualifiers],
        )
        .unwrap();
    assert_eq!(type_name(&rt.heap, description), "ОписаниеТипов");
    assert_eq!(text(&rt, description), "ОписаниеТипов");
    assert_eq!(
        rt.member_get(description, "КвалификаторыЧисла").unwrap(),
        number_qualifiers
    );
    let string_qualifiers_prop = rt.member_get(description, "КвалификаторыСтроки").unwrap();
    assert_eq!(
        type_name(&rt.heap, string_qualifiers_prop),
        "КвалификаторыСтроки"
    );
    assert_eq!(
        rt.member_get(string_qualifiers_prop, "Длина").unwrap(),
        Value::int(0)
    );
    let date_qualifiers_prop = rt.member_get(description, "КвалификаторыДаты").unwrap();
    assert_eq!(
        type_name(&rt.heap, date_qualifiers_prop),
        "КвалификаторыДаты"
    );

    let xml = rt.new_object("ЗаписьXML", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, xml), "ЗаписьXML");
    assert_eq!(text(&rt, xml), "ЗаписьXML");
    let expected_type = rt.new_type("ЗаписьXML");
    let actual_type = rt.type_of(xml);
    assert!(values_equal(&rt.heap, expected_type, actual_type).unwrap());
}

#[test]
fn value_list_gc_traces_items_values_descriptors_and_available_values() {
    let mut rt = Runtime::new();
    let list = new_list(&mut rt);
    let payload = rt.new_object("Структура", &[]).unwrap();
    let presentation = s(&mut rt, "представление");
    let elem = add(&mut rt, list, &[payload, presentation]);
    let number_type = s(&mut rt, "Число");
    let qualifiers = rt
        .new_object("КвалификаторыЧисла", &[Value::int(2)])
        .unwrap();
    let description = rt
        .new_object("ОписаниеТипов", &[number_type, qualifiers])
        .unwrap();
    rt.member_set(list, "ТипЗначения", description).unwrap();
    let allowed = allowed_list(&mut rt);
    rt.member_set(list, "ДоступныеЗначения", allowed).unwrap();

    let freed = rt.heap.collect(&[list, number_type]);
    assert_eq!(freed, 0, "all objects reachable from list must stay alive");
    assert!(rt.heap.get(elem.as_obj().unwrap()).is_ok());
    assert!(rt.heap.get(payload.as_obj().unwrap()).is_ok());
    assert!(rt.heap.get(description.as_obj().unwrap()).is_ok());
    assert!(rt.heap.get(allowed.as_obj().unwrap()).is_ok());
    assert!(rt.heap.get(qualifiers.as_obj().unwrap()).is_ok());

    let freed = rt.heap.collect(&[]);
    assert!(freed > 0);
    assert!(rt.heap.get(list.as_obj().unwrap()).is_err());
}
