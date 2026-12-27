use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_runtime::{value_to_string, HeapObject, Runtime, Value, ValueTag};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

const UTF8_BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_text_writer_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

macro_rules! call_m {
    ($rt:expr, $object:expr, $name:expr, &[$($arg:expr),* $(,)?] $(,)?) => {{
        let args: Vec<Value> = vec![$($arg),*];
        $rt.call_method($object, $name, &args)
    }};
}

macro_rules! new_m {
    ($rt:expr, $type_name:expr, &[$($arg:expr),* $(,)?] $(,)?) => {{
        let args: Vec<Value> = vec![$($arg),*];
        $rt.new_object($type_name, &args)
    }};
}

macro_rules! reader_m {
    ($rt:expr, &[$($arg:expr),* $(,)?] $(,)?) => {{
        let args: Vec<Value> = vec![$($arg),*];
        $rt.new_object("ЧтениеТекста", &args)
            .unwrap_or_else(|error| panic!("ЧтениеТекста: {error}"))
    }};
}

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn text_of(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

fn err_text(result: Result<Value, bsl_runtime::RuntimeError>) -> String {
    match result {
        Ok(value) => panic!("expected error, got {value:?}"),
        Err(error) => error.to_string(),
    }
}

fn call_opt(rt: &mut Runtime, object: Value, name: &str, args: &[Value]) -> Option<String> {
    let value = rt
        .call_method(object, name, args)
        .unwrap_or_else(|error| panic!("call_method {name}: {error}"));
    match value.tag() {
        ValueTag::Undefined => None,
        ValueTag::Str => Some(text_of(rt, value)),
        other => panic!("expected string or undefined, got {other:?}"),
    }
}

fn read_all(rt: &mut Runtime, reader: Value) -> Option<String> {
    call_opt(rt, reader, "Прочитать", &[])
}

fn close(rt: &mut Runtime, object: Value) {
    call_m!(rt, object, "Закрыть", &[])
        .unwrap_or_else(|error| panic!("Закрыть: {error}"));
}

fn stream_bytes(rt: &Runtime, stream: Value) -> Vec<u8> {
    let id = stream.as_obj().expect("stream object");
    match rt.heap.get(id).expect("stream heap object") {
        HeapObject::MemoryStream(state) => state.inner.borrow().data.clone(),
        other => panic!("expected memory stream, got {other:?}"),
    }
}

fn seek_beginning(rt: &mut Runtime, stream: Value) {
    let position = rt
        .global_property("ПозицияВПотоке")
        .expect("ПозицияВПотоке");
    let beginning = rt.member_get(position, "Начало").expect("Начало");
    call_m!(rt, stream, "Перейти", &[Value::int(0), beginning])
        .expect("Перейти");
}

fn encoding_member(rt: &mut Runtime, name: &str) -> Value {
    let encoding = rt
        .global_property("КодировкаТекста")
        .expect("КодировкаТекста");
    rt.member_get(encoding, name)
        .unwrap_or_else(|error| panic!("КодировкаТекста.{name}: {error}"))
}

fn utf8_privet() -> Vec<u8> {
    "Привет".as_bytes().to_vec()
}

fn cp1251_privet() -> Vec<u8> {
    vec![0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]
}

fn bom_prefixed(bytes: &[u8]) -> Vec<u8> {
    let mut result = UTF8_BOM.to_vec();
    result.extend_from_slice(bytes);
    result
}

fn write_file(dir: &PathBuf, name: &str, bytes: &[u8]) -> String {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, bytes).unwrap();
    path.to_string_lossy().to_string()
}

#[test]
fn file_writer_default_is_utf8_bom_crlf_and_writes_immediately() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("default_file");

    let path = dir.join("default.txt");
    let path_text = path.to_string_lossy().to_string();
    let path_value = s(&mut rt, &path_text);
    let writer = new_m!(rt, "ЗаписьТекста", &[path_value])
        .expect("default file writer");

    let dashes = s(&mut rt, "---");
    call_m!(rt, writer, "Записать", &[dashes]).unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        bom_prefixed(b"---"),
        "default file writer emits UTF-8 BOM and writes immediately"
    );
    assert_eq!(
        new_m!(rt, "Файл", &[s(&mut rt, &path_text)])
            .map(|file| call_m!(rt, file, "Размер", &[]).unwrap().as_int())
            .unwrap(),
        Some(6),
        "file size must observe BOM plus three bytes before close"
    );

    close(&mut rt, writer);
    close(&mut rt, writer);
    let after_close = s(&mut rt, "x");
    assert_eq!(
        err_text(call_m!(rt, writer, "Записать", &[after_close])),
        "Файл не открыт"
    );

    let line_path = dir.join("line.txt");
    let line_text = line_path.to_string_lossy().to_string();
    let path_value = s(&mut rt, &line_text);
    let line_writer = new_m!(rt, "ЗаписьТекста", &[path_value])
        .expect("default line writer");
    let data = s(&mut rt, "data");
    call_m!(rt, line_writer, "ЗаписатьСтроку", &[data]).unwrap();
    close(&mut rt, line_writer);
    assert_eq!(
        fs::read(&line_path).unwrap(),
        bom_prefixed(b"data\r\n"),
        "default file writer uses BOM and CRLF line endings"
    );

    let path_value = s(&mut rt, &line_text);
    let reader = reader_m!(rt, &[path_value]);
    assert_eq!(read_all(&mut rt, reader), Some("data\n".to_string()));
    close(&mut rt, reader);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_writer_encodings_bom_and_append_exception() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("file_encodings");
    let omitted = Value::omitted();

    // "windows-1251" writes 6 cp1251 bytes.
    let cp_path = write_file(&dir, "cp1251.txt", b"");
    let writer = new_m!(rt, "ЗаписьТекста", &[s(&mut rt, &cp_path), s(&mut rt, "windows-1251")])
        .expect("windows-1251 writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&cp_path).unwrap(), cp1251_privet());

    let reader = reader_m!(rt, &[s(&mut rt, &cp_path), s(&mut rt, "windows-1251")],
    );
    assert_eq!(read_all(&mut rt, reader), Some("Привет".to_string()));
    close(&mut rt, reader);

    // КодировкаТекста.ANSI also writes cp1251 bytes.
    let ansi_path = write_file(&dir, "ansi.txt", b"");
    let ansi = encoding_member(&mut rt, "ANSI");
    let writer = new_m!(rt, "ЗаписьТекста", &[s(&mut rt, &ansi_path), ansi])
        .expect("ANSI writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&ansi_path).unwrap(), cp1251_privet());

    // Windows-1251 special range and Cyrillic table round-trip.
    let special_path = write_file(&dir, "cp1251_special.txt", b"");
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[s(&mut rt, &special_path), s(&mut rt, "windows-1251")],
        )
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Ёжик")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&special_path).unwrap(), vec![0xA8, 0xE6, 0xE8, 0xEA]);
    let reader = reader_m!(rt, &[s(&mut rt, &special_path), s(&mut rt, "windows-1251")],
    );
    assert_eq!(read_all(&mut rt, reader), Some("Ёжик".to_string()));
    close(&mut rt, reader);

    // UTF8NoBOM enum writes 12 UTF-8 bytes without BOM.
    let nobom_path = write_file(&dir, "nobom.txt", b"");
    let utf8_nobom = encoding_member(&mut rt, "UTF8NoBOM");
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[s(&mut rt, &nobom_path), utf8_nobom],
        )
        .expect("UTF8NoBOM writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&nobom_path).unwrap(), utf8_privet());
    assert_eq!(fs::read(&nobom_path).unwrap().len(), 12);

    // "UTF-8" string and UTF8 enum add BOM when not appending.
    let utf8_path = write_file(&dir, "utf8.txt", b"");
    let writer = new_m!(rt, "ЗаписьТекста", &[s(&mut rt, &utf8_path), s(&mut rt, "UTF-8")])
        .expect("UTF-8 string writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&utf8_path).unwrap(), bom_prefixed(&utf8_privet()));
    assert_eq!(fs::read(&utf8_path).unwrap().len(), 15);

    let utf8_enum_path = write_file(&dir, "utf8_enum.txt", b"");
    let utf8_enum = encoding_member(&mut rt, "UTF8");
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[s(&mut rt, &utf8_enum_path), utf8_enum],
        )
        .expect("UTF8 enum writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(
        fs::read(&utf8_enum_path).unwrap(),
        bom_prefixed(&utf8_privet())
    );

    // Append mode suppresses BOM: create an empty file, reopen with
    // "UTF-8" + append = true => exactly 12 bytes for "Привет".
    let append_path = write_file(&dir, "append.txt", b"");
    let ansi = encoding_member(&mut rt, "ANSI");
    let writer = new_m!(rt, "ЗаписьТекста", &[s(&mut rt, &append_path), ansi])
        .expect("empty ANSI writer");
    close(&mut rt, writer);
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[
                s(&mut rt, &append_path),
                s(&mut rt, "UTF-8"),
                omitted,
                Value::bool(true),
            ],
        )
        .expect("append writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&append_path).unwrap(), utf8_privet());
    assert_eq!(fs::read(&append_path).unwrap().len(), 12);

    let append_enum_path = write_file(&dir, "append_enum.txt", b"");
    let utf8_enum = encoding_member(&mut rt, "UTF8");
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[
                s(&mut rt, &append_enum_path),
                utf8_enum,
                omitted,
                Value::bool(true),
            ],
        )
        .expect("append UTF8 enum writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&append_enum_path).unwrap(), utf8_privet());
    assert_eq!(fs::read(&append_enum_path).unwrap().len(), 12);

    // Append preserves existing bytes and does not add BOM.
    let existing_path = write_file(&dir, "append_existing.txt", b"abc");
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[
                s(&mut rt, &existing_path),
                omitted,
                omitted,
                Value::bool(true),
            ],
        )
        .expect("default append writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    let mut expected = b"abc".to_vec();
    expected.extend_from_slice(&utf8_privet());
    assert_eq!(fs::read(&existing_path).unwrap(), expected);

    // Append=false truncates existing content.
    let truncate_path = write_file(&dir, "truncate.txt", b"old content");
    let utf8_nobom = encoding_member(&mut rt, "UTF8NoBOM");
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[s(&mut rt, &truncate_path), utf8_nobom],
        )
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "new")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&truncate_path).unwrap(), b"new");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn writer_translates_only_lf_and_applies_line_delimiter() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("translation");
    let omitted = Value::omitted();

    // File arg5 EOL replacement "/" replaces only LF, preserving CR.
    let replacement_path = write_file(&dir, "replacement.txt", b"");
    let utf8_nobom = encoding_member(&mut rt, "UTF8NoBOM");
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[
                s(&mut rt, &replacement_path),
                utf8_nobom,
                omitted,
                omitted,
                s(&mut rt, "/"),
            ],
        )
        .expect("custom EOL writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "a\nb\r\nc")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&replacement_path).unwrap(), b"a/b\r/c");

    // File arg3 line delimiter "-" and arg5 EOL replacement "/" apply to
    // ЗаписатьСтроку through the same translation.
    let line_path = write_file(&dir, "line_delimiter.txt", b"");
    let utf8_nobom = encoding_member(&mut rt, "UTF8NoBOM");
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[
                s(&mut rt, &line_path),
                utf8_nobom,
                s(&mut rt, "-"),
                Value::bool(false),
                s(&mut rt, "/"),
            ],
        )
        .expect("custom line delimiter writer");
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "1")])
        .unwrap();
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "2\n3")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&line_path).unwrap(), b"1-2/3-");

    // Default line delimiter is LF and default EOL replacement is CRLF.
    let default_path = write_file(&dir, "default.txt", b"");
    let utf8_nobom = encoding_member(&mut rt, "UTF8NoBOM");
    let writer = new_m!(rt, "ЗаписьТекста", &[s(&mut rt, &default_path), utf8_nobom])
        .unwrap();
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "a")])
        .unwrap();
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "b")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&default_path).unwrap(), b"a\r\nb\r\n");

    // Stream arg4 is the EOL replacement; arg5 is writeBom.
    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let utf8_nobom = encoding_member(&mut rt, "UTF8NoBOM");
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[
                stream,
                utf8_nobom,
                omitted,
                s(&mut rt, "/"),
            ],
        )
        .expect("stream EOL writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "a\nb\r\nc")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(stream_bytes(&rt, stream), b"a/b\r/c");

    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[stream, omitted, s(&mut rt, "-"), s(&mut rt, "/")],
        )
        .expect("stream line delimiter writer");
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "1")])
        .unwrap();
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "2\n3")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(stream_bytes(&rt, stream), b"1-2/3-");

    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt, "ЗаписьТекста", &[stream])
        .expect("default stream writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "1\n2")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(stream_bytes(&rt, stream), b"1\r\n2".to_vec());

    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt, "ЗаписьТекста", &[stream])
        .expect("default stream writer");
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "1")])
        .unwrap();
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "2")])
        .unwrap();
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "3")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(stream_bytes(&rt, stream), b"1\r\n2\r\n3\r\n".to_vec());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn writer_separator_round_trips_for_file_and_stream() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("separators");
    let symbols = rt.global_property("Символы").expect("Символы");
    let lf_value = rt.member_get(symbols, "ПС").expect("ПС");
    let lf = text_of(&rt, lf_value);
    let cr_value = rt.member_get(symbols, "ВК").expect("ВК");
    let cr = text_of(&rt, cr_value);
    let separators = [
        ("lf", lf.clone()),
        ("crlf", format!("{cr}{lf}")),
        ("cr", cr),
    ];
    let text = "1\n2\n3";
    let omitted = Value::omitted();

    for (label, separator) in separators {
        // File target: (path, "UTF-8", LF, append=false, eolReplacement).
        let file_path = dir.join(format!("sep_{label}.txt"));
        let file_text = file_path.to_string_lossy().to_string();
        let writer = new_m!(rt, "ЗаписьТекста", &[]).unwrap();
        call_m!(rt,
            writer,
            "Открыть",
            &[
                s(&mut rt, &file_text),
                s(&mut rt, "UTF-8"),
                s(&mut rt, &lf),
                Value::bool(false),
                s(&mut rt, &separator),
            ],
        )
        .unwrap_or_else(|error| panic!("file open {label}: {error}"));
        call_m!(rt, writer, "Записать", &[s(&mut rt, text)])
            .unwrap();
        close(&mut rt, writer);

        let reader = reader_m!(rt, &[]);
        call_m!(rt,
            reader,
            "Открыть",
            &[
                s(&mut rt, &file_text),
                s(&mut rt, "UTF-8"),
                s(&mut rt, &lf),
                s(&mut rt, &separator),
            ],
        )
        .unwrap_or_else(|error| panic!("file reader open {label}: {error}"));
        assert_eq!(
            read_all(&mut rt, reader),
            Some(text.to_string()),
            "file round-trip with separator {label}"
        );
        assert_eq!(read_all(&mut rt, reader), None);
        close(&mut rt, reader);

        // Stream target: (stream, "UTF-8", LF, eolReplacement).
        let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
        let writer = new_m!(rt, "ЗаписьТекста", &[]).unwrap();
        call_m!(rt,
            writer,
            "Открыть",
            &[
                stream,
                s(&mut rt, "UTF-8"),
                s(&mut rt, &lf),
                s(&mut rt, &separator),
                omitted,
            ],
        )
        .unwrap_or_else(|error| panic!("stream open {label}: {error}"));
        call_m!(rt, writer, "Записать", &[s(&mut rt, text)])
            .unwrap();
        close(&mut rt, writer);

        let reader = reader_m!(rt, &[]);
        call_m!(rt,
            reader,
            "Открыть",
            &[
                stream,
                s(&mut rt, "UTF-8"),
                s(&mut rt, &lf),
                s(&mut rt, &separator),
            ],
        )
        .unwrap_or_else(|error| panic!("stream reader open {label}: {error}"));
        seek_beginning(&mut rt, stream);
        assert_eq!(
            read_all(&mut rt, reader),
            Some(text.to_string()),
            "stream round-trip with separator {label}"
        );
        assert_eq!(read_all(&mut rt, reader), None);
        close(&mut rt, reader);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stream_writer_encoding_bom_defaults_and_close_keeps_stream_open() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let omitted = Value::omitted();

    // Default stream writer: UTF-8 without BOM; Закрыть must not close the
    // underlying stream.
    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt, "ЗаписьТекста", &[stream]).unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    assert_eq!(stream_bytes(&rt, stream), utf8_privet());
    close(&mut rt, writer);
    close(&mut rt, writer);
    assert_eq!(stream_bytes(&rt, stream), utf8_privet());
    assert_eq!(
        call_m!(rt, stream, "Размер", &[]).unwrap().as_int(),
        Some(12),
        "closing the text writer must keep the memory stream open"
    );
    let reader = reader_m!(rt, &[stream]);
    seek_beginning(&mut rt, stream);
    assert_eq!(read_all(&mut rt, reader), Some("Привет".to_string()));
    close(&mut rt, reader);

    // The stream remains writable after writer close: a second writer can
    // continue at the current stream position.
    let stream2 = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt, "ЗаписьТекста", &[stream2]).unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "a")]).unwrap();
    close(&mut rt, writer);
    let writer2 = new_m!(rt, "ЗаписьТекста", &[stream2]).unwrap();
    call_m!(rt, writer2, "Записать", &[s(&mut rt, "b")])
        .unwrap();
    close(&mut rt, writer2);
    assert_eq!(stream_bytes(&rt, stream2), b"ab");

    // windows-1251 stream writer produces 6 bytes for "Привет" and reads back
    // with the same encoding.
    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[stream, s(&mut rt, "windows-1251")],
        )
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(stream_bytes(&rt, stream), cp1251_privet());
    assert_eq!(
        call_m!(rt, stream, "Размер", &[]).unwrap().as_int(),
        Some(6)
    );
    let reader = reader_m!(rt, &[stream, s(&mut rt, "windows-1251")],
    );
    seek_beginning(&mut rt, stream);
    assert_eq!(read_all(&mut rt, reader), Some("Привет".to_string()));
    close(&mut rt, reader);

    // Arg5 writeBom = true on stream: 15 bytes for "Привет"; default reader
    // strips the BOM.
    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[
                stream,
                omitted,
                omitted,
                omitted,
                Value::bool(true),
            ],
        )
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(stream_bytes(&rt, stream), bom_prefixed(&utf8_privet()));
    assert_eq!(stream_bytes(&rt, stream).len(), 15);
    let reader = reader_m!(rt, &[stream]);
    seek_beginning(&mut rt, stream);
    assert_eq!(read_all(&mut rt, reader), Some("Привет".to_string()));
    close(&mut rt, reader);

    // Explicit "UTF-8" without writeBom stays without BOM; writeBom true adds
    // it.
    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt, "ЗаписьТекста", &[stream, s(&mut rt, "UTF-8")])
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(stream_bytes(&rt, stream), utf8_privet());

    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt,
            "ЗаписьТекста",
            &[
                stream,
                s(&mut rt, "UTF-8"),
                omitted,
                omitted,
                Value::bool(true),
            ],
        )
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(stream_bytes(&rt, stream), bom_prefixed(&utf8_privet()));

    // Default stream EOL is CRLF and ЗаписатьСтроку appends default LF which is
    // translated through Записать.
    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt, "ЗаписьТекста", &[stream]).unwrap();
    call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "Привет")])
        .unwrap();
    close(&mut rt, writer);
    let mut expected = utf8_privet();
    expected.extend_from_slice(b"\r\n");
    assert_eq!(stream_bytes(&rt, stream), expected);
}

#[test]
fn writer_closed_and_read_only_stream_errors_are_exact() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let omitted = Value::omitted();

    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    call_m!(rt, stream, "Закрыть", &[]).unwrap();
    let writer = new_m!(rt, "ЗаписьТекста", &[stream])
        .expect("constructor on closed stream succeeds");
    assert_eq!(
        err_text(call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет")])),
        "Ошибка обращения к закрытому потоку"
    );
    assert_eq!(
        err_text(call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "Привет")])),
        "Ошибка обращения к закрытому потоку"
    );

    let closed_bom_writer = new_m!(rt,
            "ЗаписьТекста",
            &[
                stream,
                omitted,
                omitted,
                omitted,
                Value::bool(true),
            ],
        )
        .expect("writeBom constructor on closed stream succeeds");
    assert_eq!(
        err_text(call_m!(rt,
            closed_bom_writer,
            "Записать",
            &[s(&mut rt, "Привет")]
        )),
        "Ошибка обращения к закрытому потоку"
    );

    let opened = new_m!(rt, "ЗаписьТекста", &[]).unwrap();
    call_m!(rt, opened, "Открыть", &[stream]).unwrap();
    assert_eq!(
        err_text(call_m!(rt, opened, "Записать", &[s(&mut rt, "x")])),
        "Ошибка обращения к закрытому потоку"
    );

    // A stream closed externally while a text writer holds it raises the same
    // error on write.
    let stream2 = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer2 = new_m!(rt, "ЗаписьТекста", &[stream2]).unwrap();
    call_m!(rt, stream2, "Закрыть", &[]).unwrap();
    assert_eq!(
        err_text(call_m!(rt, writer2, "Записать", &[s(&mut rt, "x")])),
        "Ошибка обращения к закрытому потоку"
    );

    // Read-only view: constructor succeeds, first write raises exact error.
    let stream3 = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let view = call_m!(rt, stream3, "ПолучитьПотокТолькоДляЧтения", &[])
        .unwrap();
    let writer3 = new_m!(rt, "ЗаписьТекста", &[view])
        .expect("constructor on read-only view succeeds");
    assert_eq!(
        err_text(call_m!(rt, writer3, "Записать", &[s(&mut rt, "Привет")])),
        "Попытка записи в поток не поддерживающий запись"
    );
    assert_eq!(
        err_text(call_m!(rt, writer3, "ЗаписатьСтроку", &[s(&mut rt, "Привет")])),
        "Попытка записи в поток не поддерживающий запись"
    );
}

#[test]
fn unopened_writer_errors_and_open_forms() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("unopened");
    let omitted = Value::omitted();

    let writer = new_m!(rt, "ЗаписьТекста", &[])
        .expect("no-arg writer is unopened");

    assert_eq!(
        err_text(call_m!(rt, writer, "Записать", &[s(&mut rt, "---")])),
        "Файл не открыт"
    );
    assert_eq!(
        err_text(call_m!(rt, writer, "ЗаписатьСтроку", &[s(&mut rt, "---")])),
        "Файл не открыт"
    );
    close(&mut rt, writer);

    assert!(rt
        .new_object("ЗаписьТекста", &[omitted, omitted])
        .is_err());

    let path = dir.join("via-open.txt");
    let path_text = path.to_string_lossy().to_string();
    call_m!(rt, writer, "Открыть", &[s(&mut rt, &path_text)])
        .expect("Open on unopened writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "ok")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&path).unwrap(), bom_prefixed(b"ok"));

    // Reopening a closed writer with new arguments works.
    let second = dir.join("second.txt");
    let second_text = second.to_string_lossy().to_string();
    call_m!(rt, writer, "Открыть", &[s(&mut rt, &second_text)])
        .expect("Open on closed writer");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "again")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&second).unwrap(), bom_prefixed(b"again"));
    assert_eq!(
        err_text(call_m!(rt, writer, "Записать", &[s(&mut rt, "x")])),
        "Файл не открыт"
    );

    assert!(new_m!(rt, "ЗаписьТекста", &[Value::int(1)]).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn writer_reopens_between_file_and_stream_in_both_directions() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("reopen");

    // File -> stream.
    let file_path = dir.join("file_to_stream.txt");
    let file_text = file_path.to_string_lossy().to_string();
    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt, "ЗаписьТекста", &[]).unwrap();
    call_m!(rt, writer, "Открыть", &[s(&mut rt, &file_text)])
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет1")])
        .unwrap();

    // While the writer targets the file, an exclusive reader is blocked.
    assert!(
        new_m!(rt, "ЧтениеТекста", &[s(&mut rt, &file_text)])
            .is_err(),
        "writer must hold the file lock while the file is the target"
    );

    call_m!(rt, writer, "Открыть", &[stream]).unwrap();

    // Switching to the stream releases the old file lock and leaves the old
    // file content intact.
    let reader_path_value = s(&mut rt, &file_text);
    let file_reader = reader_m!(rt, &[reader_path_value]);
    assert_eq!(read_all(&mut rt, file_reader), Some("Привет1".to_string()));
    close(&mut rt, file_reader);
    assert_eq!(
        fs::read(&file_path).unwrap(),
        bom_prefixed("Привет1".as_bytes())
    );

    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет2")])
        .unwrap();
    close(&mut rt, writer);

    let stream_reader = reader_m!(rt, &[stream]);
    seek_beginning(&mut rt, stream);
    assert_eq!(
        read_all(&mut rt, stream_reader),
        Some("Привет2".to_string())
    );
    close(&mut rt, stream_reader);
    assert_eq!(stream_bytes(&rt, stream), "Привет2".as_bytes());

    // Stream -> file.
    let file_path = dir.join("stream_to_file.txt");
    let file_text = file_path.to_string_lossy().to_string();
    let stream = new_m!(rt, "ПотокВПамяти", &[]).unwrap();
    let writer = new_m!(rt, "ЗаписьТекста", &[]).unwrap();
    call_m!(rt, writer, "Открыть", &[stream]).unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет1")])
        .unwrap();
    call_m!(rt, writer, "Открыть", &[s(&mut rt, &file_text)])
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "Привет2")])
        .unwrap();
    close(&mut rt, writer);

    let stream_reader = reader_m!(rt, &[stream]);
    seek_beginning(&mut rt, stream);
    assert_eq!(
        read_all(&mut rt, stream_reader),
        Some("Привет1".to_string())
    );
    close(&mut rt, stream_reader);
    let reader_path_value = s(&mut rt, &file_text);
    let file_reader = reader_m!(rt, &[reader_path_value]);
    assert_eq!(read_all(&mut rt, file_reader), Some("Привет2".to_string()));
    close(&mut rt, file_reader);
    assert_eq!(
        fs::read(&file_path).unwrap(),
        bom_prefixed("Привет2".as_bytes())
    );

    // Reopening the same writer on the same file releases its own lock,
    // truncates, and writes only the new content.
    let same_path = dir.join("same_file.txt");
    let same_text = same_path.to_string_lossy().to_string();
    let writer = new_m!(rt, "ЗаписьТекста", &[]).unwrap();
    call_m!(rt, writer, "Открыть", &[s(&mut rt, &same_text)])
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "old")])
        .unwrap();
    call_m!(rt, writer, "Открыть", &[s(&mut rt, &same_text)])
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "new")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&same_path).unwrap(), bom_prefixed(b"new"));

    // Switching between two files releases the old file lock.
    let first_path = dir.join("first.txt");
    let second_path = dir.join("second.txt");
    let first_text = first_path.to_string_lossy().to_string();
    let second_text = second_path.to_string_lossy().to_string();
    let writer = new_m!(rt, "ЗаписьТекста", &[]).unwrap();
    call_m!(rt, writer, "Открыть", &[s(&mut rt, &first_text)])
        .unwrap();
    call_m!(rt, writer, "Записать", &[s(&mut rt, "one")])
        .unwrap();
    call_m!(rt, writer, "Открыть", &[s(&mut rt, &second_text)])
        .unwrap();
    let reader_path_value = s(&mut rt, &first_text);
    let first_reader = reader_m!(rt, &[reader_path_value]);
    assert_eq!(read_all(&mut rt, first_reader), Some("one".to_string()));
    close(&mut rt, first_reader);
    call_m!(rt, writer, "Записать", &[s(&mut rt, "two")])
        .unwrap();
    close(&mut rt, writer);
    assert_eq!(fs::read(&first_path).unwrap(), bom_prefixed(b"one"));
    assert_eq!(fs::read(&second_path).unwrap(), bom_prefixed(b"two"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_writer_bom_at_open_and_close_without_writes() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("bom_at_open");

    // The default file constructor truncates on open and writes the UTF-8 BOM
    // immediately; closing without writes keeps only that BOM.
    let default_text = write_file(&dir, "default_bom.txt", b"old");
    let default_path = dir.join("default_bom.txt");
    let writer = new_m!(rt, "ЗаписьТекста", &[s(&mut rt, &default_text)])
        .expect("default file writer");
    assert_eq!(
        fs::read(&default_path).unwrap(),
        UTF8_BOM.to_vec(),
        "default file writer writes BOM at open before any Записать"
    );
    close(&mut rt, writer);
    assert_eq!(fs::read(&default_path).unwrap(), UTF8_BOM.to_vec());

    // UTF8NoBOM also truncates at open; closing without writes leaves it empty.
    let nobom_text = write_file(&dir, "nobom_open.txt", b"old");
    let nobom_path = dir.join("nobom_open.txt");
    let utf8_nobom = encoding_member(&mut rt, "UTF8NoBOM");
    let writer = new_m!(
        rt,
        "ЗаписьТекста",
        &[s(&mut rt, &nobom_text), utf8_nobom]
    )
    .expect("UTF8NoBOM file writer");
    assert_eq!(fs::read(&nobom_path).unwrap(), b"");
    close(&mut rt, writer);
    assert_eq!(fs::read(&nobom_path).unwrap(), b"");

    // Append mode preserves existing bytes when closed without writes.
    let append_text = write_file(&dir, "append_open.txt", b"old");
    let append_path = dir.join("append_open.txt");
    let writer = new_m!(
        rt,
        "ЗаписьТекста",
        &[
            s(&mut rt, &append_text),
            s(&mut rt, "UTF-8"),
            Value::omitted(),
            Value::bool(true),
        ]
    )
    .expect("append file writer");
    assert_eq!(fs::read(&append_path).unwrap(), b"old");
    close(&mut rt, writer);
    assert_eq!(fs::read(&append_path).unwrap(), b"old");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn writer_failed_open_releases_previous_file_lock_and_marks_unopened() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("failed_open_lock");
    let omitted = Value::omitted();

    let first_text = write_file(&dir, "first.txt", b"");
    let writer = new_m!(rt, "ЗаписьТекста", &[s(&mut rt, &first_text)])
        .expect("writer on file A");
    call_m!(rt, writer, "Записать", &[s(&mut rt, "data")])
        .unwrap();
    let first_value = s(&mut rt, &first_text);
    assert!(
        new_m!(rt, "ЧтениеТекста", &[first_value]).is_err(),
        "writer lock must block exclusive reader before failed open"
    );

    // A path inside a missing directory fails after the writer releases its
    // previous target and marks itself closed.
    let invalid_text = dir
        .join("missing")
        .join("target.txt")
        .to_string_lossy()
        .to_string();
    assert!(
        call_m!(rt, writer, "Открыть", &[s(&mut rt, &invalid_text)]).is_err(),
        "invalid target must fail"
    );

    // The old lock on file A is released, so an exclusive reader can open it.
    let first_value = s(&mut rt, &first_text);
    let reader = new_m!(
        rt,
        "ЧтениеТекста",
        &[
            first_value,
            omitted,
            omitted,
            omitted,
            Value::bool(true),
        ]
    )
    .expect("exclusive reader opens file A after failed writer open");
    assert_eq!(
        read_all(&mut rt, reader),
        Some("data".to_string()),
        "file A retains its written content"
    );
    close(&mut rt, reader);

    // The failed open leaves the writer unopened.
    assert_eq!(
        err_text(call_m!(rt, writer, "Записать", &[s(&mut rt, "x")])),
        "Файл не открыт"
    );
    close(&mut rt, writer);

    let _ = fs::remove_dir_all(&dir);
}
