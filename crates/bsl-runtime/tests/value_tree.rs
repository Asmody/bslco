use bsl_runtime::*;

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn new_tree(rt: &mut Runtime) -> Value {
    rt.new_object("ДеревоЗначений", &[])
        .expect("Новый ДеревоЗначений")
}

fn new_desc(rt: &mut Runtime, types: &str) -> Value {
    let arg = s(rt, types);
    rt.new_object("ОписаниеТипов", &[arg])
        .expect("ОписаниеТипов")
}

fn field(rt: &mut Runtime, object: Value, name: &str) -> Value {
    rt.member_get(object, name)
        .unwrap_or_else(|error| panic!("member_get {name}: {error}"))
}

fn field_result(
    rt: &mut Runtime,
    object: Value,
    name: &str,
) -> Result<Value, RuntimeError> {
    rt.member_get(object, name)
}

fn set_field(rt: &mut Runtime, object: Value, name: &str, value: Value) {
    rt.member_set(object, name, value)
        .unwrap_or_else(|error| panic!("member_set {name}: {error}"));
}

fn set_field_s(rt: &mut Runtime, object: Value, name: &str, text: &str) {
    let value = s(rt, text);
    set_field(rt, object, name, value);
}

fn set_field_result(
    rt: &mut Runtime,
    object: Value,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    rt.member_set(object, name, value)
}

fn call(rt: &mut Runtime, receiver: Value, name: &str, args: &[Value]) -> Value {
    rt.call_method(receiver, name, args)
        .unwrap_or_else(|error| panic!("method {name}: {error}"))
}

fn call_result(
    rt: &mut Runtime,
    receiver: Value,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    rt.call_method(receiver, name, args)
}

fn call_s(rt: &mut Runtime, receiver: Value, name: &str, arg: &str) -> Value {
    let arg = s(rt, arg);
    call(rt, receiver, name, &[arg])
}

fn int_value(rt: &mut Runtime, receiver: Value, name: &str, args: &[Value]) -> i64 {
    let value = call(rt, receiver, name, args);
    value.as_int().unwrap_or_else(|| {
        panic!(
            "{name} must return Int, got {}",
            value_to_string(&rt.heap, value).unwrap_or_default()
        )
    })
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

fn assert_bsl_error(result: Result<Value, RuntimeError>) -> String {
    match result {
        Err(RuntimeError::Bsl(message)) => message,
        other => panic!("expected Bsl error, got {other:?}"),
    }
}

fn assert_bsl_error_unit(result: Result<(), RuntimeError>) {
    match result {
        Err(RuntimeError::Bsl(_)) => {}
        other => panic!("expected Bsl error, got {other:?}"),
    }
}

fn columns(rt: &mut Runtime, tree: Value) -> Value {
    field(rt, tree, "Колонки")
}

fn rows(rt: &mut Runtime, tree: Value) -> Value {
    field(rt, tree, "Строки")
}

fn row_rows(rt: &mut Runtime, row: Value) -> Value {
    field(rt, row, "Строки")
}

fn add_column(rt: &mut Runtime, tree: Value, name: &str) -> Value {
    let cols = columns(rt, tree);
    call_s(rt, cols, "Добавить", name)
}

fn add_typed_column(rt: &mut Runtime, tree: Value, name: &str, desc: Value) -> Value {
    let cols = columns(rt, tree);
    let name = s(rt, name);
    call(rt, cols, "Добавить", &[name, desc])
}

fn add_row(rt: &mut Runtime, collection: Value) -> Value {
    call(rt, collection, "Добавить", &[])
}

fn add_tree_row(rt: &mut Runtime, tree: Value) -> Value {
    let collection = rows(rt, tree);
    add_row(rt, collection)
}

fn add_child_row(rt: &mut Runtime, row: Value) -> Value {
    let collection = row_rows(rt, row);
    add_row(rt, collection)
}

fn row_count(rt: &mut Runtime, collection: Value) -> i64 {
    int_value(rt, collection, "Количество", &[])
}

fn child_row_count(rt: &mut Runtime, row: Value) -> i64 {
    let children = row_rows(rt, row);
    row_count(rt, children)
}

fn column_count(rt: &mut Runtime, tree: Value) -> i64 {
    let cols = columns(rt, tree);
    int_value(rt, cols, "Количество", &[])
}

fn column_index(rt: &mut Runtime, cols: Value, column: Value) -> i64 {
    int_value(rt, cols, "Индекс", &[column])
}

fn level(rt: &mut Runtime, row: Value) -> i64 {
    int_value(rt, row, "Уровень", &[])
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
    rt.new_object("Структура", &args).expect("Структура")
}

fn assert_cell_s(rt: &mut Runtime, row: Value, column: &str, expected: &str) {
    let actual = field(rt, row, column);
    let expected = s(rt, expected);
    assert!(
        values_equal(&rt.heap, actual, expected).unwrap(),
        "{column}: expected {expected:?}, got {actual:?}"
    );
}

#[test]
fn tree_creation_columns_rows_and_type_labels() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    let cols = columns(&mut rt, tree);
    assert!(cols.as_obj().is_some());
    let root_rows = rows(&mut rt, tree);
    assert!(root_rows.as_obj().is_some());

    for index in 1..=5 {
        add_column(&mut rt, tree, &format!("К{index}"));
        add_tree_row(&mut rt, tree);
    }
    assert_eq!(column_count(&mut rt, tree), 5);
    assert_eq!(row_count(&mut rt, root_rows), 5);

    let column = call(&mut rt, cols, "Получить", &[Value::int(0)]);
    let row = call(&mut rt, root_rows, "Получить", &[Value::int(0)]);
    let child_rows = row_rows(&mut rt, row);
    assert_eq!(type_name(&rt.heap, tree), "ДеревоЗначений");
    assert_eq!(type_name(&rt.heap, cols), "КолонкиДереваЗначений");
    assert_eq!(type_name(&rt.heap, column), "КолонкаДереваЗначений");
    assert_eq!(type_name(&rt.heap, root_rows), "СтрокиДереваЗначений");
    assert_eq!(type_name(&rt.heap, row), "СтрокаДереваЗначений");
    assert_eq!(type_name(&rt.heap, child_rows), "СтрокиДереваЗначений");

    let tree_type = rt.type_of(tree);
    assert_eq!(text(&rt, tree_type), "ДеревоЗначений");
    let row_type = rt.type_of(row);
    assert_eq!(text(&rt, row_type), "СтрокаДереваЗначений");
    let cols_type = rt.type_of(cols);
    assert_eq!(text(&rt, cols_type), "КолонкиДереваЗначений");
    let column_type = rt.type_of(column);
    assert_eq!(text(&rt, column_type), "КолонкаДереваЗначений");
    let rows_type = rt.type_of(root_rows);
    assert_eq!(text(&rt, rows_type), "СтрокиДереваЗначений");
}

#[test]
fn tree_columns_collection_operations_and_errors() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    let k2 = add_column(&mut rt, tree, "К2");
    let k3 = add_column(&mut rt, tree, "К3");
    let k4 = add_column(&mut rt, tree, "К4");
    let k5 = add_column(&mut rt, tree, "К5");
    let cols = columns(&mut rt, tree);
    let k1 = {
        let index = Value::int(0);
        let name = s(&mut rt, "К1");
        call(&mut rt, cols, "Вставить", &[index, name])
    };

    for (expected, position) in [(&k1, 0), (&k2, 1), (&k3, 2), (&k4, 3), (&k5, 4)] {
        let actual = call(&mut rt, cols, "Получить", &[Value::int(position)]);
        assert_eq!(actual, *expected);
    }
    let count = column_count(&mut rt, tree);
    let out_of_range = call_result(&mut rt, cols, "Получить", &[Value::int(count)]);
    assert_eq!(
        bsl_message(out_of_range),
        "Значение индекса выходит за пределы диапазона"
    );

    let copy = call(&mut rt, tree, "Скопировать", &[]);
    assert_eq!(column_count(&mut rt, copy), 5);

    call(&mut rt, cols, "Сдвинуть", &[k1, Value::int(-1)]);
    assert_eq!(column_index(&mut rt, cols, k1), 4);
    assert_eq!(column_index(&mut rt, cols, k2), 0);
    assert_eq!(column_index(&mut rt, cols, k3), 1);
    assert_eq!(column_index(&mut rt, cols, k4), 2);
    assert_eq!(column_index(&mut rt, cols, k5), 3);
    let copied_columns = columns(&mut rt, copy);
    let copied_k1 = field(&mut rt, copied_columns, "К1");
    assert_eq!(column_index(&mut rt, cols, copied_k1), -1);

    for (name, expected) in [
        ("К1", k1),
        ("К2", k2),
        ("К3", k3),
        ("К4", k4),
        ("К5", k5),
    ] {
        let actual = call_s(&mut rt, cols, "Найти", name);
        assert_eq!(actual, expected);
    }
    let missing = call_s(&mut rt, cols, "Найти", "Неверно");
    assert_eq!(missing, Value::undefined());

    call(&mut rt, cols, "Удалить", &[k3]);
    assert_eq!(column_count(&mut rt, tree), 4);
    let gone = call_s(&mut rt, cols, "Найти", "К3");
    assert_eq!(gone, Value::undefined());
    let found = call_s(&mut rt, cols, "Найти", "К2");
    assert_eq!(found, k2);

    let root_rows = rows(&mut rt, tree);
    let row1 = add_row(&mut rt, root_rows);
    let _row2 = add_row(&mut rt, root_rows);
    let k6 = add_column(&mut rt, tree, "К6");
    let k6_name = s(&mut rt, "К6");
    rt.index_set(row1, k6_name, Value::int(123)).unwrap();
    assert_eq!(rt.index_get(row1, k6_name).unwrap(), Value::int(123));
    let found = call_s(&mut rt, cols, "Найти", "К6");
    assert_eq!(found, k6);

    call(&mut rt, cols, "Удалить", &[Value::int(0)]);
    assert_eq!(column_count(&mut rt, tree), 4);
    let gone = call_s(&mut rt, cols, "Найти", "К2");
    assert_eq!(gone, Value::undefined());
    let found = call_s(&mut rt, cols, "Найти", "К4");
    assert_eq!(found, k4);

    call_s(&mut rt, cols, "Удалить", "К4");
    assert_eq!(column_count(&mut rt, tree), 3);
    let gone = call_s(&mut rt, cols, "Найти", "К4");
    assert_eq!(gone, Value::undefined());
    let found = call_s(&mut rt, cols, "Найти", "К1");
    assert_eq!(found, k1);

    let removed_name = s(&mut rt, "К4");
    let removed_read = rt.index_get(row1, removed_name);
    assert!(removed_read.is_err(), "deleted column must not be readable");

    call(&mut rt, cols, "Очистить", &[]);
    assert_eq!(column_count(&mut rt, tree), 0);
}

#[test]
fn tree_rows_add_insert_delete_move_and_iteration() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    for index in 1..=5 {
        add_column(&mut rt, tree, &format!("К{index}"));
    }
    let root_rows = rows(&mut rt, tree);
    let c1 = add_row(&mut rt, root_rows);
    let c2 = add_row(&mut rt, root_rows);
    let c2_5 = add_row(&mut rt, root_rows);
    let c4 = add_row(&mut rt, root_rows);
    let c3 = call(&mut rt, root_rows, "Вставить", &[Value::int(2)]);
    call(&mut rt, root_rows, "Удалить", &[c2_5]);

    let copy = call(&mut rt, tree, "Скопировать", &[]);
    let copy_rows = rows(&mut rt, copy);
    assert_eq!(row_count(&mut rt, copy_rows), 4);
    for (position, expected) in [(0, c1), (1, c2), (2, c3), (3, c4)] {
        let by_method = call(&mut rt, root_rows, "Получить", &[Value::int(position)]);
        assert_eq!(by_method, expected);
        let by_index = rt.index_get(root_rows, Value::int(position)).unwrap();
        assert_eq!(by_index, expected);
        let by_lookup = call(&mut rt, root_rows, "Индекс", &[expected]);
        assert_eq!(by_lookup, Value::int(position));
    }

    let iterator = rt.alloc_iterator(root_rows).unwrap();
    let mut seen = Vec::new();
    loop {
        let (value, done) = rt.iterator_next(iterator).unwrap();
        if done {
            break;
        }
        seen.push(value);
    }
    assert_eq!(seen, vec![c1, c2, c3, c4]);

    call(&mut rt, root_rows, "Очистить", &[]);
    assert_eq!(row_count(&mut rt, root_rows), 0);
}

fn check_tree_order(rt: &mut Runtime, tree: Value, expected: &[i64]) {
    let copied = call(rt, tree, "Скопировать", &[]);
    let copied_rows = rows(rt, copied);
    for (position, value) in expected.iter().enumerate() {
        let row = call(rt, copied_rows, "Получить", &[Value::int(position as i64)]);
        let actual = field(rt, row, "Индекс");
        assert_eq!(actual, Value::int(*value), "row order at position {position}");
    }
}

#[test]
fn tree_rows_shift_wraps_cyclically_and_preserves_column_values() {
    let mut rt = Runtime::new();
    let mut tree = new_tree(&mut rt);
    add_column(&mut rt, tree, "Индекс");
    let root_rows = rows(&mut rt, tree);
    for index in 1..=5 {
        let row = add_row(&mut rt, root_rows);
        set_field(&mut rt, row, "Индекс", Value::int(index));
    }

    tree = call(&mut rt, tree, "Скопировать", &[]);
    let root_rows = rows(&mut rt, tree);
    let s1 = call(&mut rt, root_rows, "Получить", &[Value::int(0)]);
    let s2 = call(&mut rt, root_rows, "Получить", &[Value::int(1)]);

    call(&mut rt, root_rows, "Сдвинуть", &[s1, Value::int(-1)]);
    let position = call(&mut rt, root_rows, "Индекс", &[s1]);
    assert_eq!(position, Value::int(4), "offset -1");
    for offset in [1i64, 5, 10, 15, -5, -10, -15] {
        call(&mut rt, root_rows, "Сдвинуть", &[s1, Value::int(offset)]);
        let position = call(&mut rt, root_rows, "Индекс", &[s1]);
        assert_eq!(position, Value::int(0), "offset {offset}");
    }

    call(&mut rt, root_rows, "Сдвинуть", &[s2, Value::int(-1)]);
    check_tree_order(&mut rt, tree, &[2, 1, 3, 4, 5]);

    call(&mut rt, root_rows, "Сдвинуть", &[s1, Value::int(2)]);
    check_tree_order(&mut rt, tree, &[2, 3, 4, 1, 5]);
}

#[test]
fn tree_hierarchy_parent_level_and_child_collections() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    let root = add_tree_row(&mut rt, tree);
    let child = add_child_row(&mut rt, root);
    let grandchild = add_child_row(&mut rt, child);

    assert_eq!(field(&mut rt, root, "Родитель"), Value::undefined());
    assert_eq!(field(&mut rt, child, "Родитель"), root);
    assert_eq!(field(&mut rt, grandchild, "Родитель"), child);
    assert_eq!(level(&mut rt, root), 0);
    assert_eq!(level(&mut rt, child), 1);
    assert_eq!(level(&mut rt, grandchild), 2);
    assert_eq!(child_row_count(&mut rt, root), 1);
    assert_eq!(child_row_count(&mut rt, child), 1);
    assert_eq!(child_row_count(&mut rt, grandchild), 0);
    let root_rows = rows(&mut rt, tree);
    assert_eq!(row_count(&mut rt, root_rows), 1);
}

#[test]
fn tree_copy_is_independent_and_deep() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    let desc = new_desc(&mut rt, "Строка");
    let key_column = add_typed_column(&mut rt, tree, "Ключ", desc);
    set_field(&mut rt, key_column, "Ширина", Value::int(7));
    let root1 = add_tree_row(&mut rt, tree);
    let root2 = add_tree_row(&mut rt, tree);
    set_field_s(&mut rt, root1, "Ключ", "A");
    set_field_s(&mut rt, root2, "Ключ", "C");
    let child1 = add_child_row(&mut rt, root1);
    let grandchild = add_child_row(&mut rt, child1);
    set_field_s(&mut rt, child1, "Ключ", "B");
    set_field_s(&mut rt, grandchild, "Ключ", "D");

    let copy = call(&mut rt, tree, "Скопировать", &[]);
    let copy_rows = rows(&mut rt, copy);
    assert_eq!(row_count(&mut rt, copy_rows), 2);
    let copy_root1 = call(&mut rt, copy_rows, "Получить", &[Value::int(0)]);
    let copy_root2 = call(&mut rt, copy_rows, "Получить", &[Value::int(1)]);
    assert_ne!(copy_root1, root1);
    assert_ne!(copy_root2, root2);
    assert_cell_s(&mut rt, copy_root1, "Ключ", "A");
    assert_cell_s(&mut rt, copy_root2, "Ключ", "C");
    assert_eq!(field(&mut rt, copy_root1, "Родитель"), Value::undefined());
    let copy_children = row_rows(&mut rt, copy_root1);
    let copy_child1 = call(&mut rt, copy_children, "Получить", &[Value::int(0)]);
    let copy_grandchildren = row_rows(&mut rt, copy_child1);
    let copy_grandchild = call(&mut rt, copy_grandchildren, "Получить", &[Value::int(0)]);
    assert_cell_s(&mut rt, copy_child1, "Ключ", "B");
    assert_cell_s(&mut rt, copy_grandchild, "Ключ", "D");
    assert_eq!(field(&mut rt, copy_child1, "Родитель"), copy_root1);

    let copy_columns = columns(&mut rt, copy);
    let copy_key = field(&mut rt, copy_columns, "Ключ");
    assert_ne!(copy_key, key_column);
    assert_eq!(field(&mut rt, copy_key, "Ширина"), Value::int(7));
    assert_eq!(field(&mut rt, copy_key, "ТипЗначения"), desc);

    set_field_s(&mut rt, root1, "Ключ", "оригинал");
    set_field_s(&mut rt, copy_root1, "Ключ", "копия");
    assert_cell_s(&mut rt, root1, "Ключ", "оригинал");
    assert_cell_s(&mut rt, copy_root1, "Ключ", "копия");
}

#[test]
fn tree_column_alignment_during_add_delete_and_row_creation() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    let root_rows = rows(&mut rt, tree);
    let root = add_row(&mut rt, root_rows);
    let child = add_child_row(&mut rt, root);
    add_column(&mut rt, tree, "Временная");
    let cols = columns(&mut rt, tree);
    call_s(&mut rt, cols, "Удалить", "Временная");
    add_column(&mut rt, tree, "Колонка1");

    set_field(&mut rt, root, "Колонка1", Value::int(1));
    assert_eq!(field(&mut rt, root, "Колонка1"), Value::int(1));
    assert_eq!(rt.index_get(root, Value::int(0)).unwrap(), Value::int(1));
    set_field(&mut rt, child, "Колонка1", Value::int(2));
    assert_eq!(field(&mut rt, child, "Колонка1"), Value::int(2));
    assert_eq!(rt.index_get(child, Value::int(0)).unwrap(), Value::int(2));

    // Mirrors the reference test order: create row before any column.
    let tree2 = new_tree(&mut rt);
    let tree2_rows = rows(&mut rt, tree2);
    let row = add_row(&mut rt, tree2_rows);
    add_column(&mut rt, tree2, "Родитель");
    let cols2 = columns(&mut rt, tree2);
    call_s(&mut rt, cols2, "Удалить", "Родитель");
    add_column(&mut rt, tree2, "Колонка1");
    set_field(&mut rt, row, "Колонка1", Value::int(1));
    assert_eq!(field(&mut rt, row, "Колонка1"), Value::int(1));
    assert_eq!(rt.index_get(row, Value::int(0)).unwrap(), Value::int(1));
}

#[test]
fn tree_type_coercion_and_column_width() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    let qualifiers = rt
        .new_object("КвалификаторыСтроки", &[Value::int(10)])
        .expect("КвалификаторыСтроки");
    let string_type = s(&mut rt, "Строка");
    let string_desc = rt
        .new_object(
            "ОписаниеТипов",
            &[string_type, Value::undefined(), qualifiers],
        )
        .expect("ОписаниеТипов");
    let column1 = add_typed_column(&mut rt, tree, "Колонка1", string_desc);
    assert_eq!(field(&mut rt, column1, "ТипЗначения"), string_desc);
    set_field(&mut rt, column1, "Ширина", Value::int(5));
    assert_eq!(field(&mut rt, column1, "Ширина"), Value::int(5));

    let row = add_tree_row(&mut rt, tree);
    set_field(&mut rt, row, "Колонка1", Value::int(1));
    assert_cell_s(&mut rt, row, "Колонка1", "1");
    set_field(&mut rt, row, "Колонка1", Value::undefined());
    assert_cell_s(&mut rt, row, "Колонка1", "");
    let cell = field(&mut rt, row, "Колонка1");
    assert_eq!(type_name(&rt.heap, cell), "Строка");

    let mixed_desc = new_desc(&mut rt, "Строка,Число");
    add_typed_column(&mut rt, tree, "Колонка2", mixed_desc);
    set_field(&mut rt, row, "Колонка2", Value::int(1));
    assert_eq!(field(&mut rt, row, "Колонка2"), Value::int(1));
    set_field_s(&mut rt, row, "Колонка2", "ъ");
    assert_cell_s(&mut rt, row, "Колонка2", "ъ");
    set_field(&mut rt, row, "Колонка2", Value::undefined());
    assert_eq!(field(&mut rt, row, "Колонка2"), Value::undefined());

    // New rows get the default coerced value for typed columns.
    let default_row = add_tree_row(&mut rt, tree);
    assert_cell_s(&mut rt, default_row, "Колонка1", "");
    assert_eq!(
        field(&mut rt, default_row, "Колонка2"),
        Value::undefined()
    );
}

#[test]
fn tree_builtin_parent_is_readonly_and_shadows_column() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    add_column(&mut rt, tree, "Колонка1");
    let row = add_tree_row(&mut rt, tree);
    let expected = "Свойство \"Родитель\" строки дерева должно быть только на чтение";
    let message = match set_field_result(&mut rt, row, "Родитель", Value::int(1)) {
        Err(RuntimeError::Bsl(message)) => message,
        other => panic!("expected Bsl error, got {other:?}"),
    };
    assert_eq!(message, expected);

    add_column(&mut rt, tree, "Родитель");
    let message = match set_field_result(&mut rt, row, "Родитель", Value::int(1)) {
        Err(RuntimeError::Bsl(message)) => message,
        other => panic!("expected Bsl error, got {other:?}"),
    };
    assert_eq!(message, expected);
    assert_eq!(field(&mut rt, row, "Родитель"), Value::undefined());

    rt.index_set(row, Value::int(1), Value::int(1)).unwrap();
    assert_eq!(rt.index_get(row, Value::int(1)).unwrap(), Value::int(1));
    let name = s(&mut rt, "Родитель");
    assert_eq!(rt.index_get(row, name).unwrap(), Value::int(1));
    rt.index_set(row, name, Value::int(2)).unwrap();
    assert_eq!(rt.index_get(row, name).unwrap(), Value::int(2));
    assert_eq!(field(&mut rt, row, "Родитель"), Value::undefined());
}

#[test]
fn tree_unload_and_load_column() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    add_column(&mut rt, tree, "Ключ");
    add_column(&mut rt, tree, "Значение");
    let root_rows = rows(&mut rt, tree);
    let mut expected_keys = Vec::new();
    let mut expected_values = Vec::new();
    for index in 1..=5 {
        let row = add_row(&mut rt, root_rows);
        let key = s(&mut rt, &format!("Ключ{index}"));
        set_field(&mut rt, row, "Ключ", key);
        set_field(&mut rt, row, "Значение", Value::int(index));
        expected_keys.push(key);
        expected_values.push(Value::int(index));
    }

    let unloaded_keys = call_s(&mut rt, root_rows, "ВыгрузитьКолонку", "Ключ");
    let unloaded_values = call_s(&mut rt, root_rows, "ВыгрузитьКолонку", "Значение");
    assert_eq!(int_value(&mut rt, unloaded_keys, "Количество", &[]), 5);
    for (position, expected) in expected_keys.iter().enumerate() {
        let actual = rt
            .index_get(unloaded_keys, Value::int(position as i64))
            .unwrap();
        assert!(values_equal(&rt.heap, actual, *expected).unwrap());
    }
    for (position, expected) in expected_values.iter().enumerate() {
        let actual = rt
            .index_get(unloaded_values, Value::int(position as i64))
            .unwrap();
        assert!(values_equal(&rt.heap, actual, *expected).unwrap());
    }

    let source = call_s(&mut rt, root_rows, "ВыгрузитьКолонку", "Значение");
    let target_name = s(&mut rt, "Ключ");
    call(&mut rt, root_rows, "ЗагрузитьКолонку", &[source, target_name]);
    let keys_after = call_s(&mut rt, root_rows, "ВыгрузитьКолонку", "Ключ");
    let values_after = call_s(&mut rt, root_rows, "ВыгрузитьКолонку", "Значение");
    for position in 0..5 {
        let a = rt.index_get(keys_after, Value::int(position)).unwrap();
        let b = rt.index_get(values_after, Value::int(position)).unwrap();
        assert!(values_equal(&rt.heap, a, b).unwrap());
    }

    let short_array = rt
        .new_object("Массив", &[Value::int(2)])
        .expect("Массив");
    let name = s(&mut rt, "Ключ");
    let short_result = call_result(
        &mut rt,
        root_rows,
        "ЗагрузитьКолонку",
        &[short_array, name],
    );
    assert!(short_result.is_err());

    let string_desc = new_desc(&mut rt, "Строка");
    add_typed_column(&mut rt, tree, "Строковая", string_desc);
    let numbers = rt.new_object("Массив", &[]).expect("Массив");
    for value in 1..=5 {
        call(&mut rt, numbers, "Добавить", &[Value::int(value)]);
    }
    let name = s(&mut rt, "Строковая");
    call(&mut rt, root_rows, "ЗагрузитьКолонку", &[numbers, name]);
    let loaded = call_s(&mut rt, root_rows, "ВыгрузитьКолонку", "Строковая");
    for position in 0..5 {
        let actual = rt.index_get(loaded, Value::int(position)).unwrap();
        let expected = s(&mut rt, &(position + 1).to_string());
        assert!(values_equal(&rt.heap, actual, expected).unwrap());
    }
    let cols = columns(&mut rt, tree);
    let column = field(&mut rt, cols, "Ключ");
    let by_column = call(&mut rt, root_rows, "ВыгрузитьКолонку", &[column]);
    assert_eq!(int_value(&mut rt, by_column, "Количество", &[]), 5);
}

#[test]
fn tree_find_and_find_rows_recursive() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    add_column(&mut rt, tree, "Ключ");
    add_column(&mut rt, tree, "Значение");
    let root_rows = rows(&mut rt, tree);
    for index in 1..=5 {
        let row = add_row(&mut rt, root_rows);
        let key = format!("Ключ{index}");
        set_field_s(&mut rt, row, "Ключ", &key);
        set_field(&mut rt, row, "Значение", Value::int(index));
        let children = row_rows(&mut rt, row);
        for child_index in 4..=8 {
            let child = add_row(&mut rt, children);
            let child_key = format!("Ключ{child_index}");
            set_field_s(&mut rt, child, "Ключ", &child_key);
            set_field(&mut rt, child, "Значение", Value::int(child_index));
        }
    }

    let column = s(&mut rt, "Ключ");
    let needle = s(&mut rt, "Ключ2");
    let found = call(&mut rt, root_rows, "Найти", &[needle, column]);
    assert_ne!(found, Value::undefined());
    assert_eq!(field(&mut rt, found, "Значение"), Value::int(2));

    let needle = s(&mut rt, "Ключ8");
    let not_found = call(&mut rt, root_rows, "Найти", &[needle]);
    assert_eq!(not_found, Value::undefined());
    let needle = s(&mut rt, "Ключ8");
    let found = call(
        &mut rt,
        root_rows,
        "Найти",
        &[needle, Value::undefined(), Value::bool(true)],
    );
    assert_ne!(found, Value::undefined());
    assert_eq!(field(&mut rt, found, "Значение"), Value::int(8));

    let bool_tree = new_tree(&mut rt);
    add_column(&mut rt, bool_tree, "Ключ");
    add_column(&mut rt, bool_tree, "Значение");
    let bool_rows = rows(&mut rt, bool_tree);
    for index in 1..=8 {
        let row = add_row(&mut rt, bool_rows);
        if index % 2 == 1 {
            set_field_s(&mut rt, row, "Ключ", "Истина");
            set_field(&mut rt, row, "Значение", Value::bool(true));
        } else {
            set_field_s(&mut rt, row, "Ключ", "Ложь");
            set_field(&mut rt, row, "Значение", Value::bool(false));
            let children = row_rows(&mut rt, row);
            for _ in 1..=4 {
                let child = add_row(&mut rt, children);
                set_field_s(&mut rt, child, "Ключ", "Истина");
                set_field(&mut rt, child, "Значение", Value::bool(true));
            }
        }
    }
    let filter_key = s(&mut rt, "Истина");
    let filter = new_structure(
        &mut rt,
        &[("Ключ", filter_key), ("Значение", Value::bool(true))],
    );
    let found = call(&mut rt, bool_rows, "НайтиСтроки", &[filter]);
    assert_eq!(int_value(&mut rt, found, "Количество", &[]), 4);
    for position in 0..4 {
        let row = rt.index_get(found, Value::int(position)).unwrap();
        assert_cell_s(&mut rt, row, "Ключ", "Истина");
        assert_eq!(field(&mut rt, row, "Значение"), Value::bool(true));
    }

    let filter_key = s(&mut rt, "Истина");
    let filter = new_structure(
        &mut rt,
        &[("Ключ", filter_key), ("Значение", Value::bool(true))],
    );
    let found = call(
        &mut rt,
        bool_rows,
        "НайтиСтроки",
        &[filter, Value::bool(true)],
    );
    assert_eq!(int_value(&mut rt, found, "Количество", &[]), 20);
    for position in 0..20 {
        let row = rt.index_get(found, Value::int(position)).unwrap();
        assert_cell_s(&mut rt, row, "Ключ", "Истина");
        assert_eq!(field(&mut rt, row, "Значение"), Value::bool(true));
    }

    // Strict typed search: Bool does not match Int.
    let strict_column = s(&mut rt, "Значение");
    let not_found = call(
        &mut rt,
        bool_rows,
        "Найти",
        &[Value::int(1), strict_column],
    );
    assert_eq!(not_found, Value::undefined());
    let int_filter = new_structure(&mut rt, &[("Значение", Value::int(1))]);
    let found = call(&mut rt, bool_rows, "НайтиСтроки", &[int_filter]);
    assert_eq!(int_value(&mut rt, found, "Количество", &[]), 0);

    // Missing column errors.
    let missing = s(&mut rt, "НетТакой");
    let needle = s(&mut rt, "x");
    let missing_result = call_result(&mut rt, root_rows, "Найти", &[needle, missing]);
    assert_bsl_error(missing_result);
    let missing_filter = new_structure(&mut rt, &[("НетТакой", Value::int(1))]);
    let missing_result = call_result(&mut rt, root_rows, "НайтиСтроки", &[missing_filter]);
    assert_bsl_error(missing_result);
    let bad_filter = s(&mut rt, "not a structure");
    let bad_result = call_result(&mut rt, root_rows, "НайтиСтроки", &[bad_filter]);
    assert_bsl_error(bad_result);
}

fn fill_rows(rt: &mut Runtime, collection: Value, limit: i64) {
    for index in 1..=5 {
        let row = add_row(rt, collection);
        set_field(rt, row, "Индекс", Value::int(index));
        if level(rt, row) < limit {
            let children = row_rows(rt, row);
            fill_rows(rt, children, limit);
        }
    }
}

fn assert_sorted(rt: &mut Runtime, collection: Value, ascending: bool, recursive: bool) {
    let count = row_count(rt, collection);
    for position in 0..count {
        let row = call(rt, collection, "Получить", &[Value::int(position)]);
        let expected = if ascending {
            (position % 5) + 1
        } else {
            5 - (position % 5)
        };
        let actual = field(rt, row, "Индекс");
        assert_eq!(
            actual,
            Value::int(expected),
            "position {position} asc={ascending} recursive={recursive}"
        );
        if recursive {
            let children = row_rows(rt, row);
            if row_count(rt, children) > 0 {
                assert_sorted(rt, children, ascending, true);
            }
        }
    }
}

#[test]
fn tree_sort_rows_and_recursive_flag() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    add_column(&mut rt, tree, "Индекс");
    let root_rows = rows(&mut rt, tree);
    fill_rows(&mut rt, root_rows, 3);

    let index_column = s(&mut rt, "Индекс");
    let descending = s(&mut rt, "Индекс Убыв");
    let ascending = s(&mut rt, "Индекс Возр");

    call(
        &mut rt,
        root_rows,
        "Сортировать",
        &[index_column, Value::bool(false)],
    );
    assert_sorted(&mut rt, root_rows, true, false);

    call(
        &mut rt,
        root_rows,
        "Сортировать",
        &[descending, Value::bool(false)],
    );
    assert_sorted(&mut rt, root_rows, false, false);

    call(
        &mut rt,
        root_rows,
        "Сортировать",
        &[ascending, Value::bool(false)],
    );
    assert_sorted(&mut rt, root_rows, true, false);

    let descending = s(&mut rt, "Индекс Убыв");
    call(
        &mut rt,
        root_rows,
        "Сортировать",
        &[descending, Value::bool(true)],
    );
    assert_sorted(&mut rt, root_rows, false, true);

    let index_column = s(&mut rt, "Индекс");
    call(
        &mut rt,
        root_rows,
        "Сортировать",
        &[index_column, Value::bool(true)],
    );
    assert_sorted(&mut rt, root_rows, true, true);

    // Sorting a nested collection directly affects only its own children.
    let first_root = call(&mut rt, root_rows, "Получить", &[Value::int(0)]);
    let nested = row_rows(&mut rt, first_root);
    let descending_one = s(&mut rt, "Индекс Убыв");
    call(&mut rt, nested, "Сортировать", &[descending_one]);
    assert_sorted(&mut rt, nested, false, false);
}

fn fill_level_with_totals(rt: &mut Runtime, collection: Value) -> Value {
    for index in 1..=5 {
        let row = add_row(rt, collection);
        set_field(rt, row, "Количество", Value::int(index));
    }
    let prices = rt.new_object("Массив", &[]).expect("Массив");
    let decimal_price = Decimal::parse("32.3").unwrap();
    let decimal_value = rt.alloc_decimal(decimal_price);
    for price in [
        Value::int(100),
        Value::int(50),
        Value::int(30),
        decimal_value,
        Value::int(16),
    ] {
        call(rt, prices, "Добавить", &[price]);
    }
    let price_name = s(rt, "Цена");
    call(rt, collection, "ЗагрузитьКолонку", &[prices, price_name]);
    let mut total = Value::int(0);
    let count = row_count(rt, collection);
    for position in 0..count {
        let row = call(rt, collection, "Получить", &[Value::int(position)]);
        let quantity = field(rt, row, "Количество");
        let price = field(rt, row, "Цена");
        let sum = rt.binary(BinOp::Mul, quantity, price).unwrap();
        set_field(rt, row, "Сумма", sum);
        total = rt.binary(BinOp::Add, total, sum).unwrap();
    }
    total
}

#[test]
fn tree_totals_and_children_toggle() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    add_column(&mut rt, tree, "Количество");
    add_column(&mut rt, tree, "Цена");
    add_column(&mut rt, tree, "Сумма");
    let root_rows = rows(&mut rt, tree);
    let root_total = fill_level_with_totals(&mut rt, root_rows);
    let mut all_total = root_total;
    let root_count = row_count(&mut rt, root_rows);
    for position in 0..root_count {
        let row = call(&mut rt, root_rows, "Получить", &[Value::int(position)]);
        let children = row_rows(&mut rt, row);
        let child_total = fill_level_with_totals(&mut rt, children);
        all_total = rt.binary(BinOp::Add, all_total, child_total).unwrap();
    }

    let sum_column = s(&mut rt, "Сумма");
    let default_total = call(&mut rt, root_rows, "Итог", &[sum_column]);
    assert!(values_equal(&rt.heap, default_total, root_total).unwrap());
    let sum_column = s(&mut rt, "Сумма");
    let root_only = call(
        &mut rt,
        root_rows,
        "Итог",
        &[sum_column, Value::bool(false)],
    );
    assert!(values_equal(&rt.heap, root_only, root_total).unwrap());
    let sum_column = s(&mut rt, "Сумма");
    let total = call(
        &mut rt,
        root_rows,
        "Итог",
        &[sum_column, Value::bool(true)],
    );
    assert!(values_equal(&rt.heap, total, all_total).unwrap());
    let cols = columns(&mut rt, tree);
    let sum_desc = field(&mut rt, cols, "Сумма");
    let by_column = call(&mut rt, root_rows, "Итог", &[sum_desc]);
    assert!(values_equal(&rt.heap, by_column, root_total).unwrap());
}

#[test]
fn tree_property_access_and_errors() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    let key = add_column(&mut rt, tree, "Ключ");
    add_column(&mut rt, tree, "Значение");
    let root_rows = rows(&mut rt, tree);
    let row = add_row(&mut rt, root_rows);
    set_field_s(&mut rt, row, "Ключ", "к");
    assert_cell_s(&mut rt, row, "Ключ", "к");
    let name = s(&mut rt, "Ключ");
    let by_name = rt.index_get(row, name).unwrap();
    let expected = s(&mut rt, "к");
    assert!(values_equal(&rt.heap, by_name, expected).unwrap());
    let by_index = rt.index_get(row, Value::int(0)).unwrap();
    let expected = s(&mut rt, "к");
    assert!(values_equal(&rt.heap, by_index, expected).unwrap());
    let column_name = field(&mut rt, key, "Имя");
    let expected = s(&mut rt, "Ключ");
    assert!(values_equal(&rt.heap, column_name, expected).unwrap());
    let cols = columns(&mut rt, tree);
    assert_eq!(column_index(&mut rt, cols, key), 0);

    assert_bsl_error(rt.index_get(row, Value::int(2)));
    let missing = s(&mut rt, "Нет");
    assert_bsl_error(rt.index_get(row, missing));
    assert_bsl_error_unit(rt.index_set(row, Value::int(5), Value::int(1)));
    assert_bsl_error_unit(set_field_result(&mut rt, row, "Нет", Value::int(1)));
    assert!(field_result(&mut rt, tree, "НетТакогоСвойства").is_err());
    assert!(call_result(&mut rt, root_rows, "Найти", &[]).is_err());
    let too_many = [Value::int(1), Value::int(1), Value::int(1), Value::int(1)];
    assert_bsl_error(call_result(&mut rt, root_rows, "Найти", &too_many));

    let bad_name = s(&mut rt, "1 плохое");
    assert_bsl_error(call_result(&mut rt, cols, "Добавить", &[bad_name]));
    let duplicate = s(&mut rt, "Ключ");
    assert_bsl_error(call_result(&mut rt, cols, "Добавить", &[duplicate]));
    let missing_name = s(&mut rt, "Нет");
    assert_bsl_error(call_result(&mut rt, cols, "Удалить", &[missing_name]));
    assert_bsl_error(call_result(
        &mut rt,
        root_rows,
        "Получить",
        &[Value::int(5)],
    ));
    // Tree row shifts are cyclic; a full wrap keeps the row at index 0.
    call(&mut rt, root_rows, "Сдвинуть", &[row, Value::int(-5)]);
    let position = call(&mut rt, root_rows, "Индекс", &[row]);
    assert_eq!(position, Value::int(0));
}

#[test]
fn tree_gc_traces_columns_rows_children_and_collections() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    let desc = new_desc(&mut rt, "Строка");
    let column = add_typed_column(&mut rt, tree, "Ключ", desc);
    let root = add_tree_row(&mut rt, tree);
    let child = add_child_row(&mut rt, root);
    let root_payload = s(&mut rt, "корень");
    let child_payload = s(&mut rt, "потомок");
    set_field(&mut rt, root, "Ключ", root_payload);
    set_field(&mut rt, child, "Ключ", child_payload);

    let cols = columns(&mut rt, tree);
    let root_rows = rows(&mut rt, tree);
    let child_rows = row_rows(&mut rt, root);
    let ids = [
        column.as_obj().unwrap(),
        desc.as_obj().unwrap(),
        root.as_obj().unwrap(),
        child.as_obj().unwrap(),
        root_payload.heap_obj().unwrap(),
        child_payload.heap_obj().unwrap(),
        cols.as_obj().unwrap(),
        root_rows.as_obj().unwrap(),
        child_rows.as_obj().unwrap(),
    ];

    let _ = rt.heap.collect(&[tree]);
    for id in ids {
        assert!(
            rt.heap.get(id).is_ok(),
            "traced object must stay alive: {id:?}"
        );
    }

    let freed = rt.heap.collect(&[]);
    assert!(freed > 0);
    assert!(rt.heap.get(tree.as_obj().unwrap()).is_err());
    assert!(rt.heap.get(child_rows.as_obj().unwrap()).is_err());
}

#[test]
fn tree_empty_collections_and_numeric_delete() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    let root_rows = rows(&mut rt, tree);
    assert_eq!(row_count(&mut rt, root_rows), 0);
    assert_eq!(column_count(&mut rt, tree), 0);
    let sum_column_name = s(&mut rt, "Нет");
    assert_bsl_error(call_result(
        &mut rt,
        root_rows,
        "Итог",
        &[sum_column_name],
    ));
    assert_bsl_error(call_result(
        &mut rt,
        root_rows,
        "Получить",
        &[Value::int(0)],
    ));

    let row = add_row(&mut rt, root_rows);
    assert!(rt.index_get(row, Value::int(0)).is_err());

    let row2 = add_row(&mut rt, root_rows);
    call(&mut rt, root_rows, "Удалить", &[Value::int(0)]);
    assert_eq!(row_count(&mut rt, root_rows), 1);
    let remaining = call(&mut rt, root_rows, "Получить", &[Value::int(0)]);
    assert_eq!(remaining, row2);
    let _ = row;
}


#[test]
fn tree_shift_handles_i64_boundary_offsets() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    for name in ["К0", "К1", "К2", "К3", "К4"] {
        add_column(&mut rt, tree, name);
    }
    let root_rows = rows(&mut rt, tree);
    let row = add_row(&mut rt, root_rows);
    for (position, value) in [10, 20, 30, 40, 50].into_iter().enumerate() {
        let name = format!("К{position}");
        set_field(&mut rt, row, &name, Value::int(value));
    }
    let cols = columns(&mut rt, tree);
    let col0 = field(&mut rt, cols, "К0");

    call(&mut rt, cols, "Сдвинуть", &[col0, Value::int(i64::MAX)]);
    assert_eq!(column_index(&mut rt, cols, col0), 2);
    assert_eq!(field(&mut rt, row, "К0"), Value::int(10));
    assert_eq!(field(&mut rt, row, "К2"), Value::int(30));
    assert_eq!(
        rt.index_get(row, Value::int(2)).unwrap(),
        Value::int(10)
    );

    call(&mut rt, cols, "Сдвинуть", &[col0, Value::int(i64::MIN)]);
    assert_eq!(column_index(&mut rt, cols, col0), 4);
    assert_eq!(field(&mut rt, row, "К0"), Value::int(10));
    assert_eq!(field(&mut rt, row, "К4"), Value::int(50));
    assert_eq!(
        rt.index_get(row, Value::int(4)).unwrap(),
        Value::int(10)
    );

    let row_tree = new_tree(&mut rt);
    add_column(&mut rt, row_tree, "Индекс");
    let row_root = rows(&mut rt, row_tree);
    for index in 1..=5 {
        let added = add_row(&mut rt, row_root);
        set_field(&mut rt, added, "Индекс", Value::int(index));
    }
    let first = call(&mut rt, row_root, "Получить", &[Value::int(0)]);

    call(&mut rt, row_root, "Сдвинуть", &[first, Value::int(i64::MAX)]);
    assert_eq!(
        call(&mut rt, row_root, "Индекс", &[first]),
        Value::int(2)
    );
    assert_eq!(field(&mut rt, first, "Индекс"), Value::int(1));
    let mut order = Vec::new();
    for position in 0..5 {
        let current = call(&mut rt, row_root, "Получить", &[Value::int(position)]);
        order.push(field(&mut rt, current, "Индекс").as_int().unwrap());
    }
    assert_eq!(order, vec![2, 3, 1, 4, 5]);

    call(&mut rt, row_root, "Сдвинуть", &[first, Value::int(i64::MIN)]);
    assert_eq!(
        call(&mut rt, row_root, "Индекс", &[first]),
        Value::int(4)
    );
    let mut order = Vec::new();
    for position in 0..5 {
        let current = call(&mut rt, row_root, "Получить", &[Value::int(position)]);
        order.push(field(&mut rt, current, "Индекс").as_int().unwrap());
    }
    assert_eq!(order, vec![2, 3, 4, 5, 1]);
}

#[test]
fn tree_detached_rows_keep_alignment_after_column_mutations() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    add_column(&mut rt, tree, "A");
    add_column(&mut rt, tree, "B");
    add_column(&mut rt, tree, "C");
    let root_rows = rows(&mut rt, tree);
    let r1 = add_row(&mut rt, root_rows);
    let r2 = add_row(&mut rt, root_rows);
    let c1 = add_child_row(&mut rt, r1);
    set_field(&mut rt, r1, "A", Value::int(1));
    set_field(&mut rt, r1, "B", Value::int(2));
    set_field(&mut rt, r1, "C", Value::int(3));
    set_field(&mut rt, r2, "A", Value::int(4));
    set_field(&mut rt, r2, "B", Value::int(5));
    set_field(&mut rt, r2, "C", Value::int(6));
    set_field(&mut rt, c1, "A", Value::int(10));
    set_field(&mut rt, c1, "B", Value::int(20));
    set_field(&mut rt, c1, "C", Value::int(30));

    // Detach r1 with its child subtree, retaining both row objects.
    call(&mut rt, root_rows, "Удалить", &[r1]);

    let cols = columns(&mut rt, tree);
    let x_name = s(&mut rt, "X");
    call(&mut rt, cols, "Вставить", &[Value::int(1), x_name]);
    assert_eq!(field(&mut rt, r1, "A"), Value::int(1));
    assert_eq!(field(&mut rt, r1, "B"), Value::int(2));
    assert_eq!(field(&mut rt, r1, "C"), Value::int(3));
    assert_eq!(field(&mut rt, r1, "X"), Value::undefined());
    assert_eq!(rt.index_get(r1, Value::int(2)).unwrap(), Value::int(2));
    assert_eq!(field(&mut rt, c1, "A"), Value::int(10));
    assert_eq!(field(&mut rt, c1, "B"), Value::int(20));
    assert_eq!(field(&mut rt, c1, "C"), Value::int(30));
    assert_eq!(field(&mut rt, c1, "X"), Value::undefined());
    assert_eq!(rt.index_get(c1, Value::int(2)).unwrap(), Value::int(20));
    assert_eq!(field(&mut rt, r2, "B"), Value::int(5));

    call_s(&mut rt, cols, "Удалить", "B");
    assert_eq!(field(&mut rt, r1, "A"), Value::int(1));
    assert_eq!(field(&mut rt, r1, "C"), Value::int(3));
    assert_eq!(field(&mut rt, r1, "X"), Value::undefined());
    assert_eq!(rt.index_get(r1, Value::int(2)).unwrap(), Value::int(3));
    assert_eq!(field(&mut rt, c1, "A"), Value::int(10));
    assert_eq!(field(&mut rt, c1, "C"), Value::int(30));
    assert_eq!(rt.index_get(c1, Value::int(2)).unwrap(), Value::int(30));
    assert_eq!(field(&mut rt, r2, "C"), Value::int(6));

    let c_name = s(&mut rt, "C");
    call(&mut rt, cols, "Сдвинуть", &[c_name, Value::int(-1)]);
    assert_eq!(field(&mut rt, r1, "A"), Value::int(1));
    assert_eq!(field(&mut rt, r1, "C"), Value::int(3));
    assert_eq!(field(&mut rt, r1, "X"), Value::undefined());
    assert_eq!(rt.index_get(r1, Value::int(1)).unwrap(), Value::int(3));
    assert_eq!(field(&mut rt, c1, "A"), Value::int(10));
    assert_eq!(field(&mut rt, c1, "C"), Value::int(30));
    assert_eq!(rt.index_get(c1, Value::int(1)).unwrap(), Value::int(30));
    assert_eq!(field(&mut rt, r2, "C"), Value::int(6));

    let retained_children = row_rows(&mut rt, r1);
    let retained = call(&mut rt, retained_children, "Получить", &[Value::int(0)]);
    assert_eq!(retained, c1);
}

#[test]
fn tree_prunes_collected_detached_rows_from_all_rows() {
    let mut rt = Runtime::new();
    let tree = new_tree(&mut rt);
    add_column(&mut rt, tree, "A");
    let root_rows = rows(&mut rt, tree);
    for _ in 0..4 {
        add_row(&mut rt, root_rows);
    }
    for _ in 0..4 {
        let row = call(&mut rt, root_rows, "Получить", &[Value::int(0)]);
        call(&mut rt, root_rows, "Удалить", &[row]);
    }
    let tree_id = tree.as_obj().unwrap();
    let before = match rt.heap.get(tree_id).unwrap() {
        HeapObject::ValueTree(state) => state.all_rows.len(),
        _ => panic!("expected tree"),
    };
    assert_eq!(before, 4);
    // Detached rows are no longer GC roots; once collected, column operations
    // compact all_rows while still retaining live detached rows.
    assert!(rt.heap.collect(&[tree]) > 0);
    let cols = columns(&mut rt, tree);
    let name = s(&mut rt, "B");
    call(&mut rt, cols, "Добавить", &[name]);
    let after = match rt.heap.get(tree_id).unwrap() {
        HeapObject::ValueTree(state) => state.all_rows.len(),
        _ => panic!("expected tree"),
    };
    assert_eq!(after, 0);
}
