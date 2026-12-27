use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::{run_test_file, run_test_file_with_gc_stress, TestReport};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_asserts_compat_{name}_{}_{id}",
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

fn run_script(name: &str, content: &str) -> (TestReport, PathBuf) {
    let dir = temp_dir(name);
    let path = write_script(&dir, &format!("{name}.os"), content);
    let report = run_test_file(&path).expect("run_test_file should succeed");
    (report, dir)
}

const PASSING_ASSERTS: &str = r#"#Использовать asserts

Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестОжидаемПроходит");
    ВсеТесты.Добавить("ТестПроверитьТип");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестОжидаемПроходит() Экспорт
    юТест.ПодробныеОписанияОшибок(Истина);
    Ожидаем.Что(1 + 1, "сумма").Равно(2);
    Ожидаем.Что(ТипЗнч(1)).Равно(Тип("Число"));
    Ожидаем.Что(Истина).ЭтоИстина();
    Ожидаем.Что(Ложь).ЭтоЛожь();
    Ожидаем.Что("Привет").Содержит("рив");
    Массив = Новый Массив;
    Массив.Добавить("а");
    Массив.Добавить("б");
    Ожидаем.Что(Массив).Содержит("б");
    Ожидаем.Что("Привет").ИмеетДлину(6);
    Ожидаем.Что(5).БольшеИлиРавно(5);
    Ожидаем.Что(1 = 1, "равенство").ЭтоИстина();
    Ожидаем.Что("значение").Существует();
    юТест.ТестПройден();
КонецПроцедуры

Процедура ТестПроверитьТип() Экспорт
    юТест.ПроверитьТип(1, Тип("Число"));
    юТест.ПроверитьТип("x", "String");
    юТест.ПроверитьТип(Истина, "Булево");
КонецПроцедуры
"#;

#[test]
fn asserts_module_resolves_and_fluent_assertions_pass() {
    let (report, dir) = run_script("passing_asserts", PASSING_ASSERTS);
    assert_eq!(report.total_tests, 2);
    assert_eq!(report.passed_tests, 2);
    assert_eq!(report.failed_tests, 0);
    assert_eq!(report.checks, 13, "report: {report:?}");
    assert!(
        report.failures.is_empty(),
        "failures: {:?}",
        report.failures
    );
    assert!(report.ok());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn failed_fluent_assertion_is_reported_with_message() {
    let script = r#"#Использовать asserts

Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПровал");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестПровал() Экспорт
    Ожидаем.Что(1, "значение").Равно(2);
КонецПроцедуры
"#;
    let (report, dir) = run_script("failed_asserts", script);
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 1);
    assert_eq!(report.checks, 1);
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 1, "failures: {:?}", report.failures);
    assert_eq!(report.failures[0].test, "ТестПровал");
    assert!(
        report.failures[0].message.contains("значение"),
        "message: {}",
        report.failures[0].message
    );
    assert!(
        report.failures[0].message.contains('1') && report.failures[0].message.contains('2'),
        "message: {}",
        report.failures[0].message
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fluent_assertions_of_boolean_and_existence_failures_are_reported() {
    let script = r#"#Использовать asserts

Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестЛожныеОжидания");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестЛожныеОжидания() Экспорт
    Ожидаем.Что(Ложь).ЭтоИстина();
    Ожидаем.Что(Истина).ЭтоЛожь();
    Ожидаем.Что(Неопределено).Существует();
    Ожидаем.Что("Привет").Содержит("нет");
    Ожидаем.Что("Привет").ИмеетДлину(2);
    Ожидаем.Что(4).БольшеИлиРавно(5);
КонецПроцедуры
"#;
    let (report, dir) = run_script("failed_fluent", script);
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.failed_tests, 1);
    assert_eq!(report.checks, 6);
    assert_eq!(report.failures.len(), 6, "failures: {:?}", report.failures);
    assert!(report
        .failures
        .iter()
        .all(|f| f.test == "ТестЛожныеОжидания"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_failed_and_check_type_failures_are_reported() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестРучнойПровал");
    ВсеТесты.Добавить("ТестНеверныйТип");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестРучнойПровал() Экспорт
    юТест.ТестПровален("ручной провал");
КонецПроцедуры

Процедура ТестНеверныйТип() Экспорт
    юТест.ПроверитьТип(1, "Строка");
КонецПроцедуры
"#;
    let (report, dir) = run_script("harness_additions", script);
    assert_eq!(report.total_tests, 2);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 2);
    assert_eq!(report.failures.len(), 2, "failures: {:?}", report.failures);
    assert_eq!(report.failures[0].test, "ТестРучнойПровал");
    assert!(report.failures[0].message.contains("ручной провал"));
    assert_eq!(report.failures[1].test, "ТестНеверныйТип");
    assert!(
        report.failures[1].message.contains("Строка")
            && report.failures[1].message.contains("Число"),
        "message: {}",
        report.failures[1].message
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn negated_fluent_assertions_pass_when_positive_check_would_fail() {
    let script = r#"#Использовать asserts

Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестОтрицания");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестОтрицания() Экспорт
    Ожидаем.Что("Привет").Не_().Содержит("нет");
    Ожидаем.Что(1).Не_().Равно(2);
    Ожидаем.Что(Ложь).Не_().ЭтоИстина();
    Ожидаем.Что(Истина).Не_().ЭтоЛожь();
    Ожидаем.Что("Привет").Не_().ИмеетДлину(2);
    Ожидаем.Что(4).Не_().БольшеИлиРавно(5);
    Ожидаем.Что(Неопределено).Не_().Существует();
    Массив = Новый Массив;
    Массив.Добавить("а");
    Ожидаем.Что(Массив).Не_().Содержит("б");
КонецПроцедуры
"#;
    let (report, dir) = run_script("negated_asserts_pass", script);
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 1);
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert_eq!(report.checks, 8, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn negated_fluent_assertions_fail_when_positive_check_would_pass() {
    let script = r#"#Использовать asserts

Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестОтрицанияПровал");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестОтрицанияПровал() Экспорт
    Ожидаем.Что("Привет").Не_().Содержит("рив");
    Ожидаем.Что(1).Не_().Равно(1);
    Ожидаем.Что(Истина).Не_().ЭтоИстина();
    Ожидаем.Что(Ложь).Не_().ЭтоЛожь();
    Ожидаем.Что("Привет").Не_().ИмеетДлину(6);
    Ожидаем.Что(5).Не_().БольшеИлиРавно(5);
    Ожидаем.Что(1).Не_().Существует();
КонецПроцедуры
"#;
    let (report, dir) = run_script("negated_asserts_fail", script);
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 1);
    assert_eq!(report.checks, 7);
    assert_eq!(report.failures.len(), 7, "failures: {:?}", report.failures);
    assert!(report
        .failures
        .iter()
        .all(|failure| failure.test == "ТестОтрицанияПровал"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn negated_assertions_keep_value_rooted_under_gc_stress() {
    let script = r#"#Использовать asserts

Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестОтрицаниеСборкаМусора");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестОтрицаниеСборкаМусора() Экспорт
    Для Инд = 1 По 30 Цикл
        Значение = "строка-" + Инд;
        Ожидаем.Что(Значение, "значение сохраняется").Не_().Равно("нет-" + Инд);
        Ожидаем.Что(Значение).Не_().Содержит("отсутствует");
    КонецЦикла;
КонецПроцедуры
"#;
    let dir = temp_dir("negated_gc_stress");
    let path = write_script(&dir, "negated_gc_stress.os", script);
    let report = run_test_file_with_gc_stress(&path).expect("run_test_file_with_gc_stress");
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert_eq!(report.checks, 60, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn assertions_survive_gc_stress() {
    let script = r#"#Использовать asserts

Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестСборкаМусора");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестСборкаМусора() Экспорт
    Для Инд = 1 По 30 Цикл
        Значение = "строка-" + Инд;
        Ожидаем.Что(Значение, "значение сохраняется").Равно(Значение);
        Массив = Новый Массив;
        Массив.Добавить(Значение);
        Ожидаем.Что(Массив).Содержит(Значение);
        Ожидаем.Что(Массив).ИмеетДлину(1);
    КонецЦикла;
КонецПроцедуры
"#;
    let dir = temp_dir("gc_stress");
    let path = write_script(&dir, "gc_stress.os", script);
    let report = run_test_file_with_gc_stress(&path).expect("run_test_file_with_gc_stress");
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 1);
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert_eq!(report.checks, 90, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}
