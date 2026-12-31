mod common;

use bsl_runtime::{value_to_string, Value};
use common::{build_vm, build_vm_keep, run_export, run_export_text};

#[test]
fn reads_and_writes_caller_locals_params_and_module_globals() {
    let source = r#"
Перем Глоб;

Функция Тест(Парам) Экспорт
    Лок = 5;
    Глоб = 1;
    Результат = Вычислить("Лок + Парам + Глоб");
    Выполнить "Лок = Лок + 1; Парам = Парам + 1; Глоб = Глоб + 1;";
    Возврат Результат * 1000 + Лок * 100 + Парам * 10 + Глоб;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![Value::int(3)]).unwrap();
    assert_eq!(result.as_int(), Some(9642));
}

#[test]
fn local_shadows_module_global_and_writes_through_to_caller() {
    let source = r#"
Перем Значение;

Функция Тест() Экспорт
    Значение = 7;
    Результат = 0;
    Выполнить "Значение = Значение + 1; Результат = Значение;";
    Возврат Значение * 1000 + Результат;
КонецФункции

Функция ТестЛокальное() Экспорт
    Локальное = 2;
    Возврат Вычислить("Локальное * 10");
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(8008));
    let local = run_export(&[("main.os", source)], "main", "ТестЛокальное", vec![]).unwrap();
    assert_eq!(local.as_int(), Some(20));
}

#[test]
fn snippet_locals_do_not_leak_between_activations() {
    let source = r#"
Функция Тест() Экспорт
    Код1 = 0;
    Попытка
        Выполнить "Новая = 1;";
        Попытка
            Выполнить "Чтение = Новая;";
            Код1 = 10;
        Исключение
            Код1 = 1;
        КонецПопытки;
    Исключение
        Код1 = -1;
    КонецПопытки;
    Код2 = 0;
    Попытка
        Выполнить "Т = 5;";
        Выполнить "Т = Т + 1;";
        Код2 = 20;
    Исключение
        Код2 = 2;
    КонецПопытки;
    Возврат Код1 * 10 + Код2;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(12));
}

#[test]
fn three_level_nested_execute_sees_ancestor_locals() {
    let source = r#"
Функция Тест() Экспорт
    Итог = 0;
    Выполнить "А = 1; Выполнить ""Б = 2; Выполнить """"В = 3; Итог = А + Б + В;"""";"";";
    Возврат Итог;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(6));
}

#[test]
fn inner_snippet_locals_do_not_leak_to_outer() {
    let source = r#"
Функция Тест() Экспорт
    Код = 0;
    Попытка
        Выполнить "Выполнить ""Внутр = 7;""; Х = Внутр;";
    Исключение
        Код = 1;
    КонецПопытки;
    Возврат Код;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(1));
}

#[test]
fn method_called_from_snippet_starts_fresh_context() {
    let source = r#"
Функция Метод()
    Попытка
        Выполнить "Чтение = Скрытая;";
        Возврат 0;
    Исключение
        Возврат 1;
    КонецПопытки;
КонецФункции

Функция Тест() Экспорт
    Итог = 0;
    Выполнить "Скрытая = 99; Итог = Метод();";
    Возврат Итог;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(1));
}

#[test]
fn nested_execute_inside_control_flow_and_try() {
    let source = r#"
Функция Тест() Экспорт
    Итог = 0;
    Выполнить "Если Истина Тогда Выполнить ""Итог = Итог + 1;""; КонецЕсли;";
    Выполнить "Для й = 1 По 3 Цикл Выполнить ""Итог = Итог + й;""; КонецЦикла;";
    Выполнить "Попытка Выполнить ""ВызватьИсключение """"бум"""";""; Исключение Итог = Итог + 100; КонецПопытки;";
    Возврат Итог;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(107));
}

#[test]
fn snippet_error_context_is_isolated_from_caller() {
    let source = r#"
Функция ТестОписание() Экспорт
    Попытка
        ВызватьИсключение "внешняя";
    Исключение
        Возврат Вычислить("ОписаниеОшибки()");
    КонецПопытки;
КонецФункции

Функция ТестИнфо() Экспорт
    Попытка
        ВызватьИсключение "внешняя";
    Исключение
        Возврат Вычислить("ИнформацияОбОшибке().Описание");
    КонецПопытки;
КонецФункции
"#;
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестОписание", vec![]).unwrap(),
        ""
    );
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестИнфо", vec![]).unwrap(),
        ""
    );
}

#[test]
fn nested_execute_inside_snippet_handler_has_empty_error_context() {
    let source = r#"
Функция Тест() Экспорт
    Результат = "не";
    Выполнить "Попытка ВызватьИсключение ""внешняя""; Исключение Выполнить ""Результат = ОписаниеОшибки();""; КонецПопытки;";
    Возврат Результат;
КонецФункции
"#;
    let result = run_export_text(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result, "");
}

#[test]
fn own_try_catches_and_clears_error_context() {
    let source = r#"
Функция Тест() Экспорт
    Результат = "";
    После = "";
    Выполнить "Попытка ВызватьИсключение ""бум""; Исключение Результат = ОписаниеОшибки() + ""|"" + ИнформацияОбОшибке().Описание; КонецПопытки; После = ОписаниеОшибки() + ""|"" + ИнформацияОбОшибке().Описание;";
    Возврат Результат + ";" + После;
КонецФункции
"#;
    let result = run_export_text(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result, "бум|бум;|");
}

#[test]
fn return_inside_snippet_try_is_caught_and_outer_text_is_exact() {
    let source = r#"
Функция ТестВнутри() Экспорт
    Результат = "";
    Выполнить "Попытка Возврат 1; Исключение Результат = ОписаниеОшибки(); КонецПопытки;";
    Возврат Результат;
КонецФункции

Функция ТестСнаружи() Экспорт
    Попытка
        Выполнить "Возврат 1;";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции
"#;
    let expected = "Оператор \"Возврат\" может использоваться только внутри метода";
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестВнутри", vec![]).unwrap(),
        expected
    );
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестСнаружи", vec![]).unwrap(),
        expected
    );
}

#[test]
fn break_and_continue_outside_loop_bypass_snippet_try() {
    let source = r#"
Функция ТестПрервать() Экспорт
    Попытка
        Выполнить "Попытка Прервать; Исключение Возврат ""поймано""; КонецПопытки;";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции

Функция ТестПродолжить() Экспорт
    Попытка
        Выполнить "Попытка Продолжить; Исключение Возврат ""поймано""; КонецПопытки;";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции
"#;
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестПрервать", vec![]).unwrap(),
        "Оператор \"Прервать\" может использоваться только внутри цикла"
    );
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестПродолжить", vec![]).unwrap(),
        "Оператор \"Продолжить\" может использоваться только внутри цикла"
    );
}

#[test]
fn unsupported_statements_raise_exact_messages_and_are_catchable() {
    let source = r#"
Функция ТестПерейти() Экспорт
    Попытка
        Выполнить "Перейти ~М;";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции

Функция ТестМетка() Экспорт
    Попытка
        Выполнить "~М:";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции

Функция ТестДобавить() Экспорт
    Попытка
        Выполнить "ДобавитьОбработчик Событие, Обработчик;";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции

Функция ТестУдалить() Экспорт
    Попытка
        Выполнить "УдалитьОбработчик Событие, Обработчик;";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции

Функция ТестПерейтиВнутри() Экспорт
    Результат = "";
    Выполнить "Попытка Перейти ~М; Исключение Результат = ОписаниеОшибки(); КонецПопытки;";
    Возврат Результат;
КонецФункции
"#;
    for (name, expected) in [
        ("ТестПерейти", "Операция не поддерживается: Перейти"),
        ("ТестМетка", "Операция не поддерживается: Метка"),
        (
            "ТестДобавить",
            "Операция не поддерживается: ДобавитьОбработчик",
        ),
        (
            "ТестУдалить",
            "Операция не поддерживается: УдалитьОбработчик",
        ),
        ("ТестПерейтиВнутри", "Операция не поддерживается: Перейти"),
    ] {
        assert_eq!(
            run_export_text(&[("main.os", source)], "main", name, vec![]).unwrap(),
            expected,
            "{name}"
        );
    }
}

#[test]
fn perem_with_existing_caller_local_updates_it() {
    let source = r#"
Функция Тест() Экспорт
    Лок = 1;
    Выполнить "Перем Лок; Лок = 99;";
    Возврат Лок;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(99));
}

#[test]
fn perem_with_new_name_creates_snippet_local_only() {
    let source = r#"
Функция Тест() Экспорт
    Итог = 0;
    Попытка
        Выполнить "Перем Нов; Нов = 7; Итог = Нов;";
    Исключение
        Возврат -1;
    КонецПопытки;
    Попытка
        Выполнить "Х = Нов;";
        Возврат -2;
    Исключение
        Возврат Итог;
    КонецПопытки;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(7));
}

#[test]
fn perem_with_module_global_is_noop_and_writes_global() {
    let source = r#"
Перем Г;

Функция Тест() Экспорт
    Г = 1;
    Выполнить "Перем Г; Г = 5;";
    Возврат Г;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(5));
}

#[test]
fn module_function_wins_for_calls_while_local_wins_for_reads() {
    let source = r#"
Функция Ф()
    Возврат "10";
КонецФункции

Функция Тест() Экспорт
    Результат = "";
    Выполнить "Ф = 5; Результат = Ф + Ф();";
    Возврат Результат;
КонецФункции
"#;
    let result = run_export_text(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result, "510");
}

#[test]
fn callable_variable_overrides_special_eval() {
    let source = r#"
Функция Удвоить(Х)
    Возврат Х * 2;
КонецФункции

Функция Тест() Экспорт
    Колбэк = Удвоить;
    Результат = 0;
    Выполнить "Вычислить = Колбэк; Результат = Вычислить(21);";
    Возврат Результат;
КонецФункции

Функция ТестЛев() Экспорт
    Лев = Удвоить;
    Результат = 0;
    Выполнить "Результат = Лев(21);";
    Возврат Результат;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(42));
    let left = run_export(&[("main.os", source)], "main", "ТестЛев", vec![]).unwrap();
    assert_eq!(left.as_int(), Some(42));
}

#[test]
fn special_eval_arity_error_text() {
    let source = r#"
Функция Тест() Экспорт
    Попытка
        Выполнить "Х = Вычислить(""1"", ""2"");";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции
"#;
    let result = run_export_text(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(
        result,
        "Неверное количество аргументов 'Вычислить': передано 2, ожидается 1"
    );
}

#[test]
fn function_names_alone_are_not_values() {
    let source = r#"
Функция Ф()
    Возврат 1;
КонецФункции

Функция ТестФункция() Экспорт
    Попытка
        Возврат Вычислить("Ф");
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции

Функция ТестВстроенная() Экспорт
    Попытка
        Возврат Вычислить("СтрДлина");
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции
"#;
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестФункция", vec![]).unwrap(),
        "Неизвестный идентификатор: Ф"
    );
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестВстроенная", vec![]).unwrap(),
        "Неизвестный идентификатор: СтрДлина"
    );
}

#[test]
fn byref_aliases_member_index_and_reports_unknown_identifier() {
    let source = r#"
Процедура Увел(П)
    П = П + 1;
КонецПроцедуры

Функция Тест() Экспорт
    М = Новый Массив;
    М.Добавить(5);
    С = Новый Структура("Поле", 10);
    Выполнить "Увел(М[0]); Увел(С.Поле);";
    Возврат М[0] * 100 + С.Поле;
КонецФункции

Функция ТестНеизвестная() Экспорт
    Попытка
        Выполнить "Увел(Неизвестная);";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(611));
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестНеизвестная", vec![]).unwrap(),
        "Неизвестный идентификатор: Неизвестная"
    );
}

#[test]
fn foreach_and_for_locals_behave_like_oracle() {
    let source = r#"
Функция Тест() Экспорт
    М = Новый Массив;
    М.Добавить(1);
    М.Добавить(2);
    М.Добавить(3);
    Сумма = 0;
    Выполнить "Для Каждого Э Из М Цикл Сумма = Сумма + Э; КонецЦикла; Для й = 1 По 2 Цикл КонецЦикла;";
    Попытка
        Выполнить "Х = й;";
        Возврат Сумма * 100 + 2;
    Исключение
        Возврат Сумма * 100 + 1;
    КонецПопытки;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(601));
}

#[test]
fn snippet_parse_and_typedbsl_errors_keep_exact_texts() {
    let source = r#"
Функция ТестВыражение() Экспорт
    Попытка
        Вычислить("1 +");
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции

Функция ТестВыполнить() Экспорт
    Попытка
        Выполнить "А = ;";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "нет";
КонецФункции

Функция ТестЛитерал() Экспорт
    Попытка
        Возврат Вычислить("[1, 2]");
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции

Функция ТестНеизвестное() Экспорт
    Попытка
        Возврат Вычислить("Неизвестное");
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции
"#;
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестВыражение", vec![]).unwrap(),
        "Ошибка разбора кода: parse.expected_expression: Ожидалось выражение, получено '' (строка 1, столбец 4)"
    );
    let statements_error =
        run_export_text(&[("main.os", source)], "main", "ТестВыполнить", vec![]).unwrap();
    assert!(
        statements_error.starts_with("Ошибка разбора кода: "),
        "{statements_error}"
    );
    assert!(
        statements_error.contains("(строка 1, столбец "),
        "{statements_error}"
    );
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестЛитерал", vec![]).unwrap(),
        "Литералы TypedBSL не поддерживаются в Вычислить"
    );
    assert_eq!(
        run_export_text(&[("main.os", source)], "main", "ТестНеизвестное", vec![]).unwrap(),
        "Неизвестный идентификатор: Неизвестное"
    );
}

#[test]
fn context_builtins_use_root_frame() {
    let files = [
        (
            "main.os",
            r#"
Функция ТестТекущий() Экспорт
    Возврат Вычислить("ТекущийСценарий().Имя");
КонецФункции

Функция ТестСтартовый() Экспорт
    Возврат Вычислить("СтартовыйСценарий().Имя");
КонецФункции

Функция ТестЗагрузка() Экспорт
    Возврат Вычислить("ЗагрузитьСценарий(""lib.os"").Семь()");
КонецФункции

Функция ТестПодключение() Экспорт
    Результат = 0;
    Выполнить "ПодключитьСценарий(""class.os"", ""Класс""); О = Новый Класс(5); Результат = О.Значение;";
    Возврат Результат;
КонецФункции
"#,
        ),
        (
            "lib.os",
            "Функция Семь() Экспорт\n    Возврат 7;\nКонецФункции\n",
        ),
        (
            "class.os",
            r#"
Перем Значение Экспорт;

Процедура ПриСозданииОбъекта(В) Экспорт
    Значение = В;
КонецПроцедуры
"#,
        ),
    ];
    let (mut vm, dir) = build_vm_keep(&files);
    let current = vm
        .call_export("main", "ТестТекущий", vec![])
        .expect("current script");
    assert_eq!(
        value_to_string(&vm.runtime().heap, current).unwrap(),
        "main.os"
    );
    let start = vm
        .call_export("main", "ТестСтартовый", vec![])
        .expect("start script");
    assert_eq!(
        value_to_string(&vm.runtime().heap, start).unwrap(),
        "main.os"
    );
    let loaded = vm
        .call_export("main", "ТестЗагрузка", vec![])
        .expect("relative load script");
    assert_eq!(loaded.as_int(), Some(7));
    let connected = vm
        .call_export("main", "ТестПодключение", vec![])
        .expect("relative connect script");
    assert_eq!(connected.as_int(), Some(5));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn raise_event_from_snippet_uses_root_this() {
    let source = r#"
Перем Счетчик;

Процедура Обработчик(Параметр) Экспорт
    Счетчик = Счетчик + Параметр;
КонецПроцедуры

Функция Тест() Экспорт
    Счетчик = 0;
    ДобавитьОбработчик ЭтотОбъект.МоеСобытие, ЭтотОбъект.Обработчик;
    Параметры = Новый Массив;
    Параметры.Добавить(5);
    Выполнить "ВызватьСобытие(""МоеСобытие"", Параметры);";
    Возврат Счетчик;
КонецФункции
"#;
    let result = run_export(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(5));
}

#[test]
fn snippet_cache_is_bounded_and_active_slot_is_not_evicted() {
    let source = r#"
Функция Тест() Экспорт
    Итог = 0;
    Выполнить "Для й = 1 По 140 Цикл Итог = Итог + Вычислить(""1 + "" + й); КонецЦикла;";
    Возврат Итог;
КонецФункции
"#;
    let mut vm = build_vm(&[("main.os", source)]);
    let initial_modules = vm.program().modules.len();
    let result = vm.call_export("main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(10010));
    assert!(
        vm.program().modules.len() <= initial_modules + 128,
        "snippet modules grew to {}",
        vm.program().modules.len()
    );
    let again = vm.call_export("main", "Тест", vec![]).unwrap();
    assert_eq!(again.as_int(), Some(10010));
    assert!(vm.program().modules.len() <= initial_modules + 128);
}

#[test]
fn gc_stress_roots_snippet_locals_and_nested_activations() {
    let source = r#"
Функция Тест() Экспорт
    Итог = 0;
    Выполнить "Для й = 1 По 5 Цикл А = й; Выполнить ""Б = А * 2; Итог = Итог + Б;""; КонецЦикла;";
    Возврат Итог;
КонецФункции
"#;
    let mut vm = build_vm(&[("main.os", source)]);
    vm.runtime_mut().heap.set_gc_stress(true);
    let result = vm.call_export("main", "Тест", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(30));
}
