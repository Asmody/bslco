mod common;

use bsl_runtime::{type_name, value_to_string, values_equal, Value, ValueTag};
use bsl_vm::Vm;
use common::{build_vm, build_vm_keep};

const ANNOTATED_MODULE: &str = r#"
Перем Поле1 Экспорт;
Перем Поле2;
&АннотацияПервая
&Вторая(Имя = "Значение")
Перем Поле3 Экспорт;

&Аннотация(Параметр = &ТожеАннотация(&СТожеПараметромАннотацией, П2 = &СТожеПараметромАннотацией))
&НаСервере
&НаЧемУгодно(ДажеСПараметром = "Да", СПараметромБезЗначения, "Значение без параметра")
&НаЧемУгодно(ДажеДважды = Истина)
&НаЧемУгодно()
Функция АннотированныйМетод(
    &АннотацияДляПараметра
    Знач Парам1,
    &АннотацияДляПараметра()
    &АннотацияДляПараметра1
    &АннотацияДляПараметра2(СПараметрами = 3, 4, -5)
    Знач Парам2,
    Парам3,
    Парам4 = Неопределено
) Экспорт
    Возврат 1;
КонецФункции

Процедура БезПараметров() Экспорт
КонецПроцедуры

Функция ТаблицаМетодов() Экспорт
    Рефлектор = Новый Рефлектор;
    Возврат Рефлектор.ПолучитьТаблицуМетодов(ЭтотОбъект);
КонецФункции

Функция СвойстваПоУмолчанию() Экспорт
    Рефлектор = Новый Рефлектор;
    Возврат Рефлектор.ПолучитьТаблицуСвойств(ЭтотОбъект);
КонецФункции

Функция ВсеСвойства() Экспорт
    Рефлектор = Новый Рефлектор;
    Возврат Рефлектор.ПолучитьТаблицуСвойств(ЭтотОбъект, Истина);
КонецФункции

Функция СвойстваПеречисления() Экспорт
    Рефлектор = Новый Рефлектор;
    Возврат Рефлектор.ПолучитьТаблицуСвойств(ДопустимыйЗнак);
КонецФункции

Функция СвойстваЧерезВычислить() Экспорт
    Рефлектор = Новый Рефлектор;
    Возврат Вычислить("Рефлектор.ПолучитьТаблицуСвойств(ДопустимыйЗнак)");
КонецФункции
"#;

const STRING_LOAD_SOURCE: &str = r#"
Функция Текст()
    Возврат "&Аннотация1
    |Перем Поле1 Экспорт, Поле2;
    |Перем Поле3;
    |&АннотацияМетода
    |Процедура Метод1(&АннотацияПараметра Знач П) Экспорт
    |КонецПроцедуры
    |";
КонецФункции

Функция СвойстваИзСтроки() Экспорт
    Сценарий = ЗагрузитьСценарийИзСтроки(Текст());
    Рефлектор = Новый Рефлектор;
    Возврат Рефлектор.ПолучитьТаблицуСвойств(Сценарий, Истина);
КонецФункции

Функция МетодыИзСтроки() Экспорт
    Сценарий = ЗагрузитьСценарийИзСтроки(Текст());
    Рефлектор = Новый Рефлектор;
    Возврат Рефлектор.ПолучитьТаблицуМетодов(Сценарий);
КонецФункции
"#;

const FILE_LOAD_MAIN: &str = r#"
Функция Тест() Экспорт
    Сценарий = ЗагрузитьСценарий("lib.os");
    Рефлектор = Новый Рефлектор;
    Возврат Рефлектор.ПолучитьТаблицуСвойств(Сценарий);
КонецФункции
"#;

const FILE_LOAD_LIB: &str = r#"
&Аннотация1
Перем Поле1 Экспорт;
"#;

fn text(vm: &Vm, value: Value) -> String {
    value_to_string(&vm.runtime().heap, value).expect("value_to_string")
}

fn type_label(vm: &Vm, value: Value) -> String {
    type_name(&vm.runtime().heap, value)
}

fn table_count(vm: &mut Vm, table: Value) -> i64 {
    vm.runtime_mut()
        .call_method(table, "Количество", &[])
        .expect("Количество")
        .as_int()
        .expect("Количество must return Int")
}

fn table_row(vm: &mut Vm, table: Value, index: i64) -> Value {
    vm.runtime_mut()
        .index_get(table, Value::int(index))
        .unwrap_or_else(|error| panic!("table row {index}: {error}"))
}

fn cell(vm: &mut Vm, row: Value, name: &str) -> Value {
    vm.runtime_mut()
        .member_get(row, name)
        .unwrap_or_else(|error| panic!("cell {name}: {error}"))
}

fn cell_text(vm: &mut Vm, row: Value, name: &str) -> String {
    let value = cell(vm, row, name);
    text(vm, value)
}

fn cell_type(vm: &mut Vm, row: Value, name: &str) -> String {
    let value = cell(vm, row, name);
    type_label(vm, value)
}

fn cell_table_count(vm: &mut Vm, row: Value, name: &str) -> i64 {
    let table = cell(vm, row, name);
    table_count(vm, table)
}

fn cell_at(vm: &mut Vm, table: Value, row_index: i64, column: &str) -> Value {
    let row = table_row(vm, table, row_index);
    cell(vm, row, column)
}

fn cell_text_at(vm: &mut Vm, table: Value, row_index: i64, column: &str) -> String {
    let value = cell_at(vm, table, row_index, column);
    text(vm, value)
}

fn has_column(vm: &mut Vm, table: Value, name: &str) -> bool {
    let columns = vm
        .runtime_mut()
        .member_get(table, "Колонки")
        .expect("Колонки");
    let needle = vm.runtime_mut().alloc_string(name);
    let found = vm
        .runtime_mut()
        .call_method(columns, "Найти", &[needle])
        .expect("Колонки.Найти");
    !matches!(found.tag(), ValueTag::Undefined | ValueTag::Omitted)
}

fn rows_by_name(vm: &mut Vm, table: Value) -> Vec<(String, Value)> {
    let count = table_count(vm, table);
    let mut rows = Vec::with_capacity(count as usize);
    for index in 0..count {
        let row = table_row(vm, table, index);
        let name = cell_text(vm, row, "Имя");
        rows.push((name, row));
    }
    rows
}

fn find_row(vm: &mut Vm, table: Value, name: &str) -> Value {
    rows_by_name(vm, table)
        .into_iter()
        .find(|(row_name, _)| row_name == name)
        .map(|(_, row)| row)
        .unwrap_or_else(|| panic!("row {name} not found"))
}

fn annotation_names(vm: &mut Vm, table: Value) -> Vec<String> {
    rows_by_name(vm, table)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn reflector_methods_table_exposes_annotations_params_and_nested_values() {
    let files = [("main.os", ANNOTATED_MODULE)];
    let mut vm = build_vm(&files);
    let table = vm
        .call_export("main", "ТаблицаМетодов", vec![])
        .expect("call ТаблицаМетодов");

    assert_eq!(type_label(&vm, table), "ТаблицаЗначений");
    assert!(has_column(&mut vm, table, "Имя"));
    assert!(has_column(&mut vm, table, "Аннотации"));
    assert!(has_column(&mut vm, table, "Параметры"));
    assert!(
        vm.program().modules[0]
            .bytecode
            .functions
            .iter()
            .any(|function| function.name.starts_with("$default_")),
        "fixture should contain a default value thunk to filter out"
    );

    let rows = rows_by_name(&mut vm, table);
    assert!(
        rows.iter().all(|(name, _)| !name.starts_with('$')),
        "internal functions must be filtered: {:?}",
        rows.iter().map(|(name, _)| name).collect::<Vec<_>>()
    );
    assert!(rows.iter().any(|(name, _)| name == "АннотированныйМетод"));
    assert!(rows.iter().any(|(name, _)| name == "БезПараметров"));

    let method_row = find_row(&mut vm, table, "АннотированныйМетод");
    let annotations = cell(&mut vm, method_row, "Аннотации");
    assert_eq!(type_label(&vm, annotations), "ТаблицаЗначений");
    assert!(has_column(&mut vm, annotations, "Имя"));
    assert!(has_column(&mut vm, annotations, "Параметры"));
    assert_eq!(
        annotation_names(&mut vm, annotations),
        vec![
            "Аннотация",
            "НаСервере",
            "НаЧемУгодно",
            "НаЧемУгодно",
            "НаЧемУгодно",
        ]
    );

    let ann0_params = {
        let ann0 = table_row(&mut vm, annotations, 0);
        cell(&mut vm, ann0, "Параметры")
    };
    assert_eq!(type_label(&vm, ann0_params), "ТаблицаЗначений");
    assert_eq!(table_count(&mut vm, ann0_params), 1);
    let param0 = table_row(&mut vm, ann0_params, 0);
    assert_eq!(cell_text(&mut vm, param0, "Имя"), "Параметр");
    let nested = cell(&mut vm, param0, "Значение");
    assert_eq!(type_label(&vm, nested), "СтрокаТаблицыЗначений");
    assert_eq!(cell_text(&mut vm, nested, "Имя"), "ТожеАннотация");
    assert_eq!(cell_type(&mut vm, nested, "Параметры"), "ТаблицаЗначений");
    let nested_params = cell(&mut vm, nested, "Параметры");
    assert_eq!(table_count(&mut vm, nested_params), 2);

    let nested0 = table_row(&mut vm, nested_params, 0);
    assert_eq!(cell(&mut vm, nested0, "Имя").tag(), ValueTag::Undefined);
    let nested0_value = cell(&mut vm, nested0, "Значение");
    assert_eq!(type_label(&vm, nested0_value), "СтрокаТаблицыЗначений");
    assert_eq!(
        cell_text(&mut vm, nested0_value, "Имя"),
        "СТожеПараметромАннотацией"
    );
    assert_eq!(
        cell_type(&mut vm, nested0_value, "Параметры"),
        "ТаблицаЗначений"
    );

    let nested1 = table_row(&mut vm, nested_params, 1);
    assert_eq!(cell_text(&mut vm, nested1, "Имя"), "П2");
    let nested1_value = cell(&mut vm, nested1, "Значение");
    assert_eq!(type_label(&vm, nested1_value), "СтрокаТаблицыЗначений");
    assert_eq!(
        cell_text(&mut vm, nested1_value, "Имя"),
        "СТожеПараметромАннотацией"
    );

    let ann2_params = {
        let ann2 = table_row(&mut vm, annotations, 2);
        cell(&mut vm, ann2, "Параметры")
    };
    assert_eq!(table_count(&mut vm, ann2_params), 3);
    let ann2_p0 = table_row(&mut vm, ann2_params, 0);
    assert_eq!(cell_text(&mut vm, ann2_p0, "Имя"), "ДажеСПараметром");
    assert_eq!(cell_text(&mut vm, ann2_p0, "Значение"), "Да");
    let ann2_p1 = table_row(&mut vm, ann2_params, 1);
    assert_eq!(cell_text(&mut vm, ann2_p1, "Имя"), "СПараметромБезЗначения");
    assert_eq!(
        cell(&mut vm, ann2_p1, "Значение").tag(),
        ValueTag::Undefined
    );
    let ann2_p2 = table_row(&mut vm, ann2_params, 2);
    assert_eq!(cell(&mut vm, ann2_p2, "Имя").tag(), ValueTag::Undefined);
    assert_eq!(
        cell_text(&mut vm, ann2_p2, "Значение"),
        "Значение без параметра"
    );

    let ann3_params = {
        let ann3 = table_row(&mut vm, annotations, 3);
        cell(&mut vm, ann3, "Параметры")
    };
    assert_eq!(table_count(&mut vm, ann3_params), 1);
    let ann3_p0 = table_row(&mut vm, ann3_params, 0);
    assert_eq!(cell_text(&mut vm, ann3_p0, "Имя"), "ДажеДважды");
    assert_eq!(cell(&mut vm, ann3_p0, "Значение").as_bool(), Some(true));

    let ann4_params = {
        let ann4 = table_row(&mut vm, annotations, 4);
        cell(&mut vm, ann4, "Параметры")
    };
    assert_eq!(type_label(&vm, ann4_params), "ТаблицаЗначений");
    assert_eq!(table_count(&mut vm, ann4_params), 0);

    let params_table = cell(&mut vm, method_row, "Параметры");
    assert_eq!(type_label(&vm, params_table), "ТаблицаЗначений");
    assert!(has_column(&mut vm, params_table, "Имя"));
    assert!(has_column(&mut vm, params_table, "Аннотации"));
    assert_eq!(table_count(&mut vm, params_table), 4);
    let param_rows: Vec<Value> = (0..4)
        .map(|index| table_row(&mut vm, params_table, index))
        .collect();
    assert_eq!(cell_text(&mut vm, param_rows[0], "Имя"), "Парам1");
    assert_eq!(cell_text(&mut vm, param_rows[1], "Имя"), "Парам2");
    assert_eq!(cell_text(&mut vm, param_rows[2], "Имя"), "Парам3");
    assert_eq!(cell_text(&mut vm, param_rows[3], "Имя"), "Парам4");

    let param1_annotations = cell(&mut vm, param_rows[0], "Аннотации");
    assert_eq!(
        annotation_names(&mut vm, param1_annotations),
        vec!["АннотацияДляПараметра"]
    );
    let param2_annotations = cell(&mut vm, param_rows[1], "Аннотации");
    assert_eq!(
        annotation_names(&mut vm, param2_annotations),
        vec![
            "АннотацияДляПараметра",
            "АннотацияДляПараметра1",
            "АннотацияДляПараметра2",
        ]
    );
    let param2_ann2_params = {
        let param2_ann2 = table_row(&mut vm, param2_annotations, 2);
        cell(&mut vm, param2_ann2, "Параметры")
    };
    assert_eq!(table_count(&mut vm, param2_ann2_params), 3);
    assert_eq!(
        cell_at(&mut vm, param2_ann2_params, 0, "Значение").as_int(),
        Some(3)
    );
    assert_eq!(
        cell_at(&mut vm, param2_ann2_params, 1, "Значение").as_int(),
        Some(4)
    );
    assert_eq!(
        cell_at(&mut vm, param2_ann2_params, 2, "Значение").as_int(),
        Some(-5)
    );
    assert_eq!(cell_table_count(&mut vm, param_rows[2], "Аннотации"), 0);
    assert_eq!(cell_table_count(&mut vm, param_rows[3], "Аннотации"), 0);

    let empty_row = find_row(&mut vm, table, "БезПараметров");
    assert_eq!(
        cell_type(&mut vm, empty_row, "Параметры"),
        "ТаблицаЗначений"
    );
    assert_eq!(cell_table_count(&mut vm, empty_row, "Параметры"), 0);
    let empty_params = cell(&mut vm, empty_row, "Параметры");
    assert!(has_column(&mut vm, empty_params, "Имя"));
    assert!(has_column(&mut vm, empty_params, "Аннотации"));
    assert_eq!(
        cell_type(&mut vm, empty_row, "Аннотации"),
        "ТаблицаЗначений"
    );
    assert_eq!(cell_table_count(&mut vm, empty_row, "Аннотации"), 0);
    let empty_annotations = cell(&mut vm, empty_row, "Аннотации");
    assert!(has_column(&mut vm, empty_annotations, "Имя"));
    assert!(has_column(&mut vm, empty_annotations, "Параметры"));
}

#[test]
fn reflector_properties_table_filters_exports_and_reflects_enum_values() {
    let files = [("main.os", ANNOTATED_MODULE)];
    let mut vm = build_vm(&files);

    let default_table = vm
        .call_export("main", "СвойстваПоУмолчанию", vec![])
        .expect("call СвойстваПоУмолчанию");
    assert_eq!(type_label(&vm, default_table), "ТаблицаЗначений");
    assert!(has_column(&mut vm, default_table, "Имя"));
    assert!(has_column(&mut vm, default_table, "Аннотации"));
    let default_names: Vec<String> = rows_by_name(&mut vm, default_table)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(default_names, vec!["Поле1", "Поле3"]);
    let field1 = find_row(&mut vm, default_table, "Поле1");
    assert_eq!(cell_table_count(&mut vm, field1, "Аннотации"), 0);
    let field3 = find_row(&mut vm, default_table, "Поле3");
    let field3_annotations = cell(&mut vm, field3, "Аннотации");
    assert_eq!(
        annotation_names(&mut vm, field3_annotations),
        vec!["АннотацияПервая", "Вторая"]
    );
    let field3_ann2 = table_row(&mut vm, field3_annotations, 1);
    let field3_ann2_params = cell(&mut vm, field3_ann2, "Параметры");
    assert_eq!(table_count(&mut vm, field3_ann2_params), 1);
    assert_eq!(cell_text_at(&mut vm, field3_ann2_params, 0, "Имя"), "Имя");
    assert_eq!(
        cell_text_at(&mut vm, field3_ann2_params, 0, "Значение"),
        "Значение"
    );

    let all_table = vm
        .call_export("main", "ВсеСвойства", vec![])
        .expect("call ВсеСвойства");
    let all_names: Vec<String> = rows_by_name(&mut vm, all_table)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(all_names, vec!["Поле1", "Поле2", "Поле3"]);
    let all_field2 = find_row(&mut vm, all_table, "Поле2");
    assert_eq!(cell_table_count(&mut vm, all_field2, "Аннотации"), 0);

    let enum_table = vm
        .call_export("main", "СвойстваПеречисления", vec![])
        .expect("call СвойстваПеречисления");
    assert_eq!(type_label(&vm, enum_table), "ТаблицаЗначений");
    assert!(has_column(&mut vm, enum_table, "Имя"));
    assert_eq!(table_count(&mut vm, enum_table), 2);
    let enum_names: Vec<String> = rows_by_name(&mut vm, enum_table)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(enum_names, vec!["Любой", "Неотрицательный"]);

    let eval_table = vm
        .call_export("main", "СвойстваЧерезВычислить", vec![])
        .expect("call СвойстваЧерезВычислить");
    assert_eq!(table_count(&mut vm, eval_table), 2);
    let eval_names: Vec<String> = rows_by_name(&mut vm, eval_table)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(eval_names, vec!["Любой", "Неотрицательный"]);
}

#[test]
fn reflector_reflects_annotations_of_loaded_string_script() {
    let files = [("main.os", STRING_LOAD_SOURCE)];
    let mut vm = build_vm(&files);

    let props = vm
        .call_export("main", "СвойстваИзСтроки", vec![])
        .expect("call СвойстваИзСтроки");
    assert_eq!(type_label(&vm, props), "ТаблицаЗначений");
    let prop_names: Vec<String> = rows_by_name(&mut vm, props)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(prop_names, vec!["Поле1", "Поле2", "Поле3"]);
    let prop0 = find_row(&mut vm, props, "Поле1");
    let prop0_annotations = cell(&mut vm, prop0, "Аннотации");
    assert_eq!(
        annotation_names(&mut vm, prop0_annotations),
        vec!["Аннотация1"]
    );
    let prop1 = find_row(&mut vm, props, "Поле2");
    let prop1_annotations = cell(&mut vm, prop1, "Аннотации");
    assert_eq!(
        annotation_names(&mut vm, prop1_annotations),
        vec!["Аннотация1"]
    );
    let prop2 = find_row(&mut vm, props, "Поле3");
    assert_eq!(cell_table_count(&mut vm, prop2, "Аннотации"), 0);

    let methods = vm
        .call_export("main", "МетодыИзСтроки", vec![])
        .expect("call МетодыИзСтроки");
    assert_eq!(type_label(&vm, methods), "ТаблицаЗначений");
    let method_names: Vec<String> = rows_by_name(&mut vm, methods)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(method_names, vec!["Метод1"]);
    let method = find_row(&mut vm, methods, "Метод1");
    let method_annotations = cell(&mut vm, method, "Аннотации");
    assert_eq!(
        annotation_names(&mut vm, method_annotations),
        vec!["АннотацияМетода"]
    );
    let method_params = cell(&mut vm, method, "Параметры");
    assert_eq!(table_count(&mut vm, method_params), 1);
    let method_param0 = table_row(&mut vm, method_params, 0);
    assert_eq!(cell_text(&mut vm, method_param0, "Имя"), "П");
    let method_param_annotations = cell(&mut vm, method_param0, "Аннотации");
    assert_eq!(
        annotation_names(&mut vm, method_param_annotations),
        vec!["АннотацияПараметра"]
    );
}

#[test]
fn reflector_reflects_annotations_of_loaded_script_file() {
    let files = [("main.os", FILE_LOAD_MAIN), ("lib.os", FILE_LOAD_LIB)];
    let (mut vm, dir) = build_vm_keep(&files);
    let props = vm.call_export("main", "Тест", vec![]);
    let _ = std::fs::remove_dir_all(&dir);
    let props = props.expect("call Тест");
    assert_eq!(type_label(&vm, props), "ТаблицаЗначений");
    assert_eq!(table_count(&mut vm, props), 1);
    let field = table_row(&mut vm, props, 0);
    assert_eq!(cell_text(&mut vm, field, "Имя"), "Поле1");
    let annotations = cell(&mut vm, field, "Аннотации");
    assert_eq!(annotation_names(&mut vm, annotations), vec!["Аннотация1"]);
}

#[test]
fn reflector_tables_survive_gc_stress() {
    let files = [("main.os", ANNOTATED_MODULE)];
    let mut vm = build_vm(&files);
    vm.runtime_mut().heap.set_gc_stress(true);

    let methods = vm
        .call_export("main", "ТаблицаМетодов", vec![])
        .expect("methods under GC stress");
    assert!(table_count(&mut vm, methods) >= 3);
    let method = find_row(&mut vm, methods, "АннотированныйМетод");
    assert_eq!(cell_text(&mut vm, method, "Имя"), "АннотированныйМетод");
    assert_eq!(cell(&mut vm, method, "Индекс").tag(), ValueTag::Int);
    assert_eq!(cell_table_count(&mut vm, method, "Параметры"), 4);
    let annotations = cell(&mut vm, method, "Аннотации");
    assert_eq!(table_count(&mut vm, annotations), 5);
    let columns = vm
        .runtime_mut()
        .member_get(methods, "Колонки")
        .expect("reflection columns");
    let name_column = vm
        .runtime_mut()
        .member_get(columns, "Имя")
        .expect("reflection column Имя");
    let name_type = vm
        .runtime_mut()
        .member_get(name_column, "ТипЗначения")
        .expect("reflection column type");
    assert_eq!(type_label(&vm, name_type), "ОписаниеТипов");

    let props = vm
        .call_export("main", "ВсеСвойства", vec![])
        .expect("properties under GC stress");
    let prop_names: Vec<String> = rows_by_name(&mut vm, props)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(prop_names, vec!["Поле1", "Поле2", "Поле3"]);
    let field = find_row(&mut vm, props, "Поле3");
    let field_annotations = cell(&mut vm, field, "Аннотации");
    assert_eq!(table_count(&mut vm, field_annotations), 2);

    let string_files = [("main.os", STRING_LOAD_SOURCE)];
    let mut string_vm = build_vm(&string_files);
    string_vm.runtime_mut().heap.set_gc_stress(true);
    let string_methods = string_vm
        .call_export("main", "МетодыИзСтроки", vec![])
        .expect("string-loaded methods under GC stress");
    assert_eq!(table_count(&mut string_vm, string_methods), 1);
    let method = find_row(&mut string_vm, string_methods, "Метод1");
    let method_annotations = cell(&mut string_vm, method, "Аннотации");
    assert_eq!(
        annotation_names(&mut string_vm, method_annotations),
        vec!["АннотацияМетода"]
    );
    let _ = values_equal(&string_vm.runtime().heap, method, method).unwrap();
}
