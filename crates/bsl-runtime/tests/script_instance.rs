use std::path::PathBuf;

use bsl_runtime::{type_name, value_to_string, values_equal, HeapObject, Runtime, Value};

fn text(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

#[test]
fn script_instance_reports_its_stored_type_and_identity() {
    let mut rt = Runtime::new();
    let instance = rt.alloc_script_instance(7, "Проверка", None);
    assert_eq!(type_name(&rt.heap, instance), "Проверка");
    assert_eq!(text(&rt, instance), "Проверка");

    let type_of_instance = rt.type_of(instance);
    let checker = rt.new_type("Проверка");
    assert!(values_equal(&rt.heap, type_of_instance, checker).unwrap());

    let same = instance;
    let other = rt.alloc_script_instance(7, "Проверка", None);
    assert!(values_equal(&rt.heap, instance, same).unwrap());
    assert!(!values_equal(&rt.heap, instance, other).unwrap());

    match rt.heap.get(instance.as_obj().unwrap()).unwrap() {
        HeapObject::ScriptInstance {
            module,
            type_name,
            fields,
        } => {
            assert_eq!(*module, 7);
            assert_eq!(type_name, "Проверка");
            assert!(fields.is_none());
        }
        other => panic!("expected ScriptInstance, got {other:?}"),
    }
}

#[test]
fn script_instance_fields_are_traced_as_gc_children() {
    let mut rt = Runtime::new();
    let field = rt.alloc_string("поле экземпляра");
    let instance = rt.alloc_script_instance(3, "Класс", Some(vec![Value::int(1), field]));
    let instance_id = instance.as_obj().unwrap();

    rt.heap.collect(&[instance]);
    assert_eq!(rt.heap.live_count(), 2, "instance and its field should survive");
    assert!(rt.heap.get(instance_id).is_ok());
    assert_eq!(text(&rt, field), "поле экземпляра");

    rt.heap.collect(&[]);
    assert_eq!(rt.heap.live_count(), 0);
    assert!(rt.heap.get(instance_id).is_err());
}

#[test]
fn default_script_instance_without_fields_is_a_gc_leaf() {
    let mut rt = Runtime::new();
    let instance = rt.alloc_script_instance(0, "main", None);
    let instance_id = instance.as_obj().unwrap();
    rt.heap.collect(&[instance]);
    assert_eq!(rt.heap.live_count(), 1);
    rt.heap.collect(&[]);
    assert_eq!(rt.heap.live_count(), 0);
    assert!(rt.heap.get(instance_id).is_err());
}

#[test]
fn alloc_structure_with_builds_named_fields() {
    let mut rt = Runtime::new();
    let value = rt.alloc_string("значение");
    let structure = rt.alloc_structure_with(vec![
        ("Первый".to_string(), Value::int(1)),
        ("Второй".to_string(), value),
    ]);
    assert_eq!(type_name(&rt.heap, structure), "Структура");
    let first = rt.member_get(structure, "Первый").unwrap();
    assert_eq!(first.as_int(), Some(1));
    let second = rt.member_get(structure, "Второй").unwrap();
    assert_eq!(text(&rt, second), "значение");
    assert!(rt.member_get(structure, "Третий").is_err());
}

#[test]
fn file_constructor_exposes_file_object_with_path_parts() {
    let mut rt = Runtime::new();
    let full_path: PathBuf = std::env::temp_dir()
        .join("bslco_runtime_file_test")
        .join("sample.os");
    let full_text = full_path.to_string_lossy().to_string();
    let path_value = rt.alloc_string(&full_text);
    let file = rt.new_object("Файл", &[path_value]).unwrap();
    assert_eq!(type_name(&rt.heap, file), "Файл");
    assert_eq!(text(&rt, file), "Файл");

    let expected_parent = full_path
        .parent()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let mut expected_parent_trailing = expected_parent.clone();
    if !expected_parent_trailing.ends_with(['\\', '/']) {
        expected_parent_trailing.push(std::path::MAIN_SEPARATOR);
    }
    let field = |rt: &mut Runtime, name: &str| {
        let value = rt.member_get(file, name).unwrap();
        text(rt, value)
    };
    assert_eq!(field(&mut rt, "Источник"), full_text);
    assert_eq!(field(&mut rt, "ПолноеИмя"), full_text);
    assert_eq!(field(&mut rt, "Путь"), expected_parent_trailing);
    assert_eq!(field(&mut rt, "Каталог"), expected_parent);
    assert_eq!(field(&mut rt, "Имя"), "sample.os");
    assert_eq!(field(&mut rt, "ИмяБезРасширения"), "sample");
    assert_eq!(field(&mut rt, "Расширение"), ".os");
}

#[test]
fn path_join_builtin_joins_all_arguments() {
    let mut rt = Runtime::new();
    let base = std::env::temp_dir().join("bslco_runtime_path_join");
    let base_text = base.to_string_lossy().to_string();
    let base_value = rt.alloc_string(&base_text);
    let sub_value = rt.alloc_string("testdata");
    let file_value = rt.alloc_string("script.os");

    let joined = rt
        .call_builtin("ОбъединитьПути", &[base_value, sub_value, file_value])
        .unwrap();
    let expected = base.join("testdata").join("script.os");
    assert_eq!(text(&rt, joined), expected.to_string_lossy());

    let pair = rt
        .call_builtin("объединитьпути", &[base_value, file_value])
        .unwrap();
    assert_eq!(
        text(&rt, pair),
        base.join("script.os").to_string_lossy()
    );
}

#[test]
fn detailed_error_description_extracts_description_field_or_value() {
    let mut rt = Runtime::new();
    let info = rt.alloc_error_info("Подробная ошибка");
    let rendered = rt
        .call_builtin("ПодробноеПредставлениеОшибки", &[info])
        .unwrap();
    assert_eq!(text(&rt, rendered), "Подробная ошибка");

    let fallback = rt.alloc_string("просто строка");
    let rendered = rt
        .call_builtin("ПодробноеПредставлениеОшибки", &[fallback])
        .unwrap();
    assert_eq!(text(&rt, rendered), "просто строка");
}
