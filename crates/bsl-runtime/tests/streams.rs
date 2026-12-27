use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_runtime::{type_name, value_to_string, Runtime, Value};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslc_streams_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn text_of(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

fn member(rt: &mut Runtime, object: Value, name: &str) -> Value {
    rt.member_get(object, name)
        .unwrap_or_else(|error| panic!("member_get {name}: {error}"))
}

fn err_text(result: Result<Value, bsl_runtime::RuntimeError>) -> String {
    match result {
        Ok(value) => panic!("expected error, got {value:?}"),
        Err(error) => error.to_string(),
    }
}

fn binary_data(rt: &mut Runtime, bytes: &[u8]) -> (Value, PathBuf) {
    let dir = temp_dir("binary_data");
    let path = dir.join("payload.bin");
    fs::write(&path, bytes).unwrap();
    let noisy = format!("{}\0ignored-suffix", path.to_string_lossy());
    let path_value = s(rt, &noisy);
    let data = rt
        .new_object("ДвоичныеДанные", &[path_value])
        .expect("Новый ДвоичныеДанные");
    (data, dir)
}

#[test]
fn stream_globals_install_enum_members_and_encoding_utf8() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let position = rt
        .global_property("ПозицияВПотоке")
        .expect("ПозицияВПотоке global property");
    assert_eq!(type_name(&rt.heap, position), "ПозицияВПотоке");
    for name in ["Начало", "Конец", "Текущая"] {
        let value = member(&mut rt, position, name);
        assert_eq!(type_name(&rt.heap, value), "ПозицияВПотоке", "member {name}");
        assert_eq!(text_of(&rt, value), name, "member text {name}");
    }

    let encoding = rt
        .global_property("КодировкаТекста")
        .expect("КодировкаТекста global property");
    let utf8 = member(&mut rt, encoding, "UTF8");
    assert_eq!(type_name(&rt.heap, utf8), "КодировкаТекста");
    assert_eq!(text_of(&rt, utf8), "UTF8");
}

#[test]
fn memory_stream_binary_data_and_data_writer_handle_raw_bytes_and_positions() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let payload: &[u8] = &[0xEF, 0xBB, 0xBF, b'A', b'B', 0x00, 0xFF];
    let (data, dir) = binary_data(&mut rt, payload);
    assert_eq!(type_name(&rt.heap, data), "ДвоичныеДанные");
    assert_eq!(text_of(&rt, data), "ДвоичныеДанные");

    let stream = rt
        .new_object("ПотокВПамяти", &[])
        .expect("Новый ПотокВПамяти");
    assert_eq!(type_name(&rt.heap, stream), "ПотокВПамяти");
    assert_eq!(text_of(&rt, stream), "ПотокВПамяти");
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(0)
    );

    let encoding = s(&mut rt, "UTF-8");
    let writer = rt
        .new_object("ЗаписьДанных", &[stream, encoding])
        .expect("Новый ЗаписьДанных");
    assert_eq!(type_name(&rt.heap, writer), "ЗаписьДанных");
    assert_eq!(text_of(&rt, writer), "ЗаписьДанных");

    rt.call_method(writer, "Записать", &[data]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(7),
        "writer must write raw bytes without adding BOM or newline"
    );

    rt.call_method(writer, "Записать", &[data]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(14),
        "write advances the shared stream position"
    );

    let position = rt.global_property("ПозицияВПотоке").unwrap();
    let current = member(&mut rt, position, "Текущая");
    let beginning = member(&mut rt, position, "Начало");
    let end = member(&mut rt, position, "Конец");

    // Current -7 moves from 14 back to 7, so the next write overwrites.
    let offset = Value::int(-7);
    rt.call_method(stream, "Перейти", &[offset, current]).unwrap();
    rt.call_method(writer, "Записать", &[data]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(14),
        "seek to current position must overwrite"
    );

    let zero = Value::int(0);
    rt.call_method(stream, "Перейти", &[zero, beginning]).unwrap();
    rt.call_method(writer, "Записать", &[data]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(14),
        "seek to beginning must overwrite"
    );

    rt.call_method(stream, "Перейти", &[zero, end]).unwrap();
    rt.call_method(writer, "Записать", &[data]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(21),
        "seek to end must append"
    );

    let back = Value::int(-14);
    rt.call_method(stream, "Перейти", &[back, end]).unwrap();
    rt.call_method(writer, "Записать", &[data]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(21),
        "negative end offset seeks inside existing data"
    );

    let second_stream = rt.new_object("ПотокВПамяти", &[]).unwrap();
    let writer_without_encoding = rt
        .new_object("ЗаписьДанных", &[second_stream])
        .expect("ЗаписьДанных without encoding");
    rt.call_method(writer_without_encoding, "Записать", &[data])
        .unwrap();
    assert_eq!(
        rt.call_method(second_stream, "Размер", &[])
            .unwrap()
            .as_int(),
        Some(7),
        "default encoding must not add a BOM to raw bytes"
    );

    // Writing through ЗаписьДанных must not close the stream.
    let view = rt
        .call_method(stream, "ПолучитьПотокТолькоДляЧтения", &[])
        .unwrap();
    assert_eq!(type_name(&rt.heap, view), "ПотокВПамяти");
    rt.call_method(stream, "Закрыть", &[]).unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn memory_stream_read_only_view_shares_position_closed_state_and_errors() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let (data, dir) = binary_data(&mut rt, b"abc");

    let stream = rt.new_object("ПотокВПамяти", &[]).unwrap();
    let writer = rt
        .new_object("ЗаписьДанных", &[stream])
        .expect("ЗаписьДанных");
    rt.call_method(writer, "Записать", &[data]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(3)
    );

    let view = rt
        .call_method(stream, "ПолучитьПотокТолькоДляЧтения", &[])
        .expect("view");
    assert_eq!(type_name(&rt.heap, view), "ПотокВПамяти");
    assert_ne!(stream.as_obj(), view.as_obj(), "view is a distinct object");

    let position = rt.global_property("ПозицияВПотоке").unwrap();
    let beginning = member(&mut rt, position, "Начало");
    let zero = Value::int(0);
    rt.call_method(view, "Перейти", &[zero, beginning]).unwrap();
    rt.call_method(writer, "Записать", &[data]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(3),
        "view seek must update the shared position"
    );

    let view_writer = rt
        .new_object("ЗаписьДанных", &[view])
        .expect("ЗаписьДанных on read-only view");
    assert_eq!(
        err_text(rt.call_method(view_writer, "Записать", &[data])),
        "Попытка записи в поток не поддерживающий запись"
    );

    rt.call_method(view, "Закрыть", &[]).unwrap();
    rt.call_method(view, "Закрыть", &[]).unwrap();
    assert_eq!(
        err_text(rt.call_method(writer, "Записать", &[data])),
        "Ошибка обращения к закрытому потоку"
    );

    let closed_stream = rt.new_object("ПотокВПамяти", &[]).unwrap();
    rt.call_method(closed_stream, "Закрыть", &[]).unwrap();
    let closed_writer = rt
        .new_object("ЗаписьДанных", &[closed_stream])
        .expect("constructor on closed stream succeeds");
    assert_eq!(
        err_text(rt.call_method(closed_writer, "Записать", &[data])),
        "Ошибка обращения к закрытому потоку"
    );
    let closed_view = rt
        .call_method(closed_stream, "ПолучитьПотокТолькоДляЧтения", &[])
        .expect("view of closed stream");
    let closed_view_writer = rt
        .new_object("ЗаписьДанных", &[closed_view])
        .expect("writer on closed view");
    assert_eq!(
        err_text(rt.call_method(closed_view_writer, "Записать", &[data])),
        "Ошибка обращения к закрытому потоку"
    );

    rt.call_method(closed_stream, "Перейти", &[zero, beginning])
        .expect_err("seek on closed stream must fail");
    let bad_kind = rt.new_type("НеизвестнаяПозиция");
    assert!(rt
        .call_method(stream, "Перейти", &[zero, bad_kind])
        .is_err());
    let bad_offset = s(&mut rt, "0");
    assert!(rt
        .call_method(stream, "Перейти", &[bad_offset, beginning])
        .is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stream_objects_are_gc_leaves_and_survive_rooted_collection() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("gc");
    let binary_path = dir.join("gc.bin");
    fs::write(&binary_path, b"data").unwrap();
    let binary_path_value = s(&mut rt, &binary_path.to_string_lossy());
    let binary = rt
        .new_object("ДвоичныеДанные", &[binary_path_value])
        .unwrap();
    let stream = rt.new_object("ПотокВПамяти", &[]).unwrap();
    let view = rt
        .call_method(stream, "ПолучитьПотокТолькоДляЧтения", &[])
        .unwrap();
    let writer = rt
        .new_object("ЗаписьДанных", &[stream])
        .expect("ЗаписьДанных");

    let text_path = dir.join("text.txt");
    fs::write(&text_path, "text").unwrap();
    let text_path_value = s(&mut rt, &text_path.to_string_lossy());
    let text_writer = rt
        .new_object("ЗаписьТекста", &[text_path_value])
        .unwrap();
    let reader_path_value = s(&mut rt, &text_path.to_string_lossy());
    let text_reader = rt
        .new_object("ЧтениеТекста", &[reader_path_value])
        .unwrap();

    let roots = [binary, stream, view, writer, text_writer, text_reader];
    rt.heap.collect(&roots);
    assert_eq!(rt.heap.live_count(), roots.len(), "stream objects are GC leaves");
    for value in roots {
        assert!(
            rt.heap.get(value.as_obj().unwrap()).is_ok(),
            "rooted object must survive collection"
        );
    }
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(0)
    );
    rt.call_method(writer, "Записать", &[binary]).unwrap();
    assert_eq!(
        rt.call_method(view, "Размер", &[]).unwrap().as_int(),
        Some(4)
    );

    rt.heap.collect(&[]);
    assert_eq!(rt.heap.live_count(), 0);
    for value in roots {
        assert!(rt.heap.get(value.as_obj().unwrap()).is_err());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stream_constructors_and_methods_validate_arguments() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let number = Value::int(1);
    let text = s(&mut rt, "text");

    assert_eq!(
        err_text(rt.new_object("ПотокВПамяти", &[number])),
        "Слишком много фактических параметров для конструктора ПотокВПамяти"
    );
    assert_eq!(
        err_text(rt.new_object("ДвоичныеДанные", &[])),
        "Недостаточно фактических параметров: не указан путь файла"
    );
    assert_eq!(
        err_text(rt.new_object("ДвоичныеДанные", &[number])),
        "Ожидался тип Строка, получен Число"
    );
    assert!(rt.new_object("ДвоичныеДанные", &[text]).is_err());

    assert_eq!(
        err_text(rt.new_object("ЗаписьДанных", &[])),
        "Недостаточно аргументов: ЗаписьДанных"
    );
    assert_eq!(
        err_text(rt.new_object("ЗаписьДанных", &[number])),
        "Ожидался тип ПотокВПамяти, получен Число"
    );
    let stream = rt.new_object("ПотокВПамяти", &[]).unwrap();
    assert_eq!(
        err_text(rt.new_object("ЗаписьДанных", &[stream, number])),
        "Ожидался тип Строка, получен Число"
    );
    assert!(rt
        .new_object("ЗаписьДанных", &[stream, text, text])
        .is_err());

    let writer = rt.new_object("ЗаписьДанных", &[stream]).unwrap();
    assert_eq!(
        err_text(rt.call_method(writer, "Записать", &[])),
        "Недостаточно аргументов: Записать"
    );
    assert_eq!(
        err_text(rt.call_method(writer, "Записать", &[number])),
        "Ожидался тип ДвоичныеДанные, получен Число"
    );
    assert!(rt.call_method(writer, "Записать", &[text, text]).is_err());

    let position = rt.global_property("ПозицияВПотоке").unwrap();
    let beginning = member(&mut rt, position, "Начало");
    assert!(rt.call_method(stream, "Перейти", &[Value::int(0)]).is_err());
    assert!(rt
        .call_method(stream, "Перейти", &[Value::int(0), beginning, number])
        .is_err());
    assert!(rt.call_method(stream, "Размер", &[number]).is_err());
    assert!(rt.call_method(stream, "ПолучитьПотокТолькоДляЧтения", &[number]).is_err());
    assert!(rt.call_method(stream, "Закрыть", &[number]).is_err());
}
