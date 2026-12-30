use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::{run_test_file, RunError, TestReport};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_conformance_harness_{name}_{}_{id}",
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

const PASSING: &str = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПростой");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестПростой() Экспорт
    юТест.ПроверитьРавенство(1 + 1, 2);
КонецПроцедуры
"#;

#[test]
fn passing_test_file_reports_one_test_and_checks() {
    let (report, dir) = run_script("passing", PASSING);
    assert_eq!(report.module, "passing");
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 1);
    assert_eq!(report.failed_tests, 0);
    assert_eq!(report.checks, 1);
    assert!(
        report.failures.is_empty(),
        "failures: {:?}",
        report.failures
    );
    assert!(report.ok());
    assert_eq!(report.file, dir.join("passing.os"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn all_harness_assertion_methods_pass_on_truthy_checks() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестМетоды");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестМетоды() Экспорт
    юТест.Проверить(Истина);
    юТест.ПроверитьИстину(1);
    юТест.ПроверитьЛожь(0);
    юТест.ПроверитьНеравенство(1, 2);
КонецПроцедуры
"#;
    let (report, dir) = run_script("methods", script);
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 1);
    assert_eq!(report.failed_tests, 0);
    assert_eq!(report.checks, 4);
    assert!(report.ok());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn failing_assertion_reports_test_name_and_message() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПровал");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестПровал() Экспорт
    юТест.ПроверитьРавенство(1, 2, "сообщение");
КонецПроцедуры
"#;
    let (report, dir) = run_script("assertion_fail", script);
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 1);
    assert_eq!(report.checks, 1);
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 1, "failures: {:?}", report.failures);
    assert_eq!(report.failures[0].test, "ТестПровал");
    assert_eq!(
        report.failures[0].message,
        "сообщение: ожидалось '1', получено '2'"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn failing_assertion_without_comment_uses_default_label() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПровал");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестПровал() Экспорт
    юТест.ПроверитьРавенство(1, 2);
КонецПроцедуры
"#;
    let (report, dir) = run_script("assertion_default", script);
    assert_eq!(report.failed_tests, 1);
    assert_eq!(report.failures.len(), 1, "failures: {:?}", report.failures);
    assert_eq!(
        report.failures[0].message,
        "Проверка равенства: ожидалось '1', получено '2'"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_throwing_bsl_exception_is_reported_as_failed() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестИсключение");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестИсключение() Экспорт
    А = 1 / 0;
КонецПроцедуры
"#;
    let (report, dir) = run_script("exception", script);
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 1);
    assert_eq!(report.checks, 0);
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 1, "failures: {:?}", report.failures);
    assert_eq!(report.failures[0].test, "ТестИсключение");
    assert!(
        report.failures[0].message.contains("Деление на ноль"),
        "message: {}",
        report.failures[0].message
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn failed_assertion_followed_by_exception_keeps_both_failures_for_one_test() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестДвойной");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестДвойной() Экспорт
    юТест.ПроверитьРавенство(1, 2, "сообщение");
    А = 1 / 0;
КонецПроцедуры
"#;
    let (report, dir) = run_script("double_failure", script);
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 1);
    assert_eq!(report.checks, 1);
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 2, "failures: {:?}", report.failures);
    assert_eq!(report.failures[0].test, "ТестДвойной");
    assert!(
        report.failures[0].message.contains("сообщение"),
        "first message: {}",
        report.failures[0].message
    );
    assert_eq!(report.failures[1].test, "ТестДвойной");
    assert!(
        report.failures[1].message.contains("Деление на ноль"),
        "second message: {}",
        report.failures[1].message
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn multiple_tests_count_passed_and_failed_separately() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПроход");
    ВсеТесты.Добавить("ТестПровал");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестПроход() Экспорт
    юТест.ПроверитьИстину(1 = 1);
КонецПроцедуры

Процедура ТестПровал() Экспорт
    юТест.ПроверитьЛожь(1);
КонецПроцедуры
"#;
    let (report, dir) = run_script("mixed", script);
    assert_eq!(report.total_tests, 2);
    assert_eq!(report.passed_tests, 1);
    assert_eq!(report.failed_tests, 1);
    assert_eq!(report.checks, 2);
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 1, "failures: {:?}", report.failures);
    assert_eq!(report.failures[0].test, "ТестПровал");
    assert_eq!(report.failures[0].message, "Ожидалось ложное значение");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn assertion_failure_during_test_list_setup_fails_report() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    юТест.ПроверитьЛожь(Истина);
    ВсеТесты = Новый Массив;
    Возврат ВсеТесты;
КонецФункции
"#;
    let (report, dir) = run_script("setup_failure", script);
    assert_eq!(report.total_tests, 0);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 0);
    assert_eq!(report.checks, 1);
    assert!(!report.ok(), "setup failure must fail report: {report:?}");
    assert_eq!(report.failures.len(), 1, "failures: {:?}", report.failures);
    assert_eq!(report.failures[0].test, "<setup>");
    assert_eq!(report.failures[0].message, "Ожидалось ложное значение");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn harness_method_names_are_case_insensitive() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестРегистр");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестРегистр() Экспорт
    юТест.ПРОВЕРИТЬРАВЕНСТВО(1, 1);
КонецПроцедуры
"#;
    let (report, dir) = run_script("case_insensitive", script);
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.passed_tests, 1);
    assert_eq!(report.failed_tests, 0);
    assert_eq!(report.checks, 1);
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unknown_method_and_missing_argument_do_not_increment_checks() {
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестНеизвестный");
    ВсеТесты.Добавить("ТестБезАргумента");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестНеизвестный() Экспорт
    юТест.НеизвестныйМетод();
КонецПроцедуры

Процедура ТестБезАргумента() Экспорт
    юТест.ПроверитьРавенство(1);
КонецПроцедуры
"#;
    let (report, dir) = run_script("invalid_host_calls", script);
    assert_eq!(report.total_tests, 2);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 2);
    assert_eq!(report.checks, 0, "invalid host calls must not count checks");
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 2, "failures: {:?}", report.failures);
    assert!(
        report.failures[0].message.contains("Неизвестный метод"),
        "message: {}",
        report.failures[0].message
    );
    assert!(
        report.failures[1]
            .message
            .contains("Недостаточно аргументов"),
        "message: {}",
        report.failures[1].message
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_list_with_non_string_content_is_invalid() {
    let script = r#"Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПростой");
    ВсеТесты.Добавить(42);
    Возврат ВсеТесты;
КонецФункции
"#;
    let dir = temp_dir("invalid_item");
    let path = write_script(&dir, "invalid_item.os", script);
    let error = run_test_file(&path).expect_err("non-string test name should be invalid");
    match error {
        RunError::InvalidTestList(message) => assert!(!message.is_empty()),
        other => panic!("expected InvalidTestList, got {other:?}"),
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_list_that_is_not_an_array_is_invalid() {
    let script = r#"Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    Возврат 42;
КонецФункции
"#;
    let dir = temp_dir("invalid_list");
    let path = write_script(&dir, "invalid_list.os", script);
    let error = run_test_file(&path).expect_err("non-array test list should be invalid");
    match &error {
        RunError::InvalidTestList(message) => assert!(!message.is_empty()),
        other => panic!("expected InvalidTestList, got {other:?}"),
    }
    assert!(!format!("{error}").is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_code_with_error_passes_when_expected_text_matches() {
    let script = r##"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестКодСОшибкой");
    ВсеТесты.Добавить("ТестКодСОшибкойСинтаксис");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестКодСОшибкой() Экспорт
    Скрипт = "#Итератор
    |Процедура Привет() КонецПроцедуры";
    юТест.ПроверитьКодСОшибкой(Скрипт, "Обязательный метод Следующий отсутствует");
КонецПроцедуры

Процедура ТестКодСОшибкойСинтаксис() Экспорт
    юТест.ПроверитьКодСОшибкой("Процедура Сломанная(", "Ошибки на этапе 'parse'");
КонецПроцедуры
"##;
    let (report, dir) = run_script("code_with_error_pass", script);
    assert_eq!(report.total_tests, 2);
    assert_eq!(report.passed_tests, 2);
    assert_eq!(report.failed_tests, 0);
    assert_eq!(report.checks, 2);
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_code_with_error_fails_when_code_compiles_or_error_differs() {
    let script = r##"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестКомпилируется");
    ВсеТесты.Добавить("ТестДругаяОшибка");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестКомпилируется() Экспорт
    юТест.ПроверитьКодСОшибкой("Процедура Привет() КонецПроцедуры", "Обязательный метод Следующий отсутствует");
КонецПроцедуры

Процедура ТестДругаяОшибка() Экспорт
    юТест.ПроверитьКодСОшибкой("#Итератор
    |Процедура Привет() КонецПроцедуры", "Другой текст ошибки");
КонецПроцедуры
"##;
    let (report, dir) = run_script("code_with_error_fail", script);
    assert_eq!(report.total_tests, 2);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 2);
    assert_eq!(report.checks, 2);
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 2, "failures: {:?}", report.failures);
    assert_eq!(report.failures[0].test, "ТестКомпилируется");
    assert!(
        report.failures[0]
            .message
            .contains("Обязательный метод Следующий отсутствует"),
        "message: {}",
        report.failures[0].message
    );
    assert_eq!(report.failures[1].test, "ТестДругаяОшибка");
    assert!(
        report.failures[1].message.contains("Другой текст ошибки"),
        "message: {}",
        report.failures[1].message
    );
    assert!(
        report.failures[1]
            .message
            .contains("Обязательный метод Следующий отсутствует"),
        "message: {}",
        report.failures[1].message
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_code_with_error_missing_or_non_string_arguments_throw() {
    let script = r##"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестБезАргумента");
    ВсеТесты.Добавить("ТестНеСтрока");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестБезАргумента() Экспорт
    юТест.ПроверитьКодСОшибкой("Процедура Привет() КонецПроцедуры");
КонецПроцедуры

Процедура ТестНеСтрока() Экспорт
    юТест.ПроверитьКодСОшибкой(42, "текст");
КонецПроцедуры
"##;
    let (report, dir) = run_script("code_with_error_args", script);
    assert_eq!(report.total_tests, 2);
    assert_eq!(report.passed_tests, 0);
    assert_eq!(report.failed_tests, 2);
    assert_eq!(report.checks, 0, "invalid host calls must not count checks");
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 2, "failures: {:?}", report.failures);
    assert!(
        report.failures[0]
            .message
            .contains("Недостаточно аргументов"),
        "message: {}",
        report.failures[0].message
    );
    assert!(
        report.failures[1].message.contains("Ожидался тип Строка"),
        "message: {}",
        report.failures[1].message
    );
    let _ = fs::remove_dir_all(&dir);
}
