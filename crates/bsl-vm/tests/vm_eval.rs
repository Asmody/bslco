mod common;

use bsl_runtime::{value_to_string, Value};
use common::{build_vm, build_vm_keep, run_export, run_export_text, run_export_vm};

const BASIC_SOURCE: &str = r#"
Функция Тест(Парам) Экспорт
    Лок = 10;
    А = Вычислить("Лок + Парам");
    Выполнить "Лок = Лок + 1";
    Возврат А * 100 + Лок;
КонецФункции
"#;

#[test]
fn eval_expression_reads_and_updates_caller_locals_and_params() {
    let files = [("main.os", BASIC_SOURCE)];
    let result = run_export(&files, "main", "Тест", vec![Value::int(5)]).unwrap();
    assert_eq!(result.as_int(), Some(1511));
}

const INSTANCE_SOURCE: &str = r#"
Функция Тест() Экспорт
    Первый = ЗагрузитьСценарий("lib.os");
    Второй = ЗагрузитьСценарий("lib.os");
    Первый.Установить("Первый");
    Второй.Установить("Второй");
    Возврат Первый.ПолучитьЧерезВычислить() + "|" + Второй.ПолучитьЧерезВычислить();
КонецФункции
"#;

const INSTANCE_LIB_SOURCE: &str = r#"
Перем Значение Экспорт;

Процедура Установить(Новое) Экспорт
    Значение = Новое;
КонецПроцедуры

Функция ПолучитьЧерезВычислить() Экспорт
    Возврат Вычислить("Значение");
КонецФункции
"#;

#[test]
fn eval_expression_resolves_module_globals_and_instance_fields() {
    let files = [
        ("main.os", INSTANCE_SOURCE),
        ("lib.os", INSTANCE_LIB_SOURCE),
    ];
    let (mut vm, dir) = build_vm_keep(&files);
    let result = vm.call_export("main", "Тест", vec![]);
    let _ = std::fs::remove_dir_all(&dir);
    let value = result.expect("instance eval");
    assert_eq!(
        value_to_string(&vm.runtime().heap, value).unwrap(),
        "Первый|Второй"
    );
}

const NESTED_EXECUTE_SOURCE: &str = r#"
Функция Тест() Экспорт
    Результат = 0;
    Выполнить "Лок = 1; Выполнить(""Лок = Лок + 1""); Результат = Лок;";
    Возврат Результат;
КонецФункции
"#;

#[test]
fn eval_nested_execute_shares_snippet_locals() {
    let files = [("main.os", NESTED_EXECUTE_SOURCE)];
    let result = run_export(&files, "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(2));
}

const BYREF_SOURCE: &str = r#"
Процедура Проц(Пар)
    Пар = Пар + 1;
КонецПроцедуры

Функция Тест() Экспорт
    Лок = 5;
    Выполнить "Проц(Лок);";
    Возврат Лок;
КонецФункции

Функция ТестЛокальный() Экспорт
    Итог = 0;
    Выполнить "Лок = 10; Проц(Лок); Итог = Лок;";
    Возврат Итог;
КонецФункции
"#;

#[test]
fn eval_byref_argument_aliases_caller_local() {
    let files = [("main.os", BYREF_SOURCE)];
    let result = run_export(&files, "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(6));
    let local = run_export(&files, "main", "ТестЛокальный", vec![]).unwrap();
    assert_eq!(local.as_int(), Some(11));
}

const RETURN_ERROR_SOURCE: &str = r#"
Функция Тест() Экспорт
    Попытка
        Выполнить "Возврат 1;";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции
"#;

#[test]
fn eval_returns_exact_return_error() {
    let files = [("main.os", RETURN_ERROR_SOURCE)];
    let message = run_export_text(&files, "main", "Тест", vec![]).unwrap();
    assert_eq!(
        message,
        "Оператор \"Возврат\" может использоваться только внутри метода"
    );
}

const FOREACH_TRY_SOURCE: &str = r#"
Функция Тест() Экспорт
    Массив = Новый Массив;
    Массив.Добавить(1);
    Массив.Добавить(2);
    Массив.Добавить(3);
    Сумма = 0;
    Статус = "нет";
    Выполнить "Для Каждого Элемент Из Массив Цикл Сумма = Сумма + Элемент; КонецЦикла; Попытка 1 / 0; Исключение Статус = ""поймано""; КонецПопытки;";
    Если Статус = "поймано" Тогда
        Возврат Сумма;
    Иначе
        Возврат -1;
    КонецЕсли;
КонецФункции

Функция ТестИнфо() Экспорт
    Результат = "";
    Выполнить "Попытка ВызватьИсключение ""бум""; Исключение Результат = ОписаниеОшибки() + ""|"" + ИнформацияОбОшибке().Описание; КонецПопытки;";
    Возврат Результат;
КонецФункции
"#;

#[test]
fn eval_foreach_and_try_catch_update_locals() {
    let files = [("main.os", FOREACH_TRY_SOURCE)];
    let result = run_export(&files, "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(6));
    let info = run_export_text(&files, "main", "ТестИнфо", vec![]).unwrap();
    assert_eq!(info, "бум|бум");
}

const FOR_COUNTER_SOURCE: &str = r#"
Функция ТестНормальный() Экспорт
    Итог = 0;
    Выполнить "Для й = 1 По 3 Цикл КонецЦикла; Итог = й;";
    Возврат Итог;
КонецФункции

Функция ТестПрерывание() Экспорт
    Итог = 0;
    Выполнить "Для й = 1 По 5 Цикл Если й = 2 Тогда Прервать; КонецЕсли; КонецЦикла; Итог = й;";
    Возврат Итог;
КонецФункции

Функция ТестПродолжить() Экспорт
    Сумма = 0;
    Итог = 0;
    Выполнить "Для й = 1 По 3 Цикл Если й = 2 Тогда Продолжить; КонецЕсли; Сумма = Сумма + й; КонецЦикла; Итог = й;";
    Возврат Сумма * 10 + Итог;
КонецФункции
"#;

#[test]
fn eval_for_counter_leave_semantics() {
    let files = [("main.os", FOR_COUNTER_SOURCE)];
    assert_eq!(
        run_export(&files, "main", "ТестНормальный", vec![])
            .unwrap()
            .as_int(),
        Some(4)
    );
    assert_eq!(
        run_export(&files, "main", "ТестПрерывание", vec![])
            .unwrap()
            .as_int(),
        Some(2)
    );
    assert_eq!(
        run_export(&files, "main", "ТестПродолжить", vec![])
            .unwrap()
            .as_int(),
        Some(44)
    );
}

const ALIAS_SOURCE: &str = r#"
Функция ТестСтрока() Экспорт
    Возврат Вычислить("Лев(""фыв""+Символы.ПС,1)+Left(""fgh""+Chars.LF,1)");
КонецФункции

Функция ТестЗамена() Экспорт
    Возврат СтрЗаменить("a""b""c", """", """""");
КонецФункции

Функция ТестСимволы() Экспорт
    Возврат Вычислить("Символы.ПС") + "|" + Вычислить("Chars.LF") + "|" + Вычислить("Символы.ВК") + "|" + Вычислить("Chars.CR") + "|" + Вычислить("Символы.Таб") + "|" + Вычислить("Chars.Tab");
КонецФункции

Функция ТестСообщить() Экспорт
    Сообщить("раз");
    Сообщить("раз", "два");
    Возврат 1;
КонецФункции
"#;

#[test]
fn eval_concat_alias_builtins() {
    let files = [("main.os", ALIAS_SOURCE)];
    assert_eq!(
        run_export_text(&files, "main", "ТестСтрока", vec![]).unwrap(),
        "фf"
    );
    assert_eq!(
        run_export_text(&files, "main", "ТестЗамена", vec![]).unwrap(),
        r#"a""b""c"#
    );
    assert_eq!(
        run_export_text(&files, "main", "ТестСимволы", vec![]).unwrap(),
        "\n|\n|\r|\r|\t|\t"
    );
    assert_eq!(
        run_export(&files, "main", "ТестСообщить", vec![])
            .unwrap()
            .as_int(),
        Some(1)
    );
}

const GC_STRESS_SOURCE: &str = r#"
Функция Первый()
    Возврат "пер" + "вый";
КонецФункции

Функция Второй()
    Возврат "вто" + "рой";
КонецФункции

Функция Ф(А, Б)
    Возврат А + "|" + Б;
КонецФункции

Функция Обернуть(Х)
    Возврат "[" + Строка(Х) + "]";
КонецФункции

Процедура Увел(П)
    П = П + "!";
КонецПроцедуры

Функция ТестВыражение() Экспорт
    Возврат Вычислить("Ф(Первый(), Второй())");
КонецФункции

Функция ТестЦикл() Экспорт
    Итог = "";
    Выполнить "Для й = 1 По 5 Цикл Итог = Итог + (Обернуть(й) + Обернуть(й)); КонецЦикла;";
    Возврат Итог;
КонецФункции

Функция ТестСсылка() Экспорт
    Итог = "";
    Выполнить "Лок = ""а""; Увел(Лок); Увел(Лок); Итог = Лок;";
    Возврат Итог;
КонецФункции
"#;

#[test]
fn eval_gc_stress_roots_intermediate_values() {
    let mut vm = build_vm(&[("main.os", GC_STRESS_SOURCE)]);
    vm.runtime_mut().heap.set_gc_stress(true);

    let expression = vm.call_export("main", "ТестВыражение", vec![]).unwrap();
    assert_eq!(
        value_to_string(&vm.runtime().heap, expression).unwrap(),
        "первый|второй"
    );

    let loop_result = vm.call_export("main", "ТестЦикл", vec![]).unwrap();
    assert_eq!(
        value_to_string(&vm.runtime().heap, loop_result).unwrap(),
        "[1][1][2][2][3][3][4][4][5][5]"
    );

    let byref = vm.call_export("main", "ТестСсылка", vec![]).unwrap();
    assert_eq!(
        value_to_string(&vm.runtime().heap, byref).unwrap(),
        "а!!"
    );
    assert!(vm.runtime().heap.collections() > 0);
}

const RECURSIVE_EVAL_SOURCE: &str = r#"
Функция Тест() Экспорт
    Рез = "Вычислить(1)";
    Для й = 1 По 100 Цикл
        Рез = "Вычислить(" + Рез + ")+1";
    КонецЦикла;
    Возврат Вычислить(Рез);
КонецФункции
"#;

#[test]
fn eval_recursive_nested_expressions() {
    let files = [("main.os", RECURSIVE_EVAL_SOURCE)];
    let result = run_export(&files, "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(101));
}

const DIRECTORY_LIB_MAIN_SOURCE: &str = r#"
Функция Тест() Экспорт
    ПодключитьСценарий("src/Тесты/Тест.os", "ТестEvalInLibraries");
    А = Новый ТестEvalInLibraries();
    Возврат А.Тест();
КонецФункции
"#;

const DIRECTORY_LIB_ENTRY_SOURCE: &str = r#"
#Использовать ".."

Функция Тест() Экспорт
    Инструмент.Тест();
    А = Вычислить("Инструмент");
    Возврат А.Тест();
КонецФункции
"#;

const DIRECTORY_LIB_MODULE_SOURCE: &str = r#"
Функция Тест() Экспорт
    Возврат 1;
КонецФункции
"#;

#[test]
fn directory_import_eval_loaded_module_object() {
    let files = [
        ("main.os", DIRECTORY_LIB_MAIN_SOURCE),
        ("src/Тесты/Тест.os", DIRECTORY_LIB_ENTRY_SOURCE),
        ("src/Модули/Инструмент.os", DIRECTORY_LIB_MODULE_SOURCE),
    ];
    let (mut vm, dir) = build_vm_keep(&files);
    let result = vm.call_export("main", "Тест", vec![]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(result.expect("directory import eval").as_int(), Some(1));
}

const NONCALLABLE_FALLTHROUGH_SOURCE: &str = r#"
Функция ТестВстроенная() Экспорт
    Лев = 42;
    Возврат Вычислить("Лев(""привет"", 2)");
КонецФункции

Функция ТестСпециальная() Экспорт
    Вычислить = 42;
    Возврат Вычислить("Вычислить(""2 + 2"")");
КонецФункции
"#;

#[test]
fn eval_non_callable_variable_falls_through_to_global_builtin_or_special() {
    let files = [("main.os", NONCALLABLE_FALLTHROUGH_SOURCE)];
    assert_eq!(
        run_export_text(&files, "main", "ТестВстроенная", vec![]).unwrap(),
        "пр"
    );
    assert_eq!(
        run_export(&files, "main", "ТестСпециальная", vec![])
            .unwrap()
            .as_int(),
        Some(4)
    );
}

const UNKNOWN_BYREF_SOURCE: &str = r#"
Процедура Проц(Пар)
    Пар = 1;
КонецПроцедуры

Функция Тест() Экспорт
    Попытка
        Выполнить "Проц(Неизвестная);";
    Исключение
        Возврат 1;
    КонецПопытки;
    Возврат 0;
КонецФункции
"#;

#[test]
fn eval_byref_argument_to_unknown_identifier_is_an_error() {
    let files = [("main.os", UNKNOWN_BYREF_SOURCE)];
    let result = run_export(&files, "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(1));
}

#[test]
fn vm_report_captures_output_in_runtime_buffer() {
    let source = r#"
Процедура ТестСообщить() Экспорт
    Сообщить("раз");
    Сообщить("раз", "два");
КонецПроцедуры
"#;
    let files = [("main.os", source)];
    let (vm, result) = run_export_vm(&files, "main", "ТестСообщить", vec![]);
    assert!(result.is_ok());
    assert_eq!(vm.runtime().output(), "раз\nраз\n");
}
