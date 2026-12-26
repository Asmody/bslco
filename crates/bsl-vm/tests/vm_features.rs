mod common;

use bsl_runtime::{value_to_string, Value, ValueTag};
use bsl_vm::VmError;

use common::{build_vm, run_export, run_export_text, run_export_vm};

const BY_REF_SLOT_SOURCE: &str = "\
Функция ТестByRef() Экспорт
    А = 1;
    Увеличить(А);
    Возврат А;
КонецФункции
Функция ТестЦепочка() Экспорт
    А = 1;
    Обертка(А);
    Возврат А;
КонецФункции
Процедура Увеличить(Счетчик)
    Счетчик = Счетчик + 1;
КонецПроцедуры
Процедура Обертка(Значение)
    Увеличить(Значение);
КонецПроцедуры
";

const BY_REF_GLOBAL_SOURCE: &str = "\
Перем Глоб;
Функция ТестГлоб() Экспорт
    Глоб = 10;
    Увеличить(Глоб);
    Возврат Глоб;
КонецФункции
Процедура Увеличить(Счетчик)
    Счетчик = Счетчик + 1;
КонецПроцедуры
";

const BY_REF_INDEX_SOURCE: &str = "\
Процедура Установить(Х)
    Х = 7;
КонецПроцедуры
Функция ТестIndex() Экспорт
    А = Новый Массив;
    А.Добавить(1);
    Установить(А[1]);
    Возврат А[1];
КонецФункции
";

const MEMBER_SOURCE: &str = "\
Функция ТестMember() Экспорт
    С = Новый Структура;
    С.Вставить(\"Поле\", 1);
    С.Поле = 5;
    Возврат С.Поле;
КонецФункции
Функция ТестMemberByRef() Экспорт
    С = Новый Структура;
    С.Вставить(\"Поле\", 1);
    УстановитьПоле(С);
    Возврат С.Поле;
КонецФункции
Процедура УстановитьПоле(С)
    С.Поле = 9;
КонецПроцедуры
";

const DEFAULT_ARG_SOURCE: &str = "\
Функция Сумма(Знач А = 7, Б = 1) Экспорт
    Возврат А + Б;
КонецФункции
Функция ТестПропуска() Экспорт
    Возврат Сумма(, 5);
КонецФункции
Функция Минус(Знач А = -3) Экспорт
    Возврат А;
КонецФункции
Функция Привет(Знач Кто = \"мир\") Экспорт
    Возврат \"привет \" + Кто;
КонецФункции
";

const REQUIRED_ARG_SOURCE: &str = "\
Функция Обязательный(А) Экспорт
    Возврат А;
КонецФункции
Функция Один(А) Экспорт
    Возврат А;
КонецФункции
";

const CAUGHT_DIVISION_SOURCE: &str = "\
Функция ТестДеление() Экспорт
    Попытка
        Х = 1 / 0;
    Исключение
        Возврат \"деление поймано\";
    КонецПопытки;
    Возврат \"не поймано\";
КонецФункции
Функция ТестВызвать() Экспорт
    Возврат ТестДеление();
КонецФункции
";

const NESTED_TRACE_SOURCE: &str = "\
Процедура Ф2()
    ВызватьИсключение \"бум\";
КонецПроцедуры
Функция Ф1() Экспорт
    Ф2();
    Возврат 0;
КонецФункции
";

const NESTED_RETHROW_SOURCE: &str = "\
Функция ТестПовтор() Экспорт
    Попытка
        Попытка
            ВызватьИсключение \"внутренняя\";
        Исключение
            ВызватьИсключение;
        КонецПопытки;
    Исключение
        Возврат \"поймано внешним\";
    КонецПопытки;
    Возврат \"нет\";
КонецФункции
Функция ТестВложенный() Экспорт
    Попытка
        ВызватьИсключение \"внешняя\";
    Исключение
        Попытка
            Х = 1;
        Исключение
            Х = 2;
        КонецПопытки;
        ВызватьИсключение;
    КонецПопытки;
КонецФункции
";

const FOREACH_SOURCE: &str = "\
Функция ТестForEach() Экспорт
    А = Новый Массив;
    А.Добавить(1);
    А.Добавить(2);
    А.Добавить(3);
    Сумма = 0;
    Для Каждого Элемент Из А Цикл
        Сумма = Сумма + Элемент;
    КонецЦикла;
    Возврат Сумма;
КонецФункции
Функция ТестReturnForEach() Экспорт
    А = Новый Массив;
    А.Добавить(10);
    А.Добавить(20);
    Для Каждого Элемент Из А Цикл
        Возврат Элемент;
    КонецЦикла;
    Возврат 0;
КонецФункции
Функция ТестForEachОшибка() Экспорт
    А = Новый Массив;
    А.Добавить(1);
    А.Добавить(2);
    Попытка
        Для Каждого Элемент Из А Цикл
            Возврат 1 / 0;
        КонецЦикла;
    Исключение
        Возврат 42;
    КонецПопытки;
    Возврат 0;
КонецФункции
";

const UNSUPPORTED_SOURCE: &str = "\
Функция ТестВыполнить() Экспорт
    Выполнить(\"Х = 1;\");
КонецФункции
Функция ТестЭтотОбъект() Экспорт
    Возврат ЭтотОбъект;
КонецФункции
Функция ТестСвойство() Экспорт
    Возврат Курс;
КонецФункции
";

const GC_STRESS_SOURCE: &str = "\
Функция ТестGC() Экспорт
    Итог = 0;
    Сч = 1;
    Пока Сч <= 20 Цикл
        А = Новый Массив;
        А.Добавить(Сч);
        А.Добавить(Сч + 1);
        Текст = \"abc\" + Строка(Сч);
        Итог = Итог + А[1] + А[2];
        Сч = Сч + 1;
    КонецЦикла;
    Возврат Итог;
КонецФункции
Функция ТестGCСтрока() Экспорт
    А = Новый Массив;
    Сч = 1;
    Пока Сч <= 5 Цикл
        А.Добавить(\"э\" + Строка(Сч));
        Сч = Сч + 1;
    КонецЦикла;
    Возврат А[5];
КонецФункции
Функция ТестGCСсылки() Экспорт
    А = 1;
    Итог = 0;
    Сч = 1;
    Пока Сч <= 10 Цикл
        УвеличитьЗначение(А);
        Итог = Итог + А;
        Сч = Сч + 1;
    КонецЦикла;
    Возврат Итог;
КонецФункции
Процедура УвеличитьЗначение(Значение)
    Значение = Значение + 1;
КонецПроцедуры
Функция ТестGCОшибка() Экспорт
    Попытка
        Х = 1 / 0;
    Исключение
        ВызватьИсключение;
    КонецПопытки;
    Возврат 0;
КонецФункции
";

#[test]
fn by_ref_slot_parameter_updates_caller_variable() {
    let files = [("main.os", BY_REF_SLOT_SOURCE)];
    let value = run_export(&files, "main", "ТестByRef", vec![]).unwrap();
    assert_eq!(value.as_int(), Some(2));
    let chained = run_export(&files, "main", "ТестЦепочка", vec![]).unwrap();
    assert_eq!(chained.as_int(), Some(2));
}

#[test]
fn by_ref_slot_parameter_updates_caller_global() {
    let files = [("main.os", BY_REF_GLOBAL_SOURCE)];
    let value = run_export(&files, "main", "ТестГлоб", vec![]).unwrap();
    assert_eq!(value.as_int(), Some(11));
}

#[test]
fn by_ref_index_argument_updates_array_element() {
    let files = [("main.os", BY_REF_INDEX_SOURCE)];
    let value = run_export(&files, "main", "ТестIndex", vec![]).unwrap();
    assert_eq!(value.as_int(), Some(7));
}

#[test]
fn structure_member_and_by_ref_member_updates() {
    let files = [("main.os", MEMBER_SOURCE)];
    let direct = run_export(&files, "main", "ТестMember", vec![]).unwrap();
    assert_eq!(direct.as_int(), Some(5));
    let by_ref = run_export(&files, "main", "ТестMemberByRef", vec![]).unwrap();
    assert_eq!(by_ref.as_int(), Some(9));
}

#[test]
fn default_arguments_evaluate_thunks_and_handle_omitted_arguments() {
    let files = [("main.os", DEFAULT_ARG_SOURCE)];

    let defaults = run_export(&files, "main", "Сумма", vec![]).unwrap();
    assert_eq!(defaults.as_int(), Some(8));

    let omitted = run_export(&files, "main", "ТестПропуска", vec![]).unwrap();
    assert_eq!(omitted.as_int(), Some(12));

    let explicit = run_export(
        &files,
        "main",
        "Сумма",
        vec![Value::int(2), Value::int(3)],
    )
    .unwrap();
    assert_eq!(explicit.as_int(), Some(5));

    let unary_default = run_export(&files, "main", "Минус", vec![]).unwrap();
    assert_eq!(unary_default.as_int(), Some(-3));

    let string_default = run_export_text(&files, "main", "Привет", vec![]).unwrap();
    assert_eq!(string_default, "привет мир");

    let mut vm = build_vm(&files);
    let arg = vm.runtime_mut().alloc_string("всем");
    let string_override = vm.call_export("main", "Привет", vec![arg]).unwrap();
    assert_eq!(
        value_to_string(&vm.runtime().heap, string_override).unwrap(),
        "привет всем"
    );

    let omitted_arg = run_export(
        &files,
        "main",
        "Сумма",
        vec![Value::omitted(), Value::int(5)],
    )
    .unwrap();
    assert_eq!(omitted_arg.as_int(), Some(12));
}

#[test]
fn missing_required_and_extra_arguments_raise_bsl_exceptions() {
    let files = [("main.os", REQUIRED_ARG_SOURCE)];

    let missing = run_export(&files, "main", "Обязательный", vec![]).unwrap_err();
    match missing {
        VmError::BslException { message, .. } => {
            assert!(!message.is_empty());
            assert!(
                message.contains("Недостаточно фактических параметров"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected BslException, got {other:?}"),
    }

    let extra = run_export(
        &files,
        "main",
        "Один",
        vec![Value::int(1), Value::int(2)],
    )
    .unwrap_err();
    match extra {
        VmError::BslException { message, .. } => {
            assert!(
                message.contains("Слишком много фактических параметров"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected BslException, got {other:?}"),
    }

    let omitted_required = run_export(
        &files,
        "main",
        "Обязательный",
        vec![Value::omitted()],
    )
    .unwrap_err();
    match omitted_required {
        VmError::BslException { message, .. } => {
            assert!(
                message.contains("Недостаточно фактических параметров"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected BslException, got {other:?}"),
    }
}

#[test]
fn caught_division_returns_handler_value_and_does_not_propagate() {
    let files = [("main.os", CAUGHT_DIVISION_SOURCE)];
    let text = run_export_text(&files, "main", "ТестДеление", vec![]).unwrap();
    assert_eq!(text, "деление поймано");

    let via_call = run_export_text(&files, "main", "ТестВызвать", vec![]).unwrap();
    assert_eq!(via_call, "деление поймано");
}

#[test]
fn uncaught_nested_trace_is_innermost_first() {
    let files = [("main.os", NESTED_TRACE_SOURCE)];
    let (vm, result) = run_export_vm(&files, "main", "Ф1", vec![]);
    let error = result.unwrap_err();
    match error {
        VmError::BslException { message, trace } => {
            assert_eq!(message, "бум");
            assert_eq!(trace.len(), 2, "trace: {trace:?}");
            assert_eq!(trace[0].module, "main");
            assert_eq!(trace[0].function, "Ф2");
            assert_eq!(trace[1].module, "main");
            assert_eq!(trace[1].function, "Ф1");
            let vm_module = vm.program().module(0).expect("module 0");
            let function = vm_module
                .bytecode
                .functions
                .iter()
                .find(|function| function.name == "Ф2")
                .expect("Ф2");
            assert!((trace[0].pc as usize) < function.ops.len());
        }
        other => panic!("expected BslException, got {other:?}"),
    }
}

#[test]
fn nested_rethrow_is_caught_and_original_rethrow_propagates() {
    let files = [("main.os", NESTED_RETHROW_SOURCE)];

    let caught = run_export_text(&files, "main", "ТестПовтор", vec![]).unwrap();
    assert_eq!(caught, "поймано внешним");

    let uncaught = run_export(&files, "main", "ТестВложенный", vec![]).unwrap_err();
    match uncaught {
        VmError::BslException { message, trace } => {
            assert_eq!(message, "внешняя");
            assert_eq!(trace.len(), 1, "trace: {trace:?}");
            assert_eq!(trace[0].function, "ТестВложенный");
        }
        other => panic!("expected BslException, got {other:?}"),
    }
}

#[test]
fn foreach_iterates_array_closes_on_return_and_on_error() {
    let files = [("main.os", FOREACH_SOURCE)];

    let sum = run_export(&files, "main", "ТестForEach", vec![]).unwrap();
    assert_eq!(sum.as_int(), Some(6));

    let first = run_export(&files, "main", "ТестReturnForEach", vec![]).unwrap();
    assert_eq!(first.as_int(), Some(10));

    let handled = run_export(&files, "main", "ТестForEachОшибка", vec![]).unwrap();
    assert_eq!(handled.as_int(), Some(42));
}

#[test]
fn unsupported_execute_this_and_global_property_behaviour() {
    let files = [("main.os", UNSUPPORTED_SOURCE)];

    let execute = run_export(&files, "main", "ТестВыполнить", vec![]).unwrap_err();
    match execute {
        VmError::BslException { message, .. } => {
            assert!(
                message.contains("не поддерживается"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected BslException, got {other:?}"),
    }

    let this_value = run_export(&files, "main", "ТестЭтотОбъект", vec![]).unwrap();
    assert_eq!(this_value.tag(), ValueTag::Undefined);
    assert_eq!(this_value, Value::undefined());

    let property = run_export(&files, "main", "ТестСвойство", vec![]).unwrap_err();
    match property {
        VmError::BslException { message, .. } => {
            assert!(
                message.contains("Свойство не найдено"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected BslException, got {other:?}"),
    }
}

#[test]
fn gc_stress_keeps_live_values_during_loops() {
    let files = [("main.os", GC_STRESS_SOURCE)];
    let mut vm = build_vm(&files);
    vm.runtime_mut().heap.set_gc_stress(true);

    let sum = vm.call_export("main", "ТестGC", vec![]).unwrap();
    assert_eq!(sum.as_int(), Some(440));
    assert!(
        vm.runtime().heap.collections() >= 1,
        "expected GC stress collections"
    );

    let text = vm.call_export("main", "ТестGCСтрока", vec![]).unwrap();
    assert_eq!(
        value_to_string(&vm.runtime().heap, text).expect("value_to_string"),
        "э5"
    );

    let by_ref = vm.call_export("main", "ТестGCСсылки", vec![]).unwrap();
    assert_eq!(by_ref.as_int(), Some(65));

    let error = vm.call_export("main", "ТестGCОшибка", vec![]).unwrap_err();
    match error {
        VmError::BslException { message, .. } => {
            assert!(
                message.contains("Деление на ноль"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected BslException, got {other:?}"),
    }
    assert!(vm.runtime().heap.collections() > 1);
}
