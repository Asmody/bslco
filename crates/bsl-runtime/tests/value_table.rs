use bsl_runtime::*;

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn new_table(rt: &mut Runtime) -> Value {
    rt.new_object("ТаблицаЗначений", &[])
        .expect("Новый ТаблицаЗначений")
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

fn set_field(rt: &mut Runtime, object: Value, name: &str, value: Value) {
    rt.member_set(object, name, value)
        .unwrap_or_else(|error| panic!("member_set {name}: {error}"))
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

fn call_s_result(
    rt: &mut Runtime,
    receiver: Value,
    name: &str,
    arg: &str,
) -> Result<Value, RuntimeError> {
    let arg = s(rt, arg);
    call_result(rt, receiver, name, &[arg])
}

fn call_s2(rt: &mut Runtime, receiver: Value, name: &str, first: &str, second: &str) -> Value {
    let first = s(rt, first);
    let second = s(rt, second);
    call(rt, receiver, name, &[first, second])
}

fn call_s2_result(
    rt: &mut Runtime,
    receiver: Value,
    name: &str,
    first: &str,
    second: &str,
) -> Result<Value, RuntimeError> {
    let first = s(rt, first);
    let second = s(rt, second);
    call_result(rt, receiver, name, &[first, second])
}

fn int_value(rt: &mut Runtime, receiver: Value, name: &str, args: &[Value]) -> i64 {
    let value = call(rt, receiver, name, args);
    value.as_int().unwrap_or_else(|| {
        panic!(
            "{name} must return Int, got {} ({:?})",
            value_to_string(&rt.heap, value).unwrap_or_default(),
            value.tag()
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

fn columns(rt: &mut Runtime, table: Value) -> Value {
    field(rt, table, "Колонки")
}

fn add_column(rt: &mut Runtime, table: Value, name: &str) -> Value {
    let cols = columns(rt, table);
    call_s(rt, cols, "Добавить", name)
}

fn add_typed_column(rt: &mut Runtime, table: Value, name: &str, desc: Value) -> Value {
    let cols = columns(rt, table);
    let name = s(rt, name);
    call(rt, cols, "Добавить", &[name, desc])
}

fn add_row(rt: &mut Runtime, table: Value) -> Value {
    call(rt, table, "Добавить", &[])
}

fn row_count(rt: &mut Runtime, table: Value) -> i64 {
    int_value(rt, table, "Количество", &[])
}

fn column_count(rt: &mut Runtime, table: Value) -> i64 {
    let cols = columns(rt, table);
    int_value(rt, cols, "Количество", &[])
}

fn set_cell(rt: &mut Runtime, row: Value, column: &str, value: Value) {
    set_field(rt, row, column, value);
}

fn cell(rt: &mut Runtime, row: Value, column: &str) -> Value {
    field(rt, row, column)
}

fn set_cell_s(rt: &mut Runtime, row: Value, column: &str, text: &str) {
    let value = s(rt, text);
    set_field(rt, row, column, value);
}

fn cell_text(rt: &mut Runtime, row: Value, column: &str) -> String {
    let value = field(rt, row, column);
    text(rt, value)
}

fn row_at(rt: &mut Runtime, table: Value, index: i64) -> Value {
    rt.index_get(table, Value::int(index)).unwrap()
}

fn make_sample_table(rt: &mut Runtime) -> Value {
    let table = new_table(rt);
    add_column(rt, table, "Ключ");
    add_column(rt, table, "Значение");
    for index in 1..=5 {
        let row = add_row(rt, table);
        let key_text = format!("Ключ{index}");
        set_cell_s(rt, row, "Ключ", &key_text);
        set_cell(rt, row, "Значение", Value::int(index));
    }
    table
}

#[test]
fn table_creation_columns_and_type_labels() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    assert_eq!(type_name(&rt.heap, table), "ТаблицаЗначений");
    let cols = columns(&mut rt, table);
    assert_eq!(type_name(&rt.heap, cols), "КолонкиТаблицыЗначений");
    assert_eq!(column_count(&mut rt, table), 0);
    assert_eq!(row_count(&mut rt, table), 0);

    let k1 = add_column(&mut rt, table, "К1");
    let k2 = add_column(&mut rt, table, "К2");
    assert_eq!(type_name(&rt.heap, k1), "КолонкаТаблицыЗначений");
    assert_eq!(column_count(&mut rt, table), 2);
    assert_eq!(cell_text(&mut rt, k1, "Имя"), "К1");
    let k1_type = field(&mut rt, k1, "ТипЗначения");
    assert_eq!(type_name(&rt.heap, k1_type), "ОписаниеТипов");
    let k1_number_qualifiers = field(&mut rt, k1_type, "КвалификаторыЧисла");
    let k1_sign = field(&mut rt, k1_number_qualifiers, "ДопустимыйЗнак");
    assert_eq!(type_name(&rt.heap, k1_sign), "ДопустимыйЗнак");
    assert_eq!(text(&rt, k1_sign), "Любой");
    let k1_width = field(&mut rt, k1, "Ширина");
    assert!(values_equal(&rt.heap, k1_width, Value::int(0)).unwrap());

    let by_name = field(&mut rt, cols, "К2");
    assert!(values_equal(&rt.heap, by_name, k2).unwrap());
    let by_index = rt.index_get(cols, Value::int(0)).unwrap();
    assert!(values_equal(&rt.heap, by_index, k1).unwrap());

    let found = call_s(&mut rt, cols, "Найти", "К2");
    assert!(values_equal(&rt.heap, found, k2).unwrap());
    let missing = call_s(&mut rt, cols, "Найти", "К3");
    assert!(values_equal(&rt.heap, missing, Value::undefined()).unwrap());

    let idx = int_value(&mut rt, cols, "Индекс", &[k1]);
    assert_eq!(idx, 0);
    assert_eq!(int_value(&mut rt, cols, "Индекс", &[k2]), 1);

    let expected_type = rt.type_of(table);
    let known = rt.new_type("ТаблицаЗначений");
    assert!(values_equal(&rt.heap, expected_type, known).unwrap());

    let row = add_row(&mut rt, table);
    assert_eq!(type_name(&rt.heap, row), "СтрокаТаблицыЗначений");
    assert_eq!(row_count(&mut rt, table), 1);
    let row_by_index = rt.index_get(table, Value::int(0)).unwrap();
    assert!(values_equal(&rt.heap, row_by_index, row).unwrap());
    assert_eq!(int_value(&mut rt, table, "Индекс", &[row]), 0);
}

#[test]
fn column_collection_operations_and_validation_errors() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    let cols = columns(&mut rt, table);
    let _k1 = add_column(&mut rt, table, "К1");
    let k2 = add_column(&mut rt, table, "К2");
    let k3 = add_column(&mut rt, table, "К3");
    let _k4 = add_column(&mut rt, table, "К4");
    let _k5 = add_column(&mut rt, table, "К5");

    let inserted_name = s(&mut rt, "Вст");
    let inserted = call(&mut rt, cols, "Вставить", &[Value::int(1), inserted_name]);
    assert_eq!(column_count(&mut rt, table), 6);
    assert_eq!(cell_text(&mut rt, inserted, "Имя"), "Вст");
    assert_eq!(int_value(&mut rt, cols, "Индекс", &[inserted]), 1);

    call(&mut rt, cols, "Удалить", &[k3]);
    assert_eq!(column_count(&mut rt, table), 5);
    let missing = call_s(&mut rt, cols, "Найти", "К3");
    assert!(values_equal(&rt.heap, missing, Value::undefined()).unwrap());

    call(&mut rt, cols, "Удалить", &[Value::int(0)]);
    assert_eq!(column_count(&mut rt, table), 4);
    let missing = call_s(&mut rt, cols, "Найти", "К1");
    assert!(values_equal(&rt.heap, missing, Value::undefined()).unwrap());

    call_s(&mut rt, cols, "Удалить", "К4");
    assert_eq!(column_count(&mut rt, table), 3);

    // Adding a column after rows exist makes it visible on existing rows.
    let row1 = add_row(&mut rt, table);
    let row2 = add_row(&mut rt, table);
    add_column(&mut rt, table, "К6");
    set_cell(&mut rt, row1, "К6", Value::int(123));
    assert_eq!(cell(&mut rt, row1, "К6"), Value::int(123));
    assert_eq!(cell(&mut rt, row2, "К6"), Value::undefined());
    let _ = k2;

    // Invalid names.
    let bad_name = s(&mut rt, "!@#");
    assert!(call_result(&mut rt, cols, "Добавить", &[bad_name]).is_err());
    let bad_name = s(&mut rt, "!@#");
    assert!(call_result(&mut rt, cols, "Вставить", &[Value::int(0), bad_name]).is_err());

    // Invalid index arguments.
    let msg = bsl_message(call_result(&mut rt, cols, "Индекс", &[Value::int(0)]));
    assert!(msg.contains("Неверный тип аргумента"), "message: {msg}");
    let msg = bsl_message(call_result(&mut rt, cols, "Индекс", &[table]));
    assert!(msg.contains("Неверный тип аргумента"), "message: {msg}");

    // Column rename and width.
    let new_name = s(&mut rt, "НовоеИмя");
    set_field(&mut rt, k2, "Имя", new_name);
    assert_eq!(cell_text(&mut rt, k2, "Имя"), "НовоеИмя");
    let renamed = field(&mut rt, cols, "НовоеИмя");
    assert!(values_equal(&rt.heap, renamed, k2).unwrap());
    set_field(&mut rt, k2, "Ширина", Value::int(15));
    assert_eq!(field(&mut rt, k2, "Ширина"), Value::int(15));

    // Clear columns keeps rows.
    call(&mut rt, cols, "Очистить", &[]);
    assert_eq!(column_count(&mut rt, table), 0);
    assert_eq!(row_count(&mut rt, table), 2);
}

#[test]
fn row_add_insert_delete_move_and_errors() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "Индекс");
    for index in 1..=5 {
        let row = add_row(&mut rt, table);
        set_cell(&mut rt, row, "Индекс", Value::int(index));
    }
    let row_ids: Vec<Value> = (0..5).map(|index| row_at(&mut rt, table, index)).collect();

    // Move by row object and offset.
    call(&mut rt, table, "Сдвинуть", &[row_ids[1], Value::int(-1)]);
    let first = row_at(&mut rt, table, 0);
    assert_eq!(cell(&mut rt, first, "Индекс"), Value::int(2));
    let second = row_at(&mut rt, table, 1);
    assert_eq!(cell(&mut rt, second, "Индекс"), Value::int(1));
    call(&mut rt, table, "Сдвинуть", &[row_ids[0], Value::int(2)]);
    let fourth = row_at(&mut rt, table, 3);
    assert_eq!(cell(&mut rt, fourth, "Индекс"), Value::int(1));

    let order = |rt: &mut Runtime| -> Vec<i64> {
        let count = row_count(rt, table);
        (0..count)
            .map(|index| {
                let row = row_at(rt, table, index);
                cell(rt, row, "Индекс").as_int().unwrap()
            })
            .collect()
    };
    assert_eq!(order(&mut rt), vec![2, 3, 4, 1, 5]);

    call(&mut rt, table, "Сдвинуть", &[Value::int(3), Value::int(-2)]);
    assert_eq!(order(&mut rt), vec![2, 1, 3, 4, 5]);
    call(&mut rt, table, "Сдвинуть", &[Value::int(1), Value::int(2)]);
    assert_eq!(order(&mut rt), vec![2, 3, 4, 1, 5]);

    // String arguments are converted to numeric offsets/indices.
    let arg1 = s(&mut rt, "2");
    let arg2 = s(&mut rt, "2");
    call(&mut rt, table, "Сдвинуть", &[arg1, arg2]);
    assert_eq!(order(&mut rt), vec![2, 3, 1, 5, 4]);
    let arg1 = s(&mut rt, "1");
    let arg2 = s(&mut rt, "2");
    call(&mut rt, table, "Сдвинуть", &[arg1, arg2]);
    assert_eq!(order(&mut rt), vec![2, 1, 5, 3, 4]);
    call(&mut rt, table, "Сдвинуть", &[Value::int(0), Value::int(4)]);
    assert_eq!(order(&mut rt), vec![1, 5, 3, 4, 2]);
    call(&mut rt, table, "Сдвинуть", &[Value::int(4), Value::int(-4)]);
    assert_eq!(order(&mut rt), vec![2, 1, 5, 3, 4]);

    // Move errors.
    let msg = bsl_message(call_result(
        &mut rt,
        table,
        "Сдвинуть",
        &[Value::int(0), Value::int(5)],
    ));
    assert_eq!(msg, "Неправильное смещение внутри коллекции");
    let msg = bsl_message(call_result(
        &mut rt,
        table,
        "Сдвинуть",
        &[Value::int(1), Value::int(-6)],
    ));
    assert_eq!(msg, "Неправильное смещение внутри коллекции");
    let msg = bsl_message(call_result(
        &mut rt,
        table,
        "Сдвинуть",
        &[Value::int(10), Value::int(2)],
    ));
    assert_eq!(msg, "Значение индекса выходит за пределы диапазона");
    let bad = s(&mut rt, "ё");
    let msg = bsl_message(call_result(
        &mut rt,
        table,
        "Сдвинуть",
        &[bad, Value::int(2)],
    ));
    assert_eq!(msg, "Неверный тип аргумента");

    let other = new_table(&mut rt);
    add_column(&mut rt, other, "Индекс");
    let foreign = add_row(&mut rt, other);
    let msg = bsl_message(call_result(
        &mut rt,
        table,
        "Сдвинуть",
        &[foreign, Value::int(2)],
    ));
    assert_eq!(msg, "Строка не принадлежит таблице значений");

    // Delete by row and by index.
    let snapshot = order(&mut rt);
    let first = row_at(&mut rt, table, 0);
    call(&mut rt, table, "Удалить", &[first]);
    assert_eq!(row_count(&mut rt, table), 4);
    assert_eq!(order(&mut rt), snapshot[1..].to_vec());
    call(&mut rt, table, "Удалить", &[Value::int(1)]);
    assert_eq!(row_count(&mut rt, table), 3);

    // Insert out of bounds appends.
    let inserted = call(&mut rt, table, "Вставить", &[Value::int(8)]);
    set_cell(&mut rt, inserted, "Индекс", Value::int(-2));
    assert_eq!(row_count(&mut rt, table), 4);
    let last = row_at(&mut rt, table, 3);
    assert_eq!(cell(&mut rt, last, "Индекс"), Value::int(-2));

    // Get / index errors.
    let msg = bsl_message(call_result(&mut rt, table, "Получить", &[Value::int(-1)]));
    assert!(
        msg.contains("Значение индекса выходит за пределы"),
        "message: {msg}"
    );
    let row = add_row(&mut rt, table);
    let msg = bsl_message(call_result(&mut rt, row, "Получить", &[Value::int(-1)]));
    assert!(
        msg.contains("Значение индекса выходит за пределы"),
        "message: {msg}"
    );
    let msg = bsl_message(
        rt.index_get(row, Value::int(-1))
            .map(|_| Value::undefined()),
    );
    assert!(
        msg.contains("Значение индекса выходит за пределы"),
        "message: {msg}"
    );

    // Table.Индекс rejects non-row arguments.
    let arg = s(&mut rt, "Тест");
    assert!(call_result(&mut rt, table, "Индекс", &[arg]).is_err());
}

#[test]
fn row_cell_access_member_index_and_type_coercion() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    let _k1 = add_column(&mut rt, table, "Ключ");
    let _k2 = add_column(&mut rt, table, "Значение");
    let row = add_row(&mut rt, table);

    set_cell_s(&mut rt, row, "Ключ", "abc");
    set_cell(&mut rt, row, "Значение", Value::int(42));
    assert_eq!(cell_text(&mut rt, row, "Ключ"), "abc");
    assert_eq!(cell(&mut rt, row, "Значение"), Value::int(42));
    let key_name = s(&mut rt, "Ключ");
    let new_key = s(&mut rt, "xyz");
    rt.index_set(row, key_name, new_key).unwrap();
    let key_name = s(&mut rt, "Ключ");
    let got = rt.index_get(row, key_name).unwrap();
    assert_eq!(text(&rt, got), "xyz");
    rt.index_set(row, Value::int(1), Value::int(7)).unwrap();
    assert_eq!(rt.index_get(row, Value::int(1)).unwrap(), Value::int(7));
    let searched = call(&mut rt, row, "Получить", &[Value::int(0)]);
    assert_eq!(text(&rt, searched), "xyz");

    // Deleted column is no longer accessible through old row indexes.
    let cols = columns(&mut rt, table);
    call_s(&mut rt, cols, "Удалить", "Ключ");
    let key_name = s(&mut rt, "Ключ");
    assert!(rt.index_get(row, key_name).is_err());
    assert_eq!(row_count(&mut rt, table), 1);

    // String coercion and Undefined -> empty string.
    let typed = new_table(&mut rt);
    let string_desc = new_desc(&mut rt, "Строка");
    add_typed_column(&mut rt, typed, "Строка", string_desc);
    let r = add_row(&mut rt, typed);
    set_cell(&mut rt, r, "Строка", Value::int(1));
    let one = s(&mut rt, "1");
    let stored = cell(&mut rt, r, "Строка");
    assert!(values_equal(&rt.heap, stored, one).unwrap());
    set_cell(&mut rt, r, "Строка", Value::undefined());
    let empty = s(&mut rt, "");
    let stored = cell(&mut rt, r, "Строка");
    assert!(values_equal(&rt.heap, stored, empty).unwrap());

    // Multi-type descriptor preserves matching runtime types.
    let multi_desc = new_desc(&mut rt, "Строка,Число");
    add_typed_column(&mut rt, typed, "Мульти", multi_desc);
    set_cell(&mut rt, r, "Мульти", Value::int(1));
    assert_eq!(cell(&mut rt, r, "Мульти"), Value::int(1));
    set_cell_s(&mut rt, r, "Мульти", "ъ");
    let value = s(&mut rt, "ъ");
    let stored = cell(&mut rt, r, "Мульти");
    assert!(values_equal(&rt.heap, stored, value).unwrap());
    set_cell(&mut rt, r, "Мульти", Value::undefined());
    assert_eq!(cell(&mut rt, r, "Мульти"), Value::undefined());

    // Row iteration yields table rows in order.
    let iteration_table = make_sample_table(&mut rt);
    let iterator = rt.alloc_iterator(iteration_table).unwrap();
    let mut seen = 0;
    loop {
        let (value, done) = rt.iterator_next(iterator).unwrap();
        if done {
            break;
        }
        assert_eq!(type_name(&rt.heap, value), "СтрокаТаблицыЗначений");
        seen += 1;
    }
    assert_eq!(seen, 5);
}

#[test]
fn copy_variants_and_column_copy() {
    let mut rt = Runtime::new();
    let table = make_sample_table(&mut rt);
    add_column(&mut rt, table, "Третья");
    let all = call(&mut rt, table, "Скопировать", &[]);
    assert_eq!(row_count(&mut rt, all), 5);
    assert_eq!(column_count(&mut rt, all), 3);
    for index in 0..5 {
        let source = row_at(&mut rt, table, index);
        let target = row_at(&mut rt, all, index);
        assert!(!values_equal(&rt.heap, source, target).unwrap());
        let source_key = cell(&mut rt, source, "Ключ");
        let target_key = cell(&mut rt, target, "Ключ");
        assert!(values_equal(&rt.heap, source_key, target_key).unwrap());
        let source_value = cell(&mut rt, source, "Значение");
        let target_value = cell(&mut rt, target, "Значение");
        assert!(values_equal(&rt.heap, source_value, target_value).unwrap());
    }

    let rows = rt.new_object("Массив", &[]).unwrap();
    let first = row_at(&mut rt, table, 0);
    let third = row_at(&mut rt, table, 2);
    call(&mut rt, rows, "Добавить", &[first]);
    call(&mut rt, rows, "Добавить", &[third]);
    let by_rows = call(&mut rt, table, "Скопировать", &[rows]);
    assert_eq!(row_count(&mut rt, by_rows), 2);
    assert_eq!(column_count(&mut rt, by_rows), 3);
    let clone_first = row_at(&mut rt, by_rows, 0);
    let cloned_key = cell(&mut rt, clone_first, "Ключ");
    let expected_key = s(&mut rt, "Ключ1");
    assert!(values_equal(&rt.heap, cloned_key, expected_key).unwrap());

    let spec = s(&mut rt, "Ключ, Значение");
    let subset = call(&mut rt, table, "Скопировать", &[rows, spec]);
    assert_eq!(row_count(&mut rt, subset), 2);
    assert_eq!(column_count(&mut rt, subset), 2);

    let empty_spec = s(&mut rt, "");
    let empty_copy = call(
        &mut rt,
        table,
        "Скопировать",
        &[Value::omitted(), empty_spec],
    );
    assert_eq!(row_count(&mut rt, empty_copy), 5);
    assert_eq!(column_count(&mut rt, empty_copy), 3);

    let filter_key = s(&mut rt, "Значение");
    let filter = rt.alloc_structure_with(vec![("Значение".to_string(), Value::int(4))]);
    let _ = filter_key;
    let spec = s(&mut rt, "Ключ");
    let filtered = call(&mut rt, table, "Скопировать", &[filter, spec]);
    assert_eq!(row_count(&mut rt, filtered), 1);
    assert_eq!(column_count(&mut rt, filtered), 1);
    let filtered_row = row_at(&mut rt, filtered, 0);
    let filtered_key = cell(&mut rt, filtered_row, "Ключ");
    let expected_key = s(&mut rt, "Ключ4");
    assert!(values_equal(&rt.heap, filtered_key, expected_key).unwrap());

    let copied_columns = call(&mut rt, table, "СкопироватьКолонки", &[]);
    assert_eq!(column_count(&mut rt, copied_columns), 3);
    assert_eq!(row_count(&mut rt, copied_columns), 0);
    let copied_cols = columns(&mut rt, copied_columns);
    let col0 = rt.index_get(copied_cols, Value::int(0)).unwrap();
    assert_eq!(cell_text(&mut rt, col0, "Имя"), "Ключ");

    // Foreign row in the array is rejected.
    let other = new_table(&mut rt);
    add_column(&mut rt, other, "Тест");
    let foreign = add_row(&mut rt, other);
    let bad_rows = rt.new_object("Массив", &[]).unwrap();
    call(&mut rt, bad_rows, "Добавить", &[foreign]);
    assert!(call_result(&mut rt, table, "Скопировать", &[bad_rows]).is_err());
}

#[test]
fn unload_and_load_column() {
    let mut rt = Runtime::new();
    let table = make_sample_table(&mut rt);
    let keys = call_s(&mut rt, table, "ВыгрузитьКолонку", "Ключ");
    assert_eq!(int_value(&mut rt, keys, "Количество", &[]), 5);
    let first_key = rt.index_get(keys, Value::int(0)).unwrap();
    let expected_key = s(&mut rt, "Ключ1");
    assert!(values_equal(&rt.heap, first_key, expected_key).unwrap());

    let by_index = call(&mut rt, table, "ВыгрузитьКолонку", &[Value::int(1)]);
    assert_eq!(
        rt.index_get(by_index, Value::int(4)).unwrap(),
        Value::int(5)
    );
    let cols = columns(&mut rt, table);
    let col = field(&mut rt, cols, "Значение");
    let by_column = call(&mut rt, table, "ВыгрузитьКолонку", &[col]);
    assert_eq!(
        rt.index_get(by_column, Value::int(2)).unwrap(),
        Value::int(3)
    );

    let values = rt.new_object("Массив", &[]).unwrap();
    for value in [10, 20, 30, 40, 50] {
        call(&mut rt, values, "Добавить", &[Value::int(value)]);
    }
    let col_name = s(&mut rt, "Значение");
    call(&mut rt, table, "ЗагрузитьКолонку", &[values, col_name]);
    let row3 = row_at(&mut rt, table, 3);
    assert_eq!(cell(&mut rt, row3, "Значение"), Value::int(40));
    let total_col = s(&mut rt, "Значение");
    let total = int_value(&mut rt, table, "Итог", &[total_col]);
    assert_eq!(total, 150);

    // Invalid array argument reports a BSL error, not a panic/NRE.
    let bad_arg = s(&mut rt, "Значение");
    let msg = bsl_message(call_result(
        &mut rt,
        table,
        "ЗагрузитьКолонку",
        &[Value::int(8), bad_arg],
    ));
    assert!(!msg.contains("NullReferenceException"), "message: {msg}");
    assert!(call_s_result(&mut rt, table, "ВыгрузитьКолонку", "Нет").is_err());
}

#[test]
fn find_and_find_rows_strict_typed() {
    let mut rt = Runtime::new();
    let table = make_sample_table(&mut rt);
    let found = call_s2(&mut rt, table, "Найти", "Ключ2", "Ключ");
    let row2 = cell(&mut rt, found, "Значение");
    assert_eq!(row2, Value::int(2));

    // Empty columns spec means all columns.
    let by_value = call_s2(&mut rt, table, "Найти", "4", "");
    let _ = by_value;
    let args = [Value::int(4), s(&mut rt, "")];
    let by_value = call(&mut rt, table, "Найти", &args);
    let found_value = cell(&mut rt, by_value, "Значение");
    assert_eq!(found_value, Value::int(4));

    // Multiple columns: match in any selected column.
    let multi = new_table(&mut rt);
    for name in ["А", "Б", "В"] {
        add_column(&mut rt, multi, name);
    }
    let row = add_row(&mut rt, multi);
    set_cell_s(&mut rt, row, "А", "ЗначениеА");
    set_cell_s(&mut rt, row, "Б", "ЗначениеБ");
    set_cell_s(&mut rt, row, "В", "ЗначениеВ");
    let found = call_s2(&mut rt, multi, "Найти", "ЗначениеБ", "А, Б");
    assert!(values_equal(&rt.heap, found, row).unwrap());
    let missed = call_s2(&mut rt, multi, "Найти", "ЗначениеВ", "А, Б");
    assert!(values_equal(&rt.heap, missed, Value::undefined()).unwrap());
    let found = call_s(&mut rt, multi, "Найти", "ЗначениеВ");
    assert!(values_equal(&rt.heap, found, row).unwrap());

    // Bool is not equal to numbers.
    let typed = new_table(&mut rt);
    add_column(&mut rt, typed, "Кол1");
    add_column(&mut rt, typed, "Кол2");
    let r1 = add_row(&mut rt, typed);
    let r2 = add_row(&mut rt, typed);
    set_cell(&mut rt, r1, "Кол1", Value::int(1));
    set_cell(&mut rt, r1, "Кол2", Value::int(0));
    set_cell(&mut rt, r2, "Кол1", Value::int(0));
    set_cell(&mut rt, r2, "Кол2", Value::int(1));
    let found_true = call(&mut rt, typed, "Найти", &[Value::bool(true)]);
    assert!(values_equal(&rt.heap, found_true, Value::undefined()).unwrap());
    let found_false = call(&mut rt, typed, "Найти", &[Value::bool(false)]);
    assert!(values_equal(&rt.heap, found_false, Value::undefined()).unwrap());

    // НайтиСтроки filter matching.
    let rows_table = new_table(&mut rt);
    add_column(&mut rt, rows_table, "Ключ");
    add_column(&mut rt, rows_table, "Значение");
    for index in 1..=8 {
        let r = add_row(&mut rt, rows_table);
        if index % 2 == 1 {
            set_cell_s(&mut rt, r, "Ключ", "Истина");
            set_cell(&mut rt, r, "Значение", Value::bool(true));
        } else {
            set_cell_s(&mut rt, r, "Ключ", "Ложь");
            set_cell(&mut rt, r, "Значение", Value::bool(false));
        }
    }
    let filter_key = s(&mut rt, "Истина");
    let filter = rt.alloc_structure_with(vec![
        ("Ключ".to_string(), filter_key),
        ("Значение".to_string(), Value::bool(true)),
    ]);
    let matched = call(&mut rt, rows_table, "НайтиСтроки", &[filter]);
    assert_eq!(int_value(&mut rt, matched, "Количество", &[]), 4);
    let expected_key = s(&mut rt, "Истина");
    for index in 0..4 {
        let r = rt.index_get(matched, Value::int(index)).unwrap();
        let key = cell(&mut rt, r, "Ключ");
        assert!(values_equal(&rt.heap, key, expected_key).unwrap());
        let value = cell(&mut rt, r, "Значение");
        assert!(values_equal(&rt.heap, value, Value::bool(true)).unwrap());
    }

    // Missing filter column must be a BSL error.
    let absent = s(&mut rt, "НетКолонки");
    let filter = rt.alloc_structure_with(vec![
        ("Ключ".to_string(), Value::int(1)),
        ("НетКолонки".to_string(), Value::int(2)),
    ]);
    let _ = absent;
    let msg = bsl_message(call_result(&mut rt, rows_table, "НайтиСтроки", &[filter]));
    assert!(!msg.contains("NullException"), "message: {msg}");
}

#[test]
fn sort_distinguishes_fractional_dates_by_ticks() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "Д");
    let base_args = [
        Value::int(2026),
        Value::int(2),
        Value::int(1),
        Value::int(15),
        Value::int(30),
        Value::int(45),
    ];
    let base = rt.call_builtin("Дата", &base_args).unwrap();
    let delta = rt.alloc_decimal(Decimal::parse("0.001").unwrap());
    let fractional = rt.binary(BinOp::Add, base, delta).unwrap();
    let delta2 = rt.alloc_decimal(Decimal::parse("0.002").unwrap());
    let after = rt.binary(BinOp::Add, base, delta2).unwrap();

    for value in [after, fractional, base] {
        let row = add_row(&mut rt, table);
        set_cell(&mut rt, row, "Д", value);
    }
    call_s(&mut rt, table, "Сортировать", "Д");
    let mut sorted = Vec::new();
    for index in 0..3 {
        let row = row_at(&mut rt, table, index);
        sorted.push(cell(&mut rt, row, "Д"));
    }
    assert!(values_equal(&rt.heap, sorted[0], base).unwrap());
    assert!(values_equal(&rt.heap, sorted[1], fractional).unwrap());
    assert!(values_equal(&rt.heap, sorted[2], after).unwrap());
    assert!(!values_equal(&rt.heap, sorted[0], sorted[1]).unwrap());
    assert!(!values_equal(&rt.heap, sorted[1], sorted[2]).unwrap());
}

#[test]
fn sort_by_columns_directions_and_mixed_types() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "Тест");
    for value in [5, 10, -2] {
        let row = add_row(&mut rt, table);
        set_cell(&mut rt, row, "Тест", Value::int(value));
    }
    call_s(&mut rt, table, "Сортировать", "Тест");
    let values: Vec<i64> = (0..3)
        .map(|index| {
            let row = row_at(&mut rt, table, index);
            cell(&mut rt, row, "Тест").as_int().unwrap()
        })
        .collect();
    assert_eq!(values, vec![-2, 5, 10]);

    call_s(&mut rt, table, "Сортировать", "Тест УБЫВ");
    let values: Vec<i64> = (0..3)
        .map(|index| {
            let row = row_at(&mut rt, table, index);
            cell(&mut rt, row, "Тест").as_int().unwrap()
        })
        .collect();
    assert_eq!(values, vec![10, 5, -2]);

    // Multi-column with extra whitespace.
    let multi = new_table(&mut rt);
    add_column(&mut rt, multi, "Тест");
    add_column(&mut rt, multi, "Тест2");
    let r1 = add_row(&mut rt, multi);
    set_cell(&mut rt, r1, "Тест", Value::int(1));
    set_cell(&mut rt, r1, "Тест2", Value::int(2));
    let r2 = add_row(&mut rt, multi);
    set_cell(&mut rt, r2, "Тест", Value::int(1));
    set_cell(&mut rt, r2, "Тест2", Value::int(1));
    call_s(
        &mut rt,
        multi,
        "Сортировать",
        "   Тест   УБЫВ   , Тест2   ВОЗР   ",
    );
    let first = row_at(&mut rt, multi, 0);
    assert_eq!(cell(&mut rt, first, "Тест2"), Value::int(1));

    // Invalid sort spec extra token.
    assert!(call_s_result(
        &mut rt,
        multi,
        "Сортировать",
        "Тест УБЫВ и_лишнее_через_пробел"
    )
    .is_err());

    // Mixed types sorting order.
    let mixed = new_table(&mut rt);
    add_column(&mut rt, mixed, "Тест");
    let type_string = rt.new_type("Строка");
    let type_bool = rt.new_type("Булево");
    let structure = rt.new_object("Структура", &[]).unwrap();
    let array = rt.new_object("Массив", &[]).unwrap();
    let type_array = rt.new_type("Массив");
    let str2 = s(&mut rt, "Стр2");
    let str_hard = s(&mut rt, "СтрЪ");
    for value in [
        type_string,
        str2,
        str_hard,
        structure,
        array,
        Value::null(),
        type_bool,
        type_array,
    ] {
        let row = add_row(&mut rt, mixed);
        set_cell(&mut rt, row, "Тест", value);
    }
    call_s(&mut rt, mixed, "Сортировать", "Тест");
    let first_row = row_at(&mut rt, mixed, 0);
    assert_eq!(cell(&mut rt, first_row, "Тест"), Value::null());
    let row1 = row_at(&mut rt, mixed, 1);
    let cell_str2 = cell(&mut rt, row1, "Тест");
    let expected_str2 = s(&mut rt, "Стр2");
    assert!(values_equal(&rt.heap, cell_str2, expected_str2).unwrap());
    let row2 = row_at(&mut rt, mixed, 2);
    let cell_str_hard = cell(&mut rt, row2, "Тест");
    let expected_str_hard = s(&mut rt, "СтрЪ");
    assert!(values_equal(&rt.heap, cell_str_hard, expected_str_hard).unwrap());
    let row3 = row_at(&mut rt, mixed, 3);
    let value3 = cell(&mut rt, row3, "Тест");
    assert_eq!(type_name(&rt.heap, value3), "Массив");
    let row4 = row_at(&mut rt, mixed, 4);
    let value4 = cell(&mut rt, row4, "Тест");
    assert_eq!(type_name(&rt.heap, value4), "Структура");
    let row5 = row_at(&mut rt, mixed, 5);
    let cell_bool_type = cell(&mut rt, row5, "Тест");
    let expected_bool_type = rt.new_type("Булево");
    assert!(values_equal(&rt.heap, cell_bool_type, expected_bool_type).unwrap());

    // String ordering with Cyrillic and ё.
    let strings = new_table(&mut rt);
    add_column(&mut rt, strings, "Тест");
    for value in ["Ели", "ежи", "Ёлки", "ёжики"] {
        let row = add_row(&mut rt, strings);
        set_cell_s(&mut rt, row, "Тест", value);
    }
    call_s(&mut rt, strings, "Сортировать", "Тест");
    let order: Vec<String> = (0..4)
        .map(|index| {
            let row = row_at(&mut rt, strings, index);
            cell_text(&mut rt, row, "Тест")
        })
        .collect();
    assert_eq!(order, vec!["ежи", "ёжики", "Ели", "Ёлки"]);
}

#[test]
fn collapse_groups_sums_and_empty_specs() {
    let mut rt = Runtime::new();
    let table = make_sample_table(&mut rt);
    let keys_only = call_s(&mut rt, table, "Свернуть", "Ключ");
    let _ = keys_only;
    assert_eq!(row_count(&mut rt, table), 5);
    let table2 = make_sample_table(&mut rt);
    call_s2(&mut rt, table2, "Свернуть", "", "Значение");
    assert_eq!(row_count(&mut rt, table2), 1);
    assert_eq!(column_count(&mut rt, table2), 1);
    let row = row_at(&mut rt, table2, 0);
    assert_eq!(cell(&mut rt, row, "Значение"), Value::int(15));

    // Group by one column, sum another.
    let data = new_table(&mut rt);
    add_column(&mut rt, data, "Ключ");
    add_column(&mut rt, data, "Сумма");
    add_column(&mut rt, data, "Лишняя");
    for (key, amount, extra) in [
        ("a", 1, 10),
        ("b", 2, 20),
        ("a", 3, 30),
        ("b", 4, 40),
        ("a", 5, 50),
    ] {
        let row = add_row(&mut rt, data);
        set_cell_s(&mut rt, row, "Ключ", key);
        set_cell(&mut rt, row, "Сумма", Value::int(amount));
        set_cell(&mut rt, row, "Лишняя", Value::int(extra));
    }
    call_s2(&mut rt, data, "Свернуть", "Ключ", "Сумма");
    assert_eq!(row_count(&mut rt, data), 2);
    assert_eq!(column_count(&mut rt, data), 2);
    let a_row = call_s2(&mut rt, data, "Найти", "a", "Ключ");
    assert_eq!(cell(&mut rt, a_row, "Сумма"), Value::int(9));
    let b_row = call_s2(&mut rt, data, "Найти", "b", "Ключ");
    assert_eq!(cell(&mut rt, b_row, "Сумма"), Value::int(6));

    // Mixed numeric/date sum ignores non-numeric values.
    let mixed = new_table(&mut rt);
    add_column(&mut rt, mixed, "Ключ");
    add_column(&mut rt, mixed, "Сумма");
    for (key, amount) in [
        ("a", Some(1)),
        ("a", None),
        ("b", Some(1)),
        ("a", None),
        ("b", None),
        ("a", Some(1)),
    ] {
        let row = add_row(&mut rt, mixed);
        set_cell_s(&mut rt, row, "Ключ", key);
        match amount {
            Some(value) => set_cell(&mut rt, row, "Сумма", Value::int(value)),
            None => set_cell(&mut rt, row, "Сумма", Value::date(0)),
        }
    }
    call_s2(&mut rt, mixed, "Свернуть", "Ключ", "Сумма");
    let a_row = call_s2(&mut rt, mixed, "Найти", "a", "Ключ");
    assert_eq!(cell(&mut rt, a_row, "Сумма"), Value::int(2));
    let b_row = call_s2(&mut rt, mixed, "Найти", "b", "Ключ");
    assert_eq!(cell(&mut rt, b_row, "Сумма"), Value::int(1));

    // Strict typed key groups: number 12 and string "12" are distinct.
    let keys = new_table(&mut rt);
    add_column(&mut rt, keys, "Ключ");
    add_column(&mut rt, keys, "Сумма");
    let numeric_key = Value::int(12);
    let string_key = s(&mut rt, "12");
    for (key, amount) in [(numeric_key, 1), (string_key, 2)] {
        let row = add_row(&mut rt, keys);
        set_cell(&mut rt, row, "Ключ", key);
        set_cell(&mut rt, row, "Сумма", Value::int(amount));
    }
    call_s2(&mut rt, keys, "Свернуть", "Ключ", "Сумма");
    assert_eq!(row_count(&mut rt, keys), 2);
    let arg = Value::int(12);
    let col = s(&mut rt, "Ключ");
    let num_row = call(&mut rt, keys, "Найти", &[arg, col]);
    assert_eq!(cell(&mut rt, num_row, "Сумма"), Value::int(1));
    let arg = s(&mut rt, "12");
    let col = s(&mut rt, "Ключ");
    let str_row = call(&mut rt, keys, "Найти", &[arg, col]);
    assert_eq!(cell(&mut rt, str_row, "Сумма"), Value::int(2));

    // Comma/whitespace edge cases.
    let edge = new_table(&mut rt);
    add_column(&mut rt, edge, "Тест");
    add_column(&mut rt, edge, "Тест2");
    add_row(&mut rt, edge);
    call_s2(&mut rt, edge, "Свернуть", ", Тест", "Тест2,");
    assert!(call_s2_result(&mut rt, edge, "Свернуть", "Тест, ", "Тест2").is_err());
}

#[test]
fn fill_values_totals_and_empty_column_specs() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "Тест");
    add_column(&mut rt, table, "Второй");
    let row = add_row(&mut rt, table);
    set_cell(&mut rt, row, "Тест", Value::int(1));
    let spec = s(&mut rt, "");
    call(&mut rt, table, "ЗаполнитьЗначения", &[Value::int(3), spec]);
    assert_eq!(cell(&mut rt, row, "Тест"), Value::int(3));
    assert_eq!(cell(&mut rt, row, "Второй"), Value::int(3));

    let spec = s(&mut rt, "Тест");
    call(&mut rt, table, "ЗаполнитьЗначения", &[Value::int(7), spec]);
    assert_eq!(cell(&mut rt, row, "Тест"), Value::int(7));
    assert_eq!(cell(&mut rt, row, "Второй"), Value::int(3));

    // Totals without descriptor sum numeric values, zero when none.
    let numeric = new_table(&mut rt);
    add_column(&mut rt, numeric, "Количество");
    add_column(&mut rt, numeric, "Цена");
    add_column(&mut rt, numeric, "Сумма");
    for index in 1..=5 {
        let row = add_row(&mut rt, numeric);
        set_cell(&mut rt, row, "Количество", Value::int(index));
        set_cell(&mut rt, row, "Цена", Value::int(index * 10));
        set_cell(&mut rt, row, "Сумма", Value::int(index * index));
    }
    let expected_total: i64 = (1..=5).map(|v| v * v).sum();
    let name = s(&mut rt, "Сумма");
    assert_eq!(int_value(&mut rt, numeric, "Итог", &[name]), expected_total);
    assert_eq!(
        int_value(&mut rt, numeric, "Итог", &[Value::int(2)]),
        expected_total
    );
    let cols = columns(&mut rt, numeric);
    let sum_col = field(&mut rt, cols, "Сумма");
    assert_eq!(
        int_value(&mut rt, numeric, "Итог", &[sum_col]),
        expected_total
    );

    // Type descriptor rules for totals.
    let text_desc = new_desc(&mut rt, "Строка");
    let text_table = new_table(&mut rt);
    add_typed_column(&mut rt, text_table, "Тест", text_desc);
    for value in [Value::int(-3), s(&mut rt, "7"), s(&mut rt, "ц5")] {
        let row = add_row(&mut rt, text_table);
        set_cell(&mut rt, row, "Тест", value);
    }
    let col = s(&mut rt, "Тест");
    assert_eq!(int_value(&mut rt, text_table, "Итог", &[col]), 4);

    let string_number_desc = new_desc(&mut rt, "Строка,Число");
    let multi_table = new_table(&mut rt);
    add_typed_column(&mut rt, multi_table, "Тест", string_number_desc);
    for value in [Value::int(-3), s(&mut rt, "7"), s(&mut rt, "ц5")] {
        let row = add_row(&mut rt, multi_table);
        set_cell(&mut rt, row, "Тест", value);
    }
    let col = s(&mut rt, "Тест");
    assert_eq!(int_value(&mut rt, multi_table, "Итог", &[col]), -3);

    let string_date_desc = new_desc(&mut rt, "Строка,Дата");
    let date_table = new_table(&mut rt);
    add_typed_column(&mut rt, date_table, "Тест", string_date_desc);
    for value in [Value::int(-3), s(&mut rt, "7"), s(&mut rt, "ц5")] {
        let row = add_row(&mut rt, date_table);
        set_cell(&mut rt, row, "Тест", value);
    }
    let col = s(&mut rt, "Тест");
    let total = call(&mut rt, date_table, "Итог", &[col]);
    assert_eq!(total, Value::undefined());

    // No numeric values without descriptor -> 0.
    let plain = new_table(&mut rt);
    add_column(&mut rt, plain, "Тест");
    for value in ["без", "числовых", "значений"] {
        let row = add_row(&mut rt, plain);
        set_cell_s(&mut rt, row, "Тест", value);
    }
    let col = s(&mut rt, "Тест");
    assert_eq!(int_value(&mut rt, plain, "Итог", &[col]), 0);
}

#[test]
fn indexed_search_finds_matching_and_missing_rows() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "СИндексом");
    add_column(&mut rt, table, "БезИндекса");
    let indices = field(&mut rt, table, "Индексы");
    assert_eq!(type_name(&rt.heap, indices), "ИндексыТаблицыЗначений");
    let index = call_s(&mut rt, indices, "Добавить", "СИндексом");
    assert_eq!(type_name(&rt.heap, index), "ИндексТаблицыЗначений");

    for index in 0..100 {
        let row = add_row(&mut rt, table);
        let key_text = format!("Ключ{index}");
        let key = s(&mut rt, &key_text);
        let other = s(&mut rt, &key_text);
        set_cell(&mut rt, row, "СИндексом", key);
        set_cell(&mut rt, row, "БезИндекса", other);
    }
    let needle = s(&mut rt, "Ключ50");
    let col = s(&mut rt, "СИндексом");
    let found = call(&mut rt, table, "Найти", &[needle, col]);
    let found_key = cell(&mut rt, found, "СИндексом");
    let expected = s(&mut rt, "Ключ50");
    assert!(values_equal(&rt.heap, found_key, expected).unwrap());
    let needle = s(&mut rt, "Ключ999");
    let col = s(&mut rt, "СИндексом");
    let missing = call(&mut rt, table, "Найти", &[needle, col]);
    assert_eq!(missing, Value::undefined());

    // Mutating an indexed cell updates the lookup.
    let new_value = s(&mut rt, "Новый");
    set_cell(&mut rt, found, "СИндексом", new_value);
    let needle = s(&mut rt, "Ключ50");
    let col = s(&mut rt, "СИндексом");
    let old = call(&mut rt, table, "Найти", &[needle, col]);
    assert_eq!(old, Value::undefined());
    let needle = s(&mut rt, "Новый");
    let col = s(&mut rt, "СИндексом");
    let updated = call(&mut rt, table, "Найти", &[needle, col]);
    assert!(values_equal(&rt.heap, updated, found).unwrap());

    // Partial/multi-column search returns first row in table order.
    let partial = new_table(&mut rt);
    add_column(&mut rt, partial, "Товар");
    add_column(&mut rt, partial, "Цвет");
    let indices = field(&mut rt, partial, "Индексы");
    call_s(&mut rt, indices, "Добавить", "Цвет");
    let c1 = add_row(&mut rt, partial);
    set_cell_s(&mut rt, c1, "Товар", "Иск");
    set_cell_s(&mut rt, c1, "Цвет", "Красный");
    let c2 = add_row(&mut rt, partial);
    set_cell_s(&mut rt, c2, "Товар", "Другой");
    set_cell_s(&mut rt, c2, "Цвет", "Иск");
    let found = call_s2(&mut rt, partial, "Найти", "Иск", "Товар, Цвет");
    assert!(values_equal(&rt.heap, found, c1).unwrap());
}

#[test]
fn table_helpers_format_trim_symbol_and_dates() {
    let mut rt = Runtime::new();
    let format = s(&mut rt, "ЧГ=");
    let formatted = rt
        .call_builtin("Формат", &[Value::int(5000), format])
        .unwrap();
    assert_eq!(text(&rt, formatted), "5000");
    let format = s(&mut rt, "ЧГ=");
    let formatted_zero = rt.call_builtin("Формат", &[Value::int(0), format]).unwrap();
    assert_eq!(text(&rt, formatted_zero), "0");

    let padded = s(&mut rt, "  53 ");
    let trimmed = rt.call_builtin("СокрЛП", &[padded]).unwrap();
    assert_eq!(text(&rt, trimmed), "53");

    let letter = s(&mut rt, "Е");
    let symbol = rt
        .call_builtin("КодСимвола", &[letter, Value::int(1)])
        .unwrap();
    assert_eq!(symbol.as_int(), Some(1045));
    let symbol_text = s(&mut rt, "∃");
    let symbol_default = rt.call_builtin("КодСимвола", &[symbol_text]).unwrap();
    assert_eq!(symbol_default.as_int(), Some(8707));

    let now_value = rt.call_builtin("ТекущаяДата", &[]).unwrap();
    assert_eq!(now_value.tag(), ValueTag::Date);
    let plus_two = rt.binary(BinOp::Add, now_value, Value::int(2)).unwrap();
    assert_eq!(plus_two.tag(), ValueTag::Date);
    assert!(plus_two.as_date().unwrap() > now_value.as_date().unwrap());

    let ms1 = rt
        .call_builtin("ТекущаяУниверсальнаяДатаВМиллисекундах", &[])
        .unwrap();
    assert_eq!(ms1.tag(), ValueTag::Int);
    assert!(ms1.as_int().unwrap() > 0);
}

#[test]
fn table_gc_traces_rows_columns_and_cells() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    let description = new_desc(&mut rt, "Строка");
    let col = add_typed_column(&mut rt, table, "Ключ", description);
    let row = add_row(&mut rt, table);
    let payload = s(&mut rt, "значение ячейки");
    set_cell(&mut rt, row, "Ключ", payload);
    let cols = columns(&mut rt, table);
    let col_id = col.as_obj().unwrap();
    let row_id = row.as_obj().unwrap();
    let desc_id = description.as_obj().unwrap();
    let payload_id = payload.heap_obj().unwrap();
    let cols_id = cols.as_obj().unwrap();

    let _ = rt.heap.collect(&[table]);
    assert!(rt.heap.get(col_id).is_ok(), "column must stay alive");
    assert!(rt.heap.get(row_id).is_ok(), "row must stay alive");
    assert!(
        rt.heap.get(desc_id).is_ok(),
        "type description must stay alive"
    );
    assert!(
        rt.heap.get(payload_id).is_ok(),
        "cell string must stay alive"
    );
    assert!(
        rt.heap.get(cols_id).is_ok(),
        "columns collection must stay alive"
    );
    assert!(rt.heap.get(col_id).is_ok());
    assert!(rt.heap.get(row_id).is_ok());
    assert!(rt.heap.get(desc_id).is_ok());
    assert!(rt.heap.get(payload_id).is_ok());
    assert!(rt.heap.get(cols_id).is_ok());

    let freed = rt.heap.collect(&[]);
    assert!(freed > 0);
    assert!(rt.heap.get(table.as_obj().unwrap()).is_err());
}

#[test]
fn indexed_lookup_handles_key_type_transitions_and_detached_rows() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "К");
    let indices = field(&mut rt, table, "Индексы");
    let index = call_s(&mut rt, indices, "Добавить", "К");
    let row = add_row(&mut rt, table);
    set_cell(&mut rt, row, "К", Value::int(1));

    let col = s(&mut rt, "К");
    let found = call(&mut rt, table, "Найти", &[Value::int(1), col]);
    assert!(values_equal(&rt.heap, found, row).unwrap());

    // Int(1) and Decimal(1.0) are equal by values_equal, but Decimal is not
    // keyable by the fast index. Later transitions must not expose a stale bucket.
    let decimal = rt.alloc_decimal(Decimal::parse("1.0").unwrap());
    set_cell(&mut rt, row, "К", decimal);
    let col = s(&mut rt, "К");
    let found = call(&mut rt, table, "Найти", &[Value::int(1), col]);
    assert!(values_equal(&rt.heap, found, row).unwrap());

    set_cell(&mut rt, row, "К", Value::undefined());
    let col = s(&mut rt, "К");
    let found = call(&mut rt, table, "Найти", &[Value::int(1), col]);
    assert_eq!(found, Value::undefined());

    set_cell(&mut rt, row, "К", Value::int(2));
    let col = s(&mut rt, "К");
    let stale = call(&mut rt, table, "Найти", &[Value::int(1), col]);
    assert_eq!(stale, Value::undefined());
    let col = s(&mut rt, "К");
    let found = call(&mut rt, table, "Найти", &[Value::int(2), col]);
    assert!(values_equal(&rt.heap, found, row).unwrap());

    // Mutating a detached row must not pollute the table's index buckets.
    call(&mut rt, table, "Удалить", &[row]);
    set_cell(&mut rt, row, "К", Value::int(5));
    let col = s(&mut rt, "К");
    let found = call(&mut rt, table, "Найти", &[Value::int(5), col]);
    assert_eq!(found, Value::undefined());

    let new_row = add_row(&mut rt, table);
    set_cell(&mut rt, new_row, "К", Value::int(2));
    let col = s(&mut rt, "К");
    let found = call(&mut rt, table, "Найти", &[Value::int(2), col]);
    assert!(values_equal(&rt.heap, found, new_row).unwrap());
    let _ = index;
}

#[test]
fn index_lifecycle_on_table_clear_and_column_delete() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "К1");
    add_column(&mut rt, table, "К2");
    let indices = field(&mut rt, table, "Индексы");
    call_s(&mut rt, indices, "Добавить", "К1");
    call_s(&mut rt, indices, "Добавить", "К1, К2");
    call_s(&mut rt, indices, "Добавить", "К2");
    assert_eq!(int_value(&mut rt, indices, "Количество", &[]), 3);

    // Table row clear drops all indexes.
    call(&mut rt, table, "Очистить", &[]);
    assert_eq!(row_count(&mut rt, table), 0);
    assert_eq!(int_value(&mut rt, indices, "Количество", &[]), 0);

    // Column delete strips only the removed field from each index's field
    // list (like FieldRemoved) and keeps every index handle.
    let table2 = new_table(&mut rt);
    add_column(&mut rt, table2, "A");
    add_column(&mut rt, table2, "B");
    let indices2 = field(&mut rt, table2, "Индексы");
    call_s(&mut rt, indices2, "Добавить", "A");
    call_s(&mut rt, indices2, "Добавить", "A, B");
    call_s(&mut rt, indices2, "Добавить", "B");
    let r1 = add_row(&mut rt, table2);
    set_cell(&mut rt, r1, "A", Value::int(1));
    set_cell_s(&mut rt, r1, "B", "b1");
    let r2 = add_row(&mut rt, table2);
    set_cell(&mut rt, r2, "A", Value::int(2));
    set_cell_s(&mut rt, r2, "B", "b2");
    let cols2 = columns(&mut rt, table2);
    call_s(&mut rt, cols2, "Удалить", "A");
    assert_eq!(column_count(&mut rt, table2), 1);
    assert_eq!(int_value(&mut rt, indices2, "Количество", &[]), 3);
    let index0 = rt.index_get(indices2, Value::int(0)).unwrap();
    let index1 = rt.index_get(indices2, Value::int(1)).unwrap();
    let index2 = rt.index_get(indices2, Value::int(2)).unwrap();
    assert_eq!(text(&rt, index0), "");
    assert_eq!(text(&rt, index1), "B");
    assert_eq!(text(&rt, index2), "B");
    let empty_index = rt.index_get(indices2, Value::int(0)).unwrap();
    match rt.heap.get(empty_index.as_obj().unwrap()).unwrap() {
        HeapObject::TableIndex(state) => {
            assert!(state.columns.is_empty());
            assert!(state.map.is_none());
        }
        other => panic!("expected TableIndex, got {other:?}"),
    }
    let rebuilt_index = rt.index_get(indices2, Value::int(1)).unwrap();
    match rt.heap.get(rebuilt_index.as_obj().unwrap()).unwrap() {
        HeapObject::TableIndex(state) => {
            assert_eq!(state.columns, vec!["B".to_string()]);
            assert!(state.map.is_some(), "rebuilt map should be present");
        }
        other => panic!("expected TableIndex, got {other:?}"),
    }
    let found = call_s2(&mut rt, table2, "Найти", "b2", "B");
    assert!(values_equal(&rt.heap, found, r2).unwrap());

    // Deleting the only remaining column also leaves empty indexes.
    call_s(&mut rt, cols2, "Удалить", "B");
    assert_eq!(column_count(&mut rt, table2), 0);
    assert_eq!(int_value(&mut rt, indices2, "Количество", &[]), 3);
    for position in 0..3 {
        let handle = rt.index_get(indices2, Value::int(position)).unwrap();
        assert_eq!(text(&rt, handle), "");
    }

    // Deleting the only column of a one-column index matches clearing all
    // columns: the index handle remains with an empty field list.
    let table3 = new_table(&mut rt);
    add_column(&mut rt, table3, "К1");
    let indices3 = field(&mut rt, table3, "Индексы");
    call_s(&mut rt, indices3, "Добавить", "К1");
    let cols3 = columns(&mut rt, table3);
    call_s(&mut rt, cols3, "Удалить", "К1");
    assert_eq!(int_value(&mut rt, indices3, "Количество", &[]), 1);
    let remaining = rt.index_get(indices3, Value::int(0)).unwrap();
    assert_eq!(text(&rt, remaining), "");
    match rt.heap.get(remaining.as_obj().unwrap()).unwrap() {
        HeapObject::TableIndex(state) => assert!(state.map.is_none()),
        other => panic!("expected TableIndex, got {other:?}"),
    }

    // Clearing all columns keeps an index with an empty field list,
    // matching ValueTableIndex.os reference semantics.
    let table4 = new_table(&mut rt);
    add_column(&mut rt, table4, "К1");
    add_column(&mut rt, table4, "К2");
    let indices4 = field(&mut rt, table4, "Индексы");
    call_s(&mut rt, indices4, "Добавить", "К1, К2");
    let cols4 = columns(&mut rt, table4);
    call(&mut rt, cols4, "Очистить", &[]);
    assert_eq!(int_value(&mut rt, indices4, "Количество", &[]), 1);
    let remaining = rt.index_get(indices4, Value::int(0)).unwrap();
    assert_eq!(text(&rt, remaining), "");
}

#[test]
fn find_rows_with_columns_restriction() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "A");
    add_column(&mut rt, table, "B");
    let r1 = add_row(&mut rt, table);
    set_cell(&mut rt, r1, "A", Value::int(1));
    set_cell(&mut rt, r1, "B", Value::int(2));
    let r2 = add_row(&mut rt, table);
    set_cell(&mut rt, r2, "A", Value::int(1));
    set_cell(&mut rt, r2, "B", Value::int(3));
    let r3 = add_row(&mut rt, table);
    set_cell(&mut rt, r3, "A", Value::int(2));
    set_cell(&mut rt, r3, "B", Value::int(2));

    let filter = rt.alloc_structure_with(vec![
        ("A".to_string(), Value::int(1)),
        ("B".to_string(), Value::int(2)),
    ]);

    let all = call(&mut rt, table, "НайтиСтроки", &[filter]);
    assert_eq!(int_value(&mut rt, all, "Количество", &[]), 1);
    let first = rt.index_get(all, Value::int(0)).unwrap();
    assert!(values_equal(&rt.heap, first, r1).unwrap());

    let empty_spec = s(&mut rt, "");
    let all_explicit = call(&mut rt, table, "НайтиСтроки", &[filter, empty_spec]);
    assert_eq!(int_value(&mut rt, all_explicit, "Количество", &[]), 1);

    let only_a = s(&mut rt, "A");
    let matched_a = call(&mut rt, table, "НайтиСтроки", &[filter, only_a]);
    assert_eq!(int_value(&mut rt, matched_a, "Количество", &[]), 2);
    let first = rt.index_get(matched_a, Value::int(0)).unwrap();
    let second = rt.index_get(matched_a, Value::int(1)).unwrap();
    assert!(values_equal(&rt.heap, first, r1).unwrap());
    assert!(values_equal(&rt.heap, second, r2).unwrap());

    let only_b = s(&mut rt, "B");
    let matched_b = call(&mut rt, table, "НайтиСтроки", &[filter, only_b]);
    assert_eq!(int_value(&mut rt, matched_b, "Количество", &[]), 2);
    let first = rt.index_get(matched_b, Value::int(0)).unwrap();
    let second = rt.index_get(matched_b, Value::int(1)).unwrap();
    assert!(values_equal(&rt.heap, first, r1).unwrap());
    assert!(values_equal(&rt.heap, second, r3).unwrap());

    let both = s(&mut rt, "A, B");
    let matched_both = call(&mut rt, table, "НайтиСтроки", &[filter, both]);
    assert_eq!(int_value(&mut rt, matched_both, "Количество", &[]), 1);

    let bad_spec = s(&mut rt, "Нет");
    assert!(call_result(&mut rt, table, "НайтиСтроки", &[filter, bad_spec]).is_err());
    assert!(call_result(&mut rt, table, "НайтиСтроки", &[filter, Value::int(1)]).is_err());
}

#[test]
fn table_gc_traces_indices_and_index_bucket_handles() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "К");
    let indices = field(&mut rt, table, "Индексы");
    let index = call_s(&mut rt, indices, "Добавить", "К");
    let row = add_row(&mut rt, table);
    let payload = s(&mut rt, "значение");
    set_cell(&mut rt, row, "К", payload);

    let table_id = table.as_obj().unwrap();
    let indices_id = indices.as_obj().unwrap();
    let index_id = index.as_obj().unwrap();
    let row_id = row.as_obj().unwrap();
    let payload_id = payload.heap_obj().unwrap();

    let _ = rt.heap.collect(&[table]);
    assert!(rt.heap.get(index_id).is_ok());
    match rt.heap.get(index_id).unwrap() {
        HeapObject::TableIndex(state) => {
            let has_bucket_row = state
                .map
                .as_ref()
                .map(|map| map.values().any(|bucket| bucket.contains(&row)))
                .unwrap_or(false);
            assert!(
                has_bucket_row,
                "index bucket should contain the indexed row"
            );
        }
        other => panic!("expected TableIndex, got {other:?}"),
    }

    // Rooting only the index keeps its table and bucket row alive via GC tracing.
    let _ = rt.heap.collect(&[index]);
    assert!(rt.heap.get(table_id).is_ok());
    assert!(rt.heap.get(row_id).is_ok());
    assert!(rt.heap.get(payload_id).is_ok());

    // Clearing table rows/indices releases the row, payload, and detached index.
    call(&mut rt, table, "Очистить", &[]);
    assert_eq!(int_value(&mut rt, indices, "Количество", &[]), 0);
    let _ = rt.heap.collect(&[table]);
    assert!(rt.heap.get(index_id).is_err());
    assert!(rt.heap.get(row_id).is_err());
    assert!(rt.heap.get(payload_id).is_err());
    assert!(rt.heap.get(table_id).is_ok());
    assert!(rt.heap.get(indices_id).is_ok());
}

#[test]
fn table_detached_rows_keep_alignment_after_column_mutations() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "A");
    add_column(&mut rt, table, "B");
    add_column(&mut rt, table, "C");
    let r1 = add_row(&mut rt, table);
    let r2 = add_row(&mut rt, table);
    for (row, a, b, c) in [(r1, 1, 2, 3), (r2, 4, 5, 6)] {
        set_cell(&mut rt, row, "A", Value::int(a));
        set_cell(&mut rt, row, "B", Value::int(b));
        set_cell(&mut rt, row, "C", Value::int(c));
    }

    // Detach r1 by deleting it from the table.
    call(&mut rt, table, "Удалить", &[r1]);
    let cols = columns(&mut rt, table);
    let x_name = s(&mut rt, "X");
    call(&mut rt, cols, "Вставить", &[Value::int(1), x_name]);
    assert_eq!(cell(&mut rt, r1, "A"), Value::int(1));
    assert_eq!(cell(&mut rt, r1, "B"), Value::int(2));
    assert_eq!(cell(&mut rt, r1, "C"), Value::int(3));
    assert_eq!(cell(&mut rt, r1, "X"), Value::undefined());
    assert_eq!(rt.index_get(r1, Value::int(2)).unwrap(), Value::int(2));
    assert_eq!(cell(&mut rt, r2, "B"), Value::int(5));

    call_s(&mut rt, cols, "Удалить", "B");
    assert_eq!(cell(&mut rt, r1, "A"), Value::int(1));
    assert_eq!(cell(&mut rt, r1, "C"), Value::int(3));
    assert_eq!(cell(&mut rt, r1, "X"), Value::undefined());
    assert_eq!(rt.index_get(r1, Value::int(2)).unwrap(), Value::int(3));
    assert!(rt.member_get(r1, "B").is_err());
    assert_eq!(cell(&mut rt, r2, "C"), Value::int(6));

    let c_name = s(&mut rt, "C");
    call(&mut rt, cols, "Сдвинуть", &[c_name, Value::int(-1)]);
    assert_eq!(cell(&mut rt, r1, "A"), Value::int(1));
    assert_eq!(cell(&mut rt, r1, "C"), Value::int(3));
    assert_eq!(cell(&mut rt, r1, "X"), Value::undefined());
    assert_eq!(rt.index_get(r1, Value::int(1)).unwrap(), Value::int(3));
    assert_eq!(cell(&mut rt, r2, "C"), Value::int(6));

    // Clearing columns and adding a same-named column creates a new column
    // handle; the detached row falls back to the default value.
    call(&mut rt, cols, "Очистить", &[]);
    assert_eq!(column_count(&mut rt, table), 0);
    add_column(&mut rt, table, "A");
    assert_eq!(cell(&mut rt, r1, "A"), Value::undefined());
    assert_eq!(rt.index_get(r1, Value::int(0)).unwrap(), Value::undefined());
    assert_eq!(cell(&mut rt, r2, "A"), Value::undefined());

    // Detach all rows via table clear, then mutate columns.
    let cleared = new_table(&mut rt);
    add_column(&mut rt, cleared, "A");
    add_column(&mut rt, cleared, "B");
    add_column(&mut rt, cleared, "C");
    let retained = add_row(&mut rt, cleared);
    set_cell(&mut rt, retained, "A", Value::int(10));
    set_cell(&mut rt, retained, "B", Value::int(20));
    set_cell(&mut rt, retained, "C", Value::int(30));
    call(&mut rt, cleared, "Очистить", &[]);
    assert_eq!(row_count(&mut rt, cleared), 0);
    let cleared_cols = columns(&mut rt, cleared);
    let x_name = s(&mut rt, "X");
    call(&mut rt, cleared_cols, "Вставить", &[Value::int(0), x_name]);
    assert_eq!(cell(&mut rt, retained, "A"), Value::int(10));
    assert_eq!(cell(&mut rt, retained, "B"), Value::int(20));
    assert_eq!(cell(&mut rt, retained, "C"), Value::int(30));
    assert_eq!(cell(&mut rt, retained, "X"), Value::undefined());
    assert_eq!(
        rt.index_get(retained, Value::int(1)).unwrap(),
        Value::int(10)
    );
    assert_eq!(
        rt.index_get(retained, Value::int(3)).unwrap(),
        Value::int(30)
    );
    call_s(&mut rt, cleared_cols, "Удалить", "B");
    let c_name = s(&mut rt, "C");
    call(&mut rt, cleared_cols, "Сдвинуть", &[c_name, Value::int(-1)]);
    assert_eq!(cell(&mut rt, retained, "A"), Value::int(10));
    assert_eq!(cell(&mut rt, retained, "C"), Value::int(30));
    assert_eq!(cell(&mut rt, retained, "X"), Value::undefined());
    assert_eq!(
        rt.index_get(retained, Value::int(1)).unwrap(),
        Value::int(30)
    );

    // Collapse reuses retained column handles and first rows; rows detached by
    // collapse still read surviving columns correctly after later mutations.
    let collapsed = new_table(&mut rt);
    add_column(&mut rt, collapsed, "A");
    add_column(&mut rt, collapsed, "B");
    add_column(&mut rt, collapsed, "C");
    let cr1 = add_row(&mut rt, collapsed);
    let cr2 = add_row(&mut rt, collapsed);
    let cr3 = add_row(&mut rt, collapsed);
    for (row, a, b, c) in [(cr1, 1, 10, 100), (cr2, 1, 20, 200), (cr3, 2, 30, 300)] {
        set_cell(&mut rt, row, "A", Value::int(a));
        set_cell(&mut rt, row, "B", Value::int(b));
        set_cell(&mut rt, row, "C", Value::int(c));
    }
    call_s2(&mut rt, collapsed, "Свернуть", "A", "B");
    assert_eq!(row_count(&mut rt, collapsed), 2);
    assert_eq!(column_count(&mut rt, collapsed), 2);
    let first = row_at(&mut rt, collapsed, 0);
    let second = row_at(&mut rt, collapsed, 1);
    assert_eq!(cell(&mut rt, first, "A"), Value::int(1));
    assert_eq!(cell(&mut rt, first, "B"), Value::int(30));
    assert_eq!(cell(&mut rt, second, "A"), Value::int(2));
    assert_eq!(cell(&mut rt, second, "B"), Value::int(30));
    assert_eq!(cell(&mut rt, cr3, "A"), Value::int(2));
    assert_eq!(cell(&mut rt, cr3, "B"), Value::int(30));
    assert!(rt.member_get(cr3, "C").is_err());
    let collapsed_cols = columns(&mut rt, collapsed);
    let x_name = s(&mut rt, "X");
    call(
        &mut rt,
        collapsed_cols,
        "Вставить",
        &[Value::int(1), x_name],
    );
    assert_eq!(cell(&mut rt, cr3, "A"), Value::int(2));
    assert_eq!(cell(&mut rt, cr3, "B"), Value::int(30));
    assert_eq!(cell(&mut rt, cr3, "X"), Value::undefined());
    assert_eq!(rt.index_get(cr3, Value::int(2)).unwrap(), Value::int(30));
    call_s(&mut rt, collapsed_cols, "Удалить", "B");
    assert_eq!(cell(&mut rt, cr3, "A"), Value::int(2));
    assert_eq!(cell(&mut rt, cr3, "X"), Value::undefined());
    assert!(rt.member_get(cr3, "B").is_err());
    let a_name = s(&mut rt, "A");
    call(
        &mut rt,
        collapsed_cols,
        "Сдвинуть",
        &[a_name, Value::int(1)],
    );
    assert_eq!(cell(&mut rt, cr3, "A"), Value::int(2));
    assert_eq!(rt.index_get(cr3, Value::int(1)).unwrap(), Value::int(2));
}

#[test]
fn table_sort_keys_are_total_with_script_presentations() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "Тест");
    // Type labels order: Абрикос < Структура < Яблоко.
    // Cached presentations deliberately reverse the script class labels.
    let class_a = rt.alloc_script_instance(0, "Яблоко", Some(Vec::new()));
    let class_b = rt.alloc_script_instance(0, "Абрикос", Some(Vec::new()));
    rt.set_script_presentation(class_a, "Абрикос".to_string());
    rt.set_script_presentation(class_b, "Яблоко".to_string());
    let structure = rt.alloc_structure();
    for value in [class_a, structure, class_b] {
        let row = add_row(&mut rt, table);
        set_cell(&mut rt, row, "Тест", value);
    }

    call_s(&mut rt, table, "Сортировать", "Тест");
    let expected = [class_a, structure, class_b];
    for (index, expected_value) in expected.iter().copied().enumerate() {
        let row = row_at(&mut rt, table, index as i64);
        let actual = cell(&mut rt, row, "Тест");
        assert!(
            values_equal(&rt.heap, actual, expected_value).unwrap(),
            "row {index} has unexpected value"
        );
    }

    call_s(&mut rt, table, "Сортировать", "Тест УБЫВ");
    for (index, expected_value) in expected.iter().rev().copied().enumerate() {
        let row = row_at(&mut rt, table, index as i64);
        let actual = cell(&mut rt, row, "Тест");
        assert!(
            values_equal(&rt.heap, actual, expected_value).unwrap(),
            "descending row {index} has unexpected value"
        );
    }
}

fn date_description(rt: &mut Runtime, mode: Option<i64>) -> Value {
    let mut args = vec![s(rt, "Дата")];
    if let Some(mode) = mode {
        let qualifier = rt
            .new_object("КвалификаторыДаты", &[Value::int(mode)])
            .expect("КвалификаторыДаты");
        args.push(qualifier);
    }
    rt.new_object("ОписаниеТипов", &args)
        .expect("ОписаниеТипов")
}

#[test]
fn date_type_coercion_and_parts() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let parts = rt.global_property("ЧастиДаты").unwrap();
    assert_eq!(rt.member_get(parts, "Дата").unwrap(), Value::int(0));
    assert_eq!(rt.member_get(parts, "ДатаВремя").unwrap(), Value::int(1));
    assert_eq!(rt.member_get(parts, "Время").unwrap(), Value::int(2));

    // Default qualifiers keep full date-time; explicit parts truncate.
    let default_desc = date_description(&mut rt, None);
    let table = new_table(&mut rt);
    add_typed_column(&mut rt, table, "Д", default_desc);
    let row = add_row(&mut rt, table);
    let source = s(&mut rt, "20170106010114");
    set_cell(&mut rt, row, "Д", source);
    assert_eq!(cell_text(&mut rt, row, "Д"), "06.01.2017 1:01:14");
    let parsed = cell(&mut rt, row, "Д");
    assert_eq!(parsed.tag(), ValueTag::Date);

    for (mode, expected) in [
        (Some(0), "06.01.2017 0:00:00"),
        (Some(1), "06.01.2017 1:01:14"),
        (Some(2), "01.01.0001 1:01:14"),
    ] {
        let desc = date_description(&mut rt, mode);
        let table = new_table(&mut rt);
        add_typed_column(&mut rt, table, "Д", desc);
        let row = add_row(&mut rt, table);
        let source = s(&mut rt, "20170106010114");
        set_cell(&mut rt, row, "Д", source);
        assert_eq!(
            cell_text(&mut rt, row, "Д"),
            expected,
            "string mode {mode:?}"
        );
        let row = add_row(&mut rt, table);
        set_cell(&mut rt, row, "Д", parsed);
        assert_eq!(cell_text(&mut rt, row, "Д"), expected, "date mode {mode:?}");
    }

    // Shorter literal forms and the zero literal.
    let dt_desc = date_description(&mut rt, Some(1));
    for (input, expected) in [
        ("20170106", "06.01.2017 0:00:00"),
        ("201701060101", "06.01.2017 1:01:00"),
    ] {
        let table = new_table(&mut rt);
        add_typed_column(&mut rt, table, "Д", dt_desc);
        let row = add_row(&mut rt, table);
        let input = s(&mut rt, input);
        set_cell(&mut rt, row, "Д", input);
        assert_eq!(cell_text(&mut rt, row, "Д"), expected);
    }

    // Undefined/Null, non-date primitives/objects, invalid and zero strings
    // convert to the empty date without panicking.
    let table = new_table(&mut rt);
    add_typed_column(&mut rt, table, "Д", dt_desc);
    let invalid_text = s(&mut rt, "не дата");
    let zero_text = s(&mut rt, "00000000000000");
    let structure = rt.alloc_structure();
    for value in [
        Value::undefined(),
        Value::null(),
        Value::int(42),
        Value::bool(true),
        invalid_text,
        zero_text,
        structure,
    ] {
        let row = add_row(&mut rt, table);
        set_cell(&mut rt, row, "Д", value);
        assert_eq!(cell(&mut rt, row, "Д").tag(), ValueTag::EmptyDate);
    }
    assert_eq!(text(&rt, Value::empty_date()), "");
}

#[test]
fn table_shift_large_offsets_return_bad_move_without_overflow() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "К");
    let row = add_row(&mut rt, table);
    for offset in [Value::int(i64::MAX), Value::int(i64::MIN)] {
        let result = call_result(&mut rt, table, "Сдвинуть", &[row, offset]);
        assert_eq!(
            bsl_message(result),
            "Неправильное смещение внутри коллекции"
        );
    }
    let cols = columns(&mut rt, table);
    let col = field(&mut rt, cols, "К");
    for offset in [Value::int(i64::MAX), Value::int(i64::MIN)] {
        let result = call_result(&mut rt, cols, "Сдвинуть", &[col, offset]);
        assert_eq!(
            bsl_message(result),
            "Неправильное смещение внутри коллекции"
        );
    }
}

#[test]
fn table_index_lookup_handles_non_integral_decimals() {
    let mut rt = Runtime::new();
    let table = new_table(&mut rt);
    add_column(&mut rt, table, "К");
    let indices = field(&mut rt, table, "Индексы");
    call_s(&mut rt, indices, "Добавить", "К");
    let row = add_row(&mut rt, table);
    let value = rt.alloc_decimal(Decimal::parse("1.25").unwrap());
    set_cell(&mut rt, row, "К", value);
    let lookup = rt.alloc_decimal(Decimal::parse("1.250").unwrap());
    let column = s(&mut rt, "К");
    let found = call(&mut rt, table, "Найти", &[lookup, column]);
    assert!(values_equal(&rt.heap, found, row).unwrap());
    let other = rt.alloc_decimal(Decimal::parse("1.5").unwrap());
    let column = s(&mut rt, "К");
    assert_eq!(
        call(&mut rt, table, "Найти", &[other, column]),
        Value::undefined()
    );
}

#[test]
fn direct_table_builder_creates_columns_rows_and_survives_gc() {
    let mut rt = Runtime::new();
    let table =
        bsl_runtime::table::new_table_with_columns(&mut rt, &["Имя", "Аннотации", "Параметры"])
            .expect("new_table_with_columns");
    assert_eq!(type_name(&rt.heap, table), "ТаблицаЗначений");
    let cols = columns(&mut rt, table);
    assert_eq!(column_count(&mut rt, table), 3);
    let name_col = call_s(&mut rt, cols, "Найти", "Имя");
    assert_eq!(type_name(&rt.heap, name_col), "КолонкаТаблицыЗначений");
    let type_desc = field(&mut rt, name_col, "ТипЗначения");
    assert_eq!(type_name(&rt.heap, type_desc), "ОписаниеТипов");
    assert_eq!(field(&mut rt, name_col, "Ширина"), Value::int(0));

    let annotations = bsl_runtime::table::new_table_with_columns(&mut rt, &["Имя", "Параметры"])
        .expect("new annotation table");
    let annotation_name = s(&mut rt, "Аннотация");
    let annotation_row =
        bsl_runtime::table::append_table_row(&mut rt, annotations, vec![annotation_name])
            .expect("append annotation row");
    assert_eq!(int_value(&mut rt, annotations, "Количество", &[]), 1);
    assert_eq!(cell_text(&mut rt, annotation_row, "Имя"), "Аннотация");
    assert_eq!(
        cell(&mut rt, annotation_row, "Параметры"),
        Value::undefined()
    );
    assert_eq!(field(&mut rt, annotation_row, "Индекс"), Value::int(0));

    let row_name = s(&mut rt, "Метод");
    let row = bsl_runtime::table::append_table_row(&mut rt, table, vec![row_name, annotations])
        .expect("append method row");
    assert_eq!(row_count(&mut rt, table), 1);
    assert_eq!(cell_text(&mut rt, row, "Имя"), "Метод");
    assert_eq!(cell(&mut rt, row, "Параметры"), Value::undefined());
    let annotations_cell = cell(&mut rt, row, "Аннотации");
    assert!(values_equal(&rt.heap, annotations_cell, annotations).unwrap());

    let extra = call_s(&mut rt, cols, "Добавить", "Доп");
    assert_eq!(type_name(&rt.heap, extra), "КолонкаТаблицыЗначений");
    assert_eq!(cell(&mut rt, row, "Доп"), Value::undefined());

    let table_id = table.as_obj().unwrap();
    let row_id = row.as_obj().unwrap();
    let annotation_id = annotations.as_obj().unwrap();
    let annotation_row_id = annotation_row.as_obj().unwrap();
    let name_id = row_name.heap_obj().unwrap();
    let _ = rt.heap.collect(&[table]);
    for id in [table_id, row_id, annotation_id, annotation_row_id, name_id] {
        assert!(
            rt.heap.get(id).is_ok(),
            "direct table value must stay alive"
        );
    }
    let _ = rt.heap.collect(&[row]);
    assert!(rt.heap.get(table_id).is_ok(), "row owner keeps table alive");
    assert!(
        rt.heap.get(annotation_id).is_ok(),
        "cell keeps nested table alive"
    );
}

#[test]
fn direct_table_builder_rejects_duplicate_and_invalid_columns() {
    let mut rt = Runtime::new();
    match bsl_runtime::table::new_table_with_columns(&mut rt, &["Имя", "имя"]) {
        Err(RuntimeError::Bsl(message)) => {
            assert_eq!(message, "Колонка с именем 'имя' уже существует")
        }
        other => panic!("expected duplicate column error, got {other:?}"),
    }
    match bsl_runtime::table::new_table_with_columns(&mut rt, &["1Имя"]) {
        Err(RuntimeError::Bsl(message)) => {
            assert_eq!(message, "Недопустимое имя колонки: 1Имя")
        }
        other => panic!("expected invalid column name error, got {other:?}"),
    }
}
