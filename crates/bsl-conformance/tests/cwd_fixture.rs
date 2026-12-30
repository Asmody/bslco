use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::{run_test_file, run_test_file_with_gc_stress};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_cwd_fixture_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

struct CurrentDirRestore {
    path: PathBuf,
}

impl Drop for CurrentDirRestore {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.path);
    }
}

#[test]
fn run_test_file_uses_test_directory_for_relative_fixtures_and_restores_cwd() {
    let original = std::env::current_dir().expect("current_dir");
    let _restore = CurrentDirRestore {
        path: original.clone(),
    };
    let root = temp_dir("relative");
    let nested = root.join("nested");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("data.txt"), "данные").unwrap();
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестОтносительныйФайл");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестОтносительныйФайл() Экспорт
    Файл = Новый Файл("data.txt");
    юТест.ПроверитьИстину(Файл.Существует());
    Чтение = Новый ЧтениеТекста("data.txt");
    Текст = Чтение.Прочитать();
    Чтение.Закрыть();
    юТест.ПроверитьРавенство(Текст, "данные");
КонецПроцедуры
"#;
    let script_path = nested.join("main.os");
    fs::write(&script_path, script).unwrap();

    std::env::set_current_dir(&root).expect("chdir to fixture root");
    let relative = Path::new("nested").join("main.os");
    let report = run_test_file(&relative).expect("run relative test file");
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    assert!(report.checks >= 2, "report: {report:?}");
    assert_eq!(
        fs::canonicalize(std::env::current_dir().unwrap()).unwrap(),
        fs::canonicalize(&root).unwrap(),
        "CWD must be restored after a successful run"
    );

    let missing = Path::new("missing_test.os");
    assert!(run_test_file(missing).is_err());
    assert_eq!(
        fs::canonicalize(std::env::current_dir().unwrap()).unwrap(),
        fs::canonicalize(&root).unwrap(),
        "CWD must be restored after a failed run"
    );

    let stress_report =
        run_test_file_with_gc_stress(&script_path).expect("run gc stress test file");
    assert_eq!(stress_report.failed_tests, 0, "report: {stress_report:?}");
    assert!(stress_report.ok(), "report: {stress_report:?}");
    assert_eq!(
        fs::canonicalize(std::env::current_dir().unwrap()).unwrap(),
        fs::canonicalize(&root).unwrap(),
        "CWD must be restored after a GC-stress run"
    );

    let _ = fs::remove_dir_all(&root);
}
