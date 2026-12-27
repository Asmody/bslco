mod common;

use bsl_runtime::{
    parse_date_literal, parse_number_literal, value_to_string, values_equal, DateLiteral,
    HeapObject, NumberLiteral, Value, ValueTag,
};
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
    Установить(А[0]);
    Возврат А[0];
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

const OMITTED_REQUIRED_SOURCE: &str = r#"
Перем Результат;
Функция Сумма(А, Б) Экспорт
    Если А = Неопределено Тогда
        Возврат "неопр:" + Строка(Б);
    КонецЕсли;
    Возврат Строка(А) + ":" + Строка(Б);
КонецФункции
Функция ТестПропуск() Экспорт
    Возврат Сумма(, 5);
КонецФункции
Процедура ПринятьПоСсылке(А, Б) Экспорт
    Если А = Неопределено Тогда
        А = 7;
    КонецЕсли;
    Результат = Строка(А) + ":" + Строка(Б);
КонецПроцедуры
Функция ТестПоСсылке() Экспорт
    ПринятьПоСсылке(, 5);
    Возврат Результат;
КонецФункции
"#;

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
Перем Событие;
Процедура Обработчик()
КонецПроцедуры
Функция ТестДобавитьОбработчик() Экспорт
    ДобавитьОбработчик Событие, Обработчик;
КонецФункции
Функция ТестУдалитьОбработчик() Экспорт
    УдалитьОбработчик Событие, Обработчик;
КонецФункции
Функция ТестЭтотОбъект() Экспорт
    Возврат ЭтотОбъект;
КонецФункции
Функция ТестСвойство() Экспорт
    Возврат Курс;
КонецФункции
";

const EXPONENT_SOURCE: &str = r#"
Функция Экспонента() Экспорт
    Возврат 1e3;
КонецФункции
Функция ДробнаяЭкспонента() Экспорт
    Возврат 1.5e-2;
КонецФункции
Функция Целое() Экспорт
    Возврат 1000;
КонецФункции
Функция ОгромнаяЭкспонентаВПопытке() Экспорт
    Попытка
        Ч = 1e100000;
    Исключение
        Возврат "поймано";
    КонецПопытки;
    Возврат "нет";
КонецФункции
Функция ОгромнаяЭкспонента() Экспорт
    Возврат 1e100000;
КонецФункции
Функция МинимумДелениеВПопытке() Экспорт
    Попытка
        М = (-170141183460469231731687303715884105727 - 1) * 0.000000000001;
        Р = М / -1;
    Исключение
        Возврат "поймано";
    КонецПопытки;
    Возврат "нет";
КонецФункции
Функция МинимумДеление() Экспорт
    М = (-170141183460469231731687303715884105727 - 1) * 0.000000000001;
    Возврат М / -1;
КонецФункции
"#;

const SLOT_ALIAS_MAY_THROW_SOURCE: &str = r#"
Функция Прочитать(Парам) Экспорт
    Попытка
        Х = Парам;
    Исключение
        Возврат "прочитано поймано";
    КонецПопытки;
    Возврат "прочитано нет";
КонецФункции
Функция Записать(Парам) Экспорт
    Попытка
        Парам = 1;
    Исключение
        Возврат "записано поймано";
    КонецПопытки;
    Возврат "записано нет";
КонецФункции
Функция ЦиклСОшибкой(Парам) Экспорт
    Кол = Новый Массив;
    Кол.Добавить(1);
    Попытка
        Для Каждого Элемент Из Кол Цикл
            Х = Парам;
        КонецЦикла;
    Исключение
        Возврат "цикл поймано";
    КонецПопытки;
    Возврат "цикл нет";
КонецФункции
Функция ТестЧтение() Экспорт
    А = Новый Массив;
    Возврат Прочитать(А[1]);
КонецФункции
Функция ТестЗапись() Экспорт
    А = Новый Массив;
    Возврат Записать(А[1]);
КонецФункции
Функция ТестЦикл() Экспорт
    А = Новый Массив;
    Возврат ЦиклСОшибкой(А[1]);
КонецФункции
"#;

const DATE_LITERAL_SOURCE: &str = r#"
Функция Дата8() Экспорт
    Возврат '20240101';
КонецФункции
Функция Дата12() Экспорт
    Возврат '202401011200';
КонецФункции
Функция Дата14() Экспорт
    Возврат '20240101120030';
КонецФункции
Функция ДатаСловами() Экспорт
    Возврат '2024 год 01 месяц 01 число 12 часов 00 минут 30 секунд';
КонецФункции
Функция ДатаПростая() Экспорт
    Возврат '20250101120000';
КонецФункции
Функция ДатаРазделители() Экспорт
    Возврат '2024.01.01';
КонецФункции
Функция ДатаПустая() Экспорт
    Возврат '00000000000000';
КонецФункции
Функция ДатаПустаяКороткая() Экспорт
    Возврат '00000000';
КонецФункции
"#;

const NESTED_HANDLED_RETHROW_SOURCE: &str = r#"
Функция ТестПовторВнешнего() Экспорт
    Попытка
        ВызватьИсключение "внешняя";
    Исключение
        Попытка
            ВызватьИсключение "внутренняя";
        Исключение
        КонецПопытки;
        ВызватьИсключение;
    КонецПопытки;
    Возврат "нет";
КонецФункции
"#;

const GC_STRESS_SOURCE: &str = "\
Функция ТестGC() Экспорт
    Итог = 0;
    Сч = 1;
    Пока Сч <= 20 Цикл
        А = Новый Массив;
        А.Добавить(Сч);
        А.Добавить(Сч + 1);
        Текст = \"abc\" + Строка(Сч);
        Итог = Итог + А[0] + А[1];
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
    Возврат А[4];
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
    .expect("an omitted argument slot is supplied as Undefined");
    assert_eq!(omitted_required.tag(), ValueTag::Undefined);
}

#[test]
fn omitted_required_argument_slots_source_level_and_byref_work() {
    let files = [("main.os", OMITTED_REQUIRED_SOURCE)];
    assert_eq!(
        run_export_text(&files, "main", "ТестПропуск", vec![]).unwrap(),
        "неопр:5"
    );
    assert_eq!(
        run_export_text(&files, "main", "ТестПоСсылке", vec![]).unwrap(),
        "7:5"
    );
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

    for (function, operator) in [
        ("ТестДобавитьОбработчик", "ДобавитьОбработчик"),
        ("ТестУдалитьОбработчик", "УдалитьОбработчик"),
    ] {
        let error = run_export(&files, "main", function, vec![]).unwrap_err();
        match error {
            VmError::BslException { message, .. } => {
                assert!(
                    message.contains("не поддерживается"),
                    "unexpected message for {function}: {message}"
                );
                assert!(
                    message.contains(operator),
                    "message for {function} should mention {operator}: {message}"
                );
            }
            other => panic!("expected BslException, got {other:?}"),
        }
    }

    let (vm, this_result) = run_export_vm(&files, "main", "ТестЭтотОбъект", vec![]);
    let this_value = this_result.unwrap();
    assert_eq!(this_value.tag(), ValueTag::Obj);
    match vm
        .runtime()
        .heap
        .get(this_value.as_obj().expect("object handle"))
        .expect("ScriptInstance object")
    {
        HeapObject::ScriptInstance {
            module,
            type_name,
            fields,
        } => {
            assert_eq!(*module, 0);
            assert_eq!(type_name, "main");
            assert!(fields.is_none(), "default module instance shares module globals");
        }
        other => panic!("expected ScriptInstance, got {other:?}"),
    }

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
fn exponent_number_literals_decode_and_overflow_as_bsl_errors() {
    let files = [("main.os", EXPONENT_SOURCE)];

    let (vm, result) = run_export_vm(&files, "main", "Экспонента", vec![]);
    let value = result.unwrap();
    assert_eq!(value.tag(), ValueTag::Decimal);
    assert_eq!(value_to_string(&vm.runtime().heap, value).unwrap(), "1000");
    assert!(values_equal(&vm.runtime().heap, value, Value::int(1000)).unwrap());

    let (vm, result) = run_export_vm(&files, "main", "ДробнаяЭкспонента", vec![]);
    let value = result.unwrap();
    assert_eq!(value.tag(), ValueTag::Decimal);
    assert_eq!(value_to_string(&vm.runtime().heap, value).unwrap(), "0.015");

    let integer = run_export(&files, "main", "Целое", vec![]).unwrap();
    assert_eq!(integer.tag(), ValueTag::Int);
    assert_eq!(integer.as_int(), Some(1000));

    let caught = run_export_text(&files, "main", "ОгромнаяЭкспонентаВПопытке", vec![]).unwrap();
    assert_eq!(caught, "поймано");

    let error = run_export(&files, "main", "ОгромнаяЭкспонента", vec![]).unwrap_err();
    match error {
        VmError::BslException { message, .. } => {
            assert!(
                message.contains("Недопустимый операнд"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected BslException, got {other:?}"),
    }
}

#[test]
fn decimal_min_div_minus_one_raises_bsl_error_instead_of_panicking() {
    let files = [("main.os", EXPONENT_SOURCE)];

    let caught = run_export_text(&files, "main", "МинимумДелениеВПопытке", vec![]).unwrap();
    assert_eq!(caught, "поймано");

    let error = run_export(&files, "main", "МинимумДеление", vec![]).unwrap_err();
    match error {
        VmError::BslException { message, .. } => {
            assert!(
                message.contains("Переполнение десятичного числа"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected BslException, got {other:?}"),
    }
}

#[test]
fn try_catches_alias_slot_errors_in_callee_and_foreach_cleanup() {
    let files = [("main.os", SLOT_ALIAS_MAY_THROW_SOURCE)];

    let read = run_export_text(&files, "main", "ТестЧтение", vec![]).unwrap();
    assert_eq!(read, "прочитано поймано");

    let write = run_export_text(&files, "main", "ТестЗапись", vec![]).unwrap();
    assert_eq!(write, "записано поймано");

    let loop_error = run_export_text(&files, "main", "ТестЦикл", vec![]).unwrap();
    assert_eq!(loop_error, "цикл поймано");
}

#[test]
fn date_literals_decode_lexer_accepted_forms() {
    let files = [("main.os", DATE_LITERAL_SOURCE)];

    for (function, expected) in [
        ("Дата8", 1_704_067_200),
        ("Дата12", 1_704_110_400),
        ("Дата14", 1_704_110_430),
        ("ДатаСловами", 1_704_110_430),
        ("ДатаПростая", 1_735_732_800),
        ("ДатаРазделители", 1_704_067_200),
    ] {
        let value = run_export(&files, "main", function, vec![]).unwrap();
        assert_eq!(value.tag(), ValueTag::Date, "{function}");
        assert_eq!(value.as_date(), Some(expected), "{function}");
        assert_eq!(
            value.as_date_ticks(),
            Some(expected * bsl_runtime::datetime::TICKS_PER_SECOND),
            "{function} stores tick payload"
        );
    }

    for function in ["ДатаПустая", "ДатаПустаяКороткая"] {
        let value = run_export(&files, "main", function, vec![]).unwrap();
        assert_eq!(value.tag(), ValueTag::EmptyDate, "{function}");
        assert_eq!(value.as_date(), None, "{function}");
    }
}

#[test]
fn nested_handled_try_then_bare_rethrow_uses_outer_exception_value() {
    let files = [("main.os", NESTED_HANDLED_RETHROW_SOURCE)];
    let error = run_export(&files, "main", "ТестПовторВнешнего", vec![]).unwrap_err();
    match error {
        VmError::BslException { message, .. } => assert_eq!(message, "внешняя"),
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

#[test]
fn shared_literal_decoders_match_vm_constant_rules() {
    // The VM delegates date/number constant decoding to these shared runtime
    // functions; pin the rules directly alongside the VM-level tests.
    assert_eq!(
        parse_date_literal("'20240101'").unwrap(),
        DateLiteral::Date(1_704_067_200)
    );
    assert_eq!(
        parse_date_literal("'2024 год 01 месяц 01 число 12 часов 00 минут 30 секунд'")
            .unwrap(),
        DateLiteral::Date(1_704_110_430)
    );
    assert_eq!(parse_date_literal("'00000000'").unwrap(), DateLiteral::Empty);
    assert_eq!(
        parse_date_literal("'00000000000000'").unwrap(),
        DateLiteral::Empty
    );
    assert!(parse_date_literal("'20241301'").is_err());
    assert!(parse_date_literal("'20240230'").is_err());
    assert!(parse_date_literal("'123'").is_err());

    assert_eq!(parse_number_literal("42").unwrap(), NumberLiteral::Int(42));
    assert_eq!(parse_number_literal("  -7 ").unwrap(), NumberLiteral::Int(-7));
    match parse_number_literal("1e3").unwrap() {
        NumberLiteral::Decimal(decimal) => assert_eq!(decimal.to_string(), "1000"),
        other => panic!("expected Decimal, got {other:?}"),
    }
    match parse_number_literal("1.5e-2").unwrap() {
        NumberLiteral::Decimal(decimal) => assert_eq!(decimal.to_string(), "0.015"),
        other => panic!("expected Decimal, got {other:?}"),
    }
    match parse_number_literal("9223372036854775808").unwrap() {
        NumberLiteral::Decimal(decimal) => {
            assert_eq!(decimal.to_string(), "9223372036854775808")
        }
        other => panic!("expected Decimal, got {other:?}"),
    }
    assert!(parse_number_literal("1e100000").is_err());
    assert!(parse_number_literal("17.").is_err());
}
