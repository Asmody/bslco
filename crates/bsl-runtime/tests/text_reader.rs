use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_runtime::{value_to_string, Runtime, Value, ValueTag};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_text_reader_{name}_{}_{id}",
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

fn opt_text(rt: &Runtime, value: Value) -> Option<String> {
    match value.tag() {
        ValueTag::Undefined => None,
        ValueTag::Str => Some(text_of(rt, value)),
        other => panic!("expected string or undefined, got {other:?}: {value:?}"),
    }
}

fn call_opt(rt: &mut Runtime, object: Value, name: &str, args: &[Value]) -> Option<String> {
    let value = rt
        .call_method(object, name, args)
        .unwrap_or_else(|error| panic!("call_method {name}: {error}"));
    opt_text(rt, value)
}

fn read_string(rt: &mut Runtime, reader: Value) -> Option<String> {
    call_opt(rt, reader, "ПрочитатьСтроку", &[])
}

fn read_all(rt: &mut Runtime, reader: Value) -> Option<String> {
    call_opt(rt, reader, "Прочитать", &[])
}

fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> String {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path.to_string_lossy().to_string()
}

fn new_reader(rt: &mut Runtime, args: &[Value]) -> Result<Value, bsl_runtime::RuntimeError> {
    rt.new_object("ЧтениеТекста", args)
}

fn open_reader(
    rt: &mut Runtime,
    reader: Value,
    args: &[Value],
) -> Result<Value, bsl_runtime::RuntimeError> {
    rt.call_method(reader, "Открыть", args)
}

fn close_reader(rt: &mut Runtime, reader: Value) {
    rt.call_method(reader, "Закрыть", &[]).unwrap();
}

#[test]
fn reader_default_splits_lines_preserves_empty_lines_and_eof() {
    let mut rt = Runtime::new();
    let dir = temp_dir("lines");
    let path = write_file(&dir, "lines.txt", b"1\r\n2\r\n3\r\n");
    let path_value = s(&mut rt, &path);
    let reader = new_reader(&mut rt, &[path_value]).expect("ЧтениеТекста");

    assert_eq!(read_string(&mut rt, reader), Some("1".to_string()));
    assert_eq!(read_string(&mut rt, reader), Some("2".to_string()));
    assert_eq!(read_string(&mut rt, reader), Some("3".to_string()));
    assert_eq!(read_string(&mut rt, reader), None);
    assert_eq!(read_string(&mut rt, reader), None);

    let empty_path = write_file(&dir, "empty-lines.txt", b"a\r\n\r\nb");
    let empty_lines_value = s(&mut rt, &empty_path);
    let empty_lines_reader = new_reader(&mut rt, &[empty_lines_value]).unwrap();
    assert_eq!(
        read_string(&mut rt, empty_lines_reader),
        Some("a".to_string())
    );
    assert_eq!(
        read_string(&mut rt, empty_lines_reader),
        Some(String::new())
    );
    assert_eq!(
        read_string(&mut rt, empty_lines_reader),
        Some("b".to_string())
    );
    assert_eq!(read_string(&mut rt, empty_lines_reader), None);

    let empty_file = write_file(&dir, "empty.txt", b"");
    let empty_value = s(&mut rt, &empty_file);
    let empty_reader = new_reader(&mut rt, &[empty_value]).unwrap();
    assert_eq!(read_string(&mut rt, empty_reader), None);
    assert_eq!(read_string(&mut rt, empty_reader), None);
    assert_eq!(read_all(&mut rt, empty_reader), None);
    assert_eq!(read_all(&mut rt, empty_reader), None);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reader_read_limit_counts_utf16_after_eol_conversion_and_eof() {
    let mut rt = Runtime::new();
    let dir = temp_dir("limit");
    let path = write_file(
        &dir,
        "limit.txt",
        b"01234567890123456789\r\n01234567890123456789\r\n",
    );
    let path_value = s(&mut rt, &path);
    let reader = new_reader(&mut rt, &[path_value]).unwrap();

    assert_eq!(
        read_limit(&mut rt, reader, 10),
        Some("0123456789".to_string())
    );
    assert_eq!(read_limit(&mut rt, reader, 8), Some("01234567".to_string()));
    assert_eq!(
        read_limit(&mut rt, reader, 10),
        Some("89\n0123456".to_string())
    );
    assert_eq!(
        read_all(&mut rt, reader),
        Some("7890123456789\n".to_string())
    );
    assert_eq!(read_all(&mut rt, reader), None);
    assert_eq!(read_limit(&mut rt, reader, 5), None);
    assert_eq!(read_limit(&mut rt, reader, 5), None);

    let cyrillic = write_file(&dir, "cyrillic.txt", "Привет\r\nмир".as_bytes());
    let cyrillic_value = s(&mut rt, &cyrillic);
    let cyrillic_reader = new_reader(&mut rt, &[cyrillic_value]).unwrap();
    assert_eq!(
        read_limit(&mut rt, cyrillic_reader, 4),
        Some("Прив".to_string())
    );
    assert_eq!(
        read_limit(&mut rt, cyrillic_reader, 3),
        Some("ет\n".to_string())
    );
    assert_eq!(
        read_limit(&mut rt, cyrillic_reader, 10),
        Some("мир".to_string())
    );
    assert_eq!(read_limit(&mut rt, cyrillic_reader, 1), None);

    let _ = fs::remove_dir_all(&dir);
}

fn read_limit(rt: &mut Runtime, reader: Value, limit: i64) -> Option<String> {
    call_opt(rt, reader, "Прочитать", &[Value::int(limit)])
}

#[test]
fn reader_custom_delimiters_default_and_analyze_semantics() {
    let mut rt = Runtime::new();
    let dir = temp_dir("separators");
    let path = write_file(&dir, "sep.txt", b"123\r\n1-2-3\r\n45/6\r\n789\r\n");

    // Default constructor: CR/CRLF converted to LF and default LF splits.
    let path_value = s(&mut rt, &path);
    let default_reader = new_reader(&mut rt, &[path_value]).unwrap();
    assert_eq!(
        read_string(&mut rt, default_reader),
        Some("123".to_string())
    );
    assert_eq!(
        read_string(&mut rt, default_reader),
        Some("1-2-3".to_string())
    );
    assert_eq!(
        read_string(&mut rt, default_reader),
        Some("45/6".to_string())
    );
    assert_eq!(
        read_string(&mut rt, default_reader),
        Some("789".to_string())
    );
    assert_eq!(read_string(&mut rt, default_reader), None);
    assert_eq!(read_all(&mut rt, default_reader), None);
    close_reader(&mut rt, default_reader);

    // Default full read converts CRLF to LF.
    let full_path_value = s(&mut rt, &path);
    let full_reader = new_reader(&mut rt, &[full_path_value]).unwrap();
    assert_eq!(
        read_all(&mut rt, full_reader),
        Some("123\n1-2-3\n45/6\n789\n".to_string())
    );
    assert_eq!(read_all(&mut rt, full_reader), None);
    close_reader(&mut rt, full_reader);

    // arg3 omitted (analyze true), arg4 "/" is converted to LF and used as EOL.
    let omitted = Value::omitted();
    let path_value = s(&mut rt, &path);
    let slash = s(&mut rt, "/");
    let slash_reader = new_reader(&mut rt, &[path_value, omitted, omitted, slash]).unwrap();
    assert_eq!(read_string(&mut rt, slash_reader), Some("123".to_string()));
    assert_eq!(
        read_string(&mut rt, slash_reader),
        Some("1-2-3".to_string())
    );
    assert_eq!(read_string(&mut rt, slash_reader), Some("45".to_string()));
    assert_eq!(read_string(&mut rt, slash_reader), Some("6".to_string()));
    assert_eq!(read_string(&mut rt, slash_reader), Some("789".to_string()));
    assert_eq!(read_string(&mut rt, slash_reader), None);
    close_reader(&mut rt, slash_reader);

    // Explicit arg3 "-" disables AnalyzeDefaultLineFeed: CRLF preserved inside
    // lines, explicit arg4 "/" still converted to LF.
    let path_value = s(&mut rt, &path);
    let dash = s(&mut rt, "-");
    let slash = s(&mut rt, "/");
    let custom_reader = new_reader(&mut rt, &[path_value, omitted, dash, slash]).unwrap();
    assert_eq!(
        read_string(&mut rt, custom_reader),
        Some("123\r\n1".to_string())
    );
    assert_eq!(read_string(&mut rt, custom_reader), Some("2".to_string()));
    assert_eq!(
        read_string(&mut rt, custom_reader),
        Some("3\r\n45\n6\r\n789\r\n".to_string())
    );
    assert_eq!(read_string(&mut rt, custom_reader), None);
    assert_eq!(read_all(&mut rt, custom_reader), None);
    close_reader(&mut rt, custom_reader);

    // Explicit arg3 "-" and full read: CRLF preserved, "/" converted to LF.
    let path_value = s(&mut rt, &path);
    let dash = s(&mut rt, "-");
    let slash = s(&mut rt, "/");
    let custom_full = new_reader(&mut rt, &[path_value, omitted, dash, slash]).unwrap();
    assert_eq!(
        read_all(&mut rt, custom_full),
        Some("123\r\n1-2-3\r\n45\n6\r\n789\r\n".to_string())
    );
    close_reader(&mut rt, custom_full);

    // Explicit arg3 "-" with arg4 omitted: CRLF is preserved, "/" is not
    // converted because no explicit eolDelimiter was supplied.
    let path_value = s(&mut rt, &path);
    let dash = s(&mut rt, "-");
    let no_eol_reader = new_reader(&mut rt, &[path_value, omitted, dash]).unwrap();
    assert_eq!(
        read_string(&mut rt, no_eol_reader),
        Some("123\r\n1".to_string())
    );
    assert_eq!(read_string(&mut rt, no_eol_reader), Some("2".to_string()));
    assert_eq!(
        read_string(&mut rt, no_eol_reader),
        Some("3\r\n45/6\r\n789\r\n".to_string())
    );
    assert_eq!(read_string(&mut rt, no_eol_reader), None);
    close_reader(&mut rt, no_eol_reader);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reader_analyze_default_line_feed_constructor_vs_open() {
    let mut rt = Runtime::new();
    let dir = temp_dir("analyze");
    let path = write_file(&dir, "crlf.txt", b"a-b\r\nc");
    let omitted = Value::omitted();

    // Explicit constructor arg3 disables default CRLF conversion.
    let path_value = s(&mut rt, &path);
    let dash = s(&mut rt, "-");
    let ctor_custom = new_reader(&mut rt, &[path_value, omitted, dash]).unwrap();
    assert_eq!(read_all(&mut rt, ctor_custom), Some("a-b\r\nc".to_string()));
    close_reader(&mut rt, ctor_custom);

    // Arity with omitted trailing defaults in constructor keeps analyze true.
    let path_value = s(&mut rt, &path);
    let ctor_defaults = new_reader(&mut rt, &[path_value, omitted, omitted, omitted]).unwrap();
    assert_eq!(read_all(&mut rt, ctor_defaults), Some("a-b\nc".to_string()));
    close_reader(&mut rt, ctor_defaults);

    // Open with explicitly provided arg3 does NOT disable analyze on a reader
    // constructed without arguments.
    let reader = rt.new_object("ЧтениеТекста", &[]).expect("default reader");
    let path_value = s(&mut rt, &path);
    let dash = s(&mut rt, "-");
    open_reader(&mut rt, reader, &[path_value, omitted, dash]).unwrap();
    assert_eq!(read_all(&mut rt, reader), Some("a-b\nc".to_string()));

    // Reopen the same reader resets to the beginning of the file.
    let path_value = s(&mut rt, &path);
    open_reader(&mut rt, reader, &[path_value]).unwrap();
    assert_eq!(read_string(&mut rt, reader), Some("a-b".to_string()));
    let path_value = s(&mut rt, &path);
    open_reader(&mut rt, reader, &[path_value]).unwrap();
    assert_eq!(read_string(&mut rt, reader), Some("a-b".to_string()));

    // Opening a second file via Open reloads from the new path.
    let other_path = write_file(&dir, "other.txt", b"first\r\nsecond");
    let path_value = s(&mut rt, &other_path);
    open_reader(&mut rt, reader, &[path_value]).unwrap();
    assert_eq!(read_string(&mut rt, reader), Some("first".to_string()));
    assert_eq!(read_string(&mut rt, reader), Some("second".to_string()));
    assert_eq!(read_string(&mut rt, reader), None);
    close_reader(&mut rt, reader);

    // A reader constructed with explicit arg3 stays non-analyzing after Open.
    let path_value = s(&mut rt, &path);
    let dash = s(&mut rt, "-");
    let custom = new_reader(&mut rt, &[path_value, omitted, dash]).unwrap();
    let other_path_value = s(&mut rt, &other_path);
    open_reader(&mut rt, custom, &[other_path_value]).unwrap();
    assert_eq!(
        read_all(&mut rt, custom),
        Some("first\r\nsecond".to_string())
    );
    close_reader(&mut rt, custom);

    let _ = fs::remove_dir_all(&dir);
}

fn memory_stream_from_bytes(rt: &mut Runtime, bytes: &[u8], encoding: Option<&str>) -> Value {
    let dir = temp_dir("stream_bytes");
    let path = write_file(&dir, "payload.bin", bytes);
    let path_value = s(rt, &path);
    let data = rt
        .new_object("ДвоичныеДанные", &[path_value])
        .expect("ДвоичныеДанные");
    let stream = rt.new_object("ПотокВПамяти", &[]).expect("ПотокВПамяти");
    let args = match encoding {
        Some(encoding) => vec![stream, s(rt, encoding)],
        None => vec![stream],
    };
    let writer = rt.new_object("ЗаписьДанных", &args).expect("ЗаписьДанных");
    rt.call_method(writer, "Записать", &[data]).unwrap();
    let _ = fs::remove_dir_all(&dir);
    stream
}

fn seek_beginning(rt: &mut Runtime, stream: Value, offset: i64) {
    let position = rt
        .global_property("ПозицияВПотоке")
        .expect("ПозицияВПотоке");
    let beginning = rt.member_get(position, "Начало").expect("Начало");
    rt.call_method(stream, "Перейти", &[Value::int(offset), beginning])
        .expect("Перейти");
}

#[test]
fn reader_stream_reads_from_shared_current_position_at_read_time() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let stream = memory_stream_from_bytes(&mut rt, b"\xEF\xBB\xBF\xD0\x9F\xD0\xA0\xD0\x98\xD0\x92\xD0\x95\xD0\xA2, \xD0\xAF \xD0\x9C\xD0\x90\xD0\x9A\xD0\x95\xD0\xA2", Some("UTF-8"));
    let encoding = s(&mut rt, "UTF-8");
    // Construct the reader while the stream is at its end; seeking happens
    // after construction and must affect the read.
    let reader = new_reader(&mut rt, &[stream, encoding]).expect("stream reader");
    seek_beginning(&mut rt, stream, 0);
    assert_eq!(
        read_all(&mut rt, reader),
        Some("ПРИВЕТ, Я МАКЕТ".to_string())
    );

    // Reading from the current position: seek into the middle of the data.
    let stream2 = memory_stream_from_bytes(&mut rt, b"abc\r\ndef\r\nghi", None);
    let reader2 = new_reader(&mut rt, &[stream2]).expect("stream reader 2");
    seek_beginning(&mut rt, stream2, 5);
    assert_eq!(read_all(&mut rt, reader2), Some("def\nghi".to_string()));

    // Open on an existing unopened reader also reads at read time.
    let stream3 = memory_stream_from_bytes(&mut rt, b"line1\r\nline2", None);
    let reader3 = rt.new_object("ЧтениеТекста", &[]).unwrap();
    open_reader(&mut rt, reader3, &[stream3]).unwrap();
    seek_beginning(&mut rt, stream3, 0);
    assert_eq!(read_string(&mut rt, reader3), Some("line1".to_string()));
    assert_eq!(read_string(&mut rt, reader3), Some("line2".to_string()));
    assert_eq!(read_string(&mut rt, reader3), None);

    // The underlying stream position advances and sequential reads continue
    // from the reader's buffered cursor.
    let stream4 = memory_stream_from_bytes(&mut rt, b"abcdef", None);
    let reader4 = new_reader(&mut rt, &[stream4]).unwrap();
    seek_beginning(&mut rt, stream4, 0);
    assert_eq!(read_limit(&mut rt, reader4, 2), Some("ab".to_string()));
    assert_eq!(read_limit(&mut rt, reader4, 2), Some("cd".to_string()));
    assert_eq!(read_all(&mut rt, reader4), Some("ef".to_string()));
    assert_eq!(read_all(&mut rt, reader4), None);
}

#[test]
fn reader_encoding_bom_cp1251_and_strict_default_utf8() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("encodings");

    let utf8_bom = write_file(
        &dir,
        "utf8_bom.txt",
        b"\xEF\xBB\xBF\xD0\x9F\xD1\x80\xD0\xB8\xD0\xB2\xD0\xB5\xD1\x82",
    );
    for args in [
        vec![s(&mut rt, &utf8_bom)],
        vec![s(&mut rt, &utf8_bom), s(&mut rt, "UTF-8")],
        vec![s(&mut rt, &utf8_bom), s(&mut rt, "utf-8")],
    ] {
        let reader = new_reader(&mut rt, &args).unwrap();
        assert_eq!(read_all(&mut rt, reader), Some("Привет".to_string()));
        close_reader(&mut rt, reader);
    }
    for member_name in ["UTF8", "UTF8NoBOM", "ANSI"] {
        let encoding = rt.global_property("КодировкаТекста").unwrap();
        let encoding_value = rt.member_get(encoding, member_name).unwrap();
        let path_value = s(&mut rt, &utf8_bom);
        let reader = new_reader(&mut rt, &[path_value, encoding_value]).unwrap();
        // ANSI decodes UTF-8 bytes differently but BOM bytes are decoded as
        // cp1251; only check the UTF-8 variants strip BOM correctly.
        if member_name != "ANSI" {
            assert_eq!(read_all(&mut rt, reader), Some("Привет".to_string()));
        }
        rt.call_method(reader, "Закрыть", &[]).unwrap();
    }

    let cp1251 = write_file(&dir, "cp1251.txt", &[0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]);
    let ansi = rt.global_property("КодировкаТекста").unwrap();
    let ansi = rt.member_get(ansi, "ANSI").unwrap();
    let path_value = s(&mut rt, &cp1251);
    let explicit_reader = new_reader(&mut rt, &[path_value, ansi]).unwrap();
    assert_eq!(
        read_all(&mut rt, explicit_reader),
        Some("Привет".to_string())
    );
    close_reader(&mut rt, explicit_reader);

    let path_value = s(&mut rt, &cp1251);
    let string_ansi = s(&mut rt, "windows-1251");
    let string_reader = new_reader(&mut rt, &[path_value, string_ansi]).unwrap();
    assert_eq!(read_all(&mut rt, string_reader), Some("Привет".to_string()));
    close_reader(&mut rt, string_reader);

    // Default encoding is strict UTF-8 (no silent windows-1251 fallback).
    let path_value = s(&mut rt, &cp1251);
    let auto_reader = new_reader(&mut rt, &[path_value]).unwrap();
    let auto_text = read_all(&mut rt, auto_reader)
        .expect("default reader returns a string for invalid UTF-8 bytes");
    assert_ne!(auto_text, "Привет");
    assert!(auto_text.contains('\u{FFFD}'));
    close_reader(&mut rt, auto_reader);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reader_locks_block_exclusive_allow_shared_release_on_close_and_reopen() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("locks");
    let path = dir.join("locked.txt").to_string_lossy().to_string();
    let path_value = s(&mut rt, &path);
    let writer = rt
        .new_object("ЗаписьТекста", &[path_value])
        .expect("writer holds file");
    let line = s(&mut rt, "data");
    rt.call_method(writer, "ЗаписатьСтроку", &[line]).unwrap();

    let omitted = Value::omitted();
    let make = |rt: &mut Runtime, exclusive: Value| {
        let path_value = s(rt, &path);
        new_reader(rt, &[path_value, omitted, omitted, omitted, exclusive])
    };

    assert!(
        make(&mut rt, Value::bool(true)).is_err(),
        "explicit exclusive denied"
    );
    assert!(make(&mut rt, omitted).is_err(), "omitted exclusive denied");
    assert!(
        make(&mut rt, Value::undefined()).is_err(),
        "undefined exclusive denied"
    );
    let default_path = s(&mut rt, &path);
    assert!(
        new_reader(&mut rt, &[default_path]).is_err(),
        "default exclusive denied"
    );

    let shared = make(&mut rt, Value::bool(false)).expect("explicit false allowed");
    assert_eq!(read_string(&mut rt, shared), Some("data".to_string()));
    rt.call_method(shared, "Закрыть", &[]).unwrap();

    // Open forms observe the same exclusivity rules.
    for exclusive in [Value::bool(true), omitted, Value::undefined()] {
        let reader = rt.new_object("ЧтениеТекста", &[]).unwrap();
        let path_value = s(&mut rt, &path);
        let result = open_reader(
            &mut rt,
            reader,
            &[path_value, omitted, omitted, omitted, exclusive],
        );
        assert!(
            result.is_err(),
            "exclusive Open must fail while writer is open"
        );
    }
    let reader = rt.new_object("ЧтениеТекста", &[]).unwrap();
    let path_value = s(&mut rt, &path);
    assert!(open_reader(&mut rt, reader, &[path_value]).is_err());
    let reader = rt.new_object("ЧтениеТекста", &[]).unwrap();
    let path_value = s(&mut rt, &path);
    open_reader(
        &mut rt,
        reader,
        &[path_value, omitted, omitted, omitted, Value::bool(false)],
    )
    .expect("non-exclusive Open allowed");
    rt.call_method(reader, "Закрыть", &[]).unwrap();

    let other = dir.join("other.txt").to_string_lossy().to_string();
    let free1 = dir.join("free1.txt").to_string_lossy().to_string();
    fs::write(&free1, b"free1").unwrap();
    let free2 = dir.join("free2.txt").to_string_lossy().to_string();
    fs::write(&free2, b"free2").unwrap();

    // A failed Open releases the previous lock and leaves no stale lock on the
    // failed target.
    let reader = rt.new_object("ЧтениеТекста", &[]).unwrap();
    let free1_value = s(&mut rt, &free1);
    open_reader(&mut rt, reader, &[free1_value]).expect("exclusive open on free file");
    // Exclusive reader lock blocks a writer on the same file.
    let free1_writer_path = s(&mut rt, &free1);
    assert!(
        rt.new_object("ЗаписьТекста", &[free1_writer_path]).is_err(),
        "exclusive reader lock blocks writer"
    );
    let other_writer_path = s(&mut rt, &other);
    let other_writer = rt.new_object("ЗаписьТекста", &[other_writer_path]).unwrap();
    let other_path_value = s(&mut rt, &other);
    assert!(open_reader(
        &mut rt,
        reader,
        &[
            other_path_value,
            omitted,
            omitted,
            omitted,
            Value::bool(true)
        ]
    )
    .is_err());
    // The failed Open released the free1 lock.
    let free1_writer_path = s(&mut rt, &free1);
    let free1_writer = rt
        .new_object("ЗаписьТекста", &[free1_writer_path])
        .expect("failed Open released previous reader lock");
    rt.call_method(free1_writer, "Закрыть", &[]).unwrap();
    rt.call_method(other_writer, "Закрыть", &[]).unwrap();
    // No stale reader lock remained on the failed target.
    let other_writer_path = s(&mut rt, &other);
    let other_writer = rt
        .new_object("ЗаписьТекста", &[other_writer_path])
        .expect("failed Open left no stale lock on new target");
    rt.call_method(other_writer, "Закрыть", &[]).unwrap();

    // A successful Open to another file releases the previous lock as well.
    let reader = rt.new_object("ЧтениеТекста", &[]).unwrap();
    let free2_value = s(&mut rt, &free2);
    open_reader(&mut rt, reader, &[free2_value]).expect("exclusive open on free2");
    let other_reader_path = s(&mut rt, &other);
    open_reader(
        &mut rt,
        reader,
        &[
            other_reader_path,
            omitted,
            omitted,
            omitted,
            Value::bool(true),
        ],
    )
    .unwrap();
    let free2_writer_path = s(&mut rt, &free2);
    let free2_writer = rt
        .new_object("ЗаписьТекста", &[free2_writer_path])
        .expect("switching target released old lock");
    rt.call_method(free2_writer, "Закрыть", &[]).unwrap();
    // The new lock on other is active while the reader remains open.
    let other_writer_path = s(&mut rt, &other);
    assert!(
        rt.new_object("ЗаписьТекста", &[other_writer_path]).is_err(),
        "new reader target remains locked"
    );
    rt.call_method(reader, "Закрыть", &[]).unwrap();

    // Closing the writer releases all lock forms.
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    for exclusive in [
        Value::bool(true),
        Value::bool(false),
        omitted,
        Value::undefined(),
    ] {
        let path_value = s(&mut rt, &path);
        let reader = new_reader(&mut rt, &[path_value, omitted, omitted, omitted, exclusive])
            .expect("after writer close all forms succeed");
        rt.call_method(reader, "Закрыть", &[]).unwrap();
    }
    let path_value = s(&mut rt, &path);
    let reader = new_reader(&mut rt, &[path_value]).expect("default after close");
    rt.call_method(reader, "Закрыть", &[]).unwrap();

    // Writer switching targets releases the old file lock.
    let first_path_value = s(&mut rt, &path);
    let writer = rt.new_object("ЗаписьТекста", &[first_path_value]).unwrap();
    let other_writer_path = s(&mut rt, &other);
    rt.call_method(writer, "Открыть", &[other_writer_path])
        .unwrap();
    let first_free = s(&mut rt, &path);
    let writer_check = rt
        .new_object("ЗаписьТекста", &[first_free])
        .expect("writer switch released old file lock");
    rt.call_method(writer_check, "Закрыть", &[]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_locks_normalize_equivalent_path_spellings() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("lock_keys");
    let path = dir.join("same.txt");
    fs::write(&path, b"data").unwrap();
    let base = path.to_string_lossy().to_string();
    let nested = dir.join("nested");
    fs::create_dir_all(&nested).unwrap();
    let alternate = dir
        .join(".")
        .join("nested")
        .join("..")
        .join("same.txt")
        .to_string_lossy()
        .to_string();
    assert_ne!(base, alternate);

    let omitted = Value::omitted();
    let base_value = s(&mut rt, &base);
    let exclusive = new_reader(&mut rt, &[base_value]).expect("exclusive reader on base path");
    let alternate_value = s(&mut rt, &alternate);
    assert!(
        new_reader(
            &mut rt,
            &[
                alternate_value,
                omitted,
                omitted,
                omitted,
                Value::bool(true)
            ]
        )
        .is_err(),
        "equivalent path spelling must see the exclusive reader lock"
    );
    let alternate_value = s(&mut rt, &alternate);
    assert!(
        rt.new_object("ЗаписьТекста", &[alternate_value]).is_err(),
        "equivalent path spelling must see the writer conflict"
    );
    close_reader(&mut rt, exclusive);

    let alternate_value = s(&mut rt, &alternate);
    let writer = rt
        .new_object("ЗаписьТекста", &[alternate_value])
        .expect("normalized key released with the reader");
    rt.call_method(writer, "Закрыть", &[]).unwrap();

    #[cfg(windows)]
    {
        let upper = base.to_uppercase();
        let upper_value = s(&mut rt, &upper);
        let exclusive =
            new_reader(&mut rt, &[upper_value]).expect("exclusive reader on uppercase path");
        let alternate_value = s(&mut rt, &alternate);
        assert!(
            new_reader(
                &mut rt,
                &[
                    alternate_value,
                    omitted,
                    omitted,
                    omitted,
                    Value::bool(true)
                ]
            )
            .is_err(),
            "case-variant path must see the exclusive reader lock on Windows"
        );
        close_reader(&mut rt, exclusive);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn writer_separator_argument_and_reader_roundtrip_defaults() {
    let mut rt = Runtime::new();
    let dir = temp_dir("writer_sep");
    let omitted = Value::omitted();

    for (separator, expected_raw) in [("\n", "1\n2\n3"), ("\r\n", "1\r\n2\r\n3")] {
        let path = dir.join(format!(
            "sep_{}.txt",
            if separator == "\n" { "lf" } else { "crlf" }
        ));
        let path_text = path.to_string_lossy().to_string();
        let path_value = s(&mut rt, &path_text);
        let separator_value = s(&mut rt, separator);
        let writer = rt
            .new_object(
                "ЗаписьТекста",
                &[path_value, omitted, omitted, omitted, separator_value],
            )
            .expect("writer with separator");
        let text = s(&mut rt, "1\n2\n3");
        rt.call_method(writer, "Записать", &[text]).unwrap();
        rt.call_method(writer, "Закрыть", &[]).unwrap();
        let mut expected = vec![0xEF, 0xBB, 0xBF];
        expected.extend_from_slice(expected_raw.as_bytes());
        assert_eq!(
            fs::read(&path).unwrap(),
            expected,
            "raw bytes with default BOM for separator {separator:?}"
        );

        let path_value = s(&mut rt, &path_text);
        let reader = new_reader(&mut rt, &[path_value]).unwrap();
        assert_eq!(
            read_all(&mut rt, reader),
            Some("1\n2\n3".to_string()),
            "reader default conversion for {separator:?}"
        );
    }

    // Default writer EOL is CRLF; ЗаписатьСтроку appends default LF which is
    // translated to CRLF.
    let default_path = dir.join("default.txt");
    let default_text = default_path.to_string_lossy().to_string();
    let path_value = s(&mut rt, &default_text);
    let writer = rt.new_object("ЗаписьТекста", &[path_value]).unwrap();
    let first = s(&mut rt, "1");
    rt.call_method(writer, "ЗаписатьСтроку", &[first]).unwrap();
    let second = s(&mut rt, "2");
    rt.call_method(writer, "ЗаписатьСтроку", &[second]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    let mut default_expected = vec![0xEF, 0xBB, 0xBF];
    default_expected.extend_from_slice(b"1\r\n2\r\n");
    assert_eq!(fs::read(&default_path).unwrap(), default_expected);
    let path_value = s(&mut rt, &default_text);
    let reader = new_reader(&mut rt, &[path_value]).unwrap();
    assert_eq!(read_string(&mut rt, reader), Some("1".to_string()));
    assert_eq!(read_string(&mut rt, reader), Some("2".to_string()));
    assert_eq!(read_string(&mut rt, reader), None);

    // Writer replaces only LF with the EOL replacement, preserving CR; reader
    // analyzing default line feeds then sees CR and CRLF as separate line breaks.
    let compat_path = dir.join("compat.txt");
    let compat_text = compat_path.to_string_lossy().to_string();
    let path_value = s(&mut rt, &compat_text);
    let writer = rt.new_object("ЗаписьТекста", &[path_value]).unwrap();
    let compat = s(&mut rt, "123123123\r\n45/645/645/6\r\n789789789");
    rt.call_method(writer, "Записать", &[compat]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    let mut compat_expected = vec![0xEF, 0xBB, 0xBF];
    compat_expected.extend_from_slice("123123123\r\r\n45/645/645/6\r\r\n789789789".as_bytes());
    assert_eq!(fs::read(&compat_path).unwrap(), compat_expected);
    let path_value = s(&mut rt, &compat_text);
    let reader = new_reader(&mut rt, &[path_value]).unwrap();
    assert_eq!(read_string(&mut rt, reader), Some("123123123".to_string()));
    assert_eq!(read_string(&mut rt, reader), Some(String::new()));
    assert_eq!(
        read_string(&mut rt, reader),
        Some("45/645/645/6".to_string())
    );
    assert_eq!(read_string(&mut rt, reader), Some(String::new()));
    assert_eq!(read_string(&mut rt, reader), Some("789789789".to_string()));
    assert_eq!(read_string(&mut rt, reader), None);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn exclusive_reader_blocks_other_readers_until_closed() {
    let mut rt = Runtime::new();
    let dir = temp_dir("exclusive_readers");
    let path = write_file(&dir, "exclusive.txt", b"1\r\n2");
    let omitted = Value::omitted();

    let path_value = s(&mut rt, &path);
    let first = new_reader(&mut rt, &[path_value]).expect("first exclusive reader");
    for exclusive in [omitted, Value::bool(true), Value::bool(false)] {
        let path_value = s(&mut rt, &path);
        assert!(
            new_reader(&mut rt, &[path_value, omitted, omitted, omitted, exclusive]).is_err(),
            "exclusive reader must block another exclusive or shared reader"
        );
    }
    let opened = rt.new_object("ЧтениеТекста", &[]).unwrap();
    let path_value = s(&mut rt, &path);
    assert!(open_reader(&mut rt, opened, &[path_value]).is_err());
    close_reader(&mut rt, first);

    for exclusive in [omitted, Value::bool(true), Value::bool(false)] {
        let path_value = s(&mut rt, &path);
        let reader = new_reader(&mut rt, &[path_value, omitted, omitted, omitted, exclusive])
            .expect("after exclusive close all lock forms succeed");
        close_reader(&mut rt, reader);
    }
    let path_value = s(&mut rt, &path);
    let reader = new_reader(&mut rt, &[path_value]).expect("default after close");
    close_reader(&mut rt, reader);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn gc_collected_text_objects_release_stale_file_locks() {
    let mut rt = Runtime::new();
    let dir = temp_dir("gc_locks");
    let reader_path = write_file(&dir, "reader.txt", b"x");
    let path_value = s(&mut rt, &reader_path);
    let _reader = new_reader(&mut rt, &[path_value]).expect("reader holds lock");
    let path_value = s(&mut rt, &reader_path);
    assert!(
        new_reader(&mut rt, &[path_value]).is_err(),
        "lock is active before GC"
    );

    rt.heap.collect(&[]);
    let path_value = s(&mut rt, &reader_path);
    let fresh = new_reader(&mut rt, &[path_value]).expect("stale GCed reader lock must be pruned");
    assert_eq!(read_string(&mut rt, fresh), Some("x".to_string()));
    close_reader(&mut rt, fresh);

    let writer_path = dir.join("writer.txt").to_string_lossy().to_string();
    let path_value = s(&mut rt, &writer_path);
    let _writer = rt
        .new_object("ЗаписьТекста", &[path_value])
        .expect("writer holds lock");
    let path_value = s(&mut rt, &writer_path);
    assert!(
        new_reader(&mut rt, &[path_value]).is_err(),
        "writer blocks before GC"
    );

    rt.heap.collect(&[]);
    let path_value = s(&mut rt, &writer_path);
    let reader = new_reader(&mut rt, &[path_value]).expect("stale GCed writer lock must be pruned");
    assert_eq!(read_string(&mut rt, reader), None);
    close_reader(&mut rt, reader);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reader_large_multiline_file_and_stream_read_all_lines() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("large_reader");
    let line = "0123456789".repeat(10);
    let line_count = 4000usize;
    let mut content = String::with_capacity((line.len() + 2) * line_count);
    for _ in 0..line_count {
        content.push_str(&line);
        content.push_str("\r\n");
    }

    let path = write_file(&dir, "large.txt", content.as_bytes());
    let path_value = s(&mut rt, &path);
    let reader = new_reader(&mut rt, &[path_value]).expect("large file reader");
    for index in 0..line_count {
        assert_eq!(
            read_string(&mut rt, reader).as_deref(),
            Some(line.as_str()),
            "file line {index}"
        );
    }
    assert_eq!(read_string(&mut rt, reader), None);
    close_reader(&mut rt, reader);

    let stream = memory_stream_from_bytes(&mut rt, content.as_bytes(), None);
    let stream_reader = new_reader(&mut rt, &[stream]).expect("large stream reader");
    seek_beginning(&mut rt, stream, 0);
    let mut read_lines = 0usize;
    while let Some(value) = read_string(&mut rt, stream_reader) {
        assert_eq!(value, line);
        read_lines += 1;
    }
    assert_eq!(read_lines, line_count);
    close_reader(&mut rt, stream_reader);

    let _ = fs::remove_dir_all(&dir);
}
