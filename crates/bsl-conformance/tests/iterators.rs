use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::{run_test_file, run_test_file_with_gc_stress};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_conformance_iterators_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write_script(dir: &Path, name: &str, content: &str) {
    fs::write(dir.join(name), content).unwrap();
}

const ITERATOR_FIXTURE: &str = r#"Перем Счётчик;
Перем Коллекция;
Перем Размер;

Процедура ПриСозданииОбъекта(пКоллекция)
    Коллекция = пКоллекция;
    Счётчик = 0;
    Размер = Коллекция.Количество();
КонецПроцедуры

Функция Следующий()
    Если Счётчик < Размер Тогда
        Счётчик = Счётчик + 1;
        Возврат Истина;
    Иначе
        Возврат Ложь;
    КонецЕсли;
КонецФункции

Функция ТекущийЭлемент()
    Возврат Коллекция.Получить(Счётчик);
КонецФункции
"#;

const COLLECTION_FIXTURE: &str = r#"#Обходимое

Функция ПолучитьИтератор()
    Возврат Новый ИтераторКоллекции(ЭтотОбъект);
КонецФункции

Функция Количество() Экспорт
    Возврат 4;
КонецФункции

Функция Получить(Индекс) Экспорт
    Возврат Индекс * 10;
КонецФункции
"#;

const ANNOTATED_ITERATOR_FIXTURE: &str = r#"Перем Счётчик;
Перем Коллекция;
Перем Размер;

&Итератор
Процедура ПриСозданииОбъекта(пКоллекция)
    Коллекция = пКоллекция;
    Счётчик = 0;
    Размер = Коллекция.Количество();
КонецПроцедуры

Функция Следующий()
    Если Счётчик < Размер Тогда
        Счётчик = Счётчик + 1;
        Возврат Истина;
    Иначе
        Возврат Ложь;
    КонецЕсли;
КонецФункции

Функция ТекущийЭлемент()
    Возврат Коллекция.Получить(Счётчик);
КонецФункции
"#;

const COLLECTION_METHOD_FIXTURE: &str = r#"&Обходимое
Процедура ПриСозданииОбъекта()
КонецПроцедуры

Функция ПолучитьИтератор()
    Возврат Новый АннотированныйИтератор(ЭтотОбъект);
КонецФункции

Функция Количество() Экспорт
    Возврат 3;
КонецФункции

Функция Получить(Индекс) Экспорт
    Возврат Индекс * 2;
КонецФункции
"#;

const MAIN_FIXTURE: &str = r##"#Использовать asserts

Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестКоллекцияСДирективой");
    ВсеТесты.Добавить("ТестКоллекцияСАннотациями");
    ВсеТесты.Добавить("ТестПроверкаКодаСОшибкой");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестКоллекцияСДирективой() Экспорт
    Каталог = ТекущийСценарий().Каталог;
    ПодключитьСценарий(ОбъединитьПути(Каталог, "iterator.os"), "ИтераторКоллекции");
    ПодключитьСценарий(ОбъединитьПути(Каталог, "collection.os"), "Коллекция");
    Коллекция = Новый Коллекция;
    Сумма = 0;
    Индекс = 1;
    Для Каждого Элемент Из Коллекция Цикл
        юТест.ПроверитьРавенство(Элемент, Индекс * 10);
        Сумма = Сумма + Элемент;
        Индекс = Индекс + 1;
    КонецЦикла;
    юТест.ПроверитьРавенство(Индекс, 5);
    юТест.ПроверитьРавенство(Сумма, 100);
КонецПроцедуры

Процедура ТестКоллекцияСАннотациями() Экспорт
    Каталог = ТекущийСценарий().Каталог;
    ПодключитьСценарий(ОбъединитьПути(Каталог, "collection_method_style.os"), "КоллекцияМетод");
    ПодключитьСценарий(ОбъединитьПути(Каталог, "annotated_iterator.os"), "АннотированныйИтератор");
    К = Новый КоллекцияМетод;
    Сумма = 0;
    Индекс = 1;
    Для Каждого Элемент Из К Цикл
        юТест.ПроверитьРавенство(Элемент, Индекс * 2);
        Сумма = Сумма + Элемент;
        Индекс = Индекс + 1;
    КонецЦикла;
    юТест.ПроверитьРавенство(Индекс, 4);
    юТест.ПроверитьРавенство(Сумма, 12);
КонецПроцедуры

Процедура ТестПроверкаКодаСОшибкой() Экспорт
    Скрипт = "#Итератор
    |Процедура Привет() КонецПроцедуры";
    юТест.ПроверитьКодСОшибкой(Скрипт, "Обязательный метод Следующий отсутствует");
КонецПроцедуры
"##;

fn write_iterators_fixture(name: &str) -> (PathBuf, PathBuf) {
    let dir = temp_dir(name);
    write_script(&dir, "iterator.os", ITERATOR_FIXTURE);
    write_script(&dir, "collection.os", COLLECTION_FIXTURE);
    write_script(&dir, "annotated_iterator.os", ANNOTATED_ITERATOR_FIXTURE);
    write_script(
        &dir,
        "collection_method_style.os",
        COLLECTION_METHOD_FIXTURE,
    );
    write_script(&dir, "main.os", MAIN_FIXTURE);
    let main = dir.join("main.os");
    (main, dir)
}

#[test]
fn custom_iterators_and_iterator_directive_validation_pass() {
    let (main, dir) = write_iterators_fixture("custom");
    let report = run_test_file(&main).unwrap_or_else(|error| panic!("run failed: {error}"));
    assert_eq!(report.total_tests, 3, "report: {report:?}");
    assert_eq!(report.passed_tests, 3, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.checks >= 10, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn custom_iterators_survive_gc_stress() {
    let (main, dir) = write_iterators_fixture("gc_stress");
    let report =
        run_test_file_with_gc_stress(&main).unwrap_or_else(|error| panic!("run failed: {error}"));
    assert_eq!(report.total_tests, 3, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}
