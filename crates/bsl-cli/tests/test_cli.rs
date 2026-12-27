use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn bslco() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bslco"))
}

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_cli_test_{name}_{}_{id}", std::process::id()));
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
fn test_passing_file_exits_zero_and_prints_summary() {
    let script = r#"Перем юТест;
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
    let dir = temp_dir("passing");
    let path = write_script(&dir, "passing.os", script);
    let output = bslco()
        .args(["test", path.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("1/1 passed"), "stdout: {stdout}");
    assert!(stdout.contains("1 checks"), "stdout: {stdout}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_failing_file_exits_one_and_prints_failure() {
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
    let dir = temp_dir("failing");
    let path = write_script(&dir, "failing.os", script);
    let output = bslco()
        .args(["test", path.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("0/1 passed"), "stdout: {stdout}");
    assert!(stdout.contains("FAIL ТестПровал"), "stdout: {stdout}");
    assert!(stdout.contains("сообщение"), "stdout: {stdout}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_setup_assertion_failure_exits_one() {
    let script = r#"Перем юТест;
Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    юТест.ПроверитьЛожь(Истина);
    ВсеТесты = Новый Массив;
    Возврат ВсеТесты;
КонецФункции
"#;
    let dir = temp_dir("setup_failure");
    let path = write_script(&dir, "setup_failure.os", script);
    let output = bslco()
        .args(["test", path.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("0/0 passed (1 checks)"), "stdout: {stdout}");
    assert!(stdout.contains("FAIL <setup>"), "stdout: {stdout}");
    assert!(
        stdout.contains("Ожидалось ложное значение"),
        "stdout: {stdout}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_directory_collects_os_files_recursively() {
    let passing = r#"Перем юТест;
Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПроход");
    Возврат ВсеТесты;
КонецФункции
Процедура ТестПроход() Экспорт
    юТест.Проверить(Истина);
КонецПроцедуры
"#;
    let dir = temp_dir("directory");
    let nested = dir.join("nested");
    fs::create_dir_all(&nested).unwrap();
    write_script(&nested, "ok.os", passing);
    write_script(&dir, "readme.txt", "not bsl");
    let output = bslco()
        .args(["test", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("1/1 passed"), "stdout: {stdout}");
    assert!(stdout.contains("1 checks"), "stdout: {stdout}");
    assert!(stdout.contains("ok.os"), "stdout: {stdout}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_without_paths_exits_two_with_usage() {
    let output = bslco().arg("test").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("usage: bslco test"), "stderr: {stderr}");
}

#[test]
fn help_and_unknown_command_mention_test() {
    let help = bslco().arg("--help").output().unwrap();
    assert!(help.status.success());
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("test"), "stdout: {stdout}");

    let unknown = bslco().arg("bogus").output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("test"), "stderr: {stderr}");
}
