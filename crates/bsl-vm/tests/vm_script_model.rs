mod common;

use std::fs;

use bsl_runtime::{type_name, value_to_string, HeapObject};
use bsl_vm::VmError;

use common::build_vm_keep;

const CLASS_SOURCE: &str = r#"Перем Поле Экспорт;
Перем Скрытое;

Процедура ПриСозданииОбъекта(Нач)
    Поле = Нач;
    Скрытое = Нач * 2;
КонецПроцедуры

Функция Значение() Экспорт
    Возврат Поле + Скрытое + Удвоить(1);
КонецФункции

Функция Удвоить(Х)
    Возврат Х * 2;
КонецФункции

Функция ЭтоЯ(Другой) Экспорт
    Возврат ЭтотОбъект = Другой;
КонецФункции
"#;

const DEFAULTS_SOURCE: &str = r#"Перем Первый Экспорт;
Перем Второй Экспорт;

Процедура ПриСозданииОбъекта(А = "по умолчанию", Б)
    Первый = А;
    Второй = Б;
КонецПроцедуры
"#;

const NO_CONSTRUCTOR_SOURCE: &str = r#"Функция Значение() Экспорт
    Возврат 5;
КонецФункции
"#;

const MAGIC_SOURCE: &str = r#"Перем Представление Экспорт;

Процедура ОбработкаПолученияПредставления(Строка, СтандартнаяОбработка)
    Если Представление = Неопределено Тогда
        Возврат;
    КонецЕсли;
    СтандартнаяОбработка = Ложь;
    Строка = Представление;
КонецПроцедуры
"#;

const LOADED_SOURCE: &str = r#"Функция Семь() Экспорт
    Возврат 7;
КонецФункции
"#;

const IMPORT_LIB_SOURCE: &str = r#"Перем Значение Экспорт;

Функция ПлюсОдин(Знач А) Экспорт
    Возврат А + 1;
КонецФункции

Процедура Установить(Знач А) Экспорт
    Значение = А;
КонецПроцедуры

Функция ЗагрузитьДополнительный() Экспорт
    С = ЗагрузитьСценарий("extra.os");
    Возврат С.Значение();
КонецФункции
"#;

const IMPORT_CLASS_SOURCE: &str = r#"#Использовать lib

Перем Поле Экспорт;

Процедура ПриСозданииОбъекта(Нач)
    Поле = Нач;
КонецПроцедуры

Функция ЗначениеПоУмолчанию() Экспорт
    Если lib.Значение = Неопределено Тогда
        Возврат "нет значения";
    Иначе
        Возврат "значение";
    КонецЕсли;
КонецФункции

Функция ПрямойВызов() Экспорт
    Возврат lib.ПлюсОдин(Поле);
КонецФункции

Функция ПрямаяПеременная() Экспорт
    lib.Установить(41);
    Возврат lib.Значение;
КонецФункции

Функция ЧерезМодуль() Экспорт
    М = lib;
    М.Установить(7);
    Возврат М.ПлюсОдин(2) + М.Значение;
КонецФункции

Функция ЧерезМетод() Экспорт
    С = Новый Структура;
    С.Вставить("Функция", lib.ПлюсОдин);
    Возврат С.Функция(9);
КонецФункции

Функция ТекущееЗначение() Экспорт
    Возврат lib.Значение;
КонецФункции
"#;

const IMPORT_LOADER_SOURCE: &str = r#"#Использовать lib

Функция Ответ() Экспорт
    lib.Установить(30);
    М = lib;
    Возврат lib.Значение + М.ПлюсОдин(10);
КонецФункции

Функция СДополнительным() Экспорт
    lib.Установить(30);
    Возврат lib.Значение + lib.ЗагрузитьДополнительный();
КонецФункции
"#;

const EXTRA_SOURCE: &str = r#"Функция Значение() Экспорт
    Возврат 99;
КонецФункции
"#;

const MAIN_SOURCE: &str = r#"Функция ТестСозданиеИПоля() Экспорт
    ПодключитьСценарий("class.os", "Класс");
    О = Новый Класс(3);
    О.Поле = О.Поле + 1;
    Возврат О.Поле;
КонецФункции

Функция ТестМетодыИЭтоЯ() Экспорт
    ПодключитьСценарий("class.os", "Класс");
    О = Новый Класс(3);
    Если О.ЭтоЯ(О) И Не О.ЭтоЯ(Новый Класс(1)) Тогда
        Возврат О.Значение();
    Иначе
        Возврат -1;
    КонецЕсли;
КонецФункции

Функция ТестПоляПоСсылке() Экспорт
    ПодключитьСценарий("class.os", "Класс");
    О = Новый Класс(7);
    ИзменитьПоле(О.Поле);
    Возврат О.Поле;
КонецФункции

Процедура ИзменитьПоле(Х)
    Х = 100;
КонецПроцедуры

Функция ТестПоУмолчанию() Экспорт
    ПодключитьСценарий("defaults.os", "ПоУмолчанию");
    О = Новый ПоУмолчанию(, 23);
    Возврат О.Первый + ":" + О.Второй;
КонецФункции

Функция ТестНетКонструктора() Экспорт
    ПодключитьСценарий("noctor.os", "БезКонструктора");
    О = Новый БезКонструктора;
    Возврат О.Значение();
КонецФункции

Функция ТестОшибкаМалоПараметров() Экспорт
    ПодключитьСценарий("class.os", "Класс");
    Попытка
        О = Новый Класс();
        Возврат "нет ошибки";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции

Функция ТестОшибкаМногоПараметров() Экспорт
    ПодключитьСценарий("class.os", "Класс");
    Попытка
        О = Новый Класс(1, 2, 3);
        Возврат "нет ошибки";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции

Функция ТестОшибкаНетКонструктора() Экспорт
    ПодключитьСценарий("noctor.os", "БезКонструктора");
    Попытка
        О = Новый БезКонструктора(1);
        Возврат "нет ошибки";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции

Функция ТестСкрытыеЧлены() Экспорт
    ПодключитьСценарий("class.os", "Класс");
    О = Новый Класс(1);
    Сообщение1 = "";
    Сообщение2 = "";
    Попытка
        Х = О.Скрытое;
    Исключение
        Сообщение1 = ОписаниеОшибки();
    КонецПопытки;
    Попытка
        Х = О.Удвоить(1);
    Исключение
        Сообщение2 = ОписаниеОшибки();
    КонецПопытки;
    Возврат Сообщение1 + "|" + Сообщение2;
КонецФункции

Функция ТестПредставление() Экспорт
    ПодключитьСценарий("magic.os", "Магия");
    О = Новый Магия;
    Первое = Строка(О);
    Второе = "> " + О;
    О.Представление = "спец";
    Третье = Строка(О);
    Четвертое = О + " <";
    Возврат Первое + "|" + Второе + "|" + Третье + "|" + Четвертое;
КонецФункции

Функция ТестДинамическийИменованный() Экспорт
    ПодключитьСценарий("class.os", "Класс");
    О = Новый ("Класс")(5);
    Возврат О.Поле;
КонецФункции

Функция ТестСценарийИзСтроки() Экспорт
    С = ЗагрузитьСценарийИзСтроки("Перем Значение Экспорт;
    |Функция Ответ() Экспорт
    |    Возврат 42;
    |КонецФункции");
    Возврат С.Ответ();
КонецФункции

Функция ТестСценарийИзФайла() Экспорт
    С = ЗагрузитьСценарий("loaded.os");
    Возврат С.Семь();
КонецФункции

Функция ТестОбъект() Экспорт
    ПодключитьСценарий("class.os", "Класс");
    Возврат Новый Класс(1);
КонецФункции

Функция ТестЗагруженныйСценарий() Экспорт
    Возврат ЗагрузитьСценарий("loaded.os");
КонецФункции

Функция ТестТекущийСценарийИПути() Экспорт
    Текущий = ТекущийСценарий();
    Файл = Новый Файл(Текущий.Источник);
    Возврат Текущий.Имя + ":" + Файл.Имя + ":" + Файл.Расширение;
КонецФункции

Функция ТестНеизвестныйТип() Экспорт
    Попытка
        О = Новый НесуществующийТип;
        Возврат "нет ошибки";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции

Функция ТестИмпортВДинамическихМодулях() Экспорт
    ПодключитьСценарий("import_class.os", "Класс");
    О = Новый Класс(5);
    Часть1 = О.ЗначениеПоУмолчанию() + "|" + О.ПрямойВызов() + "|" + О.ПрямаяПеременная()
        + "|" + О.ЧерезМодуль() + "|" + О.ЧерезМетод();
    С = ЗагрузитьСценарий("import_loader.os");
    Часть2 = "" + С.Ответ() + "|" + С.СДополнительным();
    Возврат Часть1 + "|" + Часть2 + "|" + О.ЗначениеПоУмолчанию() + "|" + О.ТекущееЗначение();
КонецФункции
"#;

fn build_script_vm() -> (bsl_vm::Vm, std::path::PathBuf) {
    build_vm_keep(&[
        ("main.os", MAIN_SOURCE),
        ("class.os", CLASS_SOURCE),
        ("defaults.os", DEFAULTS_SOURCE),
        ("noctor.os", NO_CONSTRUCTOR_SOURCE),
        ("magic.os", MAGIC_SOURCE),
        ("loaded.os", LOADED_SOURCE),
        ("lib.os", IMPORT_LIB_SOURCE),
        ("import_class.os", IMPORT_CLASS_SOURCE),
        ("import_loader.os", IMPORT_LOADER_SOURCE),
        ("extra.os", EXTRA_SOURCE),
    ])
}

#[test]
fn script_class_fields_constructors_and_this_work() {
    let (mut vm, dir) = build_script_vm();

    let field = vm
        .call_export("main", "ТестСозданиеИПоля", vec![])
        .expect("field test");
    assert_eq!(field.as_int(), Some(4));

    let methods = vm
        .call_export("main", "ТестМетодыИЭтоЯ", vec![])
        .expect("methods test");
    assert_eq!(methods.as_int(), Some(11));

    let by_ref = vm
        .call_export("main", "ТестПоляПоСсылке", vec![])
        .expect("by-ref field");
    assert_eq!(by_ref.as_int(), Some(100));

    let defaults = vm
        .call_export("main", "ТестПоУмолчанию", vec![])
        .expect("defaults test");
    assert_eq!(
        value_to_string(&vm.runtime().heap, defaults).unwrap(),
        "по умолчанию:23"
    );

    let no_ctor = vm
        .call_export("main", "ТестНетКонструктора", vec![])
        .expect("no constructor test");
    assert_eq!(no_ctor.as_int(), Some(5));

    let too_few = vm
        .call_export("main", "ТестОшибкаМалоПараметров", vec![])
        .expect("too few args");
    let too_few = value_to_string(&vm.runtime().heap, too_few).unwrap();
    assert!(
        too_few.contains(
            "Недостаточно фактических параметров: необходимых параметров: 1, передано параметров 0"
        ),
        "unexpected message: {too_few}"
    );

    let too_many = vm
        .call_export("main", "ТестОшибкаМногоПараметров", vec![])
        .expect("too many args");
    let too_many = value_to_string(&vm.runtime().heap, too_many).unwrap();
    assert!(
        too_many.contains(
            "Слишком много фактических параметров: необходимых параметров: 1, передано параметров 3"
        ),
        "unexpected message: {too_many}"
    );

    let no_ctor_error = vm
        .call_export("main", "ТестОшибкаНетКонструктора", vec![])
        .expect("missing constructor");
    let no_ctor_error = value_to_string(&vm.runtime().heap, no_ctor_error).unwrap();
    assert!(
        no_ctor_error.contains("Конструктор не определен"),
        "unexpected message: {no_ctor_error}"
    );

    let hidden = vm
        .call_export("main", "ТестСкрытыеЧлены", vec![])
        .expect("hidden members");
    let hidden = value_to_string(&vm.runtime().heap, hidden).unwrap();
    let parts: Vec<&str> = hidden.split('|').collect();
    assert_eq!(parts.len(), 2, "hidden messages: {hidden}");
    assert!(
        parts
            .iter()
            .all(|part| part.contains("Метод объекта не обнаружен")),
        "unexpected messages: {hidden}"
    );

    let representation = vm
        .call_export("main", "ТестПредставление", vec![])
        .expect("representation test");
    assert_eq!(
        value_to_string(&vm.runtime().heap, representation).unwrap(),
        "Магия|> Магия|спец|спец <"
    );

    let named = vm
        .call_export("main", "ТестДинамическийИменованный", vec![])
        .expect("dynamic named type");
    assert_eq!(named.as_int(), Some(5));

    let current = vm
        .call_export("main", "ТестТекущийСценарийИПути", vec![])
        .expect("current script and file");
    assert_eq!(
        value_to_string(&vm.runtime().heap, current).unwrap(),
        "main.os:main.os:.os"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dynamic_source_and_file_loading_work_and_failures_are_bsl_errors() {
    let (mut vm, dir) = build_script_vm();

    let from_source = vm
        .call_export("main", "ТестСценарийИзСтроки", vec![])
        .expect("source script");
    assert_eq!(from_source.as_int(), Some(42));

    let from_file = vm
        .call_export("main", "ТестСценарийИзФайла", vec![])
        .expect("file script");
    assert_eq!(from_file.as_int(), Some(7));

    let unknown = vm
        .call_export("main", "ТестНеизвестныйТип", vec![])
        .expect("unknown type error text");
    let unknown_text = value_to_string(&vm.runtime().heap, unknown).unwrap();
    assert!(
        unknown_text.contains("Неизвестный тип"),
        "unexpected message: {unknown_text}"
    );
    assert!(!unknown_text.contains("NullReferenceException"));

    let error = vm
        .call_export("main", "НетТакойФункции", vec![])
        .expect_err("missing export should fail");
    assert!(matches!(error, VmError::UnknownExport { .. }), "{error:?}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dynamic_imports_remap_module_ids_and_wire_paths() {
    let (mut vm, dir) = build_script_vm();

    let text = vm
        .call_export("main", "ТестИмпортВДинамическихМодулях", vec![])
        .expect("dynamic imports");
    let text = value_to_string(&vm.runtime().heap, text).unwrap();
    assert_eq!(
        text, "нет значения|6|41|10|10|41|129|значение|7",
        "unexpected dynamic import result"
    );

    // Each dynamic load appended an independent copy of the imported module:
    // class unit (lib + class), loader unit (lib + loader), nested extra unit.
    assert_eq!(vm.program().module_by_name("main"), Some(0));
    for (id, name, file) in [
        (1u32, "lib", "lib.os"),
        (2, "import_class", "import_class.os"),
        (3, "lib", "lib.os"),
        (4, "import_loader", "import_loader.os"),
        (5, "extra", "extra.os"),
    ] {
        let module = vm.program().module(id).expect("appended dynamic module");
        assert_eq!(module.id, id);
        assert_eq!(module.name, name);
        assert!(
            vm.program()
                .module_path(id)
                .expect("module path")
                .ends_with(file),
            "module {id} path should end with {file}"
        );
    }
    assert!(
        vm.program().module(6).is_none(),
        "only six modules expected"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn script_instances_and_loaded_scripts_expose_expected_types() {
    let (mut vm, dir) = build_script_vm();
    let instance = vm
        .call_export("main", "ТестОбъект", vec![])
        .expect("script instance");
    assert_eq!(type_name(&vm.runtime().heap, instance), "Класс");
    assert_eq!(
        value_to_string(&vm.runtime().heap, instance).unwrap(),
        "Класс"
    );
    match vm
        .runtime()
        .heap
        .get(instance.as_obj().expect("object handle"))
        .expect("instance object")
    {
        HeapObject::ScriptInstance {
            type_name, fields, ..
        } => {
            assert_eq!(type_name, "Класс");
            assert!(fields.is_some(), "new instance owns its fields");
        }
        other => panic!("expected ScriptInstance, got {other:?}"),
    }

    let script = vm
        .call_export("main", "ТестЗагруженныйСценарий", vec![])
        .expect("loaded script");
    assert_eq!(type_name(&vm.runtime().heap, script), "Сценарий");
    assert_eq!(
        value_to_string(&vm.runtime().heap, script).unwrap(),
        "Сценарий"
    );
    match vm
        .runtime()
        .heap
        .get(script.as_obj().expect("object handle"))
        .expect("script instance")
    {
        HeapObject::ScriptInstance {
            type_name, fields, ..
        } => {
            assert_eq!(type_name, "Сценарий");
            assert!(fields.is_some(), "loaded script has its own field storage");
        }
        other => panic!("expected ScriptInstance, got {other:?}"),
    }

    let _ = fs::remove_dir_all(&dir);
}
