use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_runtime::heap::{MemoryStreamInner, MemoryStreamState};
use bsl_runtime::streams::{read_bytes, size};
use bsl_runtime::{type_name, value_to_string, HeapObject, Runtime, Value};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_streams_{name}_{}_{id}", std::process::id()));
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
        assert_eq!(
            type_name(&rt.heap, value),
            "ПозицияВПотоке",
            "member {name}"
        );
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
    assert_eq!(text_of(&rt, data), "EF BB BF 41 42 00 FF");

    let stream = rt
        .new_object("ПотокВПамяти", &[])
        .expect("Новый ПотокВПамяти");
    assert_eq!(type_name(&rt.heap, stream), "Поток");
    assert_eq!(text_of(&rt, stream), "Поток");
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
    rt.call_method(stream, "Перейти", &[offset, current])
        .unwrap();
    rt.call_method(writer, "Записать", &[data]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(14),
        "seek to current position must overwrite"
    );

    let zero = Value::int(0);
    rt.call_method(stream, "Перейти", &[zero, beginning])
        .unwrap();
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
    assert_eq!(type_name(&rt.heap, view), "Поток");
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
    assert_eq!(type_name(&rt.heap, view), "Поток");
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
    // Creating a view on an already-closed stream is intentionally allowed;
    // the view shares the closed state and operations on it fail.
    let closed_view = rt
        .call_method(closed_stream, "ПолучитьПотокТолькоДляЧтения", &[])
        .expect("view of closed stream");
    assert_eq!(
        err_text(rt.call_method(closed_stream, "Размер", &[])),
        "Ошибка обращения к закрытому потоку"
    );
    assert_eq!(
        err_text(rt.call_method(closed_view, "Размер", &[])),
        "Ошибка обращения к закрытому потоку"
    );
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
    let text_writer = rt.new_object("ЗаписьТекста", &[text_path_value]).unwrap();
    let reader_path = dir.join("reader.txt");
    fs::write(&reader_path, "text").unwrap();
    let reader_path_value = s(&mut rt, &reader_path.to_string_lossy());
    let text_reader = rt.new_object("ЧтениеТекста", &[reader_path_value]).unwrap();

    let roots = [binary, stream, view, writer, text_writer, text_reader];
    rt.heap.collect(&roots);
    assert_eq!(
        rt.heap.live_count(),
        roots.len(),
        "stream objects are GC leaves"
    );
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
fn read_bytes_past_end_keeps_position_and_closed_reads_fail() {
    let state = MemoryStreamState {
        inner: Rc::new(RefCell::new(MemoryStreamInner {
            data: vec![1, 2, 3],
            pos: 5,
            closed: false,
        })),
        writable: true,
    };
    assert!(read_bytes(&state, None).unwrap().is_empty());
    assert_eq!(state.inner.borrow().pos, 5, "past-end read keeps position");
    assert!(read_bytes(&state, Some(0)).unwrap().is_empty());
    assert_eq!(
        state.inner.borrow().pos,
        5,
        "past-end zero read keeps position"
    );

    state.inner.borrow_mut().pos = 1;
    assert_eq!(read_bytes(&state, Some(1)).unwrap(), vec![2]);
    assert_eq!(state.inner.borrow().pos, 2);

    state.inner.borrow_mut().pos = 3;
    assert!(read_bytes(&state, None).unwrap().is_empty());
    assert_eq!(state.inner.borrow().pos, 3, "at-end read keeps position");
    assert_eq!(size(&state).unwrap(), 3);

    state.inner.borrow_mut().closed = true;
    assert_eq!(
        read_bytes(&state, None).unwrap_err().to_string(),
        "Ошибка обращения к закрытому потоку"
    );
    assert_eq!(
        size(&state).unwrap_err().to_string(),
        "Ошибка обращения к закрытому потоку"
    );
}

#[test]
fn stream_constructors_and_methods_validate_arguments() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let number = Value::int(1);
    let text = s(&mut rt, "text");

    let capacity_stream = rt.new_object("ПотокВПамяти", &[number]).unwrap();
    assert_eq!(
        rt.call_method(capacity_stream, "Размер", &[])
            .unwrap()
            .as_int(),
        Some(0)
    );
    assert_eq!(
        err_text(rt.new_object("ПотокВПамяти", &[Value::bool(true)])),
        "Ожидался тип БуферДвоичныхДанных, получен Булево"
    );
    assert_eq!(
        err_text(rt.new_object("ДвоичныеДанные", &[])),
        "Недостаточно аргументов: ДвоичныеДанные"
    );
    assert_eq!(
        err_text(rt.new_object("ДвоичныеДанные", &[text, text])),
        "Ожидался тип 1 аргумент, получен 2"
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
    assert_eq!(
        err_text(rt.new_object("ЗаписьДанных", &[stream, text, text])),
        "Ожидался тип от 1 до 2 аргументов, получен 3"
    );
    let unknown_encoding = s(&mut rt, "неизвестная");
    assert_eq!(
        err_text(rt.new_object("ЗаписьДанных", &[stream, unknown_encoding])),
        "Недопустимая кодировка текста: неизвестная"
    );
    let position = rt.global_property("ПозицияВПотоке").unwrap();
    let beginning = member(&mut rt, position, "Начало");
    assert_eq!(
        err_text(rt.new_object("ЗаписьДанных", &[stream, beginning])),
        "Ожидался тип КодировкаТекста или Строка, получен ПозицияВПотоке"
    );
    let encoding = rt.global_property("КодировкаТекста").unwrap();
    let utf8_enum = member(&mut rt, encoding, "UTF8");
    let enum_writer = rt
        .new_object("ЗаписьДанных", &[stream, utf8_enum])
        .expect("enum encoding member is accepted");
    let enum_state = match rt.heap.get(enum_writer.as_obj().unwrap()).unwrap() {
        HeapObject::DataWriter(state) => state,
        other => panic!("expected DataWriter, got {other:?}"),
    };
    assert_eq!(enum_state.encoding.as_deref(), Some("UTF-8"));
    let windows_1251 = s(&mut rt, "windows-1251");
    let windows_writer = rt
        .new_object("ЗаписьДанных", &[stream, windows_1251])
        .expect("known cp1251 encoding string is accepted");
    let windows_state = match rt.heap.get(windows_writer.as_obj().unwrap()).unwrap() {
        HeapObject::DataWriter(state) => state,
        other => panic!("expected DataWriter, got {other:?}"),
    };
    assert_eq!(windows_state.encoding.as_deref(), Some("windows-1251"));

    let writer = rt.new_object("ЗаписьДанных", &[stream]).unwrap();
    let default_state = match rt.heap.get(writer.as_obj().unwrap()).unwrap() {
        HeapObject::DataWriter(state) => state,
        other => panic!("expected DataWriter, got {other:?}"),
    };
    assert!(default_state.encoding.is_none());
    assert_eq!(
        err_text(rt.call_method(writer, "Записать", &[])),
        "Недостаточно аргументов: Записать"
    );
    assert_eq!(
        err_text(rt.call_method(writer, "Записать", &[number])),
        "Ожидался тип ДвоичныеДанные, получен Число"
    );
    assert_eq!(
        err_text(rt.call_method(writer, "Записать", &[text, text])),
        "Ожидался тип 1 аргумент, получен 2"
    );

    rt.call_method(stream, "Перейти", &[Value::int(0)])
        .expect("one-argument Перейти defaults to stream start");
    assert_eq!(
        err_text(rt.call_method(stream, "Перейти", &[Value::int(0), beginning, number])),
        "Ожидался тип от 1 до 2 аргументов, получен 3"
    );
    assert_eq!(
        err_text(rt.call_method(stream, "Размер", &[number])),
        "Ожидался тип 0 аргументов, получен 1"
    );
    assert_eq!(
        err_text(rt.call_method(stream, "ПолучитьПотокТолькоДляЧтения", &[number])),
        "Ожидался тип 0 аргументов, получен 1"
    );
    assert_eq!(
        err_text(rt.call_method(stream, "Закрыть", &[number])),
        "Ожидался тип 0 аргументов, получен 1"
    );
}

#[test]
fn data_writer_text_methods_honor_default_and_override_encoding() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let stream = rt.new_object("ПотокВПамяти", &[]).unwrap();
    let writer = rt
        .new_object("ЗаписьДанных", &[stream])
        .expect("ЗаписьДанных default");
    let text = s(&mut rt, "Hello");
    rt.call_method(writer, "ЗаписатьСимволы", &[text]).unwrap();
    let line = s(&mut rt, "Мир");
    rt.call_method(writer, "ЗаписатьСтроку", &[line]).unwrap();
    let state = match rt.heap.get(stream.as_obj().unwrap()).unwrap() {
        HeapObject::MemoryStream(state) => state.clone(),
        other => panic!("expected MemoryStream, got {other:?}"),
    };
    let mut expected = b"Hello".to_vec();
    expected.extend_from_slice("Мир".as_bytes());
    expected.extend_from_slice(b"\r\n");
    assert_eq!(&state.inner.borrow().data, &expected);

    let cp_stream = rt.new_object("ПотокВПамяти", &[]).unwrap();
    let cp_encoding = s(&mut rt, "windows-1251");
    let cp_writer = rt
        .new_object("ЗаписьДанных", &[cp_stream, cp_encoding])
        .expect("ЗаписьДанных cp1251");
    let russian = s(&mut rt, "Привет");
    rt.call_method(cp_writer, "ЗаписатьСимволы", &[russian])
        .unwrap();
    let cp_state = match rt.heap.get(cp_stream.as_obj().unwrap()).unwrap() {
        HeapObject::MemoryStream(state) => state.clone(),
        other => panic!("expected MemoryStream, got {other:?}"),
    };
    assert_eq!(
        &cp_state.inner.borrow().data,
        &[0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]
    );

    // Explicit method encoding overrides the writer default; custom splitter is honored.
    let utf8 = s(&mut rt, "UTF-8");
    let newline = s(&mut rt, "\n");
    let line = s(&mut rt, "ok");
    rt.call_method(cp_writer, "ЗаписатьСтроку", &[line, utf8, newline])
        .unwrap();
    let bytes = cp_state.inner.borrow().data.clone();
    assert!(bytes.ends_with(b"ok\n"));

    let invalid = s(&mut rt, "unknown-encoding");
    let line = s(&mut rt, "x");
    let error = rt
        .call_method(cp_writer, "ЗаписатьСимволы", &[line, invalid])
        .expect_err("invalid encoding must fail");
    assert!(error.to_string().contains("Недопустимая кодировка"));
    let bad_line = Value::int(1);
    assert!(rt
        .call_method(cp_writer, "ЗаписатьСтроку", &[bad_line])
        .is_err());
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    assert_eq!(
        rt.call_method(stream, "Размер", &[]).unwrap().as_int(),
        Some(expected.len() as i64),
        "closing DataWriter leaves the shared stream open"
    );
}
