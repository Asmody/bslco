use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::{run_test_file, TestReport};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_check_code_error_{name}_{}_{id}",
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

#[test]
fn check_code_runs_valid_snippet_and_matches_bsl_runtime_error() {
    let script = r##"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестОшибкаВыполнения");
    ВсеТесты.Добавить("ТестСинтаксическаяОшибка");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестОшибкаВыполнения() Экспорт
    юТест.ПроверитьКодСОшибкой("ВызватьИсключение ""Бум""", "Бум");
КонецПроцедуры

Процедура ТестСинтаксическаяОшибка() Экспорт
    юТест.ПроверитьКодСОшибкой("Процедура Сломанная(", "Ошибки на этапе 'parse'");
КонецПроцедуры
"##;
    let (report, dir) = run_script("runtime_error_pass", script);
    assert_eq!(report.total_tests, 2, "report: {report:?}");
    assert_eq!(report.passed_tests, 2, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert_eq!(report.checks, 2, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_code_runtime_error_mismatch_and_success_failures_mention_expected() {
    let script = r##"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестНеТаОшибка");
    ВсеТесты.Добавить("ТестБезОшибки");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестНеТаОшибка() Экспорт
    юТест.ПроверитьКодСОшибкой("ВызватьИсключение ""Бум""", "Другое");
КонецПроцедуры

Процедура ТестБезОшибки() Экспорт
    юТест.ПроверитьКодСОшибкой("А = 1;", "ОжидаемаяОшибка");
КонецПроцедуры
"##;
    let (report, dir) = run_script("runtime_error_fail", script);
    assert_eq!(report.total_tests, 2, "report: {report:?}");
    assert_eq!(report.passed_tests, 0, "report: {report:?}");
    assert_eq!(report.failed_tests, 2, "report: {report:?}");
    assert_eq!(report.checks, 2, "report: {report:?}");
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 2, "failures: {:?}", report.failures);
    assert_eq!(report.failures[0].test, "ТестНеТаОшибка");
    assert!(
        report.failures[0].message.contains("Другое"),
        "message: {}",
        report.failures[0].message
    );
    assert!(
        report.failures[0].message.contains("Бум"),
        "message: {}",
        report.failures[0].message
    );
    assert_eq!(report.failures[1].test, "ТестБезОшибки");
    assert!(
        report.failures[1].message.contains("ОжидаемаяОшибка"),
        "message: {}",
        report.failures[1].message
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_code_executes_stream_snippet_with_standard_globals() {
    let script = r##"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестЗакрытыйПоток");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестЗакрытыйПоток() Экспорт
    Сценарий = "П = Новый ПотокВПамяти();
    |П.Закрыть();
    |П.Перейти(0, ПозицияВПотоке.Начало)";
    юТест.ПроверитьКодСОшибкой(Сценарий, "Ошибка обращения к закрытому потоку");
КонецПроцедуры
"##;
    let (report, dir) = run_script("stream_snippet", script);
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.passed_tests, 1, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert_eq!(report.checks, 1, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_code_rejects_non_string_expected_argument_without_counting_check() {
    let script = r##"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестОжидаемоеЧисло");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестОжидаемоеЧисло() Экспорт
    юТест.ПроверитьКодСОшибкой("А = 1;", 42);
КонецПроцедуры
"##;
    let (report, dir) = run_script("expected_non_string", script);
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.passed_tests, 0, "report: {report:?}");
    assert_eq!(report.failed_tests, 1, "report: {report:?}");
    assert_eq!(report.checks, 0, "report: {report:?}");
    assert!(!report.ok());
    assert_eq!(report.failures.len(), 1, "failures: {:?}", report.failures);
    assert!(
        report.failures[0].message.contains("Ожидался тип Строка"),
        "message: {}",
        report.failures[0].message
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_code_missing_and_non_string_code_arguments_do_not_count_checks() {
    let script = r##"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестБезКода");
    ВсеТесты.Добавить("ТестКодНеСтрока");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестБезКода() Экспорт
    юТест.ПроверитьКодСОшибкой();
КонецПроцедуры

Процедура ТестКодНеСтрока() Экспорт
    юТест.ПроверитьКодСОшибкой(42, "текст");
КонецПроцедуры
"##;
    let (report, dir) = run_script("missing_non_string_code", script);
    assert_eq!(report.total_tests, 2, "report: {report:?}");
    assert_eq!(report.passed_tests, 0, "report: {report:?}");
    assert_eq!(report.failed_tests, 2, "report: {report:?}");
    assert_eq!(report.checks, 0, "report: {report:?}");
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

#[test]
fn check_code_and_source_string_loading_compile_implicit_vars_consistently() {
    let script = r##"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестСогласованностьИмплиситныхПеременных");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестСогласованностьИмплиситныхПеременных() Экспорт
    Результат = 0;
    Попытка
        Сценарий = ЗагрузитьСценарийИзСтроки("Функция Ответ() Экспорт
        |    Возврат 42;
        |КонецФункции
        |Значение = 1;");
        Результат = Сценарий.Ответ();
    Исключение
        Результат = -1;
    КонецПопытки;
    юТест.ПроверитьРавенство(42, Результат);

    СценарийСПроцедурой = "Процедура Привет() КонецПроцедуры
    |Значение = 1;
    |ВызватьИсключение ""Бум""";
    юТест.ПроверитьКодСОшибкой(СценарийСПроцедурой, "Бум");
КонецПроцедуры
"##;
    let (report, dir) = run_script("implicit_consistency", script);
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.passed_tests, 1, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert_eq!(report.checks, 2, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}
