use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_runtime::encoding::{base64_decode, base64_encode, format_uuid, parse_uuid};
use bsl_runtime::{
    type_name, value_to_string, values_equal, HeapObject, Runtime, RuntimeError, Value, ValueTag,
};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_encoding_{name}_{}_{id}", std::process::id()));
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

fn binary_bytes(rt: &Runtime, value: Value) -> Vec<u8> {
    let id = value.as_obj().expect("binary data object");
    match rt.heap.get(id).expect("binary data heap object") {
        HeapObject::BinaryData(state) => state.data.clone(),
        other => panic!("expected BinaryData, got {other:?}"),
    }
}

fn new_binary_file(rt: &mut Runtime, dir: &PathBuf, name: &str, bytes: &[u8]) -> Value {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    let path_value = s(rt, &path.to_string_lossy());
    rt.new_object("ДвоичныеДанные", &[path_value])
        .expect("Новый ДвоичныеДанные")
}

#[test]
fn base64_encode_matches_standard_vectors() {
    assert_eq!(base64_encode(b""), "");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
    assert_eq!(base64_encode(b"foo"), "Zm9v");
    assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
    assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
    assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    assert_eq!(base64_encode(b"123"), "MTIz");
    assert_eq!(base64_encode(&[0xFB, 0xFF]), "+/8=");
}

#[test]
fn base64_roundtrips_all_byte_values() {
    let all: Vec<u8> = (0..=255).collect();
    let encoded = base64_encode(&all);
    assert_eq!(
        encoded,
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJygpKissLS4vMDEyMzQ1Njc4OTo7PD0+P0BBQkNERUZHSElKS0xNTk9QUVJTVFVWV1hZWltcXV5fYGFiY2RlZmdoaWprbG1ub3BxcnN0dXZ3eHl6e3x9fn+AgYKDhIWGh4iJiouMjY6PkJGSk5SVlpeYmZqbnJ2en6ChoqOkpaanqKmqq6ytrq+wsbKztLW2t7i5uru8vb6/wMHCw8TFxsfIycrLzM3Oz9DR0tPU1dbX2Nna29zd3t/g4eLj5OXm5+jp6uvs7e7v8PHy8/T19vf4+fr7/P3+/w=="
    );
    assert_eq!(base64_decode(&encoded).unwrap(), all);
}

#[test]
fn base64_decode_ignores_ascii_whitespace_and_rejects_invalid_input() {
    assert_eq!(base64_decode("").unwrap(), b"");
    assert_eq!(base64_decode("Zg==").unwrap(), b"f");
    assert_eq!(base64_decode("Zm8=").unwrap(), b"fo");
    assert_eq!(base64_decode("Zm9v").unwrap(), b"foo");
    assert_eq!(base64_decode("M T\r\nI z").unwrap(), b"123");
    assert_eq!(base64_decode("\tZm9v \nYmFy\r\n").unwrap(), b"foobar");
    assert_eq!(base64_decode(" Z m 8 = ").unwrap(), b"fo");

    for invalid in [
        "A",
        "AA",
        "AAA",
        "Zg=",
        "Zg===",
        "====",
        "=AAA",
        "A===",
        "Zm=8",
        "Zm==Zm==",
        "MTIz??",
        "Zm9v-",
        "Zm9v_",
        "Zm9v!",
        "Zm9vЖ",
    ] {
        assert!(
            base64_decode(invalid).is_err(),
            "base64_decode({invalid:?}) should fail"
        );
    }
}

#[test]
fn uuid_parse_and_format_are_canonical_and_case_insensitive() {
    let lower = "550e8400-e29b-41d4-a716-446655440000";
    let upper = "550E8400-E29B-41D4-A716-446655440000";
    let parsed = parse_uuid(lower).expect("parse lowercase uuid");
    assert_eq!(format_uuid(&parsed), lower);
    let upper_parsed = parse_uuid(upper).expect("parse uppercase uuid");
    assert_eq!(upper_parsed, parsed);
    assert_eq!(format_uuid(&upper_parsed), lower);

    assert_eq!(
        format_uuid(&[0u8; 16]),
        "00000000-0000-0000-0000-000000000000"
    );
    let all_ff = parse_uuid("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF").unwrap();
    assert_eq!(format_uuid(&all_ff), "ffffffff-ffff-ffff-ffff-ffffffffffff");

    for invalid in [
        "",
        "550e8400e29b41d4a716446655440000",
        "550e8400-e29b-41d4-a716-44665544000",
        "550e8400-e29b-41d4-a716-4466554400000",
        "550e8400-e29b-41d4-a716-44665544000g",
        "{550e8400-e29b-41d4-a716-446655440000}",
        "550e8400-e29b-41d4-a716-446655440000 ",
        " 550e8400-e29b-41d4-a716-446655440000",
        "550e8400_e29b_41d4_a716_446655440000",
        "550e840-e29b-41d4-a716-446655440000",
        "550e8400-e29b-41d4-a716-446655440000-0",
    ] {
        assert!(
            parse_uuid(invalid).is_err(),
            "parse_uuid({invalid:?}) should fail"
        );
    }
}

#[test]
fn uuid_constructor_dispatches_random_and_parsed() {
    let mut rt = Runtime::new();
    let random_a = rt
        .new_object("УникальныйИдентификатор", &[])
        .expect("random uuid");
    let random_b = rt
        .new_object("уникальныйидентификатор", &[])
        .expect("random uuid alias");
    assert_eq!(type_name(&rt.heap, random_a), "УникальныйИдентификатор");
    let text_a = text_of(&rt, random_a);
    let text_b = text_of(&rt, random_b);
    assert_ne!(text_a, text_b);
    assert!(parse_uuid(&text_a).is_ok(), "random uuid text: {text_a}");
    assert!(parse_uuid(&text_b).is_ok(), "random uuid text: {text_b}");

    let source = s(&mut rt, "550E8400-E29B-41D4-A716-446655440000");
    let parsed = rt
        .new_object("УникальныйИдентификатор", &[source])
        .expect("parsed uuid");
    assert_eq!(
        text_of(&rt, parsed),
        "550e8400-e29b-41d4-a716-446655440000"
    );
    let source_lower = s(&mut rt, "550e8400-e29b-41d4-a716-446655440000");
    let parsed_lower = rt
        .new_object("uuid", &[source_lower])
        .expect("parsed uuid lowercase");
    assert!(values_equal(&rt.heap, parsed, parsed_lower).unwrap());

    let invalid = s(&mut rt, "not-a-uuid");
    let error = match rt.new_object("УникальныйИдентификатор", &[invalid]) {
        Ok(_) => panic!("invalid uuid text must fail"),
        Err(error) => error,
    };
    assert!(matches!(error, RuntimeError::Bsl(_)), "unexpected error: {error:?}");

    let extra_text = s(&mut rt, "550e8400-e29b-41d4-a716-446655440000");
    let extra = [extra_text, Value::int(1)];
    let error = match rt.new_object("УникальныйИдентификатор", &extra) {
        Ok(_) => panic!("extra constructor args must fail"),
        Err(error) => error,
    };
    assert!(matches!(error, RuntimeError::Bsl(_)), "unexpected error: {error:?}");

    let wrong_type = rt.new_object("УникальныйИдентификатор", &[Value::int(42)]);
    let error = match wrong_type {
        Ok(_) => panic!("wrong argument type must fail"),
        Err(error) => error,
    };
    assert!(matches!(error, RuntimeError::Bsl(_)), "unexpected error: {error:?}");
}

#[test]
fn base64_globals_convert_binary_data_both_ways() {
    let mut rt = Runtime::new();
    let dir = temp_dir("base64_globals");
    let data = new_binary_file(&mut rt, &dir, "payload.bin", b"123");
    assert_eq!(type_name(&rt.heap, data), "ДвоичныеДанные");
    assert_eq!(text_of(&rt, data), "ДвоичныеДанные");

    let encoded = rt
        .call_builtin("Base64Строка", &[data])
        .expect("Base64Строка");
    assert_eq!(text_of(&rt, encoded), "MTIz");
    let alias = rt
        .call_builtin("Base64String", &[data])
        .expect("Base64String alias");
    assert_eq!(text_of(&rt, alias), "MTIz");

    let spaced = s(&mut rt, "M T\r\nI z");
    let decoded = rt
        .call_builtin("Base64Значение", &[spaced])
        .expect("Base64Значение");
    assert_eq!(type_name(&rt.heap, decoded), "ДвоичныеДанные");
    assert_eq!(binary_bytes(&rt, decoded), b"123");
    let foobar = s(&mut rt, "Zm9vYmFy");
    let decoded_alias = rt
        .call_builtin("Base64Value", &[foobar])
        .expect("Base64Value alias");
    assert_eq!(binary_bytes(&rt, decoded_alias), b"foobar");

    let invalid = s(&mut rt, "MTIz??");
    assert!(matches!(
        rt.call_builtin("Base64Значение", &[invalid]),
        Err(RuntimeError::Bsl(_))
    ));
    assert!(matches!(
        rt.call_builtin("Base64Строка", &[Value::int(1)]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.call_builtin("Base64Значение", &[Value::int(1)]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(rt.call_builtin("Base64Строка", &[]).is_err());
    assert!(rt
        .call_builtin("Base64Строка", &[data, data])
        .is_err());
    assert!(rt.call_builtin("Base64Значение", &[]).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn binary_data_methods_size_write_and_bound_method_dispatch() {
    let mut rt = Runtime::new();
    let dir = temp_dir("binary_methods");
    let payload = [0x00u8, 0x41, 0xFF, 0x42, 0x0A, 0x00];
    let data = new_binary_file(&mut rt, &dir, "source.bin", &payload);

    let size = rt
        .call_method(data, "Размер", &[])
        .expect("BinaryData.Размер");
    assert_eq!(size.as_int(), Some(payload.len() as i64));

    let bound = rt
        .member_get(data, "Размер")
        .expect("BinaryData method lookup");
    let bound_id = bound.as_obj().expect("bound method object");
    match rt.heap.get(bound_id).expect("bound method heap object") {
        HeapObject::BoundMethod { receiver, name } => {
            assert_eq!(*receiver, data);
            assert_eq!(name, "Размер");
        }
        other => panic!("expected BoundMethod, got {other:?}"),
    }
    assert!(matches!(
        rt.member_get(data, "НетТакогоСвойства"),
        Err(RuntimeError::UnknownMember(_))
    ));
    assert!(rt
        .member_set(data, "Размер", Value::int(1))
        .is_err());

    let target = dir.join("copy.bin");
    fs::write(&target, b"old trailing bytes that must be truncated").unwrap();
    let target_value = s(&mut rt, &target.to_string_lossy());
    let result = rt
        .call_method(data, "Записать", &[target_value])
        .expect("BinaryData.Записать");
    assert_eq!(result.tag(), ValueTag::Undefined);
    assert_eq!(fs::read(&target).unwrap(), payload);

    let file_target = dir.join("via_file.bin");
    let file_target_text = file_target.to_string_lossy().to_string();
    let file_path_value = s(&mut rt, &file_target_text);
    let file_object = rt
        .new_object("Файл", &[file_path_value])
        .expect("Новый Файл");
    rt.call_method(data, "Записать", &[file_object])
        .expect("BinaryData.Записать(Файл)");
    assert_eq!(fs::read(&file_target).unwrap(), payload);

    let noisy_path = format!(
        "{}\0ignored-suffix",
        dir.join("via_noisy.bin").to_string_lossy()
    );
    let noisy_value = s(&mut rt, &noisy_path);
    rt.call_method(data, "Записать", &[noisy_value])
        .expect("BinaryData.Записать NUL-safe path");
    assert_eq!(fs::read(dir.join("via_noisy.bin")).unwrap(), payload);

    assert!(matches!(
        rt.call_method(data, "Записать", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        rt.call_method(data, "Записать", &[Value::int(1)]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    let empty_path = s(&mut rt, "\0ignored");
    assert!(rt.call_method(data, "Записать", &[empty_path]).is_err());
    assert!(matches!(
        rt.call_method(data, "Записать", &[data, data]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.call_method(data, "НетТакогоМетода", &[]),
        Err(RuntimeError::UnknownMethod(_))
    ));
    assert!(matches!(
        rt.call_method(data, "Размер", &[Value::int(1)]),
        Err(RuntimeError::TypeMismatch { .. })
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn binary_data_equality_is_content_based_and_gc_safe() {
    let mut rt = Runtime::new();
    let first_text = s(&mut rt, "MTIz");
    let first = rt
        .call_builtin("Base64Значение", &[first_text])
        .expect("Base64Значение");
    let second_text = s(&mut rt, "MTIz");
    let second = rt
        .call_builtin("Base64Значение", &[second_text])
        .expect("Base64Значение");
    let different_text = s(&mut rt, "MTI0");
    let different = rt
        .call_builtin("Base64Значение", &[different_text])
        .expect("Base64Значение");
    assert!(values_equal(&rt.heap, first, second).unwrap());
    assert!(!values_equal(&rt.heap, first, different).unwrap());

    let id = first.as_obj().expect("binary data object");
    let freed = rt.heap.collect(&[first]);
    assert!(freed >= 2, "unrooted strings and other binary data collected");
    assert_eq!(rt.heap.live_count(), 1);
    assert!(rt.heap.get(id).is_ok());
    assert_eq!(
        rt.call_method(first, "Размер", &[]).unwrap().as_int(),
        Some(3)
    );
    // The binary data object itself owns no heap values and can be collected.
    let freed = rt.heap.collect(&[]);
    assert!(freed >= 1);
    assert_eq!(rt.heap.live_count(), 0);
}

#[test]
fn binary_data_size_and_write_after_gc_stress_collects() {
    let mut rt = Runtime::new();
    let dir = temp_dir("binary_gc_stress");
    let payload = b"gc-stress-payload";
    let data = new_binary_file(&mut rt, &dir, "input.bin", payload);
    rt.heap.collect(&[data]);
    assert_eq!(
        rt.call_method(data, "Размер", &[]).unwrap().as_int(),
        Some(payload.len() as i64)
    );
    let target = dir.join("out.bin");
    let target_value = s(&mut rt, &target.to_string_lossy());
    rt.call_method(data, "Записать", &[target_value]).unwrap();
    rt.heap.collect(&[data]);
    assert_eq!(fs::read(&target).unwrap(), payload);
    let missing_path = s(
        &mut rt,
        &dir.join("missing.bin").to_string_lossy().to_string(),
    );
    let missing = err_text(rt.new_object("ДвоичныеДанные", &[missing_path]));
    assert!(missing.contains("Ошибка чтения файла"));
    let _ = fs::remove_dir_all(&dir);
}
