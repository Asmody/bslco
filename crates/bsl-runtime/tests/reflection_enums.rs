use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_runtime::*;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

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

#[test]
fn enum_values_are_structural_and_qualifier_chain_uses_enum_sign() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let allowed_sign = rt
        .global_property("ДопустимыйЗнак")
        .expect("ДопустимыйЗнак global");
    let any1 = member(&mut rt, allowed_sign, "Любой");
    let any2 = member(&mut rt, allowed_sign, "любой");
    assert_ne!(
        any1.as_obj(),
        any2.as_obj(),
        "each member get allocates a fresh enum value"
    );
    assert!(values_equal(&rt.heap, any1, any2).unwrap());
    assert_eq!(type_name(&rt.heap, any1), "ДопустимыйЗнак");
    assert_eq!(text_of(&rt, any1), "Любой");
    let any_type = rt.new_type("ДопустимыйЗнак");
    let actual_type = rt.type_of(any1);
    assert!(values_equal(&rt.heap, any_type, actual_type).unwrap());

    let non_negative = member(&mut rt, allowed_sign, "Неотрицательный");
    assert_eq!(text_of(&rt, non_negative), "Неотрицательный");
    assert!(!values_equal(&rt.heap, any1, non_negative).unwrap());

    let simple_enum = rt
        .global_property("ПростоПеречисление")
        .expect("ПростоПеречисление global");
    let element1 = member(&mut rt, simple_enum, "Элемент1");
    let element2 = member(&mut rt, simple_enum, "Элемент2");
    assert_eq!(type_name(&rt.heap, element1), "ПростоПеречисление");
    assert_eq!(text_of(&rt, element1), "Элемент1");
    assert_eq!(text_of(&rt, element2), "Элемент2");
    assert!(!values_equal(&rt.heap, element1, element2).unwrap());

    let qualifiers = rt
        .new_object("КвалификаторыЧисла", &[Value::int(2)])
        .expect("КвалификаторыЧисла");
    let default_sign = member(&mut rt, qualifiers, "ДопустимыйЗнак");
    assert_eq!(type_name(&rt.heap, default_sign), "ДопустимыйЗнак");
    assert_eq!(text_of(&rt, default_sign), "Любой");
    assert!(values_equal(&rt.heap, default_sign, any1).unwrap());

    let int_sign = rt
        .new_object(
            "КвалификаторыЧисла",
            &[Value::int(2), Value::int(0), Value::int(1)],
        )
        .expect("КвалификаторыЧисла int sign");
    let int_sign_value = member(&mut rt, int_sign, "ДопустимыйЗнак");
    assert_eq!(text_of(&rt, int_sign_value), "Неотрицательный");

    let enum_sign = rt
        .new_object(
            "КвалификаторыЧисла",
            &[Value::int(2), Value::int(0), non_negative],
        )
        .expect("КвалификаторыЧисла enum sign");
    let enum_sign_value = member(&mut rt, enum_sign, "ДопустимыйЗнак");
    assert!(values_equal(&rt.heap, enum_sign_value, non_negative).unwrap());

    let any_enum_sign = rt
        .new_object("КвалификаторыЧисла", &[Value::int(2), Value::int(0), any1])
        .expect("КвалификаторыЧисла any sign");
    let any_enum_sign_value = member(&mut rt, any_enum_sign, "ДопустимыйЗнак");
    assert_eq!(text_of(&rt, any_enum_sign_value), "Любой");

    // Non-negative qualifiers still coerce negative numbers to zero.
    let number_type = s(&mut rt, "Число");
    let description = rt
        .new_object("ОписаниеТипов", &[number_type, enum_sign])
        .expect("ОписаниеТипов");
    let list = rt
        .new_object("СписокЗначений", &[description])
        .expect("СписокЗначений");
    let item = rt
        .call_method(list, "Добавить", &[Value::int(-5)])
        .expect("Добавить");
    let stored = member(&mut rt, item, "Значение");
    assert_eq!(stored.as_int(), Some(0));

    // Untyped table column exposes a default empty ОписаниеТипов chain.
    let table = rt
        .new_object("ТаблицаЗначений", &[])
        .expect("ТаблицаЗначений");
    let columns = member(&mut rt, table, "Колонки");
    let column_name = s(&mut rt, "Тест");
    rt.call_method(columns, "Добавить", &[column_name]).unwrap();
    let column = member(&mut rt, columns, "Тест");
    let type_desc = member(&mut rt, column, "ТипЗначения");
    assert_eq!(type_name(&rt.heap, type_desc), "ОписаниеТипов");
    let number_qualifiers = member(&mut rt, type_desc, "КвалификаторыЧисла");
    assert_eq!(type_name(&rt.heap, number_qualifiers), "КвалификаторыЧисла");
    let chain_sign = member(&mut rt, number_qualifiers, "ДопустимыйЗнак");
    assert!(values_equal(&rt.heap, chain_sign, any1).unwrap());
    let string_qualifiers = member(&mut rt, type_desc, "КвалификаторыСтроки");
    assert_eq!(
        type_name(&rt.heap, string_qualifiers),
        "КвалификаторыСтроки"
    );
    let date_qualifiers = member(&mut rt, type_desc, "КвалификаторыДаты");
    assert_eq!(type_name(&rt.heap, date_qualifiers), "КвалификаторыДаты");
}

#[test]
fn temp_file_name_text_writer_and_delete_files_work() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let ext_os = s(&mut rt, ".os");
    let first = rt
        .call_builtin("ПолучитьИмяВременногоФайла", &[ext_os])
        .expect("ПолучитьИмяВременногоФайла(.os)");
    let second = rt
        .call_builtin("ПолучитьИмяВременногоФайла", &[ext_os])
        .expect("second temp file");
    let first_path = text_of(&rt, first);
    let second_path = text_of(&rt, second);
    assert_ne!(first_path, second_path, "temp file names must be unique");
    assert!(
        first_path.ends_with(".os"),
        "extension preserved: {first_path}"
    );
    assert!(second_path.ends_with(".os"));
    assert!(
        !PathBuf::from(&first_path).exists(),
        "name helper must not create the file"
    );
    assert!(!PathBuf::from(&second_path).exists());

    let ext_txt = s(&mut rt, "txt");
    let with_txt = rt
        .call_builtin("ПолучитьИмяВременногоФайла", &[ext_txt])
        .expect("ПолучитьИмяВременногоФайла(txt)");
    let with_txt_path = text_of(&rt, with_txt);
    assert!(
        with_txt_path.ends_with(".txt"),
        "leading dot added: {with_txt_path}"
    );

    let path_value = s(&mut rt, &first_path);
    let writer = rt
        .new_object("ЗаписьТекста", &[path_value])
        .expect("ЗаписьТекста");
    assert_eq!(type_name(&rt.heap, writer), "ЗаписьТекста");
    assert_eq!(text_of(&rt, writer), "ЗаписьТекста");
    let first_part = s(&mut rt, "первая\n");
    rt.call_method(writer, "Записать", &[first_part]).unwrap();
    let second_part = s(&mut rt, "вторая");
    rt.call_method(writer, "Записать", &[second_part]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    let mut expected_first = vec![0xEF, 0xBB, 0xBF];
    expected_first.extend_from_slice("первая\r\nвторая".as_bytes());
    assert_eq!(
        fs::read(&first_path).expect("written file"),
        expected_first,
        "default writer emits UTF-8 BOM and CRLF"
    );
    let after_close = s(&mut rt, "нельзя");
    assert!(
        rt.call_method(writer, "Записать", &[after_close]).is_err(),
        "writing after close must fail"
    );

    let second_path_value = s(&mut rt, &second_path);
    let writer2 = rt
        .new_object(
            "ЗаписьТекста",
            &[second_path_value, Value::omitted(), Value::omitted()],
        )
        .expect("ЗаписьТекста with omitted optional args");
    rt.call_method(writer2, "Записать", &[Value::int(42)])
        .unwrap();
    rt.call_method(writer2, "Закрыть", &[]).unwrap();
    let mut expected_second = vec![0xEF, 0xBB, 0xBF];
    expected_second.extend_from_slice(b"42");
    assert_eq!(
        fs::read(&second_path).expect("written file 2"),
        expected_second,
        "non-string write arguments are stringified with default BOM"
    );

    let delete_first = s(&mut rt, &first_path);
    let removed = rt
        .call_builtin("УдалитьФайлы", &[delete_first])
        .expect("УдалитьФайлы file");
    assert_eq!(removed.tag(), ValueTag::Undefined);
    assert!(!PathBuf::from(&first_path).exists());
    let delete_second = s(&mut rt, &second_path);
    rt.call_builtin("УдалитьФайлы", &[delete_second]).unwrap();
    assert!(!PathBuf::from(&second_path).exists());

    let dir_id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "bslco_reflection_enums_dir_{}_{}",
        std::process::id(),
        dir_id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("child.txt"), "x").unwrap();
    let dir_text = dir.to_string_lossy().to_string();
    let dir_value = s(&mut rt, &dir_text);
    rt.call_builtin("УдалитьФайлы", &[dir_value]).unwrap();
    assert!(!dir.exists(), "directory should be removed");
}

#[test]
fn empty_string_symbols_and_component_stub_builtins() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let empty = s(&mut rt, "");
    let non_empty = s(&mut rt, "Любой");
    assert_eq!(
        rt.call_builtin("ПустаяСтрока", &[empty])
            .expect("ПустаяСтрока empty")
            .as_bool(),
        Some(true)
    );
    assert_eq!(
        rt.call_builtin("ПустаяСтрока", &[non_empty])
            .expect("ПустаяСтрока text")
            .as_bool(),
        Some(false)
    );
    assert!(rt.call_builtin("ПустаяСтрока", &[]).is_err());

    let component_arg = s(&mut rt, "Component.dll");
    let result = rt
        .call_builtin("ПодключитьВнешнююКомпоненту", &[component_arg])
        .expect("ПодключитьВнешнююКомпоненту");
    assert_eq!(result.tag(), ValueTag::Undefined);
    assert!(rt.call_builtin("ПодключитьВнешнююКомпоненту", &[]).is_err());
    assert!(rt
        .call_builtin(
            "ПодключитьВнешнююКомпоненту",
            &[component_arg, component_arg]
        )
        .is_err());
    assert!(rt
        .call_builtin("ПолучитьИмяВременногоФайла", &[non_empty, non_empty])
        .is_err());
    assert!(rt.call_builtin("УдалитьФайлы", &[]).is_err());

    let symbols = rt.global_property("Символы").expect("Символы");
    let chars = rt.global_property("Chars").expect("Chars");
    assert!(values_equal(&rt.heap, symbols, chars).unwrap());
    for (name, expected) in [
        ("ПС", "\n"),
        ("LF", "\n"),
        ("ВК", "\r"),
        ("CR", "\r"),
        ("Таб", "\t"),
        ("Tab", "\t"),
    ] {
        let value = member(&mut rt, symbols, name);
        assert_eq!(text_of(&rt, value), expected, "symbol {name}");
    }
    let chars_lf = member(&mut rt, chars, "LF");
    assert_eq!(text_of(&rt, chars_lf), "\n");
}
