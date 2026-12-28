use bsl_runtime::*;

fn s(rt: &mut Runtime, value: &str) -> Value {
    rt.alloc_string(value)
}

fn count(rt: &mut Runtime, collection: Value) -> i64 {
    rt.call_method(collection, "Количество", &[])
        .expect("Количество")
        .as_int()
        .expect("Количество must be Int")
}

fn type_label(rt: &Runtime, value: Value) -> String {
    let id = value.as_obj().expect("type value is object");
    match rt.heap.get(id).expect("type heap object") {
        HeapObject::Type { name } => name.clone(),
        other => panic!("expected Type, got {other:?}"),
    }
}

fn assert_bsl(result: Result<Value, RuntimeError>, expected: &str) {
    match result {
        Err(RuntimeError::Bsl(message)) => assert_eq!(message, expected),
        other => panic!("expected Bsl({expected:?}), got {other:?}"),
    }
}

fn assert_read_only(result: Result<(), RuntimeError>) {
    match result {
        Err(RuntimeError::Bsl(message)) => {
            assert_eq!(message, "Индексированное значение доступно только для чтения")
        }
        other => panic!("expected read-only Bsl error, got {other:?}"),
    }
}

fn assert_constructor_not_found(result: Result<Value, RuntimeError>, type_name: &str) {
    match result {
        Err(RuntimeError::Bsl(message)) => assert_eq!(
            message,
            format!("Конструктор не найден ({type_name})")
        ),
        other => panic!("expected missing constructor error for {type_name}, got {other:?}"),
    }
}

macro_rules! call {
    ($rt:ident, $obj:expr, $name:expr $(, $arg:expr)* $(,)?) => {{
        let args = vec![$($arg),*];
        $rt.call_method($obj, $name, &args)
    }};
}

macro_rules! builtin {
    ($rt:ident, $name:expr $(, $arg:expr)* $(,)?) => {{
        let args = vec![$($arg),*];
        $rt.call_builtin($name, &args)
    }};
}

macro_rules! new_obj {
    ($rt:ident, $name:expr $(, $arg:expr)* $(,)?) => {{
        let args = vec![$($arg),*];
        $rt.new_object($name, &args)
    }};
}

macro_rules! index_get {
    ($rt:ident, $obj:expr, $key:expr) => {{
        let key = $key;
        $rt.index_get($obj, key)
    }};
}

macro_rules! index_set {
    ($rt:ident, $obj:expr, $key:expr, $value:expr) => {{
        let key = $key;
        let value = $value;
        $rt.index_set($obj, key, value)
    }};
}

macro_rules! member_set {
    ($rt:ident, $obj:expr, $name:expr, $value:expr) => {{
        let value = $value;
        $rt.member_set($obj, $name, value)
    }};
}

macro_rules! txt {
    ($rt:ident, $expr:expr) => {{
        let value = $expr;
        value_to_string(&$rt.heap, value).expect("value_to_string")
    }};
}

macro_rules! type_label_of {
    ($rt:ident, $expr:expr) => {{
        let value = $expr;
        type_label(&$rt, value)
    }};
}

macro_rules! same {
    ($rt:ident, $left:expr, $right:expr) => {{
        let left = $left;
        let right = $right;
        values_equal(&$rt.heap, left, right).expect("values_equal")
    }};
}

#[test]
fn fixed_collection_heap_variants_type_names_and_gc() {
    let mut rt = Runtime::new();
    let array_payload = s(&mut rt, "нагрузка");
    let source_array = rt.alloc_array(vec![array_payload]);
    let fixed_array = new_obj!(rt, "ФиксированныйМассив", source_array).unwrap();
    assert_eq!(type_name(&rt.heap, fixed_array), "ФиксированныйМассив");
    assert_eq!(txt!(rt, fixed_array), "ФиксированныйМассив");
    match rt.heap.get(fixed_array.as_obj().unwrap()).unwrap() {
        HeapObject::FixedArray(items) => assert_eq!(items, &vec![array_payload]),
        other => panic!("expected FixedArray, got {other:?}"),
    }
    let array_type = rt.type_of(fixed_array);
    assert_eq!(type_label(&rt, array_type), "ФиксированныйМассив");
    let fixed_alias = new_obj!(rt, "fixedarray", source_array).unwrap();
    assert_eq!(
        type_label_of!(rt, rt.type_of(fixed_alias)),
        "ФиксированныйМассив"
    );

    let key_text = s(&mut rt, "Ключ1");
    let value_text = s(&mut rt, "Значение1");
    let fixed_structure =
        new_obj!(rt, "ФиксированнаяСтруктура", key_text, value_text).unwrap();
    assert_eq!(
        type_name(&rt.heap, fixed_structure),
        "ФиксированнаяСтруктура"
    );
    assert_eq!(txt!(rt, fixed_structure), "ФиксированнаяСтруктура");
    match rt.heap.get(fixed_structure.as_obj().unwrap()).unwrap() {
        HeapObject::FixedStructure(fields) => {
            assert_eq!(fields.len(), 1);
            assert_eq!(fields[0].0, "Ключ1");
            assert_eq!(fields[0].1, value_text);
        }
        other => panic!("expected FixedStructure, got {other:?}"),
    }
    assert_eq!(
        type_label_of!(rt, rt.type_of(fixed_structure)),
        "ФиксированнаяСтруктура"
    );
    let fixed_structure_alias =
        new_obj!(rt, "fixedstructure", s(&mut rt, "Поле"), Value::int(1)).unwrap();
    assert_eq!(
        type_label_of!(rt, rt.type_of(fixed_structure_alias)),
        "ФиксированнаяСтруктура"
    );

    let map = new_obj!(rt, "Соответствие", ).unwrap();
    let map_key = s(&mut rt, "Ключ");
    let map_value = s(&mut rt, "Значение");
    call!(rt, map, "Вставить", map_key, map_value).unwrap();
    let fixed_map = new_obj!(rt, "ФиксированноеСоответствие", map).unwrap();
    assert_eq!(
        type_name(&rt.heap, fixed_map),
        "ФиксированноеСоответствие"
    );
    assert_eq!(txt!(rt, fixed_map), "ФиксированноеСоответствие");
    match rt.heap.get(fixed_map.as_obj().unwrap()).unwrap() {
        HeapObject::FixedMap(entries) => {
            assert_eq!(entries.len(), 1);
            assert!(same!(rt, entries[0].0, map_key));
            assert_eq!(entries[0].1, map_value);
        }
        other => panic!("expected FixedMap, got {other:?}"),
    }
    assert_eq!(
        type_label_of!(rt, rt.type_of(fixed_map)),
        "ФиксированноеСоответствие"
    );
    let fixed_map_alias = new_obj!(rt, "fixedmap", map).unwrap();
    assert_eq!(
        type_label_of!(rt, rt.type_of(fixed_map_alias)),
        "ФиксированноеСоответствие"
    );

    // GC traces values held by fixed collections.
    let mut gc_array_rt = Runtime::new();
    let payload = s(&mut gc_array_rt, "живой");
    let source = gc_array_rt.alloc_array(vec![payload]);
    let fixed = new_obj!(gc_array_rt, "ФиксированныйМассив", source).unwrap();
    assert_eq!(gc_array_rt.heap.live_count(), 3);
    assert_eq!(gc_array_rt.heap.collect(&[fixed]), 1);
    assert!(gc_array_rt.heap.get(source.as_obj().unwrap()).is_err());
    assert_eq!(
        txt!(
            gc_array_rt,
            gc_array_rt.index_get(fixed, Value::int(0)).unwrap()
        ),
        "живой"
    );
    assert_eq!(gc_array_rt.heap.collect(&[]), 2);

    let mut gc_structure_rt = Runtime::new();
    let key = s(&mut gc_structure_rt, "Поле");
    let value = s(&mut gc_structure_rt, "Значение");
    let fixed_structure =
        new_obj!(gc_structure_rt, "ФиксированнаяСтруктура", key, value).unwrap();
    assert_eq!(gc_structure_rt.heap.live_count(), 3);
    // The key string is decoded into a Rust key and is not retained; the value is.
    assert_eq!(gc_structure_rt.heap.collect(&[fixed_structure]), 1);
    assert_eq!(
        txt!(
            gc_structure_rt,
            gc_structure_rt
                .member_get(fixed_structure, "Поле")
                .unwrap()
        ),
        "Значение"
    );

    let mut gc_map_rt = Runtime::new();
    let map = new_obj!(gc_map_rt, "Соответствие", ).unwrap();
    let key = s(&mut gc_map_rt, "Ключ");
    let value = s(&mut gc_map_rt, "Значение");
    call!(gc_map_rt, map, "Вставить", key, value).unwrap();
    let fixed_map = new_obj!(gc_map_rt, "ФиксированноеСоответствие", map).unwrap();
    assert_eq!(gc_map_rt.heap.live_count(), 4);
    assert_eq!(gc_map_rt.heap.collect(&[fixed_map]), 1);
    let lookup_key = s(&mut gc_map_rt, "Ключ");
    let looked_up = call!(gc_map_rt, fixed_map, "Получить", lookup_key).unwrap();
    assert_eq!(txt!(gc_map_rt, looked_up), "Значение");
    assert_eq!(gc_map_rt.heap.collect(&[fixed_map, lookup_key]), 0);
    assert_eq!(gc_map_rt.heap.collect(&[]), 4);
}

#[test]
fn structure_constructor_keys_values_validation_and_fixed_copy() {
    let mut rt = Runtime::new();

    let structure = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Ключ1,Ключ2"),
        s(&mut rt, "Значение1"),
        s(&mut rt, "Значение2")
    )
    .unwrap();
    assert_eq!(type_name(&rt.heap, structure), "Структура");
    assert_eq!(count(&mut rt, structure), 2);
    assert_eq!(
        txt!(rt, rt.member_get(structure, "Ключ1").unwrap()),
        "Значение1"
    );
    assert_eq!(
        txt!(rt, rt.member_get(structure, "ключ2").unwrap()),
        "Значение2"
    );

    let spaced = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Ключ1, Ключ2 , Ключ3"),
        s(&mut rt, "Значение1"),
        s(&mut rt, "Значение2"),
        s(&mut rt, "Значение3")
    )
    .unwrap();
    assert_eq!(count(&mut rt, spaced), 3);
    assert_eq!(
        txt!(rt, rt.member_get(spaced, "Ключ2").unwrap()),
        "Значение2"
    );
    assert_eq!(
        txt!(rt, rt.member_get(spaced, "Ключ3").unwrap()),
        "Значение3"
    );

    // Missing and omitted values become Undefined (not Omitted).
    let defaults = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Ключ1,Ключ2,Ключ3"),
        s(&mut rt, "Значение1"),
        Value::omitted(),
        s(&mut rt, "Значение3")
    )
    .unwrap();
    assert_eq!(count(&mut rt, defaults), 3);
    assert_eq!(
        rt.member_get(defaults, "Ключ2").unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.member_get(defaults, "Ключ2").unwrap().tag(),
        ValueTag::Undefined
    );
    let only_keys = new_obj!(rt, "Структура", s(&mut rt, "Ключ1,Ключ2")).unwrap();
    assert_eq!(count(&mut rt, only_keys), 2);
    assert_eq!(
        rt.member_get(only_keys, "Ключ1").unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.member_get(only_keys, "Ключ2").unwrap(),
        Value::undefined()
    );

    // Extra values are ignored.
    let extra = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Ключ1,Ключ2"),
        s(&mut rt, "Значение1"),
        s(&mut rt, "Значение2"),
        s(&mut rt, "Значение3")
    )
    .unwrap();
    assert_eq!(count(&mut rt, extra), 2);
    assert_eq!(
        txt!(rt, rt.member_get(extra, "Ключ2").unwrap()),
        "Значение2"
    );

    // Empty key segments are skipped and values map to the remaining keys.
    let sparse = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Ключ1,,Ключ2"),
        s(&mut rt, "Значение1"),
        s(&mut rt, "Значение2"),
        s(&mut rt, "Значение3")
    )
    .unwrap();
    assert_eq!(count(&mut rt, sparse), 2);
    assert_eq!(
        txt!(rt, rt.member_get(sparse, "Ключ1").unwrap()),
        "Значение1"
    );
    assert_eq!(
        txt!(rt, rt.member_get(sparse, "Ключ2").unwrap()),
        "Значение2"
    );
    let sparse2 = new_obj!(
        rt,
        "Структура",
        s(&mut rt, " , , , Ключ1 , , , , Ключ2, "),
        Value::omitted(),
        s(&mut rt, "Значение2")
    )
    .unwrap();
    assert_eq!(count(&mut rt, sparse2), 2);
    assert_eq!(
        rt.member_get(sparse2, "Ключ1").unwrap(),
        Value::undefined()
    );
    assert_eq!(
        txt!(rt, rt.member_get(sparse2, "Ключ2").unwrap()),
        "Значение2"
    );

    // Unicode letters are valid keys.
    let unicode = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "ψ,ξ"),
        s(&mut rt, "Значение1"),
        s(&mut rt, "Значение2")
    )
    .unwrap();
    assert_eq!(count(&mut rt, unicode), 2);
    assert_eq!(
        txt!(rt, rt.member_get(unicode, "ψ").unwrap()),
        "Значение1"
    );
    assert_eq!(
        txt!(rt, rt.member_get(unicode, "ξ").unwrap()),
        "Значение2"
    );

    // Invalid keys fail the constructor.
    for invalid in ["1йКлюч, 2йКлюч", "Ключ-1", "Ключ 1", "Ключ.1"] {
        let key_text = s(&mut rt, invalid);
        let result = new_obj!(rt, "Структура", key_text, Value::int(1));
        assert!(
            matches!(result, Err(RuntimeError::Bsl(_))),
            "expected invalid key error for {invalid:?}, got {result:?}"
        );
    }

    // Mutable Structure / non-string first arguments are rejected.
    let existing = new_obj!(rt, "Структура", ).unwrap();
    let array = rt.alloc_array(vec![]);
    let map = new_obj!(rt, "Соответствие", ).unwrap();
    let int_key = Value::int(1000);
    let cases = [
        vec![existing, s(&mut rt, "Значение1")],
        vec![int_key, s(&mut rt, "Значение1")],
        vec![Value::undefined(), s(&mut rt, "Значение1")],
        vec![Value::null(), s(&mut rt, "Значение1")],
        vec![array],
        vec![map],
        vec![Value::bool(true)],
    ];
    for args in cases {
        let result = rt.new_object("Структура", &args);
        assert!(
            matches!(result, Err(RuntimeError::Bsl(_))),
            "expected constructor type error for {args:?}, got {result:?}"
        );
    }

    // Structure(FixedStructure) snapshots fields and is mutable.
    let fixed = new_obj!(
        rt,
        "ФиксированнаяСтруктура",
        s(&mut rt, "Ключ1,Ключ2"),
        s(&mut rt, "Значение1"),
        s(&mut rt, "Значение2")
    )
    .unwrap();
    let copy = new_obj!(rt, "Структура", fixed).unwrap();
    assert_eq!(type_name(&rt.heap, copy), "Структура");
    assert_eq!(count(&mut rt, copy), 2);
    assert_eq!(
        txt!(rt, rt.member_get(copy, "Ключ1").unwrap()),
        "Значение1"
    );
    assert_eq!(
        txt!(rt, rt.member_get(copy, "Ключ2").unwrap()),
        "Значение2"
    );
    member_set!(rt, copy, "Ключ1", s(&mut rt, "Новое")).unwrap();
    call!(rt, copy, "Вставить", s(&mut rt, "Ключ3"), Value::int(3)).unwrap();
    assert_eq!(count(&mut rt, copy), 3);
    assert_eq!(
        txt!(rt, rt.member_get(fixed, "Ключ1").unwrap()),
        "Значение1"
    );
    assert_eq!(count(&mut rt, fixed), 2);

    // Keyword names can be inserted and read as fields.
    let keywords = new_obj!(rt, "Структура", ).unwrap();
    let entries = [
        ("Null", Value::null()),
        ("Неопределено", Value::undefined()),
        ("Истина", Value::bool(true)),
        ("Ложь", Value::bool(false)),
        ("И", Value::int(1)),
        ("ИЛИ", Value::int(2)),
        ("НЕ", Value::int(3)),
    ];
    for (name, value) in entries {
        call!(rt, keywords, "Вставить", s(&mut rt, name), value).unwrap();
    }
    assert_eq!(count(&mut rt, keywords), 7);
    assert_eq!(rt.member_get(keywords, "Null").unwrap(), Value::null());
    assert_eq!(
        rt.member_get(keywords, "неопределено").unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.member_get(keywords, "истина").unwrap(),
        Value::bool(true)
    );
    assert_eq!(
        rt.member_get(keywords, "ЛОЖЬ").unwrap(),
        Value::bool(false)
    );
    assert_eq!(rt.member_get(keywords, "И").unwrap(), Value::int(1));
    assert_eq!(rt.member_get(keywords, "ИЛИ").unwrap(), Value::int(2));
    assert_eq!(rt.member_get(keywords, "НЕ").unwrap(), Value::int(3));
}

#[test]
fn structure_methods_members_out_params_and_refs() {
    let mut rt = Runtime::new();
    let structure = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Ключ1,Ключ2"),
        s(&mut rt, "Значение1"),
        s(&mut rt, "Значение2")
    )
    .unwrap();

    // Вставить adds and replaces case-insensitively.
    call!(
        rt,
        structure,
        "Вставить",
        s(&mut rt, "ключ1"),
        s(&mut rt, "Заменено")
    )
    .unwrap();
    assert_eq!(count(&mut rt, structure), 2);
    assert_eq!(
        txt!(rt, rt.member_get(structure, "Ключ1").unwrap()),
        "Заменено"
    );
    call!(rt, structure, "Вставить", s(&mut rt, "Ключ3"), Value::int(3)).unwrap();
    assert_eq!(count(&mut rt, structure), 3);

    // Fields take priority over method names in member_get.
    member_set!(rt, structure, "Количество", Value::int(42)).unwrap();
    assert_eq!(
        rt.member_get(structure, "Количество").unwrap(),
        Value::int(42)
    );
    assert_eq!(
        rt.member_get(structure, "количество").unwrap(),
        Value::int(42)
    );
    assert_eq!(
        call!(rt, structure, "Количество").unwrap(),
        Value::int(4)
    );
    assert!(matches!(
        rt.member_get(structure, "НетТакогоПоля"),
        Err(RuntimeError::UnknownMember(_))
    ));

    // member_set updates existing fields case-insensitively and adds new ones.
    member_set!(rt, structure, "ключ2", s(&mut rt, "Новое2")).unwrap();
    assert_eq!(
        txt!(rt, rt.member_get(structure, "Ключ2").unwrap()),
        "Новое2"
    );
    assert_eq!(count(&mut rt, structure), 4);

    // Свойство returns Bool and writes the value or Undefined to the raw ref.
    let found_key = s(&mut rt, "ключ3");
    assert_eq!(
        call!(rt, structure, "Свойство", found_key).unwrap(),
        Value::bool(true)
    );
    let missing_key = s(&mut rt, "Нет");
    assert_eq!(
        call!(rt, structure, "Свойство", missing_key).unwrap(),
        Value::bool(false)
    );
    let out_ref = Value::ref_value(rt.make_ref_cell(Value::undefined()));
    assert_eq!(
        call!(rt, structure, "Свойство", found_key, out_ref).unwrap(),
        Value::bool(true)
    );
    assert_eq!(rt.ref_get(out_ref).unwrap(), Value::int(3));
    let missing_out_ref = Value::ref_value(rt.make_ref_cell(Value::int(99)));
    assert_eq!(
        call!(
            rt,
            structure,
            "Свойство",
            missing_key,
            missing_out_ref
        )
        .unwrap(),
        Value::bool(false)
    );
    assert_eq!(
        rt.ref_get(missing_out_ref).unwrap(),
        Value::undefined()
    );
    assert!(matches!(
        call!(rt, structure, "Свойство"),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        call!(
            rt,
            structure,
            "Свойство",
            found_key,
            out_ref,
            Value::int(1)
        ),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        call!(rt, structure, "Свойство", found_key, Value::int(1)),
        Err(RuntimeError::TypeMismatch { .. })
    ));

    // Удалить is silent on missing keys and removes existing keys case-insensitively.
    call!(rt, structure, "Удалить", s(&mut rt, "ключ2")).unwrap();
    assert_eq!(count(&mut rt, structure), 3);
    assert!(matches!(
        rt.member_get(structure, "Ключ2"),
        Err(RuntimeError::UnknownMember(_))
    ));
    call!(rt, structure, "Удалить", s(&mut rt, "Отсутствует")).unwrap();
    assert_eq!(count(&mut rt, structure), 3);

    // Index get returns Undefined for missing keys; index set adds/replaces.
    assert_eq!(
        index_get!(rt, structure, s(&mut rt, "Нет")).unwrap(),
        Value::undefined()
    );
    index_set!(rt, structure, s(&mut rt, "новый"), Value::int(7)).unwrap();
    assert_eq!(rt.member_get(structure, "Новый").unwrap(), Value::int(7));
    index_set!(rt, structure, s(&mut rt, "НОВЫЙ"), Value::int(8)).unwrap();
    assert_eq!(count(&mut rt, structure), 4);
    assert_eq!(rt.member_get(structure, "новый").unwrap(), Value::int(8));

    // Member and index references read and write fields.
    let key = s(&mut rt, "Ключ1");
    let member_ref = Value::ref_value(rt.make_ref_member(structure, "ключ1"));
    assert_eq!(txt!(rt, rt.ref_get(member_ref).unwrap()), "Заменено");
    rt.ref_set(member_ref, Value::int(11)).unwrap();
    assert_eq!(rt.member_get(structure, "Ключ1").unwrap(), Value::int(11));
    let new_member_ref = Value::ref_value(rt.make_ref_member(structure, "ПоСсылке"));
    rt.ref_set(new_member_ref, Value::int(12)).unwrap();
    assert_eq!(
        rt.member_get(structure, "поссылке").unwrap(),
        Value::int(12)
    );
    let missing_member_ref = Value::ref_value(rt.make_ref_member(structure, "Нет"));
    assert!(matches!(
        rt.ref_get(missing_member_ref),
        Err(RuntimeError::UnknownMember(_))
    ));
    let index_ref = Value::ref_value(rt.make_ref_index(structure, key));
    assert_eq!(rt.ref_get(index_ref).unwrap(), Value::int(11));
    rt.ref_set(index_ref, Value::int(13)).unwrap();
    assert_eq!(rt.member_get(structure, "Ключ1").unwrap(), Value::int(13));
    let indexed_key = s(&mut rt, "Индексное");
    let new_index_ref = Value::ref_value(rt.make_ref_index(structure, indexed_key));
    rt.ref_set(new_index_ref, Value::int(14)).unwrap();
    assert_eq!(
        rt.member_get(structure, "индексное").unwrap(),
        Value::int(14)
    );

    // Очистить removes all fields.
    call!(rt, structure, "Очистить").unwrap();
    assert_eq!(count(&mut rt, structure), 0);
    assert_eq!(
        call!(rt, structure, "Свойство", key).unwrap(),
        Value::bool(false)
    );
    assert_eq!(
        call!(rt, structure, "Очистить", Value::int(1)).unwrap_err(),
        RuntimeError::TypeMismatch {
            expected: "ожидалось другое число аргументов",
            actual: "1".to_string(),
        }
    );
}

#[test]
fn fixed_structure_constructor_validation_immutability_and_methods() {
    let mut rt = Runtime::new();

    let fixed = new_obj!(
        rt,
        "ФиксированнаяСтруктура",
        s(&mut rt, "Ключ1, Ключ2"),
        s(&mut rt, "Значение1"),
        s(&mut rt, "Значение2")
    )
    .unwrap();
    assert_eq!(type_name(&rt.heap, fixed), "ФиксированнаяСтруктура");
    assert_eq!(count(&mut rt, fixed), 2);
    assert_eq!(
        txt!(rt, rt.member_get(fixed, "ключ1").unwrap()),
        "Значение1"
    );
    assert_eq!(
        txt!(rt, rt.member_get(fixed, "Ключ2").unwrap()),
        "Значение2"
    );

    let defaults = new_obj!(
        rt,
        "ФиксированнаяСтруктура",
        s(&mut rt, "Ключ1,Ключ2,Ключ3"),
        s(&mut rt, "Значение1"),
        Value::omitted()
    )
    .unwrap();
    assert_eq!(count(&mut rt, defaults), 3);
    assert_eq!(
        txt!(rt, rt.member_get(defaults, "Ключ1").unwrap()),
        "Значение1"
    );
    assert_eq!(
        rt.member_get(defaults, "Ключ2").unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.member_get(defaults, "Ключ3").unwrap(),
        Value::undefined()
    );
    assert_constructor_not_found(
        rt.new_object("ФиксированнаяСтруктура", &[]),
        "ФиксированнаяСтруктура",
    );

    // Snapshot from a mutable Structure is independent from later mutations.
    let source = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Ключ1,Ключ2"),
        s(&mut rt, "З1"),
        s(&mut rt, "З2")
    )
    .unwrap();
    let copied = new_obj!(rt, "ФиксированнаяСтруктура", source).unwrap();
    assert_eq!(count(&mut rt, copied), 2);
    member_set!(rt, source, "Ключ1", s(&mut rt, "Изменено")).unwrap();
    call!(rt, source, "Вставить", s(&mut rt, "Ключ3"), Value::int(3)).unwrap();
    assert_eq!(count(&mut rt, copied), 2);
    assert_eq!(
        txt!(rt, rt.member_get(copied, "Ключ1").unwrap()),
        "З1"
    );
    assert_eq!(
        txt!(rt, rt.member_get(copied, "Ключ2").unwrap()),
        "З2"
    );
    assert!(matches!(
        rt.member_get(copied, "Ключ3"),
        Err(RuntimeError::UnknownMember(_))
    ));

    // Constructor type validation.
    let another_fixed =
        new_obj!(rt, "ФиксированнаяСтруктура", s(&mut rt, "Ключ1"), s(&mut rt, "З1"))
            .unwrap();
    let array = rt.alloc_array(vec![]);
    let map = new_obj!(rt, "Соответствие", ).unwrap();
    let bad_args_list = [
        vec![another_fixed, s(&mut rt, "З1"), s(&mut rt, "З2")],
        vec![Value::int(1000), s(&mut rt, "З1")],
        vec![Value::undefined(), s(&mut rt, "З1")],
        vec![Value::null()],
        vec![array],
        vec![map],
        vec![Value::bool(true)],
    ];
    for args in bad_args_list {
        let result = rt.new_object("ФиксированнаяСтруктура", &args);
        assert!(
            matches!(result, Err(RuntimeError::Bsl(_))),
            "expected constructor type error, got {result:?}"
        );
    }
    let invalid_key = s(&mut rt, "1Ключ");
    assert!(matches!(
        new_obj!(rt, "ФиксированнаяСтруктура", invalid_key),
        Err(RuntimeError::Bsl(_))
    ));

    // Field reads, index reads and references work.
    assert_eq!(
        txt!(rt, index_get!(rt, fixed, s(&mut rt, "ключ2")).unwrap()),
        "Значение2"
    );
    assert_eq!(
        index_get!(rt, fixed, s(&mut rt, "Нет")).unwrap(),
        Value::undefined()
    );
    let member_ref = Value::ref_value(rt.make_ref_member(fixed, "Ключ1"));
    assert_eq!(
        txt!(rt, rt.ref_get(member_ref).unwrap()),
        "Значение1"
    );
    let missing_member_ref = Value::ref_value(rt.make_ref_member(fixed, "Нет"));
    assert!(matches!(
        rt.ref_get(missing_member_ref),
        Err(RuntimeError::UnknownMember(_))
    ));
    let fixed_key2 = s(&mut rt, "Ключ2");
    let index_ref = Value::ref_value(rt.make_ref_index(fixed, fixed_key2));
    assert_eq!(
        txt!(rt, rt.ref_get(index_ref).unwrap()),
        "Значение2"
    );
    let fixed_missing_key = s(&mut rt, "Нет");
    let missing_index_ref = Value::ref_value(rt.make_ref_index(fixed, fixed_missing_key));
    assert_eq!(rt.ref_get(missing_index_ref).unwrap(), Value::undefined());

    // Immutable field and index writes fail and leave the value unchanged.
    assert_read_only(rt.member_set(fixed, "Ключ1", Value::int(99)));
    assert_eq!(
        txt!(rt, rt.member_get(fixed, "Ключ1").unwrap()),
        "Значение1"
    );
    assert!(rt.member_set(fixed, "Новое", Value::int(1)).is_err());
    assert_eq!(count(&mut rt, fixed), 2);
    assert_read_only(index_set!(rt, fixed, s(&mut rt, "Ключ1"), Value::int(99)));
    assert_eq!(
        txt!(rt, rt.member_get(fixed, "Ключ1").unwrap()),
        "Значение1"
    );
    assert!(index_set!(rt, fixed, s(&mut rt, "Нет"), Value::int(1)).is_err());
    assert_eq!(count(&mut rt, fixed), 2);
    assert!(rt.ref_set(member_ref, Value::int(1)).is_err());
    assert!(rt.ref_set(index_ref, Value::int(1)).is_err());
    assert_eq!(
        txt!(rt, rt.member_get(fixed, "Ключ1").unwrap()),
        "Значение1"
    );

    // Свойство 1/2 args with Bool result and out param.
    let key = s(&mut rt, "ключ1");
    assert_eq!(
        call!(rt, fixed, "Свойство", key).unwrap(),
        Value::bool(true)
    );
    let missing = s(&mut rt, "Нет");
    assert_eq!(
        call!(rt, fixed, "Свойство", missing).unwrap(),
        Value::bool(false)
    );
    let out_ref = Value::ref_value(rt.make_ref_cell(Value::undefined()));
    assert_eq!(
        call!(rt, fixed, "Свойство", key, out_ref).unwrap(),
        Value::bool(true)
    );
    assert_eq!(txt!(rt, rt.ref_get(out_ref).unwrap()), "Значение1");
    let missing_out_ref = Value::ref_value(rt.make_ref_cell(Value::int(7)));
    assert_eq!(
        call!(rt, fixed, "Свойство", missing, missing_out_ref).unwrap(),
        Value::bool(false)
    );
    assert_eq!(
        rt.ref_get(missing_out_ref).unwrap(),
        Value::undefined()
    );
    assert!(matches!(
        call!(rt, fixed, "Свойство"),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        call!(rt, fixed, "Свойство", key, out_ref, Value::int(1)),
        Err(RuntimeError::TypeMismatch { .. })
    ));

    // Mutation methods are absent.
    for method in ["Вставить", "Удалить", "Очистить"] {
        assert!(
            matches!(
                rt.member_get(fixed, method),
                Err(RuntimeError::UnknownMember(_))
            ),
            "{method}"
        );
        let call_result = call!(rt, fixed, method, s(&mut rt, "К"), Value::int(1));
        assert!(
            matches!(call_result, Err(RuntimeError::UnknownMethod(_))),
            "{method}: {call_result:?}"
        );
        assert_eq!(count(&mut rt, fixed), 2);
    }
}

#[test]
fn fixed_array_snapshot_reads_immutability_and_absent_methods() {
    let mut rt = Runtime::new();
    let source = rt.alloc_array(vec![Value::int(10), Value::int(20), Value::int(30)]);
    let fixed = new_obj!(rt, "ФиксированныйМассив", source).unwrap();
    assert_eq!(type_name(&rt.heap, fixed), "ФиксированныйМассив");
    assert_eq!(count(&mut rt, fixed), 3);
    assert_eq!(
        call!(rt, fixed, "ВГраница").unwrap(),
        Value::int(2)
    );
    assert_eq!(rt.index_get(fixed, Value::int(0)).unwrap(), Value::int(10));
    assert_eq!(rt.index_get(fixed, Value::int(1)).unwrap(), Value::int(20));
    let one_decimal = rt.alloc_decimal(Decimal::parse("1.0").unwrap());
    assert_eq!(rt.index_get(fixed, one_decimal).unwrap(), Value::int(20));
    assert_eq!(rt.index_get(fixed, Value::int(2)).unwrap(), Value::int(30));
    assert!(matches!(
        rt.index_get(fixed, Value::int(3)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    assert!(matches!(
        rt.index_get(fixed, Value::int(-1)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));

    // Snapshot is independent from later source mutation/clear.
    rt.index_set(source, Value::int(0), Value::int(99))
        .unwrap();
    call!(rt, source, "Добавить", Value::int(40)).unwrap();
    assert_eq!(count(&mut rt, fixed), 3);
    assert_eq!(rt.index_get(fixed, Value::int(0)).unwrap(), Value::int(10));
    call!(rt, source, "Очистить").unwrap();
    assert_eq!(count(&mut rt, fixed), 3);

    // New Array(FixedArray) is an independent mutable copy.
    let copy = new_obj!(rt, "Массив", fixed).unwrap();
    assert_eq!(type_name(&rt.heap, copy), "Массив");
    assert_eq!(count(&mut rt, copy), 3);
    for index in 0..3 {
        assert_eq!(
            rt.index_get(copy, Value::int(index)).unwrap(),
            rt.index_get(fixed, Value::int(index)).unwrap()
        );
    }
    rt.index_set(copy, Value::int(0), Value::int(55)).unwrap();
    call!(rt, copy, "Добавить", Value::int(60)).unwrap();
    assert_eq!(count(&mut rt, copy), 4);
    assert_eq!(count(&mut rt, fixed), 3);
    assert_eq!(rt.index_get(fixed, Value::int(0)).unwrap(), Value::int(10));

    // New FixedArray(FixedArray) is another independent snapshot.
    let fixed_copy = new_obj!(rt, "ФиксированныйМассив", fixed).unwrap();
    assert_eq!(count(&mut rt, fixed_copy), 3);
    assert_eq!(
        rt.index_get(fixed_copy, Value::int(0)).unwrap(),
        Value::int(10)
    );
    assert_constructor_not_found(
        rt.new_object("ФиксированныйМассив", &[]),
        "ФиксированныйМассив",
    );
    let empty_source = rt.alloc_array(Vec::new());
    let empty = new_obj!(rt, "ФиксированныйМассив", empty_source).unwrap();
    assert_eq!(count(&mut rt, empty), 0);
    assert_eq!(
        call!(rt, empty, "ВГраница").unwrap(),
        Value::int(-1)
    );

    // Invalid constructor arguments.
    let structure = new_obj!(rt, "Структура", ).unwrap();
    let map = new_obj!(rt, "Соответствие", ).unwrap();
    let text_value = s(&mut rt, "1");
    for args in [
        vec![Value::int(2)],
        vec![Value::undefined()],
        vec![Value::null()],
        vec![Value::bool(true)],
        vec![text_value],
        vec![structure],
        vec![map],
        vec![fixed, fixed],
    ] {
        let result = rt.new_object("ФиксированныйМассив", &args);
        assert!(
            matches!(result, Err(RuntimeError::Bsl(_))),
            "expected constructor error for {args:?}, got {result:?}"
        );
    }

    // Index write is rejected with the exact read-only message.
    assert_read_only(rt.index_set(fixed, Value::int(0), Value::int(111)));
    assert_eq!(rt.index_get(fixed, Value::int(0)).unwrap(), Value::int(10));
    let index_ref = Value::ref_value(rt.make_ref_index(fixed, Value::int(1)));
    assert_eq!(rt.ref_get(index_ref).unwrap(), Value::int(20));
    assert_read_only(rt.ref_set(index_ref, Value::int(222)));
    assert_eq!(rt.index_get(fixed, Value::int(1)).unwrap(), Value::int(20));
    let bad_ref = Value::ref_value(rt.make_ref_index(fixed, Value::int(5)));
    assert!(matches!(
        rt.ref_get(bad_ref),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));

    // Mutation methods are absent.
    for method in ["Добавить", "Вставить", "Удалить", "Очистить"] {
        assert!(
            matches!(
                rt.member_get(fixed, method),
                Err(RuntimeError::UnknownMember(_))
            ),
            "{method}"
        );
        let call_result = call!(rt, fixed, method, Value::int(1), Value::int(2));
        assert!(
            matches!(call_result, Err(RuntimeError::UnknownMethod(_))),
            "{method}: {call_result:?}"
        );
        assert_eq!(count(&mut rt, fixed), 3);
    }
    assert!(matches!(
        call!(rt, fixed, "Количество", Value::int(1)),
        Err(RuntimeError::TypeMismatch { .. })
    ));
}

#[test]
fn fixed_map_snapshot_reads_missing_errors_and_immutability() {
    let mut rt = Runtime::new();
    let map = new_obj!(rt, "Соответствие", ).unwrap();
    let key = s(&mut rt, "Ключ1");
    let value = s(&mut rt, "Значение1");
    call!(rt, map, "Вставить", key, value).unwrap();
    call!(rt, map, "Вставить", Value::int(7), s(&mut rt, "семь")).unwrap();
    let fixed = new_obj!(rt, "ФиксированноеСоответствие", map).unwrap();
    assert_eq!(
        type_name(&rt.heap, fixed),
        "ФиксированноеСоответствие"
    );
    assert_eq!(count(&mut rt, fixed), 2);
    assert_eq!(
        txt!(
            rt,
            call!(rt, fixed, "Получить", s(&mut rt, "Ключ1")).unwrap()
        ),
        "Значение1"
    );
    assert_eq!(
        txt!(
            rt,
            call!(rt, fixed, "Получить", Value::int(7)).unwrap()
        ),
        "семь"
    );
    assert_eq!(
        txt!(
            rt,
            index_get!(rt, fixed, s(&mut rt, "Ключ1")).unwrap()
        ),
        "Значение1"
    );
    let missing_key = s(&mut rt, "Нет");
    assert_eq!(
        call!(rt, fixed, "Получить", missing_key).unwrap(),
        Value::undefined()
    );
    assert_bsl(
        index_get!(rt, fixed, s(&mut rt, "Нет")),
        "Значение, соответствующее ключу, не задано",
    );

    // Snapshot is independent from source Map mutations.
    index_set!(rt, map, s(&mut rt, "Ключ1"), s(&mut rt, "Изменено")).unwrap();
    call!(rt, map, "Вставить", s(&mut rt, "Ключ2"), Value::int(2)).unwrap();
    assert_eq!(count(&mut rt, fixed), 2);
    assert_eq!(
        txt!(
            rt,
            call!(rt, fixed, "Получить", s(&mut rt, "Ключ1")).unwrap()
        ),
        "Значение1"
    );
    assert_eq!(
        call!(rt, fixed, "Получить", s(&mut rt, "Ключ2")).unwrap(),
        Value::undefined()
    );

    // New Map(FixedMap) and New FixedMap(FixedMap) make independent copies.
    let mutable_copy = new_obj!(rt, "Соответствие", fixed).unwrap();
    assert_eq!(type_name(&rt.heap, mutable_copy), "Соответствие");
    assert_eq!(count(&mut rt, mutable_copy), 2);
    index_set!(rt, mutable_copy, s(&mut rt, "Ключ1"), Value::int(99)).unwrap();
    call!(
        rt,
        mutable_copy,
        "Вставить",
        s(&mut rt, "Ключ3"),
        Value::int(3)
    )
    .unwrap();
    assert_eq!(count(&mut rt, mutable_copy), 3);
    assert_eq!(
        txt!(
            rt,
            call!(rt, fixed, "Получить", s(&mut rt, "Ключ1")).unwrap()
        ),
        "Значение1"
    );
    assert_eq!(count(&mut rt, fixed), 2);

    let fixed_copy = new_obj!(rt, "ФиксированноеСоответствие", fixed).unwrap();
    assert_eq!(count(&mut rt, fixed_copy), 2);
    assert_constructor_not_found(
        rt.new_object("ФиксированноеСоответствие", &[]),
        "ФиксированноеСоответствие",
    );
    let empty_source_map = new_obj!(rt, "Соответствие", ).unwrap();
    let empty = new_obj!(rt, "ФиксированноеСоответствие", empty_source_map).unwrap();
    assert_eq!(count(&mut rt, empty), 0);
    assert_eq!(
        call!(rt, empty, "Получить", s(&mut rt, "Нет")).unwrap(),
        Value::undefined()
    );
    assert_bsl(
        index_get!(rt, empty, s(&mut rt, "Нет")),
        "Значение, соответствующее ключу, не задано",
    );

    // Constructor validation.
    let structure = new_obj!(rt, "Структура", ).unwrap();
    let array = rt.alloc_array(vec![]);
    let string_value = s(&mut rt, "Ключ");
    for args in [
        vec![Value::int(1)],
        vec![Value::undefined()],
        vec![Value::null()],
        vec![Value::bool(true)],
        vec![string_value],
        vec![structure],
        vec![array],
        vec![map, map],
    ] {
        let result = rt.new_object("ФиксированноеСоответствие", &args);
        assert!(
            matches!(result, Err(RuntimeError::Bsl(_))),
            "expected constructor error for {args:?}, got {result:?}"
        );
    }

    // Write access is rejected with exact read-only message.
    assert_read_only(index_set!(rt, fixed, s(&mut rt, "Ключ1"), Value::int(5)));
    assert_eq!(
        txt!(
            rt,
            call!(rt, fixed, "Получить", s(&mut rt, "Ключ1")).unwrap()
        ),
        "Значение1"
    );
    assert_read_only(index_set!(rt, fixed, s(&mut rt, "Новый"), Value::int(5)));
    assert_eq!(count(&mut rt, fixed), 2);
    let fixed_key1 = s(&mut rt, "Ключ1");
    let index_ref = Value::ref_value(rt.make_ref_index(fixed, fixed_key1));
    assert_eq!(
        txt!(rt, rt.ref_get(index_ref).unwrap()),
        "Значение1"
    );
    assert_read_only(rt.ref_set(index_ref, Value::int(5)));
    assert_eq!(txt!(rt, rt.ref_get(index_ref).unwrap()), "Значение1");
    let fixed_missing_map_key = s(&mut rt, "Нет");
    let missing_ref = Value::ref_value(rt.make_ref_index(fixed, fixed_missing_map_key));
    assert_bsl(
        rt.ref_get(missing_ref),
        "Значение, соответствующее ключу, не задано",
    );

    // Mutation methods are absent.
    for method in ["Вставить", "Удалить", "Очистить"] {
        assert!(
            matches!(
                rt.member_get(fixed, method),
                Err(RuntimeError::UnknownMember(_))
            ),
            "{method}"
        );
        let call_result = call!(rt, fixed, method, s(&mut rt, "К"), Value::int(1));
        assert!(
            matches!(call_result, Err(RuntimeError::UnknownMethod(_))),
            "{method}: {call_result:?}"
        );
        assert_eq!(count(&mut rt, fixed), 2);
    }
    assert!(matches!(
        rt.member_get(fixed, "Количество").unwrap().tag(),
        ValueTag::Obj
    ));
    assert!(matches!(
        rt.member_get(fixed, "Получить").unwrap().tag(),
        ValueTag::Obj
    ));
    assert!(matches!(
        call!(rt, fixed, "Получить"),
        Err(RuntimeError::InsufficientArguments(_))
    ));
}

#[test]
fn map_constructor_copy_methods_and_semantic_keys() {
    let mut rt = Runtime::new();
    let empty = new_obj!(rt, "Соответствие", ).unwrap();
    assert_eq!(count(&mut rt, empty), 0);

    let source = new_obj!(rt, "Соответствие", ).unwrap();
    let key1 = s(&mut rt, "Ключ1");
    call!(rt, source, "Вставить", key1, s(&mut rt, "Значение1")).unwrap();
    let copy = new_obj!(rt, "Соответствие", source).unwrap();
    assert_ne!(copy, source);
    assert_eq!(count(&mut rt, copy), 1);
    index_set!(rt, copy, key1, Value::int(99)).unwrap();
    assert_eq!(
        txt!(rt, call!(rt, source, "Получить", key1).unwrap()),
        "Значение1"
    );
    call!(rt, copy, "Вставить", s(&mut rt, "Ключ2"), Value::int(2)).unwrap();
    assert_eq!(count(&mut rt, copy), 2);
    assert_eq!(count(&mut rt, source), 1);

    let fixed = new_obj!(rt, "ФиксированноеСоответствие", copy).unwrap();
    let from_fixed = new_obj!(rt, "Соответствие", fixed).unwrap();
    assert_eq!(type_name(&rt.heap, from_fixed), "Соответствие");
    assert_eq!(count(&mut rt, from_fixed), 2);
    call!(rt, from_fixed, "Очистить").unwrap();
    assert_eq!(count(&mut rt, from_fixed), 0);
    assert_eq!(count(&mut rt, fixed), 2);

    // Constructor validation.
    let structure = new_obj!(rt, "Структура", ).unwrap();
    let array = rt.alloc_array(vec![]);
    let text_value = s(&mut rt, "Ключ");
    for args in [
        vec![Value::int(1)],
        vec![Value::undefined()],
        vec![Value::null()],
        vec![Value::bool(true)],
        vec![text_value],
        vec![structure],
        vec![array],
        vec![source, source],
    ] {
        let result = rt.new_object("Соответствие", &args);
        assert!(
            matches!(result, Err(RuntimeError::Bsl(_))),
            "expected constructor error for {args:?}, got {result:?}"
        );
    }

    // Mutable Map methods.
    let map = new_obj!(rt, "Соответствие", ).unwrap();
    let text_key = s(&mut rt, "Текст");
    call!(rt, map, "Вставить", text_key, Value::int(1)).unwrap();
    assert_eq!(
        index_get!(rt, map, s(&mut rt, "Текст")).unwrap(),
        Value::int(1)
    );
    assert_eq!(
        call!(rt, map, "Получить", s(&mut rt, "Текст")).unwrap(),
        Value::int(1)
    );
    index_set!(rt, map, s(&mut rt, "Новый"), Value::int(2)).unwrap();
    assert_eq!(count(&mut rt, map), 2);
    index_set!(rt, map, s(&mut rt, "Новый"), Value::int(3)).unwrap();
    assert_eq!(count(&mut rt, map), 2);
    assert_eq!(
        index_get!(rt, map, s(&mut rt, "Новый")).unwrap(),
        Value::int(3)
    );
    let missing = s(&mut rt, "Нет");
    assert_eq!(
        call!(rt, map, "Получить", missing).unwrap(),
        Value::undefined()
    );
    assert_eq!(rt.index_get(map, missing).unwrap(), Value::undefined());
    call!(rt, map, "Удалить", s(&mut rt, "Текст")).unwrap();
    assert_eq!(count(&mut rt, map), 1);
    call!(rt, map, "Удалить", s(&mut rt, "Текст")).unwrap();
    assert_eq!(count(&mut rt, map), 1);
    call!(rt, map, "Очистить").unwrap();
    assert_eq!(count(&mut rt, map), 0);

    // Semantic keys of every value kind.
    let keys = new_obj!(rt, "Соответствие", ).unwrap();
    let date1 = Value::date(100);
    let date2 = Value::date(200);
    let uuid = rt.new_uuid();
    let string_type = rt.new_type("Строка");
    let decimal = rt.alloc_decimal(Decimal::parse("3.14").unwrap());
    let entries = [
        (Value::undefined(), "Неопределено"),
        (Value::null(), "Null"),
        (Value::bool(true), "Истина"),
        (Value::bool(false), "Ложь"),
        (Value::int(42), "42"),
        (Value::int(0), "0"),
        (Value::int(-100), "-100"),
        (decimal, "3.14"),
        (s(&mut rt, "Текст"), "Текст"),
        (s(&mut rt, ""), "пустая"),
        (date1, "Дата1"),
        (date2, "Дата2"),
        (uuid, "УИД"),
        (string_type, "Тип"),
    ];
    for (key, label) in entries {
        call!(rt, keys, "Вставить", key, s(&mut rt, label)).unwrap();
    }
    assert_eq!(count(&mut rt, keys), 14);
    for (key, label) in entries {
        let looked_up = call!(rt, keys, "Получить", key).expect("Получить key");
        assert_eq!(txt!(rt, looked_up), label);
    }
    assert_eq!(
        txt!(rt, index_get!(rt, keys, s(&mut rt, "Текст")).unwrap()),
        "Текст"
    );
    let fresh_decimal = rt.alloc_decimal(Decimal::parse("3.14").unwrap());
    assert_eq!(
        txt!(rt, rt.index_get(keys, fresh_decimal).unwrap()),
        "3.14"
    );
    let fresh_type = rt.new_type("String");
    assert_eq!(
        txt!(rt, rt.index_get(keys, fresh_type).unwrap()),
        "Тип"
    );
    assert_eq!(
        txt!(rt, rt.index_get(keys, uuid).unwrap()),
        "УИД"
    );
    // Numeric cross-type lookup hits the same semantic key.
    call!(rt, keys, "Вставить", Value::int(7), s(&mut rt, "семь")).unwrap();
    let seven_decimal = rt.alloc_decimal(Decimal::parse("7.0").unwrap());
    assert_eq!(
        txt!(rt, rt.index_get(keys, seven_decimal).unwrap()),
        "семь"
    );
    assert_eq!(count(&mut rt, keys), 15);
    call!(rt, keys, "Удалить", s(&mut rt, "Текст")).unwrap();
    assert_eq!(count(&mut rt, keys), 14);
    assert_eq!(
        call!(rt, keys, "Получить", s(&mut rt, "Текст")).unwrap(),
        Value::undefined()
    );

    // Ref access on Map keys.
    let ref_map = new_obj!(rt, "Соответствие", ).unwrap();
    let map_key = s(&mut rt, "К");
    call!(rt, ref_map, "Вставить", map_key, Value::int(1)).unwrap();
    let index_ref = Value::ref_value(rt.make_ref_index(ref_map, map_key));
    assert_eq!(rt.ref_get(index_ref).unwrap(), Value::int(1));
    rt.ref_set(index_ref, Value::int(2)).unwrap();
    assert_eq!(
        call!(rt, ref_map, "Получить", map_key).unwrap(),
        Value::int(2)
    );
    let map_missing_key = s(&mut rt, "Нет");
    let missing_ref = Value::ref_value(rt.make_ref_index(ref_map, map_missing_key));
    assert_eq!(rt.ref_get(missing_ref).unwrap(), Value::undefined());
}

#[test]
fn fill_properties_copies_structure_and_fixed_structure_fields() {
    let mut rt = Runtime::new();
    let receiver = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Тест1,ТолькоПриёмник"),
        Value::int(1),
        Value::int(9)
    )
    .unwrap();
    let source = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "тест1,Новое"),
        Value::int(2),
        Value::int(3)
    )
    .unwrap();
    assert_eq!(
        builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver, source).unwrap(),
        Value::undefined()
    );
    assert_eq!(count(&mut rt, receiver), 2);
    assert_eq!(rt.member_get(receiver, "Тест1").unwrap(), Value::int(2));
    assert!(
        matches!(
            rt.member_get(receiver, "Новое"),
            Err(RuntimeError::UnknownMember(_))
        ),
        "source-only property must not be added to receiver"
    );
    assert_eq!(
        rt.member_get(receiver, "ТолькоПриёмник").unwrap(),
        Value::int(9)
    );
    assert_eq!(count(&mut rt, source), 2);

    let receiver_fixed = new_obj!(rt, "Структура", s(&mut rt, "тест1")).unwrap();
    let fixed_source = new_obj!(
        rt,
        "ФиксированнаяСтруктура",
        s(&mut rt, "тест1,тест2,тест3"),
        s(&mut rt, "тест"),
        Value::bool(true)
    )
    .unwrap();
    builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver_fixed, fixed_source).unwrap();
    assert_eq!(count(&mut rt, receiver_fixed), 1);
    assert_eq!(
        txt!(rt, rt.member_get(receiver_fixed, "тест1").unwrap()),
        "тест"
    );
    assert!(
        matches!(
            rt.member_get(receiver_fixed, "тест2"),
            Err(RuntimeError::UnknownMember(_))
        ),
        "source-only property тест2 must not be added"
    );
    assert!(!call!(rt, receiver_fixed, "Свойство", s(&mut rt, "тест3"))
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(matches!(
        rt.member_get(receiver_fixed, "тест3"),
        Err(RuntimeError::UnknownMember(_))
    ));

    // Builtin dereferences refs; case-insensitive builtin name.
    let receiver2 = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Тест1"),
        Value::int(0)
    )
    .unwrap();
    let receiver_ref = Value::ref_value(rt.make_ref_cell(receiver2));
    let source_ref = Value::ref_value(rt.make_ref_cell(source));
    builtin!(
        rt,
        "заполнитьзначениясвойств",
        receiver_ref,
        source_ref
    )
    .unwrap();
    assert_eq!(count(&mut rt, receiver2), 1);
    assert_eq!(rt.member_get(receiver2, "Тест1").unwrap(), Value::int(2));
    assert!(matches!(
        rt.member_get(receiver2, "Новое"),
        Err(RuntimeError::UnknownMember(_))
    ));

    // A receiver without matching properties still gains no source fields.
    let empty_receiver = new_obj!(rt, "Структура", ).unwrap();
    let empty_ref = Value::ref_value(rt.make_ref_cell(empty_receiver));
    let source_ref = Value::ref_value(rt.make_ref_cell(source));
    builtin!(
        rt,
        "заполнитьзначениясвойств",
        empty_ref,
        source_ref
    )
    .unwrap();
    assert_eq!(count(&mut rt, empty_receiver), 0);
    assert!(matches!(
        rt.member_get(empty_receiver, "Тест1"),
        Err(RuntimeError::UnknownMember(_))
    ));

    // Non-structure receiver/source are rejected.
    let array = rt.alloc_array(vec![]);
    let map = new_obj!(rt, "Соответствие", ).unwrap();
    let fixed_receiver =
        new_obj!(rt, "ФиксированнаяСтруктура", s(&mut rt, "Поле"), Value::int(1))
            .unwrap();
    for bad_receiver in [
        array,
        map,
        fixed_receiver,
        Value::int(1),
        Value::undefined(),
        Value::null(),
    ] {
        let result = builtin!(rt, "ЗаполнитьЗначенияСвойств", bad_receiver, source);
        assert!(result.is_err(), "receiver {bad_receiver:?}");
    }
    for bad_source in [
        array,
        map,
        Value::int(1),
        Value::undefined(),
        Value::null(),
    ] {
        let receiver_before = count(&mut rt, receiver2);
        let result = builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver2, bad_source);
        assert!(result.is_err(), "source {bad_source:?}");
        assert_eq!(count(&mut rt, receiver2), receiver_before);
    }
    let empty_array = rt.alloc_array(Vec::new());
    let fixed_array = new_obj!(rt, "ФиксированныйМассив", empty_array).unwrap();
    assert!(
        builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver2, fixed_array).is_err()
    );

    assert!(matches!(
        builtin!(rt, "ЗаполнитьЗначенияСвойств"),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver2),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        builtin!(
            rt,
            "ЗаполнитьЗначенияСвойств",
            receiver2,
            source,
            Value::int(1)
        ),
        Err(RuntimeError::TypeMismatch { .. })
    ));
}

#[test]
fn array_constructors_multidim_search_and_fixed_snapshot() {
    let mut rt = Runtime::new();
    let empty = new_obj!(rt, "Массив", ).unwrap();
    assert_eq!(count(&mut rt, empty), 0);
    assert_eq!(
        call!(rt, empty, "ВГраница").unwrap(),
        Value::int(-1)
    );

    let multidim = new_obj!(
        rt,
        "Массив",
        Value::int(2),
        Value::int(4),
        Value::int(6),
        Value::int(8)
    )
    .unwrap();
    assert_eq!(count(&mut rt, multidim), 2);
    let row0 = rt.index_get(multidim, Value::int(0)).unwrap();
    let row1 = rt.index_get(multidim, Value::int(1)).unwrap();
    assert_ne!(row0, row1);
    assert_eq!(count(&mut rt, row0), 4);
    assert_eq!(count(&mut rt, row1), 4);
    let cell00 = rt.index_get(row0, Value::int(0)).unwrap();
    let cell01 = rt.index_get(row0, Value::int(1)).unwrap();
    let cell10 = rt.index_get(row1, Value::int(0)).unwrap();
    assert_ne!(cell00, cell01);
    assert_ne!(cell00, cell10);
    assert_eq!(count(&mut rt, cell00), 6);
    assert_eq!(count(&mut rt, cell01), 6);
    let leaf000 = rt.index_get(cell00, Value::int(0)).unwrap();
    let leaf001 = rt.index_get(cell00, Value::int(1)).unwrap();
    assert_ne!(leaf000, leaf001);
    assert_eq!(count(&mut rt, leaf000), 8);
    assert_eq!(count(&mut rt, leaf001), 8);
    let leaf002 = rt.index_get(cell00, Value::int(2)).unwrap();
    let leaf102 = rt.index_get(cell10, Value::int(2)).unwrap();
    assert_eq!(count(&mut rt, leaf002), 8);
    assert_eq!(count(&mut rt, leaf102), 8);
    assert_ne!(leaf002, leaf102);
    index_set!(rt, cell01, Value::int(2), s(&mut rt, "Привет")).unwrap();
    assert_eq!(
        txt!(rt, rt.index_get(cell01, Value::int(2)).unwrap()),
        "Привет"
    );
    assert_eq!(rt.index_get(cell00, Value::int(2)).unwrap(), leaf002);
    assert_eq!(rt.index_get(cell10, Value::int(2)).unwrap(), leaf102);

    for (dimensions, number) in [
        (vec![-1, -2, -3], 1),
        (vec![2, -4], 2),
        (vec![0], 1),
        (vec![2, 0], 2),
    ] {
        let args: Vec<Value> = dimensions.iter().map(|value| Value::int(*value)).collect();
        match rt.new_object("Массив", &args) {
            Err(RuntimeError::Bsl(message)) => assert!(
                message.contains(&format!("Неверное значение аргумента номер {number}")),
                "{message}"
            ),
            other => panic!("expected dimension error, got {other:?}"),
        }
    }

    // Search is 0-based; fixed snapshots round-trip.
    let list = new_obj!(rt, "Массив", ).unwrap();
    call!(rt, list, "Добавить", s(&mut rt, "1")).unwrap();
    call!(rt, list, "Добавить", s(&mut rt, "2")).unwrap();
    call!(rt, list, "Добавить", s(&mut rt, "3")).unwrap();
    assert_eq!(
        call!(rt, list, "Найти", s(&mut rt, "1")).unwrap(),
        Value::int(0)
    );
    assert_eq!(
        call!(rt, list, "Найти", s(&mut rt, "2")).unwrap(),
        Value::int(1)
    );
    assert_eq!(
        call!(rt, list, "Найти", s(&mut rt, "9")).unwrap(),
        Value::undefined()
    );
    let fixed = new_obj!(rt, "ФиксированныйМассив", list).unwrap();
    let back = new_obj!(rt, "Массив", fixed).unwrap();
    assert_eq!(count(&mut rt, back), 3);
    assert_eq!(
        call!(rt, back, "ВГраница").unwrap(),
        Value::int(2)
    );
    for index in 0..3 {
        let expected = rt.index_get(list, Value::int(index)).unwrap();
        let actual = rt.index_get(back, Value::int(index)).unwrap();
        assert_eq!(txt!(rt, actual), txt!(rt, expected));
    }
}

#[test]
fn structure_constructor_duplicate_keys_use_last_value() {
    let mut rt = Runtime::new();

    let both_values = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "А,А"),
        Value::int(1),
        Value::int(2)
    )
    .unwrap();
    assert_eq!(count(&mut rt, both_values), 1);
    assert_eq!(rt.member_get(both_values, "А").unwrap(), Value::int(2));

    let missing_value = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "А,А"),
        Value::int(1)
    )
    .unwrap();
    assert_eq!(count(&mut rt, missing_value), 1);
    assert_eq!(
        rt.member_get(missing_value, "А").unwrap(),
        Value::undefined()
    );

    let omitted_value = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "А,А"),
        Value::int(1),
        Value::omitted()
    )
    .unwrap();
    assert_eq!(count(&mut rt, omitted_value), 1);
    assert_eq!(
        rt.member_get(omitted_value, "А").unwrap(),
        Value::undefined()
    );

    let case_insensitive = new_obj!(
        rt,
        "Структура",
        s(&mut rt, "Ключ,ключ"),
        Value::int(1),
        Value::int(3)
    )
    .unwrap();
    assert_eq!(count(&mut rt, case_insensitive), 1);
    assert_eq!(
        rt.member_get(case_insensitive, "КЛЮЧ").unwrap(),
        Value::int(3)
    );

    let fixed = new_obj!(
        rt,
        "ФиксированнаяСтруктура",
        s(&mut rt, "А,А"),
        Value::int(1),
        Value::int(2)
    )
    .unwrap();
    assert_eq!(count(&mut rt, fixed), 1);
    assert_eq!(rt.member_get(fixed, "А").unwrap(), Value::int(2));

    let fixed_missing = new_obj!(
        rt,
        "ФиксированнаяСтруктура",
        s(&mut rt, "А,А"),
        Value::int(1)
    )
    .unwrap();
    assert_eq!(count(&mut rt, fixed_missing), 1);
    assert_eq!(
        rt.member_get(fixed_missing, "А").unwrap(),
        Value::undefined()
    );
}

#[test]
fn structure_mutations_validate_keys_and_allow_keywords_and_unicode() {
    let mut rt = Runtime::new();
    let structure = new_obj!(rt, "Структура", ).unwrap();

    for invalid in ["1йКлюч", "Ключ-1", "Ключ 1", "Ключ.1"] {
        let key = s(&mut rt, invalid);
        match call!(rt, structure, "Вставить", key, Value::int(1)) {
            Err(RuntimeError::Bsl(message)) => assert!(message.contains(invalid), "{message}"),
            other => panic!("expected BSL error for Вставить {invalid:?}, got {other:?}"),
        }
        match index_set!(rt, structure, key, Value::int(1)) {
            Err(RuntimeError::Bsl(message)) => assert!(message.contains(invalid), "{message}"),
            other => panic!("expected BSL error for index set {invalid:?}, got {other:?}"),
        }
        match member_set!(rt, structure, invalid, Value::int(1)) {
            Err(RuntimeError::Bsl(message)) => assert!(message.contains(invalid), "{message}"),
            other => panic!("expected BSL error for member set {invalid:?}, got {other:?}"),
        }
        assert_eq!(
            count(&mut rt, structure),
            0,
            "invalid key {invalid:?} created a field"
        );
    }

    call!(rt, structure, "Вставить", s(&mut rt, "И"), Value::int(1)).unwrap();
    let psi = s(&mut rt, "ψ");
    index_set!(rt, structure, psi, Value::int(2)).unwrap();
    member_set!(rt, structure, "НЕ", Value::int(3)).unwrap();
    member_set!(rt, structure, "Имя", Value::int(4)).unwrap();
    assert_eq!(count(&mut rt, structure), 4);
    assert_eq!(rt.member_get(structure, "и").unwrap(), Value::int(1));
    assert_eq!(rt.index_get(structure, psi).unwrap(), Value::int(2));
    assert_eq!(rt.member_get(structure, "не").unwrap(), Value::int(3));
    assert_eq!(rt.member_get(structure, "имя").unwrap(), Value::int(4));

    let invalid_source_id = rt
        .heap
        .alloc(HeapObject::Structure(vec![(
            "1йКлюч".to_string(),
            Value::int(7),
        )]));
    let invalid_source = Value::obj(invalid_source_id);
    let receiver = new_obj!(rt, "Структура", ).unwrap();
    match builtin!(rt, "ЗаполнитьЗначенияСвойств", receiver, invalid_source) {
        Err(RuntimeError::Bsl(message)) => assert!(message.contains("1йКлюч"), "{message}"),
        other => panic!("expected BSL error from fill properties, got {other:?}"),
    }
    assert_eq!(count(&mut rt, receiver), 0);
}

#[test]
fn objects_in_collections_are_aliases_and_survive_gc_through_structure() {
    let mut rt = Runtime::new();
    let array = new_obj!(rt, "Массив").unwrap();
    let structure = new_obj!(rt, "Структура").unwrap();
    let key = s(&mut rt, "м");
    call!(rt, structure, "Вставить", key, array).unwrap();

    call!(rt, array, "Добавить", Value::int(123)).unwrap();
    let through_structure = rt.member_get(structure, "м").expect("structure value");
    assert_eq!(through_structure.as_obj(), array.as_obj());
    assert_eq!(
        rt.index_get(through_structure, Value::int(0))
            .unwrap()
            .as_int(),
        Some(123)
    );

    call!(rt, through_structure, "Добавить", Value::int(456)).unwrap();
    assert_eq!(count(&mut rt, array), 2);
    assert_eq!(
        rt.index_get(array, Value::int(1)).unwrap().as_int(),
        Some(456)
    );

    // GC must keep the array alive while only the structure references it.
    let mut gc_rt = Runtime::new();
    let holder = new_obj!(gc_rt, "Структура").unwrap();
    let object = new_obj!(gc_rt, "Массив").unwrap();
    let key = s(&mut gc_rt, "м");
    call!(gc_rt, holder, "Вставить", key, object).unwrap();
    call!(gc_rt, object, "Добавить", Value::int(42)).unwrap();
    let object_id = object.as_obj().expect("object id");
    assert_eq!(gc_rt.heap.collect(&[holder]), 1);
    let recovered = gc_rt.member_get(holder, "м").expect("holder value");
    assert_eq!(recovered.as_obj(), Some(object_id));
    assert_eq!(
        gc_rt.index_get(recovered, Value::int(0)).unwrap().as_int(),
        Some(42)
    );

    // ValueList stores the same object reference, not a copy.
    let list = new_obj!(gc_rt, "СписокЗначений").unwrap();
    let item = call!(gc_rt, list, "Добавить", recovered).expect("list add");
    let item_value = gc_rt.member_get(item, "Значение").expect("item value");
    assert_eq!(item_value.as_obj(), Some(object_id));
    call!(gc_rt, item_value, "Добавить", Value::int(99)).unwrap();
    assert_eq!(count(&mut gc_rt, recovered), 2);
}

#[test]
fn structure_keys_are_identifier_validated_and_case_insensitive() {
    let mut rt = Runtime::new();
    let structure = new_obj!(rt, "Структура", s(&mut rt, "а"), Value::int(1)).unwrap();
    member_set!(rt, structure, "А", Value::int(123)).unwrap();
    assert_eq!(count(&mut rt, structure), 1);
    assert_eq!(rt.member_get(structure, "а").unwrap().as_int(), Some(123));
    assert_eq!(rt.member_get(structure, "А").unwrap().as_int(), Some(123));
    match rt.heap.get(structure.as_obj().unwrap()).unwrap() {
        HeapObject::Structure(fields) => {
            assert_eq!(fields.len(), 1);
            assert_eq!(fields[0].0, "а");
        }
        other => panic!("expected Structure, got {other:?}"),
    }

    call!(
        rt,
        structure,
        "Вставить",
        s(&mut rt, "А"),
        Value::int(456)
    )
    .unwrap();
    assert_eq!(count(&mut rt, structure), 1);
    assert_eq!(rt.member_get(structure, "а").unwrap().as_int(), Some(456));
    let uppercase_key = s(&mut rt, "А");
    index_set!(rt, structure, uppercase_key, Value::int(789)).unwrap();
    let uppercase_key = s(&mut rt, "А");
    assert_eq!(
        index_get!(rt, structure, uppercase_key).unwrap().as_int(),
        Some(789)
    );

    call!(rt, structure, "Удалить", s(&mut rt, "А")).unwrap();
    assert_eq!(count(&mut rt, structure), 0);
    assert!(rt.member_get(structure, "а").is_err());

    let invalid_structure = new_obj!(rt, "Структура").unwrap();
    for invalid in ["1а", "а б", ""] {
        let key = s(&mut rt, invalid);
        assert!(
            call!(rt, invalid_structure, "Вставить", key, Value::int(1)).is_err(),
            "invalid structure key {invalid:?} must be rejected"
        );
    }
    for invalid in ["1а", "а б"] {
        let key = s(&mut rt, invalid);
        assert!(
            new_obj!(rt, "Структура", key).is_err(),
            "invalid constructor key {invalid:?} must be rejected"
        );
    }
}

#[test]
fn map_removals_compaction_reinsertions_and_snapshot_are_consistent() {
    let mut rt = Runtime::new();
    let map = new_obj!(rt, "Соответствие").unwrap();
    for index in 0..200 {
        let key = s(&mut rt, &format!("k{index}"));
        call!(rt, map, "Вставить", key, Value::int(index)).unwrap();
    }
    assert_eq!(count(&mut rt, map), 200);
    for index in (0..200).step_by(2) {
        call!(rt, map, "Удалить", s(&mut rt, &format!("k{index}"))).unwrap();
    }
    assert_eq!(count(&mut rt, map), 100);
    for index in 0..200 {
        let key = s(&mut rt, &format!("k{index}"));
        let value = call!(rt, map, "Получить", key).unwrap();
        if index % 2 == 0 {
            assert_eq!(value.tag(), ValueTag::Undefined, "removed key {index}");
        } else {
            assert_eq!(value.as_int(), Some(index), "live key {index}");
        }
    }
    // Reinsert removed keys and force repeated remove/insert compaction cycles.
    for index in (0..200).step_by(2) {
        let key = s(&mut rt, &format!("k{index}"));
        call!(rt, map, "Вставить", key, Value::int(index)).unwrap();
    }
    assert_eq!(count(&mut rt, map), 200);
    for index in 200..500 {
        let key = s(&mut rt, &format!("k{index}"));
        call!(rt, map, "Вставить", key, Value::int(index)).unwrap();
    }
    for index in 200..500 {
        call!(rt, map, "Удалить", s(&mut rt, &format!("k{index}"))).unwrap();
    }
    assert_eq!(count(&mut rt, map), 200);
    let fixed_map = new_obj!(rt, "ФиксированноеСоответствие", map).unwrap();
    assert_eq!(count(&mut rt, fixed_map), 200);
    call!(rt, map, "Удалить", s(&mut rt, "k1")).unwrap();
    assert_eq!(count(&mut rt, map), 199);
    assert_eq!(count(&mut rt, fixed_map), 200);
    let key = s(&mut rt, "k1");
    assert_eq!(call!(rt, fixed_map, "Получить", key).unwrap().as_int(), Some(1));
    let key = s(&mut rt, "k1");
    assert_eq!(call!(rt, map, "Получить", key).unwrap().tag(), ValueTag::Undefined);

    // Object keys are compared by identity, object values stay aliased.
    let object_key = new_obj!(rt, "Массив").unwrap();
    let other_object_key = new_obj!(rt, "Массив").unwrap();
    let payload = new_obj!(rt, "Массив").unwrap();
    call!(rt, map, "Вставить", object_key, payload).unwrap();
    call!(rt, map, "Вставить", other_object_key, Value::int(2)).unwrap();
    let stored = call!(rt, map, "Получить", object_key).unwrap();
    assert_eq!(stored.as_obj(), payload.as_obj());
    call!(rt, stored, "Добавить", Value::int(5)).unwrap();
    assert_eq!(count(&mut rt, payload), 1);
}
