use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_runtime::{type_name, value_to_string, HeapObject, Runtime, RuntimeError, Value};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_text_document_{name}_{}_{id}",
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

fn err_text(result: Result<Value, RuntimeError>) -> String {
    match result {
        Ok(value) => panic!("expected error, got {value:?}"),
        Err(error) => error.to_string(),
    }
}

fn new_doc(rt: &mut Runtime) -> Value {
    rt.new_object("ТекстовыйДокумент", &[])
        .unwrap_or_else(|error| panic!("Новый ТекстовыйДокумент: {error}"))
}

fn call(rt: &mut Runtime, doc: Value, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
    rt.call_method(doc, name, args)
}

fn call_ok(rt: &mut Runtime, doc: Value, name: &str, args: &[Value]) -> Value {
    call(rt, doc, name, args).unwrap_or_else(|error| panic!("call {name}: {error}"))
}

fn call_text(rt: &mut Runtime, doc: Value, name: &str, args: &[Value]) -> String {
    let value = call_ok(rt, doc, name, args);
    text_of(rt, value)
}

fn call_int(rt: &mut Runtime, doc: Value, name: &str, args: &[Value]) -> i64 {
    call_ok(rt, doc, name, args)
        .as_int()
        .unwrap_or_else(|| panic!("{name} should return Int"))
}

fn add(rt: &mut Runtime, doc: Value, line: &str) {
    let line = s(rt, line);
    call_ok(rt, doc, "ДобавитьСтроку", &[line]);
}

fn add_lines(rt: &mut Runtime, doc: Value, lines: &[&str]) {
    for line in lines {
        add(rt, doc, line);
    }
}

fn doc_text(rt: &mut Runtime, doc: Value) -> String {
    call_text(rt, doc, "ПолучитьТекст", &[])
}

fn doc_count(rt: &mut Runtime, doc: Value) -> i64 {
    call_int(rt, doc, "КоличествоСтрок", &[])
}

fn used_name(rt: &mut Runtime, doc: Value) -> String {
    let value = rt
        .member_get(doc, "ИспользуемоеИмяФайла")
        .expect("ИспользуемоеИмяФайла");
    text_of(rt, value)
}

fn encoding(rt: &mut Runtime, name: &str) -> Value {
    let encoding = rt
        .global_property("КодировкаТекста")
        .expect("КодировкаТекста");
    rt.member_get(encoding, name)
        .unwrap_or_else(|error| panic!("КодировкаТекста.{name}: {error}"))
}

fn path_text(path: &PathBuf) -> String {
    path.to_string_lossy().to_string()
}

fn cp1251_privet() -> Vec<u8> {
    vec![0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]
}

#[test]
fn constructor_type_label_and_defaults() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let doc = new_doc(&mut rt);

    assert_eq!(type_name(&rt.heap, doc), "ТекстовыйДокумент");
    assert_eq!(text_of(&rt, doc), "ТекстовыйДокумент");
    assert_eq!(doc_count(&mut rt, doc), 0);
    assert_eq!(doc_text(&mut rt, doc), "");
    assert_eq!(used_name(&mut rt, doc), "");
    let first = call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(1)]);
    assert_eq!(first, "");

    let extra = s(&mut rt, "x");
    let result = rt.new_object("ТекстовыйДокумент", &[extra]);
    assert!(result.is_err(), "constructor must take no arguments");
}

#[test]
fn add_line_splits_newlines_and_preserves_empty_and_whitespace() {
    let mut rt = Runtime::new();
    let doc = new_doc(&mut rt);
    add(&mut rt, doc, "");
    add(&mut rt, doc, "  ");
    add(&mut rt, doc, "");
    assert_eq!(doc_count(&mut rt, doc), 3);

    add(&mut rt, doc, "Добрый вечер\r\nДо свидания");
    assert_eq!(doc_count(&mut rt, doc), 5);
    add(&mut rt, doc, "two\nthree\rfour\r\nfive\n");
    assert_eq!(doc_count(&mut rt, doc), 9);

    let mut expected = String::new();
    for line in [
        "",
        "  ",
        "",
        "Добрый вечер",
        "До свидания",
        "two",
        "three",
        "four",
        "five",
    ] {
        expected.push_str(line);
        expected.push('\n');
    }
    assert_eq!(doc_text(&mut rt, doc), expected);

    let leading = new_doc(&mut rt);
    add(&mut rt, leading, "\nfirst");
    assert_eq!(doc_count(&mut rt, leading), 2);
    assert_eq!(doc_text(&mut rt, leading), "\nfirst\n");

    let single_break = new_doc(&mut rt);
    add(&mut rt, single_break, "\n");
    assert_eq!(doc_count(&mut rt, single_break), 1);
    assert_eq!(doc_text(&mut rt, single_break), "\n");
}

#[test]
fn set_text_and_blank_parse_document_lines() {
    let mut rt = Runtime::new();
    let doc = new_doc(&mut rt);

    let input = s(&mut rt, "  \r\n\r\n  \na\r\nb\nc\rd\n");
    call_ok(&mut rt, doc, "УстановитьТекст", &[input]);
    assert_eq!(doc_count(&mut rt, doc), 7);
    assert_eq!(doc_text(&mut rt, doc), "  \n\n  \na\nb\nc\nd\n");

    // Like line-argument methods, setting an empty text produces one empty
    // line (while reading an empty file produces zero lines).
    let empty = s(&mut rt, "");
    call_ok(&mut rt, doc, "УстановитьТекст", &[empty]);
    assert_eq!(doc_count(&mut rt, doc), 1);
    assert_eq!(doc_text(&mut rt, doc), "\n");

    let spaces = s(&mut rt, "  \n\n  ");
    call_ok(&mut rt, doc, "УстановитьТекст", &[spaces]);
    assert_eq!(doc_count(&mut rt, doc), 3);
    assert_eq!(doc_text(&mut rt, doc), "  \n\n  \n");
}

#[test]
fn insert_line_clamps_and_splices_multiline() {
    let mut rt = Runtime::new();
    let doc = new_doc(&mut rt);
    add_lines(&mut rt, doc, &["1", "2", "3"]);

    for (index, value) in [(0, "zero"), (-1, "minus"), (1, "first")] {
        let arg = s(&mut rt, value);
        call_ok(&mut rt, doc, "ВставитьСтроку", &[Value::int(index), arg]);
    }
    assert_eq!(doc_text(&mut rt, doc), "first\nminus\nzero\n1\n2\n3\n");

    let far = s(&mut rt, "Строка 100");
    call_ok(&mut rt, doc, "ВставитьСтроку", &[Value::int(100), far]);
    let at_end = s(&mut rt, "Строка 4");
    call_ok(&mut rt, doc, "ВставитьСтроку", &[Value::int(7), at_end]);
    assert_eq!(
        doc_text(&mut rt, doc),
        "first\nminus\nzero\n1\n2\n3\nСтрока 4\nСтрока 100\n"
    );

    let multi = s(&mut rt, "Строка 1.5\nСтрока 1.6");
    call_ok(&mut rt, doc, "ВставитьСтроку", &[Value::int(2), multi]);
    assert_eq!(doc_count(&mut rt, doc), 10);
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(2)]),
        "Строка 1.5"
    );
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(3)]),
        "Строка 1.6"
    );

    let empty = s(&mut rt, "");
    call_ok(&mut rt, doc, "ВставитьСтроку", &[Value::int(1), empty]);
    assert_eq!(doc_count(&mut rt, doc), 11);
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(1)]),
        ""
    );
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(2)]),
        "first"
    );
}

#[test]
fn get_line_is_one_based_and_empty_for_invalid() {
    let mut rt = Runtime::new();
    let doc = new_doc(&mut rt);
    add_lines(&mut rt, doc, &["Строка 1", "Строка 2", "Строка 3"]);

    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(1)]),
        "Строка 1"
    );
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(2)]),
        "Строка 2"
    );
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(3)]),
        "Строка 3"
    );
    for invalid in [0, -1, 4, 300] {
        assert_eq!(
            call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(invalid)]),
            "",
            "index {invalid}"
        );
    }
    let wrong = s(&mut rt, "1");
    assert!(matches!(
        call(&mut rt, doc, "ПолучитьСтроку", &[wrong]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
}

#[test]
fn remove_line_is_one_based_and_validates() {
    let mut rt = Runtime::new();
    let doc = new_doc(&mut rt);
    add_lines(&mut rt, doc, &["1", "2", "3"]);

    call_ok(&mut rt, doc, "УдалитьСтроку", &[Value::int(2)]);
    assert_eq!(doc_count(&mut rt, doc), 2);
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(1)]),
        "1"
    );
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(2)]),
        "3"
    );

    for invalid in [0, -1, 3, 300] {
        assert!(
            call(&mut rt, doc, "УдалитьСтроку", &[Value::int(invalid)]).is_err(),
            "index {invalid} must fail"
        );
    }
    assert!(matches!(
        call(&mut rt, doc, "УдалитьСтроку", &[Value::int(1)]),
        Ok(_)
    ));
    assert_eq!(doc_count(&mut rt, doc), 1);
    assert!(matches!(
        call(&mut rt, doc, "УдалитьСтроку", &[Value::int(1)]),
        Ok(_)
    ));
    assert_eq!(doc_count(&mut rt, doc), 0);
    assert!(call(&mut rt, doc, "УдалитьСтроку", &[Value::int(1)]).is_err());
}

#[test]
fn replace_line_splices_multiline_and_validates() {
    let mut rt = Runtime::new();
    let doc = new_doc(&mut rt);
    add_lines(&mut rt, doc, &["Строка 1", "Строка 2", "Строка 3"]);

    let plain = s(&mut rt, "Новая строка 2");
    call_ok(&mut rt, doc, "ЗаменитьСтроку", &[Value::int(2), plain]);
    assert_eq!(
        doc_text(&mut rt, doc),
        "Строка 1\nНовая строка 2\nСтрока 3\n"
    );

    let multi = s(&mut rt, "Новая строка 2\nНовая строка 2.5");
    call_ok(&mut rt, doc, "ЗаменитьСтроку", &[Value::int(1), multi]);
    assert_eq!(
        doc_text(&mut rt, doc),
        "Новая строка 2\nНовая строка 2.5\nНовая строка 2\nСтрока 3\n"
    );

    let empty = s(&mut rt, "");
    call_ok(&mut rt, doc, "ЗаменитьСтроку", &[Value::int(4), empty]);
    assert_eq!(
        doc_text(&mut rt, doc),
        "Новая строка 2\nНовая строка 2.5\nНовая строка 2\n\n"
    );

    for invalid in [0, -1, 5, 300] {
        let line = s(&mut rt, "x");
        let values = [Value::int(invalid), line];
        assert!(
            call(&mut rt, doc, "ЗаменитьСтроку", &values).is_err(),
            "index {invalid} must fail"
        );
    }
}

#[test]
fn write_and_read_default_crlf_and_bom_tolerant() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("default_io");
    let path = dir.join("default.txt");
    let path_string = path_text(&path);

    let doc = new_doc(&mut rt);
    add_lines(&mut rt, doc, &["1", "2", "3"]);
    let target = s(&mut rt, &path_string);
    call_ok(&mut rt, doc, "Записать", &[target]);
    assert_eq!(used_name(&mut rt, doc), path_string);

    let raw = fs::read(&path).expect("written file");
    let content = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
    assert_eq!(content, b"1\r\n2\r\n3\r\n");

    let reader = new_doc(&mut rt);
    let source = s(&mut rt, &path_string);
    call_ok(&mut rt, reader, "Прочитать", &[source]);
    assert_eq!(used_name(&mut rt, reader), path_string);
    assert_eq!(doc_count(&mut rt, reader), 3);
    assert_eq!(doc_text(&mut rt, reader), "1\n2\n3\n");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_and_read_explicit_encodings_and_separator() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("explicit_io");

    // ANSI cp1251 with explicit CRLF separator.
    let ansi_path = dir.join("ansi.txt");
    let ansi_string = path_text(&ansi_path);
    let doc = new_doc(&mut rt);
    add_lines(&mut rt, doc, &["Привет", "мир"]);
    let target = s(&mut rt, &ansi_string);
    let ansi = encoding(&mut rt, "ANSI");
    let crlf = s(&mut rt, "\r\n");
    call_ok(&mut rt, doc, "Записать", &[target, ansi, crlf]);
    let mut expected_ansi = cp1251_privet();
    expected_ansi.extend_from_slice(b"\r\n");
    expected_ansi.extend_from_slice(&[0xEC, 0xE8, 0xF0]);
    expected_ansi.extend_from_slice(b"\r\n");
    assert_eq!(fs::read(&ansi_path).unwrap(), expected_ansi);

    let reader = new_doc(&mut rt);
    let source = s(&mut rt, &ansi_string);
    let ansi = encoding(&mut rt, "ANSI");
    call_ok(&mut rt, reader, "Прочитать", &[source, ansi]);
    assert_eq!(doc_text(&mut rt, reader), "Привет\nмир\n");

    // Explicit UTF8NoBOM with a custom separator written after every line.
    let nobom_path = dir.join("nobom.txt");
    let nobom_string = path_text(&nobom_path);
    let doc = new_doc(&mut rt);
    add_lines(&mut rt, doc, &["a", "b"]);
    let target = s(&mut rt, &nobom_string);
    let nobom = encoding(&mut rt, "UTF8NoBOM");
    let pipe = s(&mut rt, "|");
    call_ok(&mut rt, doc, "Записать", &[target, nobom, pipe]);
    assert_eq!(fs::read(&nobom_path).unwrap(), b"a|b|");

    // Reading with an explicit separator splits on that separator.
    let custom = new_doc(&mut rt);
    let source = s(&mut rt, &nobom_string);
    let separator = s(&mut rt, "|");
    call_ok(
        &mut rt,
        custom,
        "Прочитать",
        &[source, Value::undefined(), separator],
    );
    assert_eq!(doc_count(&mut rt, custom), 2);
    assert_eq!(doc_text(&mut rt, custom), "a\nb\n");

    // Explicit UTF8 encoding includes the UTF-8 BOM and honors the separator.
    let utf8_path = dir.join("utf8.txt");
    let utf8_string = path_text(&utf8_path);
    let doc = new_doc(&mut rt);
    add_lines(&mut rt, doc, &["x", "y"]);
    let target = s(&mut rt, &utf8_string);
    let utf8 = encoding(&mut rt, "UTF8");
    let newline = s(&mut rt, "\n");
    call_ok(&mut rt, doc, "Записать", &[target, utf8, newline]);
    assert_eq!(fs::read(&utf8_path).unwrap(), b"\xEF\xBB\xBFx\ny\n");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_zero_lines_creates_and_truncates_empty_file() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("zero_lines");
    let path = dir.join("empty.txt");
    fs::write(&path, b"existing contents").unwrap();
    let path_string = path_text(&path);

    let doc = new_doc(&mut rt);
    let target = s(&mut rt, &path_string);
    call_ok(&mut rt, doc, "Записать", &[target]);
    assert!(path.exists(), "zero-line write must create the file");
    assert!(
        fs::read(&path).unwrap().is_empty(),
        "zero-line write writes no bytes"
    );
    assert_eq!(used_name(&mut rt, doc), path_string);

    fs::write(&path, b"again").unwrap();
    let doc = new_doc(&mut rt);
    let target = s(&mut rt, &path_string);
    let ansi = encoding(&mut rt, "ANSI");
    call_ok(&mut rt, doc, "Записать", &[target, ansi]);
    assert!(fs::read(&path).unwrap().is_empty());

    let reader = new_doc(&mut rt);
    let source = s(&mut rt, &path_string);
    call_ok(&mut rt, reader, "Прочитать", &[source]);
    assert_eq!(doc_count(&mut rt, reader), 0);
    assert_eq!(doc_text(&mut rt, reader), "");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn read_splits_line_endings_and_handles_empty_and_trailing_breaks() {
    let mut rt = Runtime::new();
    let dir = temp_dir("read_lines");

    let path = dir.join("lines.txt");
    fs::write(&path, b"a\r\nb\nc\rd\r\n").unwrap();
    let doc = new_doc(&mut rt);
    let source = s(&mut rt, &path_text(&path));
    call_ok(&mut rt, doc, "Прочитать", &[source]);
    assert_eq!(doc_count(&mut rt, doc), 4);
    assert_eq!(doc_text(&mut rt, doc), "a\nb\nc\nd\n");

    let interior = dir.join("interior.txt");
    fs::write(&interior, b"a\r\n\r\nb\r\n").unwrap();
    let doc = new_doc(&mut rt);
    let source = s(&mut rt, &path_text(&interior));
    call_ok(&mut rt, doc, "Прочитать", &[source]);
    assert_eq!(doc_count(&mut rt, doc), 3);
    assert_eq!(doc_text(&mut rt, doc), "a\n\nb\n");

    let empty_path = dir.join("empty_read.txt");
    fs::write(&empty_path, b"").unwrap();
    let doc = new_doc(&mut rt);
    let source = s(&mut rt, &path_text(&empty_path));
    call_ok(&mut rt, doc, "Прочитать", &[source]);
    assert_eq!(doc_count(&mut rt, doc), 0);
    assert_eq!(doc_text(&mut rt, doc), "");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_objects_and_nul_safe_paths() {
    let mut rt = Runtime::new();
    let dir = temp_dir("file_and_nul");
    let path = dir.join("via_file.txt");
    let path_string = path_text(&path);

    let doc = new_doc(&mut rt);
    add_lines(&mut rt, doc, &["x", "y"]);
    let file_path = s(&mut rt, &path_string);
    let file = rt.new_object("Файл", &[file_path]).expect("Новый Файл");
    call_ok(&mut rt, doc, "Записать", &[file]);
    assert_eq!(used_name(&mut rt, doc), path_string);
    let content = fs::read_to_string(&path).unwrap();
    assert_eq!(content.trim_start_matches('\u{feff}'), "x\r\ny\r\n");

    let noisy_file = dir.join("via_noisy.txt");
    let noisy_string = path_text(&noisy_file);
    let noisy = format!("{noisy_string}\0ignored-suffix");
    let doc = new_doc(&mut rt);
    add(&mut rt, doc, "safe");
    let noisy_value = s(&mut rt, &noisy);
    call_ok(&mut rt, doc, "Записать", &[noisy_value]);
    assert!(noisy_file.exists());
    assert_eq!(used_name(&mut rt, doc), noisy_string);

    let missing = dir.join("missing.txt");
    let prior = used_name(&mut rt, doc);
    let missing_value = s(&mut rt, &path_text(&missing));
    let err = err_text(call(&mut rt, doc, "Прочитать", &[missing_value]));
    assert!(
        err.contains("Ошибка чтения файла"),
        "unexpected error: {err}"
    );
    assert_eq!(
        used_name(&mut rt, doc),
        prior,
        "failed read keeps used name"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn arguments_properties_methods_and_bound_methods() {
    let mut rt = Runtime::new();
    let doc = new_doc(&mut rt);

    assert!(matches!(
        call(&mut rt, doc, "ДобавитьСтроку", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    let first = s(&mut rt, "a");
    let second = s(&mut rt, "b");
    assert!(matches!(
        call(&mut rt, doc, "ДобавитьСтроку", &[first, second]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        call(&mut rt, doc, "ДобавитьСтроку", &[Value::int(1)]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        call(&mut rt, doc, "ВставитьСтроку", &[Value::int(1)]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    let bad_index = s(&mut rt, "x");
    let line = s(&mut rt, "y");
    assert!(matches!(
        call(&mut rt, doc, "ВставитьСтроку", &[bad_index, line]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        call(&mut rt, doc, "УстановитьТекст", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        call(&mut rt, doc, "НетТакогоМетода", &[]),
        Err(RuntimeError::UnknownMethod(_))
    ));
    assert!(matches!(
        rt.member_get(doc, "НетТакогоСвойства"),
        Err(RuntimeError::UnknownMember(_))
    ));

    let read_only = s(&mut rt, "x");
    assert!(rt
        .member_set(doc, "ИспользуемоеИмяФайла", read_only)
        .is_err());
    assert!(rt.member_set(doc, "НетТакогоСвойства", read_only).is_err());

    let bound = rt.member_get(doc, "ПолучитьТекст").expect("method lookup");
    let id = bound.as_obj().expect("bound method object");
    match rt.heap.get(id).expect("bound method heap object") {
        HeapObject::BoundMethod { receiver, name } => {
            assert_eq!(*receiver, doc);
            assert_eq!(name, "ПолучитьТекст");
        }
        other => panic!("expected BoundMethod, got {other:?}"),
    }

    let indexed = match rt.index_get(doc, Value::int(1)) {
        Ok(_) => panic!("index_get on document must fail"),
        Err(error) => error,
    };
    assert!(matches!(indexed, RuntimeError::TypeMismatch { .. }));
    assert!(rt.index_set(doc, Value::int(1), Value::int(1)).is_err());
}

#[test]
fn gc_leaf_safety_and_keep_alive() {
    let mut rt = Runtime::new();
    let doc = new_doc(&mut rt);
    for index in 0..10 {
        let line = format!("line {index}");
        let value = s(&mut rt, &line);
        call_ok(&mut rt, doc, "ДобавитьСтроку", &[value]);
        rt.heap.collect(&[doc]);
    }
    assert_eq!(doc_count(&mut rt, doc), 10);

    let _junk: Vec<Value> = (0..64)
        .map(|index| rt.alloc_string(&format!("junk-{index}")))
        .collect();
    rt.heap.collect(&[doc]);
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(1)]),
        "line 0"
    );
    assert_eq!(
        call_text(&mut rt, doc, "ПолучитьСтроку", &[Value::int(10)]),
        "line 9"
    );
    assert_eq!(doc_text(&mut rt, doc).lines().count(), 10);

    let freed = rt.heap.collect(&[]);
    assert!(freed >= 1, "unrooted document should be collected");
}
