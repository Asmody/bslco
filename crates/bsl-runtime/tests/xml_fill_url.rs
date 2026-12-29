use bsl_runtime::*;

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

macro_rules! call_builtin {
    ($rt:ident, $name:expr $(, $arg:expr)* $(,)?) => {{
        let args = vec![$($arg),*];
        $rt.call_builtin($name, &args)
    }};
}

macro_rules! text_of {
    ($rt:ident, $expr:expr) => {{
        let value = $expr;
        value_to_string(&$rt.heap, value).expect("value_to_string")
    }};
}

fn bsl_error(result: Result<Value, RuntimeError>) -> String {
    match result {
        Err(RuntimeError::Bsl(message)) => message,
        other => panic!("expected Bsl error, got {other:?}"),
    }
}

fn assert_bsl_err(result: Result<Value, RuntimeError>) {
    let _ = bsl_error(result);
}

fn dec(rt: &mut Runtime, literal: &str) -> Value {
    rt.alloc_decimal(Decimal::parse(literal).expect("decimal literal"))
}

fn enum_member(rt: &mut Runtime, enum_name: &str, value_name: &str) -> Value {
    let enum_type = rt
        .global_property(enum_name)
        .unwrap_or_else(|error| panic!("global {enum_name}: {error}"));
    rt.member_get(enum_type, value_name)
        .unwrap_or_else(|error| panic!("member {enum_name}.{value_name}: {error}"))
}

fn structure(rt: &mut Runtime, keys: &str, values: &[Value]) -> Value {
    let keys = s(rt, keys);
    let mut args = vec![keys];
    args.extend_from_slice(values);
    rt.new_object("Структура", &args).expect("Структура")
}

fn field(rt: &mut Runtime, object: Value, name: &str) -> Option<Value> {
    rt.member_get(object, name).ok()
}

fn new_table(rt: &mut Runtime) -> Value {
    rt.new_object("ТаблицаЗначений", &[])
        .expect("ТаблицаЗначений")
}

fn add_column(rt: &mut Runtime, table: Value, name: &str) {
    let columns = rt.member_get(table, "Колонки").expect("Колонки");
    let name = s(rt, name);
    rt.call_method(columns, "Добавить", &[name])
        .unwrap_or_else(|error| panic!("column {name:?}: {error}"));
}

fn add_row(rt: &mut Runtime, table: Value) -> Value {
    rt.call_method(table, "Добавить", &[]).expect("row")
}

fn table_with_columns(rt: &mut Runtime, names: &[&str]) -> Value {
    let table = new_table(rt);
    for name in names {
        add_column(rt, table, name);
    }
    table
}

fn new_binary_data(rt: &mut Runtime, base64: &str) -> Value {
    let input = s(rt, base64);
    call_builtin!(rt, "Base64Значение", input).expect("Base64Значение")
}

#[test]
fn xml_string_converts_supported_values_and_rejects_other_types() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let empty = s(&mut rt, "");
    let sample = s(&mut rt, "строка1");
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", empty).unwrap()),
        ""
    );
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", sample).unwrap()),
        "строка1"
    );
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "XMLСтрока", Value::bool(true)).unwrap()
        ),
        "true"
    );
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "XMLСтрока", Value::bool(false)).unwrap()
        ),
        "false"
    );
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", Value::int(100)).unwrap()),
        "100"
    );
    let decimal = dec(&mut rt, "200.8500");
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", decimal).unwrap()),
        "200.85"
    );
    let integral_decimal = dec(&mut rt, "100.0");
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "XMLСтрока", integral_decimal).unwrap()
        ),
        "100"
    );

    let date = call_builtin!(rt, "Дата", s(&mut rt, "20140101")).unwrap();
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", date).unwrap()),
        "2014-01-01T00:00:00"
    );
    let date_time = call_builtin!(rt, "Дата", s(&mut rt, "20140101122730")).unwrap();
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", date_time).unwrap()),
        "2014-01-01T12:27:30"
    );
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "XMLСтрока", Value::empty_date()).unwrap()
        ),
        "0001-01-01T00:00:00"
    );
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", Value::null()).unwrap()),
        ""
    );
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "XMLСтрока", Value::undefined()).unwrap()
        ),
        ""
    );

    let uuid_source = s(&mut rt, "ae1d6d78-c3d5-4ef0-b096-2fb4f8e4717e");
    let uuid = rt
        .new_object("УникальныйИдентификатор", &[uuid_source])
        .expect("УникальныйИдентификатор");
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", uuid).unwrap()),
        "ae1d6d78-c3d5-4ef0-b096-2fb4f8e4717e"
    );
    let upper_source = s(&mut rt, "AE1D6D78-C3D5-4EF0-B096-2FB4F8E4717E");
    let upper_uuid = rt
        .new_object("УникальныйИдентификатор", &[upper_source])
        .expect("upper UUID");
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", upper_uuid).unwrap()),
        "ae1d6d78-c3d5-4ef0-b096-2fb4f8e4717e"
    );

    let binary = new_binary_data(&mut rt, "MTIz");
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", binary).unwrap()),
        "MTIz"
    );

    let non_negative = enum_member(&mut rt, "ДопустимыйЗнак", "Неотрицательный");
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", non_negative).unwrap()),
        "Неотрицательный"
    );
    let any_sign = enum_member(&mut rt, "ДопустимыйЗнак", "Любой");
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", any_sign).unwrap()),
        "Любой"
    );
    let fixed_length = enum_member(&mut rt, "ДопустимаяДлина", "Фиксированная");
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", fixed_length).unwrap()),
        "Фиксированная"
    );
    let variable_length = enum_member(&mut rt, "ДопустимаяДлина", "Переменная");
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", variable_length).unwrap()),
        "Переменная"
    );

    let array = rt.alloc_array(vec![]);
    let fixed_array = rt
        .new_object("ФиксированныйМассив", &[array])
        .expect("ФиксированныйМассив");
    let structure = structure(&mut rt, "", &[]);
    let fixed_structure_name = s(&mut rt, "А");
    let fixed_structure = rt
        .new_object("ФиксированнаяСтруктура", &[fixed_structure_name])
        .expect("ФиксированнаяСтруктура");
    let map = rt.new_object("Соответствие", &[]).expect("Соответствие");
    let fixed_map = rt
        .new_object("ФиксированноеСоответствие", &[map])
        .expect("ФиксированноеСоответствие");
    let table = new_table(&mut rt);
    let sort_direction_enum = enum_member(&mut rt, "НаправлениеСортировки", "Возр");
    let encoding_enum = enum_member(&mut rt, "КодировкаТекста", "UTF8");
    let simple_enum = enum_member(&mut rt, "ПростоПеречисление", "Элемент1");
    let invalid_values = [
        array,
        fixed_array,
        structure,
        fixed_structure,
        map,
        fixed_map,
        table,
        sort_direction_enum,
        encoding_enum,
        simple_enum,
    ];
    for value in invalid_values {
        let result = call_builtin!(rt, "XMLСтрока", value);
        assert!(
            matches!(result, Err(RuntimeError::Bsl(_))),
            "XMLСтрока({value:?}) must fail with BSL error, got {result:?}"
        );
    }

    assert!(matches!(
        call_builtin!(rt, "XMLСтрока",),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(call_builtin!(rt, "XMLСтрока", Value::int(1), Value::int(2)).is_err());
}

#[test]
fn xml_value_parses_supported_types_and_rejects_invalid_representations() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let xml_value = |rt: &mut Runtime, type_name: &str, presentation: &str| {
        let ty = rt.new_type(type_name);
        let text = s(rt, presentation);
        call_builtin!(rt, "XMLЗначение", ty, text)
    };

    let string = xml_value(&mut rt, "Строка", "строка1").expect("Строка");
    assert_eq!(type_name(&rt.heap, string), "Строка");
    assert_eq!(text_of!(rt, string), "строка1");
    let empty_string = xml_value(&mut rt, "Строка", "").expect("empty Строка");
    assert_eq!(text_of!(rt, empty_string), "");

    let truthy = xml_value(&mut rt, "Булево", "true").expect("Булево true");
    assert_eq!(truthy.as_bool(), Some(true));
    let falsy = xml_value(&mut rt, "Булево", "false").expect("Булево false");
    assert_eq!(falsy.as_bool(), Some(false));
    for invalid in ["", "1", "yes", "истина"] {
        assert_bsl_err(xml_value(&mut rt, "Булево", invalid));
    }

    let integer = xml_value(&mut rt, "Число", "42").expect("Число integer");
    assert_eq!(integer.tag(), ValueTag::Int);
    assert_eq!(integer.as_int(), Some(42));
    let decimal = xml_value(&mut rt, "Число", "200.85").expect("Число decimal");
    assert_eq!(type_name(&rt.heap, decimal), "Число");
    assert_eq!(text_of!(rt, decimal), "200.85");
    for invalid in ["", "abc", "1.2.3"] {
        assert_bsl_err(xml_value(&mut rt, "Число", invalid));
    }

    let date_value = xml_value(&mut rt, "Дата", "2014-01-01T12:27:30").expect("Дата");
    assert_eq!(date_value.tag(), ValueTag::Date);
    assert_eq!(
        text_of!(rt, call_builtin!(rt, "XMLСтрока", date_value).unwrap()),
        "2014-01-01T12:27:30"
    );
    assert_bsl_err(xml_value(&mut rt, "Дата", "not-a-date"));
    assert_bsl_err(xml_value(&mut rt, "Дата", ""));

    let null_value = xml_value(&mut rt, "NULL", "   ").expect("NULL blank");
    assert_eq!(null_value.tag(), ValueTag::Null);
    assert_bsl_err(xml_value(&mut rt, "Null", "NULL"));
    assert_bsl_err(xml_value(&mut rt, "Null", " text "));

    let undefined = xml_value(&mut rt, "Неопределено", "  ").expect("Неопределено blank");
    assert_eq!(undefined.tag(), ValueTag::Undefined);
    assert_bsl_err(xml_value(&mut rt, "Неопределено", "NULL"));

    let uuid_text = "ae1d6d78-c3d5-4ef0-b096-2fb4f8e4717e";
    let uuid = xml_value(&mut rt, "УникальныйИдентификатор", uuid_text).expect("UUID");
    assert_eq!(type_name(&rt.heap, uuid), "УникальныйИдентификатор");
    assert_eq!(text_of!(rt, uuid), uuid_text);
    assert_bsl_err(xml_value(
        &mut rt,
        "УникальныйИдентификатор",
        "-a-e1d6d78c3d54ef0b0962fb4f8e4717e",
    ));

    let binary = xml_value(&mut rt, "ДвоичныеДанные", "MTIz").expect("BinaryData");
    assert_eq!(type_name(&rt.heap, binary), "ДвоичныеДанные");
    let binary_id = binary.as_obj().expect("binary object");
    match rt.heap.get(binary_id).expect("binary heap object") {
        HeapObject::BinaryData(state) => assert_eq!(state.data, b"123"),
        other => panic!("expected BinaryData, got {other:?}"),
    }
    assert_bsl_err(xml_value(&mut rt, "ДвоичныеДанные", "MTIz??"));

    let fixed = xml_value(&mut rt, "ДопустимаяДлина", "Fixed").expect("Fixed");
    assert_eq!(type_name(&rt.heap, fixed), "ДопустимаяДлина");
    assert_eq!(text_of!(rt, fixed), "Фиксированная");
    let expected_fixed = enum_member(&mut rt, "ДопустимаяДлина", "Фиксированная");
    assert!(values_equal(&rt.heap, fixed, expected_fixed).unwrap());
    let fixed_fresh = xml_value(&mut rt, "ДопустимаяДлина", "фиксированная").expect("fixed");
    assert_ne!(
        fixed.as_obj(),
        fixed_fresh.as_obj(),
        "each XMLЗначение enum result must be a fresh EnumValue"
    );
    let variable = xml_value(&mut rt, "ДопустимаяДлина", "Variable").expect("Variable");
    assert_eq!(text_of!(rt, variable), "Переменная");
    let expected_variable = enum_member(&mut rt, "ДопустимаяДлина", "Переменная");
    assert!(values_equal(&rt.heap, variable, expected_variable).unwrap());

    let non_negative = xml_value(&mut rt, "ДопустимыйЗнак", "Nonnegative").expect("Nonnegative");
    assert_eq!(text_of!(rt, non_negative), "Неотрицательный");
    let expected_non_negative = enum_member(&mut rt, "ДопустимыйЗнак", "Неотрицательный");
    assert!(values_equal(&rt.heap, non_negative, expected_non_negative).unwrap());
    let any_sign = xml_value(&mut rt, "ДопустимыйЗнак", "Any").expect("Any");
    assert_eq!(text_of!(rt, any_sign), "Любой");
    let russian_any = xml_value(&mut rt, "ДопустимыйЗнак", "любой").expect("любой");
    assert_eq!(text_of!(rt, russian_any), "Любой");

    assert_bsl_err(xml_value(&mut rt, "ДопустимаяДлина", "Возр"));
    assert_bsl_err(xml_value(&mut rt, "НаправлениеСортировки", "Возр"));
    assert_bsl_err(xml_value(&mut rt, "ПростоПеречисление", "Элемент1"));
    assert_bsl_err(xml_value(&mut rt, "Массив", "x"));

    let not_type = s(&mut rt, "Строка");
    let text_arg = s(&mut rt, "abc");
    assert_bsl_err(call_builtin!(rt, "XMLЗначение", not_type, text_arg));
    let int_type = Value::int(1);
    assert_bsl_err(call_builtin!(rt, "XMLЗначение", int_type, text_arg));
    let string_type = rt.new_type("Строка");
    assert_bsl_err(call_builtin!(rt, "XMLЗначение", string_type, Value::int(5)));

    assert!(matches!(
        call_builtin!(rt, "XMLЗначение",),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        call_builtin!(rt, "XMLЗначение", string_type),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(call_builtin!(rt, "XMLЗначение", string_type, text_arg, text_arg).is_err());
}

#[test]
fn standard_globals_install_new_enums_and_sort_direction() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    for (enum_name, expected_values) in [
        ("ДопустимаяДлина", vec!["Переменная", "Фиксированная"]),
        (
            "СпособКодированияСтроки",
            vec!["КодировкаURL", "URLВКодировкеURL"],
        ),
        (
            "ИспользованиеByteOrderMark",
            vec!["Использовать", "НеИспользовать"],
        ),
        ("НаправлениеСортировки", vec!["Возр", "Убыв"]),
    ] {
        let enum_type = rt
            .global_property(enum_name)
            .unwrap_or_else(|error| panic!("missing global {enum_name}: {error}"));
        assert_eq!(type_name(&rt.heap, enum_type), enum_name);
        let id = enum_type.as_obj().expect("enum type object");
        match rt.heap.get(id).expect("enum type heap object") {
            HeapObject::EnumType { name, values } => {
                assert_eq!(name, enum_name);
                assert_eq!(values, &expected_values, "enum {enum_name} values");
            }
            other => panic!("expected EnumType for {enum_name}, got {other:?}"),
        }
        for value_name in expected_values {
            let member = enum_member(&mut rt, enum_name, value_name);
            assert_eq!(type_name(&rt.heap, member), enum_name);
            assert_eq!(text_of!(rt, member), value_name);
            let member_id = member.as_obj().expect("enum value object");
            match rt.heap.get(member_id).expect("enum value heap object") {
                HeapObject::EnumValue {
                    enum_name: stored_enum,
                    value_name: stored_value,
                } => {
                    assert_eq!(stored_enum, enum_name);
                    assert_eq!(stored_value, value_name);
                }
                other => panic!("expected EnumValue for {enum_name}.{value_name}, got {other:?}"),
            }
        }
    }

    let direction = rt.global_property("НаправлениеСортировки").unwrap();
    assert_eq!(type_name(&rt.heap, direction), "НаправлениеСортировки");
    let descending = enum_member(&mut rt, "НаправлениеСортировки", "Убыв");
    let ascending = enum_member(&mut rt, "НаправлениеСортировки", "Возр");
    assert_ne!(descending.tag(), ValueTag::Int);

    let list = rt
        .new_object("СписокЗначений", &[])
        .expect("СписокЗначений");
    for value in [2, 3, 1] {
        rt.call_method(list, "Добавить", &[Value::int(value)])
            .unwrap();
    }
    rt.call_method(list, "СортироватьПоЗначению", &[descending.clone()])
        .unwrap();
    assert_eq!(list_values(&mut rt, list), vec![3, 2, 1]);

    rt.call_method(list, "СортироватьПоЗначению", &[ascending.clone()])
        .unwrap();
    assert_eq!(list_values(&mut rt, list), vec![1, 2, 3]);

    // Legacy numeric, string and Undefined direction inputs keep working.
    for (direction_arg, expected) in [
        (Value::int(1), vec![3, 2, 1]),
        (Value::int(0), vec![1, 2, 3]),
        (dec(&mut rt, "1"), vec![3, 2, 1]),
        (dec(&mut rt, "0"), vec![1, 2, 3]),
        (s(&mut rt, "Убыв"), vec![3, 2, 1]),
        (s(&mut rt, "возр"), vec![1, 2, 3]),
        (Value::undefined(), vec![1, 2, 3]),
    ] {
        rt.call_method(list, "СортироватьПоЗначению", &[direction_arg])
            .unwrap();
        assert_eq!(list_values(&mut rt, list), expected);
    }
    assert!(rt
        .call_method(list, "СортироватьПоЗначению", &[Value::bool(true)])
        .is_err());
}

fn list_values(rt: &mut Runtime, list: Value) -> Vec<i64> {
    let count = rt
        .call_method(list, "Количество", &[])
        .unwrap()
        .as_int()
        .unwrap();
    let mut out = Vec::new();
    for index in 0..count {
        let item = rt.index_get(list, Value::int(index)).unwrap();
        let value = rt.member_get(item, "Значение").unwrap();
        out.push(value.as_int().unwrap());
    }
    out
}

#[test]
fn fill_properties_reference_cases_and_errors() {
    let mut rt = Runtime::new();

    // 1. Matching properties.
    let surname = s(&mut rt, "Иванов");
    let first_name = s(&mut rt, "Иван");
    let patronymic = s(&mut rt, "Иванович");
    let source = structure(
        &mut rt,
        "Фамилия,Имя,Отчество",
        &[surname, first_name, patronymic],
    );
    let receiver = structure(&mut rt, "Фамилия,Имя,Отчество", &[]);
    let result = call_builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver, source).unwrap();
    assert_eq!(result, Value::undefined());
    for (name, expected) in [
        ("Фамилия", "Иванов"),
        ("Имя", "Иван"),
        ("Отчество", "Иванович"),
    ] {
        assert_eq!(
            text_of!(rt, field(&mut rt, receiver, name).expect(name)),
            expected
        );
    }

    // 2. Differing properties: source-only properties are not added.
    let receiver = structure(&mut rt, "Фамилия,Имя", &[]);
    call_builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver, source).unwrap();
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Фамилия").unwrap()),
        "Иванов"
    );
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Имя").unwrap()),
        "Иван"
    );
    assert!(
        field(&mut rt, receiver, "Отчество").is_none(),
        "source-only property must not be added to receiver"
    );

    // 3. Explicit list.
    let receiver = structure(&mut rt, "Фамилия,Имя,Отчество", &[]);
    let only_two = s(&mut rt, "Фамилия,Имя");
    call_builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver, source, only_two).unwrap();
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Фамилия").unwrap()),
        "Иванов"
    );
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Имя").unwrap()),
        "Иван"
    );
    assert_eq!(
        field(&mut rt, receiver, "Отчество").unwrap(),
        Value::undefined()
    );

    // 4. Exclusions with omitted/undefined/null 3rd argument.
    for omitted_third in [Value::omitted(), Value::undefined(), Value::null()] {
        let receiver = structure(&mut rt, "Фамилия,Имя,Отчество", &[]);
        let exclusions = s(&mut rt, "Фамилия,Имя");
        call_builtin!(
            rt,
            "ЗаполнитьЗначенияСвойств",
            receiver,
            source,
            omitted_third,
            exclusions
        )
        .unwrap();
        assert_eq!(
            field(&mut rt, receiver, "Фамилия").unwrap(),
            Value::undefined()
        );
        assert_eq!(field(&mut rt, receiver, "Имя").unwrap(), Value::undefined());
        assert_eq!(
            text_of!(rt, field(&mut rt, receiver, "Отчество").unwrap()),
            "Иванович"
        );
    }

    // 5. Explicit list ignores exclusions.
    let receiver = structure(&mut rt, "Фамилия,Имя,Отчество", &[]);
    let explicit = s(&mut rt, "Фамилия,Имя");
    let exclusions = s(&mut rt, "Имя");
    call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver,
        source,
        explicit,
        exclusions
    )
    .unwrap();
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Фамилия").unwrap()),
        "Иванов"
    );
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Имя").unwrap()),
        "Иван"
    );
    assert_eq!(
        field(&mut rt, receiver, "Отчество").unwrap(),
        Value::undefined()
    );

    // 6. Missing explicit property is an error.
    let receiver = structure(&mut rt, "Фамилия,Имя", &[]);
    let missing = s(&mut rt, "НетТакогоСвойства");
    assert_bsl_err(call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver,
        source,
        missing
    ));

    // 7. Missing explicit property still errors with an exclusion list.
    let receiver = structure(&mut rt, "Фамилия,Имя", &[]);
    let missing = s(&mut rt, "НетТакогоСвойства");
    let missing_exclusion = s(&mut rt, "НетТакогоСвойства");
    assert_bsl_err(call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver,
        source,
        missing,
        missing_exclusion
    ));

    // 8. Unknown exclusion without explicit list is ignored.
    let receiver = structure(&mut rt, "Фамилия,Имя,Отчество", &[]);
    let unknown = s(&mut rt, "Несуществующее");
    call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver,
        source,
        Value::omitted(),
        unknown
    )
    .unwrap();
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Фамилия").unwrap()),
        "Иванов"
    );
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Имя").unwrap()),
        "Иван"
    );
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Отчество").unwrap()),
        "Иванович"
    );

    // 9. Explicit list with unknown exclusion: exclusion ignored.
    let receiver = structure(&mut rt, "Фамилия,Имя,Отчество", &[]);
    let explicit = s(&mut rt, "Фамилия,Имя");
    let unknown = s(&mut rt, "Несуществующее");
    call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver,
        source,
        explicit,
        unknown
    )
    .unwrap();
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Фамилия").unwrap()),
        "Иванов"
    );
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "Имя").unwrap()),
        "Иван"
    );
    assert_eq!(
        field(&mut rt, receiver, "Отчество").unwrap(),
        Value::undefined()
    );

    // 10-11. Invalid optional argument types (including Bool) are rejected.
    let receiver = structure(&mut rt, "Нет", &[]);
    let bang = s(&mut rt, "!");
    let source = structure(&mut rt, "Нет", &[bang]);
    assert!(matches!(
        call_builtin!(
            rt,
            "ЗаполнитьЗначенияСвойств",
            receiver,
            source,
            Value::bool(false)
        ),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        call_builtin!(
            rt,
            "ЗаполнитьЗначенияСвойств",
            receiver,
            source,
            Value::omitted(),
            Value::bool(false)
        ),
        Err(RuntimeError::TypeMismatch { .. })
    ));

    // Explicit property missing in source only / receiver only errors.
    let receiver = structure(&mut rt, "Есть", &[]);
    let source = structure(&mut rt, "Другое", &[Value::int(1)]);
    let name = s(&mut rt, "Есть");
    assert_bsl_err(call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver,
        source,
        name
    ));
    let receiver = structure(&mut rt, "Другое", &[]);
    let source = structure(&mut rt, "Есть", &[Value::int(1)]);
    let name = s(&mut rt, "Есть");
    assert_bsl_err(call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver,
        source,
        name
    ));

    // Fixed receiver cannot be filled; empty receiver stays empty.
    let fixed_receiver_name = s(&mut rt, "Фамилия");
    let fixed_receiver = rt
        .new_object("ФиксированнаяСтруктура", &[fixed_receiver_name])
        .expect("ФиксированнаяСтруктура");
    assert!(call_builtin!(rt, "ЗаполнитьЗначенияСвойств", fixed_receiver, source).is_err());
    let empty_receiver = structure(&mut rt, "", &[]);
    let result = call_builtin!(rt, "ЗаполнитьЗначенияСвойств", empty_receiver, source).unwrap();
    assert_eq!(result, Value::undefined());
    assert_eq!(
        rt.call_method(empty_receiver, "Количество", &[])
            .unwrap()
            .as_int(),
        Some(0)
    );

    // Invalid source keys are validated even when nothing would be copied.
    let invalid_source_id = rt.heap.alloc(HeapObject::Structure(vec![
        ("1йКлюч".to_string(), Value::int(7)),
        ("Есть".to_string(), Value::int(1)),
    ]));
    let invalid_source = Value::obj(invalid_source_id);
    let receiver = structure(&mut rt, "Есть", &[]);
    let excluded = s(&mut rt, "Есть");
    match call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver,
        invalid_source,
        Value::omitted(),
        excluded
    ) {
        Err(RuntimeError::Bsl(message)) => assert!(message.contains("1йКлюч"), "{message}"),
        other => panic!("expected invalid key error, got {other:?}"),
    }

    // Arity validation.
    assert!(matches!(
        call_builtin!(rt, "ЗаполнитьЗначенияСвойств",),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        call_builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver,
        source,
        Value::omitted(),
        Value::omitted(),
        Value::omitted()
    )
    .is_err());
}

#[test]
fn fill_properties_supports_table_rows_and_structure_sources() {
    let mut rt = Runtime::new();

    // 12. TableRow receiver and TableRow source via table columns/cells.
    let source_table = table_with_columns(&mut rt, &["Имя", "Фамилия", "Лишнее"]);
    let source_row = add_row(&mut rt, source_table);
    let ivan = s(&mut rt, "Иван");
    rt.member_set(source_row, "Имя", ivan).unwrap();
    let ivanov = s(&mut rt, "Иванов");
    rt.member_set(source_row, "Фамилия", ivanov).unwrap();
    let extra = s(&mut rt, "x");
    rt.member_set(source_row, "Лишнее", extra).unwrap();

    let receiver_table = table_with_columns(&mut rt, &["Имя", "Фамилия"]);
    let receiver_row = add_row(&mut rt, receiver_table);
    let result = call_builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver_row, source_row).unwrap();
    assert_eq!(result, Value::undefined());
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver_row, "Имя").unwrap()),
        "Иван"
    );
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver_row, "Фамилия").unwrap()),
        "Иванов"
    );
    assert!(field(&mut rt, receiver_row, "Лишнее").is_none());

    // Explicit list on TableRow: only requested columns copied.
    let receiver_row2 = add_row(&mut rt, receiver_table);
    let only_name = s(&mut rt, "имя");
    call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver_row2,
        source_row,
        only_name
    )
    .unwrap();
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver_row2, "Имя").unwrap()),
        "Иван"
    );
    assert_eq!(
        field(&mut rt, receiver_row2, "Фамилия").unwrap(),
        Value::undefined()
    );

    // TableRow source into mutable Structure receiver.
    let receiver_structure = structure(&mut rt, "Имя,Фамилия", &[]);
    call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver_structure,
        source_row
    )
    .unwrap();
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver_structure, "Имя").unwrap()),
        "Иван"
    );
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver_structure, "Фамилия").unwrap()),
        "Иванов"
    );
    assert!(field(&mut rt, receiver_structure, "Лишнее").is_none());

    // Structure source into TableRow receiver.
    let petr = s(&mut rt, "Петр");
    let petrov = s(&mut rt, "Петров");
    let source_structure = structure(&mut rt, "Имя,Фамилия", &[petr, petrov]);
    let receiver_row3 = add_row(&mut rt, receiver_table);
    call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver_row3,
        source_structure
    )
    .unwrap();
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver_row3, "Имя").unwrap()),
        "Петр"
    );
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver_row3, "Фамилия").unwrap()),
        "Петров"
    );

    // Missing requested TableRow column errors.
    let missing = s(&mut rt, "НетКолонки");
    assert!(call_builtin!(
        rt,
        "ЗаполнитьЗначенияСвойств",
        receiver_row3,
        source_structure,
        missing
    )
    .is_err());

    // FixedStructure source with matching fields copies intersection only.
    let fixed_keys = s(&mut rt, "тест1,тест2,тест3");
    let fixed_value = s(&mut rt, "тест");
    let fixed_source = rt
        .new_object(
            "ФиксированнаяСтруктура",
            &[fixed_keys, fixed_value, Value::bool(true)],
        )
        .expect("ФиксированнаяСтруктура");
    let receiver = structure(&mut rt, "тест1", &[]);
    call_builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver, fixed_source).unwrap();
    assert_eq!(
        text_of!(rt, field(&mut rt, receiver, "тест1").unwrap()),
        "тест"
    );
    assert!(field(&mut rt, receiver, "тест2").is_none());
    assert!(field(&mut rt, receiver, "тест3").is_none());
}

#[test]
fn url_encode_and_decode_exact_vectors() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let standard = enum_member(&mut rt, "СпособКодированияСтроки", "КодировкаURL");
    let in_url = enum_member(&mut rt, "СпособКодированияСтроки", "URLВКодировкеURL");

    let input = s(&mut rt, "%1Script рулит!%");
    let encoded = call_builtin!(rt, "КодироватьСтроку", input, standard.clone()).unwrap();
    assert_eq!(
        text_of!(rt, encoded),
        "%251Script%20%D1%80%D1%83%D0%BB%D0%B8%D1%82%21%25"
    );
    let encoded_in_url = call_builtin!(rt, "КодироватьСтроку", input, in_url.clone()).unwrap();
    assert_eq!(
        text_of!(rt, encoded_in_url),
        "%1Script%20%D1%80%D1%83%D0%BB%D0%B8%D1%82!%"
    );

    let unreserved = s(&mut rt, "AZaz09-_.~");
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "КодироватьСтроку", unreserved, standard.clone()).unwrap()
        ),
        "AZaz09-_.~"
    );
    let special = s(&mut rt, " !'()*%+/\\");
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "КодироватьСтроку", special, standard.clone()).unwrap()
        ),
        "%20%21%27%28%29%2A%25%2B%2F%5C"
    );
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "КодироватьСтроку", special, in_url.clone()).unwrap()
        ),
        "%20!'()*%%2B%2F%5C"
    );
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "КодироватьСтроку", s(&mut rt, ""), standard.clone()).unwrap()
        ),
        ""
    );
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(rt, "КодироватьСтроку", s(&mut rt, "\0"), standard.clone()).unwrap()
        ),
        "%00"
    );

    let decoded = call_builtin!(
        rt,
        "РаскодироватьСтроку",
        s(&mut rt, "%251Script%20%D1%80%D1%83%D0%BB%D0%B8%D1%82%21%25"),
        standard.clone()
    )
    .unwrap();
    assert_eq!(text_of!(rt, decoded), "%1Script рулит!%");
    let decoded_in_url = call_builtin!(
        rt,
        "РаскодироватьСтроку",
        s(&mut rt, "%1Script%20%D1%80%D1%83%D0%BB%D0%B8%D1%82!%"),
        in_url.clone(),
    )
    .unwrap();
    assert_eq!(text_of!(rt, decoded_in_url), "%1Script рулит!%");
    let lower_hex = call_builtin!(
        rt,
        "РаскодироватьСтроку",
        s(&mut rt, "%d1%80"),
        standard.clone()
    )
    .unwrap();
    assert_eq!(text_of!(rt, lower_hex), "р");

    // Malformed or incomplete percent sequences pass through literally.
    for source in ["%1S", "abc%", "%", "%ZZ", "%2", "%2G", "100%"] {
        let value = call_builtin!(
            rt,
            "РаскодироватьСтроку",
            s(&mut rt, source),
            standard.clone()
        )
        .unwrap();
        assert_eq!(text_of!(rt, value), source, "malformed percent {source:?}");
    }
    assert_eq!(
        text_of!(
            rt,
            call_builtin!(
                rt,
                "РаскодироватьСтроку",
                s(&mut rt, "%41%2f"),
                standard.clone()
            )
            .unwrap()
        ),
        "A/"
    );
    let invalid_utf8 = call_builtin!(
        rt,
        "РаскодироватьСтроку",
        s(&mut rt, "%FF"),
        standard.clone()
    )
    .unwrap();
    assert_eq!(text_of!(rt, invalid_utf8), "\u{FFFD}");
    let incomplete_utf8 = call_builtin!(
        rt,
        "РаскодироватьСтроку",
        s(&mut rt, "%D0"),
        standard.clone()
    )
    .unwrap();
    assert_eq!(text_of!(rt, incomplete_utf8), "\u{FFFD}");

    // Undefined and Null decode to an empty string.
    for empty in [Value::undefined(), Value::null()] {
        let value = call_builtin!(rt, "РаскодироватьСтроку", empty, standard.clone()).unwrap();
        assert_eq!(type_name(&rt.heap, value), "Строка");
        assert_eq!(text_of!(rt, value), "");
    }

    // Invalid enum/type arguments are BSL errors.
    assert_bsl_err(call_builtin!(
        rt,
        "КодироватьСтроку",
        Value::int(1),
        standard.clone()
    ));
    assert_bsl_err(call_builtin!(
        rt,
        "КодироватьСтроку",
        s(&mut rt, "x"),
        Value::int(1)
    ));
    assert_bsl_err(call_builtin!(
        rt,
        "КодироватьСтроку",
        s(&mut rt, "x"),
        s(&mut rt, "КодировкаURL")
    ));
    assert_bsl_err(call_builtin!(
        rt,
        "КодироватьСтроку",
        s(&mut rt, "x"),
        enum_member(&mut rt, "НаправлениеСортировки", "Возр"),
    ));
    assert_bsl_err(call_builtin!(
        rt,
        "КодироватьСтроку",
        Value::undefined(),
        standard.clone()
    ));
    assert_bsl_err(call_builtin!(
        rt,
        "РаскодироватьСтроку",
        Value::int(1),
        standard.clone()
    ));
    assert_bsl_err(call_builtin!(
        rt,
        "РаскодироватьСтроку",
        s(&mut rt, "x"),
        Value::int(1)
    ));
    assert_bsl_err(call_builtin!(
        rt,
        "РаскодироватьСтроку",
        s(&mut rt, "x"),
        enum_member(&mut rt, "НаправлениеСортировки", "Возр"),
    ));

    assert!(call_builtin!(rt, "КодироватьСтроку",).is_err());
    assert!(call_builtin!(
        rt,
        "КодироватьСтроку",
        s(&mut rt, "x"),
        standard.clone(),
        standard.clone()
    )
    .is_err());
    assert!(call_builtin!(rt, "РаскодироватьСтроку",).is_err());
    assert!(call_builtin!(
        rt,
        "РаскодироватьСтроку",
        s(&mut rt, "x"),
        standard.clone(),
        standard.clone()
    )
    .is_err());
}
