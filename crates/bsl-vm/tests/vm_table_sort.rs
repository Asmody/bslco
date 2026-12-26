mod common;

use bsl_runtime::value_to_string;

const COUNTER_SOURCE: &str = r#"Перем Вызовов Экспорт;

Процедура ПриСозданииОбъекта()
    Вызовов = 0;
КонецПроцедуры

Процедура ОбработкаПолученияПредставления(Представление, СтандартнаяОбработка)
    Вызовов = Вызовов + 1;
    СтандартнаяОбработка = Ложь;
    Представление = "П" + Вызовов;
КонецПроцедуры
"#;

const SORTABLE_SOURCE: &str = r#"Перем Текст Экспорт;

Процедура ПриСозданииОбъекта(Знач Значение)
    Текст = Значение;
КонецПроцедуры

Процедура ОбработкаПолученияПредставления(Представление, СтандартнаяОбработка)
    СтандартнаяОбработка = Ложь;
    Представление = Текст;
КонецПроцедуры
"#;

const MAIN_SOURCE: &str = r#"Функция ТестТаблицаНеТрогаетДругиеКолонки() Экспорт
    ПодключитьСценарий("counter.os", "Счетчик");
    Т = Новый ТаблицаЗначений;
    Т.Колонки.Добавить("Ключ");
    Т.Колонки.Добавить("Представление");
    Для Инд = 1 По 3 Цикл
        Строка = Т.Добавить();
        Строка.Ключ = 4 - Инд;
        Строка.Представление = Новый Счетчик;
    КонецЦикла;
    Т.Сортировать("Ключ");
    Возврат Т[0].Ключ * 100
        + Т[0].Представление.Вызовов * 10
        + Т[1].Представление.Вызовов;
КонецФункции

Функция ТестДеревоСортируетПоПредставлению() Экспорт
    ПодключитьСценарий("sortable.os", "Сортируемый");
    Д = Новый ДеревоЗначений;
    Д.Колонки.Добавить("Тест");
    Д.Строки.Добавить().Тест = Новый Сортируемый("Б");
    Д.Строки.Добавить().Тест = Новый Сортируемый("А");
    Д.Строки.Сортировать("Тест");
    Возврат Д.Строки[0].Тест.Текст + Д.Строки[1].Тест.Текст;
КонецФункции
"#;

#[test]
fn table_sort_only_renders_sort_column_cells() {
    let (mut vm, dir) = common::build_vm_keep(&[
        ("main.os", MAIN_SOURCE),
        ("counter.os", COUNTER_SOURCE),
        ("sortable.os", SORTABLE_SOURCE),
    ]);
    vm.set_search_paths(vec![dir.clone()]);
    let result = vm
        .call_export("main", "ТестТаблицаНеТрогаетДругиеКолонки", vec![])
        .expect("table sort");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(result.as_int(), Some(100));
}

#[test]
fn tree_sort_renders_presentations_for_script_cells() {
    let (mut vm, dir) = common::build_vm_keep(&[
        ("main.os", MAIN_SOURCE),
        ("counter.os", COUNTER_SOURCE),
        ("sortable.os", SORTABLE_SOURCE),
    ]);
    vm.set_search_paths(vec![dir.clone()]);
    let result = vm
        .call_export("main", "ТестДеревоСортируетПоПредставлению", vec![])
        .expect("tree sort");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        value_to_string(&vm.runtime().heap, result).unwrap(),
        "АБ"
    );
}
