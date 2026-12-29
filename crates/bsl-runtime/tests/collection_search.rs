use bsl_runtime::*;

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn field(rt: &mut Runtime, object: Value, name: &str) -> Value {
    rt.member_get(object, name)
        .unwrap_or_else(|error| panic!("member_get {name}: {error}"))
}

fn set_field(rt: &mut Runtime, object: Value, name: &str, value: Value) {
    rt.member_set(object, name, value)
        .unwrap_or_else(|error| panic!("member_set {name}: {error}"))
}

fn call(rt: &mut Runtime, receiver: Value, name: &str, args: &[Value]) -> Value {
    rt.call_method(receiver, name, args)
        .unwrap_or_else(|error| panic!("method {name}: {error}"))
}

fn call_s(rt: &mut Runtime, receiver: Value, name: &str, arg: &str) -> Value {
    let arg = s(rt, arg);
    call(rt, receiver, name, &[arg])
}

fn new_array(rt: &mut Runtime) -> Value {
    rt.new_object("Массив", &[]).expect("Новый Массив")
}

fn new_fixed_array(rt: &mut Runtime, source: Value) -> Value {
    rt.new_object("ФиксированныйМассив", &[source])
        .expect("Новый ФиксированныйМассив")
}

fn new_structure(rt: &mut Runtime, fields: &[(&str, Value)]) -> Value {
    let mut args = Vec::new();
    let mut key_list = Vec::new();
    for (key, _) in fields {
        key_list.push(*key);
    }
    args.push(s(rt, &key_list.join(",")));
    for (_, value) in fields {
        args.push(*value);
    }
    rt.new_object("Структура", &args).expect("Новый Структура")
}

fn new_table_with_two_columns(rt: &mut Runtime) -> Value {
    let table = rt.new_object("ТаблицаЗначений", &[]).expect("table");
    let cols = field(rt, table, "Колонки");
    call_s(rt, cols, "Добавить", "Кол1");
    call_s(rt, cols, "Добавить", "Кол2");
    table
}

fn new_tree_with_two_columns(rt: &mut Runtime) -> Value {
    let tree = rt.new_object("ДеревоЗначений", &[]).expect("tree");
    let cols = field(rt, tree, "Колонки");
    call_s(rt, cols, "Добавить", "Кол1");
    call_s(rt, cols, "Добавить", "Кол2");
    tree
}

fn assert_none_found(value: Value) {
    assert_eq!(
        value,
        Value::undefined(),
        "expected Уndefined, got {}",
        value.tag() as u8
    );
}

fn list_find(rt: &mut Runtime, list: Value, needle: Value) -> Value {
    call(rt, list, "НайтиПоЗначению", &[needle])
}

#[test]
fn array_and_fixed_array_find_use_strict_typed_equality() {
    let mut rt = Runtime::new();
    let array = new_array(&mut rt);
    call(&mut rt, array, "Добавить", &[Value::int(0)]);
    call(&mut rt, array, "Добавить", &[Value::int(1)]);

    assert_none_found(call(&mut rt, array, "Найти", &[Value::bool(true)]));
    assert_none_found(call(&mut rt, array, "Найти", &[Value::bool(false)]));
    assert_eq!(
        call(&mut rt, array, "Найти", &[Value::int(1)]),
        Value::int(1)
    );
    assert_eq!(
        call(&mut rt, array, "Найти", &[Value::int(0)]),
        Value::int(0)
    );

    let fixed = new_fixed_array(&mut rt, array);
    assert_none_found(call(&mut rt, fixed, "Найти", &[Value::bool(true)]));
    assert_none_found(call(&mut rt, fixed, "Найти", &[Value::bool(false)]));
    assert_eq!(
        call(&mut rt, fixed, "Найти", &[Value::int(1)]),
        Value::int(1)
    );
    assert_eq!(
        call(&mut rt, fixed, "Найти", &[Value::int(0)]),
        Value::int(0)
    );

    let booleans = new_array(&mut rt);
    call(&mut rt, booleans, "Добавить", &[Value::bool(false)]);
    call(&mut rt, booleans, "Добавить", &[Value::bool(true)]);
    assert_none_found(call(&mut rt, booleans, "Найти", &[Value::int(1)]));
    assert_none_found(call(&mut rt, booleans, "Найти", &[Value::int(0)]));
    assert_eq!(
        call(&mut rt, booleans, "Найти", &[Value::bool(true)]),
        Value::int(1)
    );

    let fixed_booleans = new_fixed_array(&mut rt, booleans);
    assert_none_found(call(&mut rt, fixed_booleans, "Найти", &[Value::int(1)]));
    assert_none_found(call(&mut rt, fixed_booleans, "Найти", &[Value::int(0)]));
    assert_eq!(
        call(&mut rt, fixed_booleans, "Найти", &[Value::bool(false)]),
        Value::int(0)
    );
}

#[test]
fn value_list_find_by_value_is_strictly_typed() {
    let mut rt = Runtime::new();
    let numeric = rt
        .new_object("СписокЗначений", &[])
        .expect("СписокЗначений");
    call(&mut rt, numeric, "Добавить", &[Value::int(1)]);
    call(&mut rt, numeric, "Добавить", &[Value::int(0)]);
    assert_none_found(list_find(&mut rt, numeric, Value::bool(true)));
    assert_none_found(list_find(&mut rt, numeric, Value::bool(false)));
    let found = list_find(&mut rt, numeric, Value::int(1));
    assert_ne!(found, Value::undefined());
    assert_eq!(field(&mut rt, found, "Значение"), Value::int(1));

    let booleans = rt
        .new_object("СписокЗначений", &[])
        .expect("СписокЗначений");
    call(&mut rt, booleans, "Добавить", &[Value::bool(true)]);
    call(&mut rt, booleans, "Добавить", &[Value::bool(false)]);
    assert_none_found(list_find(&mut rt, booleans, Value::int(1)));
    assert_none_found(list_find(&mut rt, booleans, Value::int(0)));
    let found = list_find(&mut rt, booleans, Value::bool(false));
    assert_ne!(found, Value::undefined());
    assert_eq!(field(&mut rt, found, "Значение"), Value::bool(false));
}

#[test]
fn value_table_find_and_find_rows_are_strictly_typed() {
    let mut rt = Runtime::new();
    let numeric = new_table_with_two_columns(&mut rt);
    let row1 = call(&mut rt, numeric, "Добавить", &[]);
    let row2 = call(&mut rt, numeric, "Добавить", &[]);
    set_field(&mut rt, row1, "Кол1", Value::int(1));
    set_field(&mut rt, row1, "Кол2", Value::int(0));
    set_field(&mut rt, row2, "Кол1", Value::int(0));
    set_field(&mut rt, row2, "Кол2", Value::int(1));

    assert_none_found(call(&mut rt, numeric, "Найти", &[Value::bool(true)]));
    assert_none_found(call(&mut rt, numeric, "Найти", &[Value::bool(false)]));
    assert_eq!(call(&mut rt, numeric, "Найти", &[Value::int(1)]), row1);

    let filter = new_structure(&mut rt, &[("Кол1", Value::bool(true))]);
    let found = call(&mut rt, numeric, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(0));
    let filter = new_structure(&mut rt, &[("Кол1", Value::bool(false))]);
    let found = call(&mut rt, numeric, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(0));
    let filter = new_structure(&mut rt, &[("Кол1", Value::int(1))]);
    let found = call(&mut rt, numeric, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(1));
    assert_eq!(rt.index_get(found, Value::int(0)).unwrap(), row1);

    let booleans = new_table_with_two_columns(&mut rt);
    let row1 = call(&mut rt, booleans, "Добавить", &[]);
    let row2 = call(&mut rt, booleans, "Добавить", &[]);
    set_field(&mut rt, row1, "Кол1", Value::bool(true));
    set_field(&mut rt, row1, "Кол2", Value::bool(false));
    set_field(&mut rt, row2, "Кол1", Value::bool(false));
    set_field(&mut rt, row2, "Кол2", Value::bool(true));

    assert_none_found(call(&mut rt, booleans, "Найти", &[Value::int(1)]));
    assert_none_found(call(&mut rt, booleans, "Найти", &[Value::int(0)]));
    let filter = new_structure(&mut rt, &[("Кол1", Value::int(1))]);
    let found = call(&mut rt, booleans, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(0));
    let filter = new_structure(&mut rt, &[("Кол1", Value::int(0))]);
    let found = call(&mut rt, booleans, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(0));
    let filter = new_structure(&mut rt, &[("Кол1", Value::bool(true))]);
    let found = call(&mut rt, booleans, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(1));
}

#[test]
fn value_tree_find_and_find_rows_are_strictly_typed() {
    let mut rt = Runtime::new();
    let numeric = new_tree_with_two_columns(&mut rt);
    let rows = field(&mut rt, numeric, "Строки");
    let row1 = call(&mut rt, rows, "Добавить", &[]);
    let row2 = call(&mut rt, rows, "Добавить", &[]);
    set_field(&mut rt, row1, "Кол1", Value::int(1));
    set_field(&mut rt, row1, "Кол2", Value::int(0));
    set_field(&mut rt, row2, "Кол1", Value::int(0));
    set_field(&mut rt, row2, "Кол2", Value::int(1));

    assert_none_found(call(&mut rt, rows, "Найти", &[Value::bool(true)]));
    assert_none_found(call(&mut rt, rows, "Найти", &[Value::bool(false)]));
    assert_eq!(call(&mut rt, rows, "Найти", &[Value::int(1)]), row1);

    let filter = new_structure(&mut rt, &[("Кол1", Value::bool(true))]);
    let found = call(&mut rt, rows, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(0));
    let filter = new_structure(&mut rt, &[("Кол1", Value::bool(false))]);
    let found = call(&mut rt, rows, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(0));
    let filter = new_structure(&mut rt, &[("Кол1", Value::int(1))]);
    let found = call(&mut rt, rows, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(1));

    let booleans = new_tree_with_two_columns(&mut rt);
    let rows = field(&mut rt, booleans, "Строки");
    let row1 = call(&mut rt, rows, "Добавить", &[]);
    let row2 = call(&mut rt, rows, "Добавить", &[]);
    set_field(&mut rt, row1, "Кол1", Value::bool(true));
    set_field(&mut rt, row1, "Кол2", Value::bool(false));
    set_field(&mut rt, row2, "Кол1", Value::bool(false));
    set_field(&mut rt, row2, "Кол2", Value::bool(true));

    assert_none_found(call(&mut rt, rows, "Найти", &[Value::int(1)]));
    assert_none_found(call(&mut rt, rows, "Найти", &[Value::int(0)]));
    let filter = new_structure(&mut rt, &[("Кол1", Value::int(1))]);
    let found = call(&mut rt, rows, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(0));
    let filter = new_structure(&mut rt, &[("Кол1", Value::int(0))]);
    let found = call(&mut rt, rows, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(0));
    let filter = new_structure(&mut rt, &[("Кол1", Value::bool(true))]);
    let found = call(&mut rt, rows, "НайтиСтроки", &[filter]);
    assert_eq!(call(&mut rt, found, "Количество", &[]), Value::int(1));
}

#[test]
fn recursive_tree_find_finds_bool_only_when_column_matches() {
    let mut rt = Runtime::new();
    let tree = new_tree_with_two_columns(&mut rt);
    let rows = field(&mut rt, tree, "Строки");
    let root = call(&mut rt, rows, "Добавить", &[]);
    set_field(&mut rt, root, "Кол1", Value::int(1));
    set_field(&mut rt, root, "Кол2", Value::int(0));
    let children = field(&mut rt, root, "Строки");
    let child = call(&mut rt, children, "Добавить", &[]);
    set_field(&mut rt, child, "Кол1", Value::int(0));
    set_field(&mut rt, child, "Кол2", Value::bool(true));

    assert_none_found(call(&mut rt, rows, "Найти", &[Value::bool(true)]));
    let col = s(&mut rt, "Кол2");
    let recursive = call(
        &mut rt,
        rows,
        "Найти",
        &[Value::bool(true), col, Value::bool(true)],
    );
    assert_eq!(recursive, child);

    // Column filter must not match a value in another column.
    let col = s(&mut rt, "Кол1");
    let wrong_column = call(
        &mut rt,
        rows,
        "Найти",
        &[Value::bool(true), col, Value::bool(true)],
    );
    assert_eq!(wrong_column, Value::undefined());
}
