use bsl_runtime::{type_name, value_to_string, HeapObject, Runtime, RuntimeError, Value, ValueTag};

fn text(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

#[test]
fn error_info_constructor_properties_and_cause_identity() {
    let mut rt = Runtime::new();

    let empty = rt
        .new_object("ИнформацияОбОшибке", &[])
        .expect("zero-arg constructor");
    assert_eq!(type_name(&rt.heap, empty), "ИнформацияОбОшибке");
    assert_eq!(text(&rt, empty), "");
    let description = rt.member_get(empty, "Описание").expect(".Описание");
    assert_eq!(text(&rt, description), "");
    let cause = rt.member_get(empty, "Причина").expect(".Причина");
    assert_eq!(cause, Value::undefined());
    let filled = rt
        .call_builtin("ЗначениеЗаполнено", &[empty])
        .expect("ЗначениеЗаполнено");
    assert_eq!(filled, Value::bool(true));

    let original_text = rt.alloc_string("тест-тест-тест");
    let original = rt
        .new_object("ИнформацияОбОшибке", &[original_text])
        .expect("one-arg constructor");
    let new_text = rt.alloc_string("Я новая ошибка");
    let stack = rt.alloc_array(Vec::new());
    let wrapped = rt
        .new_object("ИнформацияОбОшибке", &[new_text, stack, original])
        .expect("three-arg constructor");

    assert_eq!(type_name(&rt.heap, wrapped), "ИнформацияОбОшибке");
    assert_eq!(text(&rt, wrapped), "Я новая ошибка");
    let wrapped_description = rt.member_get(wrapped, "Описание").expect(".Описание");
    assert_eq!(text(&rt, wrapped_description), "Я новая ошибка");
    let wrapped_cause = rt.member_get(wrapped, "Причина").expect(".Причина");
    assert_eq!(wrapped_cause, original, "cause identity must be preserved");
    assert_eq!(type_name(&rt.heap, wrapped_cause), "ИнформацияОбОшибке");
    let cause_description = rt
        .member_get(wrapped_cause, "Описание")
        .expect("Причина.Описание");
    assert_eq!(text(&rt, cause_description), "тест-тест-тест");
}

#[test]
fn error_info_constructor_validates_arguments() {
    let mut rt = Runtime::new();
    let description = rt.alloc_string("ошибка");
    let stack = rt.alloc_array(Vec::new());
    let cause_value = Value::int(42);

    let too_many = rt
        .new_object(
            "ИнформацияОбОшибке",
            &[description, stack, description, description],
        )
        .expect_err("four args must fail");
    assert!(
        matches!(too_many, RuntimeError::Bsl(ref message) if message.contains("Слишком много")),
        "unexpected error: {too_many:?}"
    );

    let bad_description = rt
        .new_object("ИнформацияОбОшибке", &[Value::int(1)])
        .expect_err("non-string description must fail");
    assert!(
        matches!(bad_description, RuntimeError::Bsl(ref message) if message.contains("ИнформацияОбОшибке")),
        "unexpected error: {bad_description:?}"
    );

    // OneScript: the second constructor argument is arbitrary parameters
    // data exposed through `.Параметры`, not a validated stack array.
    let with_parameters = rt
        .new_object("ИнформацияОбОшибке", &[description, Value::int(1)])
        .expect("arbitrary parameters must be accepted");
    let parameters = rt
        .member_get(with_parameters, "Параметры")
        .expect(".Параметры");
    assert_eq!(parameters.as_int(), Some(1));

    let bad_cause = rt
        .new_object("ИнформацияОбОшибке", &[description, stack, cause_value])
        .expect_err("non-ErrorInfo cause must fail");
    assert!(
        matches!(bad_cause, RuntimeError::Bsl(ref message) if message.contains("ИнформацияОбОшибке")),
        "unexpected error: {bad_cause:?}"
    );
}

#[test]
fn error_info_cause_is_gc_traced() {
    let mut rt = Runtime::new();
    let description = rt.alloc_string("причина");
    let cause = rt
        .new_object("ИнформацияОбОшибке", &[description])
        .expect("cause object");
    let cause_id = cause.heap_obj().expect("cause is heap object");
    let stack = rt.alloc_array(Vec::new());
    let wrapper_text = rt.alloc_string("обёртка");
    let wrapper = rt
        .new_object("ИнформацияОбОшибке", &[wrapper_text, stack, cause])
        .expect("wrapper object");

    rt.heap.collect(&[wrapper]);
    assert!(
        rt.heap.get(cause_id).is_ok(),
        "cause must survive GC while wrapper is rooted"
    );
    let cause_now = rt.member_get(wrapper, "Причина").expect(".Причина");
    assert_eq!(cause_now, cause);
    assert!(matches!(
        rt.heap.get(cause_id),
        Ok(HeapObject::ErrorInfo(_))
    ));
}

#[test]
fn runtime_error_info_builtins_use_short_form_without_location() {
    let mut rt = Runtime::new();
    let description = rt.alloc_string("Подробная ошибка");
    let info = rt
        .new_object("ИнформацияОбОшибке", &[description])
        .expect("error info");
    let short = rt
        .call_builtin("КраткоеПредставлениеОшибки", &[info])
        .expect("КраткоеПредставлениеОшибки");
    assert_eq!(text(&rt, short), "Подробная ошибка");
    let detailed = rt
        .call_builtin("ПодробноеПредставлениеОшибки", &[info])
        .expect("ПодробноеПредставлениеОшибки");
    assert_eq!(text(&rt, detailed), "Подробная ошибка");

    // Legacy Structure `.Описание` fallback remains supported.
    let legacy_desc = rt.alloc_string("legacy");
    let legacy = rt.alloc_structure_with(vec![("Описание".to_string(), legacy_desc)]);
    let short = rt
        .call_builtin("КраткоеПредставлениеОшибки", &[legacy])
        .expect("КраткоеПредставлениеОшибки legacy");
    assert_eq!(text(&rt, short), "legacy");
    let detailed = rt
        .call_builtin("ПодробноеПредставлениеОшибки", &[legacy])
        .expect("ПодробноеПредставлениеОшибки legacy");
    assert_eq!(text(&rt, detailed), "legacy");

    let fallback = rt.alloc_string("просто строка");
    let short = rt
        .call_builtin("КраткоеПредставлениеОшибки", &[fallback])
        .expect("КраткоеПредставлениеОшибки fallback");
    assert_eq!(text(&rt, short), "просто строка");
    let detailed = rt
        .call_builtin("ПодробноеПредставлениеОшибки", &[fallback])
        .expect("ПодробноеПредставлениеОшибки fallback");
    assert_eq!(text(&rt, detailed), "просто строка");

    let undefined = rt
        .call_builtin("КраткоеПредставлениеОшибки", &[Value::undefined()])
        .expect("КраткоеПредставлениеОшибки undefined");
    assert_eq!(undefined.tag(), ValueTag::Str);
    assert_eq!(text(&rt, undefined), "");
}

use bsl_runtime::error_info::{self, ErrorLocation};

#[test]
fn located_error_info_formatting_and_prepare_raise_semantics() {
    let mut rt = Runtime::new();
    let location = ErrorLocation {
        module: "main".to_string(),
        line: 7,
        source_line: "    ВызватьИсключение \"бум\";".to_string(),
    };
    let info = rt.alloc_located_error_info("бум", location.clone());

    assert_eq!(error_info::short_description(&rt.heap, info), "бум");
    let rich = error_info::rich_description(&rt.heap, info);
    assert!(
        rich.starts_with("{Модуль main, Ошибка в строке: 7, "),
        "rich: {rich:?}"
    );
    assert!(rich.contains("Ошибка в строке: 7"), "rich: {rich:?}");
    assert!(rich.contains("бум}"), "rich: {rich:?}");
    assert!(!rich.contains("ВызватьИсключение"), "rich: {rich:?}");
    let detailed = error_info::detailed_description(&rt.heap, info);
    assert!(
        detailed.starts_with("{Модуль main, Ошибка в строке: 7\n"),
        "detailed: {detailed:?}"
    );
    assert!(
        detailed.contains("ВызватьИсключение \"бум\";"),
        "detailed: {detailed:?}"
    );
    assert!(detailed.contains("бум}"), "detailed: {detailed:?}");

    let plain = rt.alloc_error_info("простой");
    assert_eq!(error_info::rich_description(&rt.heap, plain), "простой");
    assert_eq!(error_info::detailed_description(&rt.heap, plain), "простой");

    let raw = rt.alloc_string("новый текст");
    let raised = error_info::prepare_raise(&mut rt, raw, Some(location.clone()))
        .expect("prepare_raise non-ErrorInfo");
    assert_ne!(raised, raw);
    assert_eq!(type_name(&rt.heap, raised), "ИнформацияОбОшибке");
    assert_eq!(value_to_string(&rt.heap, raised).unwrap(), "новый текст");
    assert!(error_info::rich_description(&rt.heap, raised)
        .starts_with("{Модуль main, Ошибка в строке: 7, новый текст}"));

    let second_location = ErrorLocation {
        module: "main".to_string(),
        line: 9,
        source_line: "    ВызватьИсключение Объект;".to_string(),
    };
    let wrapped = error_info::prepare_raise(&mut rt, raised, Some(second_location.clone()))
        .expect("prepare_raise ErrorInfo without cause");
    assert_ne!(wrapped, raised);
    let cause = rt.member_get(wrapped, "Причина").expect(".Причина");
    assert_eq!(cause, raised);
    assert_eq!(
        rt.member_get(wrapped, "Описание")
            .map(|v| text(&rt, v))
            .unwrap(),
        "новый текст"
    );
    assert!(error_info::rich_description(&rt.heap, wrapped)
        .starts_with("{Модуль main, Ошибка в строке: 9, новый текст}"));

    let third_location = ErrorLocation {
        module: "main".to_string(),
        line: 11,
        source_line: "    ВызватьИсключение Объект;".to_string(),
    };
    let same = error_info::prepare_raise(&mut rt, wrapped, Some(third_location))
        .expect("prepare_raise ErrorInfo with cause");
    assert_eq!(same, wrapped, "ErrorInfo with cause must be raised as-is");
}
