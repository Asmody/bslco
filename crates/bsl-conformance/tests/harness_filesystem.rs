use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::run_test_file;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslc_harness_filesystem_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write_script(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

#[test]
fn harness_temp_file_methods_track_create_and_delete_paths() {
    let script = r#"Перем юТест;
Перем ВремФайл;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестВременныйФайл");
    ВсеТесты.Добавить("ТестУдалениеКогдаНичегоНет");
    ВсеТесты.Добавить("ТестНесколькихФайлов");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестВременныйФайл() Экспорт
    ВремФайл = юТест.ИмяВременногоФайла("txt");
    юТест.Проверить(ЗначениеЗаполнено(ВремФайл));
    юТест.Проверить(Не (Новый Файл(ВремФайл)).Существует());
    Запись = Новый ЗаписьТекста(ВремФайл);
    Запись.ЗаписатьСтроку("данные");
    Запись.Закрыть();
    юТест.Проверить((Новый Файл(ВремФайл)).Существует());
    юТест.УдалитьВременныеФайлы();
    юТест.Проверить(Не (Новый Файл(ВремФайл)).Существует());
КонецПроцедуры

Процедура ТестУдалениеКогдаНичегоНет() Экспорт
    юТест.УдалитьВременныеФайлы();
КонецПроцедуры

Процедура ТестНесколькихФайлов() Экспорт
    Первый = юТест.ИмяВременногоФайла();
    Второй = юТест.ИмяВременногоФайла("dat");
    юТест.Проверить(Первый <> Второй);
    Запись = Новый ЗаписьТекста(Первый);
    Запись.Закрыть();
    Каталог = Второй;
    СоздатьКаталог(Каталог);
    юТест.УдалитьВременныеФайлы();
    юТест.Проверить(Не (Новый Файл(Первый)).Существует());
    юТест.Проверить(Не (Новый Файл(Второй)).Существует());
    юТест.УдалитьВременныеФайлы();
КонецПроцедуры
"#;
    let dir = temp_dir("temp_methods");
    let path = write_script(&dir, "main.os", script);
    let report = run_test_file(&path).expect("run temp harness script");
    assert_eq!(report.total_tests, 3, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    assert!(report.checks >= 6, "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn harness_numeric_and_date_comparison_assertions_pass() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестСравнения");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестСравнения() Экспорт
    юТест.ПроверитьБольше(5, 3);
    юТест.ПроверитьМеньше(3, 5);
    юТест.ПроверитьБольшеИлиРавно(5, 5);
    юТест.ПроверитьМеньшеИлиРавно(5, 5);
    юТест.ПроверитьБольшеИлиРавно(6, 5);
    юТест.ПроверитьМеньшеИлиРавно(4, 5);
    Сейчас = ТекущаяДата();
    юТест.ПроверитьБольше(Сейчас, Сейчас - 10);
    юТест.ПроверитьМеньше(Сейчас - 10, Сейчас);
    юТест.ПроверитьБольшеИлиРавно(Сейчас, Сейчас - 10);
    юТест.ПроверитьМеньшеИлиРавно(Сейчас - 10, Сейчас);
КонецПроцедуры
"#;
    let dir = temp_dir("comparisons_pass");
    let path = write_script(&dir, "main.os", script);
    let report = run_test_file(&path).expect("run comparison script");
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert_eq!(report.checks, 10, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn harness_comparison_assertions_report_failures_with_comments() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПровалы");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестПровалы() Экспорт
    юТест.ПроверитьБольше(1, 2, "больше");
    юТест.ПроверитьМеньше(2, 1, "меньше");
    юТест.ПроверитьБольшеИлиРавно(1, 2, "больше-или-равно");
    юТест.ПроверитьМеньшеИлиРавно(2, 1, "меньше-или-равно");
КонецПроцедуры
"#;
    let dir = temp_dir("comparisons_fail");
    let path = write_script(&dir, "main.os", script);
    let report = run_test_file(&path).expect("run failing comparison script");
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.failed_tests, 1, "report: {report:?}");
    assert_eq!(report.checks, 4, "report: {report:?}");
    assert_eq!(report.failures.len(), 4, "report: {report:?}");
    for (index, needle) in ["больше", "меньше", "больше-или-равно", "меньше-или-равно"]
        .iter()
        .enumerate()
    {
        assert!(
            report.failures[index].message.contains(needle),
            "failure {index}: {}",
            report.failures[index].message
        );
    }
    let _ = fs::remove_dir_all(&dir);
}
