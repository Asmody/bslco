use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use bsl_conformance::{run_script_file, RunError, ScriptOutcome};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);
static SERIAL: Mutex<()> = Mutex::new(());

fn serial<T>(f: impl FnOnce() -> T) -> T {
    let _guard = SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f()
}

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_run_script_{name}_{}_{id}",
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

fn current_dir_canonical() -> PathBuf {
    fs::canonicalize(std::env::current_dir().expect("current_dir")).expect("canonicalize cwd")
}

#[test]
fn run_script_file_prints_module_body_output() {
    serial(|| {
        let dir = temp_dir("success");
        let path = write_script(
            &dir,
            "main.os",
            "Сообщить(\"привет\"); Сообщить(2 + 2);\n",
        );
        let run = run_script_file(&path).expect("run script");
        assert_eq!(run.output, "привет\n4\n");
        assert_eq!(run.outcome, ScriptOutcome::Success);
        let _ = fs::remove_dir_all(&dir);
    });
}

#[test]
fn run_script_file_reports_bsl_exception_and_keeps_captured_output() {
    serial(|| {
        let dir = temp_dir("exception");
        let path = write_script(
            &dir,
            "main.os",
            "Сообщить(\"до\"); ВызватьИсключение(\"бум\");\n",
        );
        let run = run_script_file(&path).expect("run script");
        assert_eq!(run.output, "до\n");
        match run.outcome {
            ScriptOutcome::BslException { message, trace } => {
                assert_eq!(message, "бум");
                assert!(!trace.is_empty(), "trace must contain the throwing frame");
            }
            other => panic!("expected BSL exception, got: {other:?}"),
        }
        let _ = fs::remove_dir_all(&dir);
    });
}

#[test]
fn run_script_file_sets_start_script_to_script_file_name() {
    serial(|| {
        let dir = temp_dir("start_script");
        let path = write_script(
            &dir,
            "main.os",
            "Сообщить(СтартовыйСценарий().Имя);\n",
        );
        let run = run_script_file(&path).expect("run script");
        assert_eq!(run.output, "main.os\n");
        assert_eq!(run.outcome, ScriptOutcome::Success);
        let _ = fs::remove_dir_all(&dir);
    });
}

#[test]
fn run_script_file_returns_compile_error_for_invalid_source() {
    serial(|| {
        let dir = temp_dir("compile_error");
        let path = write_script(&dir, "broken.os", "Процедура Сломан(\n");
        match run_script_file(&path) {
            Err(RunError::Compile(_)) => {}
            other => panic!("expected compile error, got: {other:?}"),
        }
        let _ = fs::remove_dir_all(&dir);
    });
}

#[test]
fn run_script_file_restores_cwd_after_success_error_and_compile_error() {
    serial(|| {
        let original = current_dir_canonical();
        let dir = temp_dir("cwd_restore");
        let ok_path = write_script(&dir, "ok.os", "Сообщить(\"ок\");\n");
        let error_path = write_script(&dir, "error.os", "ВызватьИсключение(\"бум\");\n");
        let broken_path = write_script(&dir, "broken.os", "Процедура Сломан(\n");

        let run = run_script_file(&ok_path).expect("run success script");
        assert_eq!(run.outcome, ScriptOutcome::Success);
        assert_eq!(
            current_dir_canonical(),
            original,
            "CWD must be restored after a successful run"
        );

        let run = run_script_file(&error_path).expect("run error script");
        assert!(matches!(run.outcome, ScriptOutcome::BslException { .. }));
        assert_eq!(
            current_dir_canonical(),
            original,
            "CWD must be restored after a BSL exception"
        );

        assert!(matches!(
            run_script_file(&broken_path),
            Err(RunError::Compile(_))
        ));
        assert_eq!(
            current_dir_canonical(),
            original,
            "CWD must be restored after a compile error"
        );

        let _ = fs::remove_dir_all(&dir);
    });
}

#[test]
fn run_script_file_maps_missing_parent_to_compile_error_and_restores_cwd() {
    serial(|| {
        let original = current_dir_canonical();
        let missing_parent = std::env::temp_dir().join(format!(
            "bslco_run_script_missing_parent_{}_{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&missing_parent);
        let missing = missing_parent.join("nested").join("main.os");
        match run_script_file(&missing) {
            Err(RunError::Compile(_)) => {}
            other => panic!(
                "expected compile error for script under missing directory, got: {other:?}"
            ),
        }
        assert_eq!(
            current_dir_canonical(),
            original,
            "CWD must be restored after setup I/O failure"
        );
    });
}

#[test]
fn run_script_file_uses_script_parent_directory_as_cwd() {
    serial(|| {
        let root = temp_dir("nested_relative");
        let nested = root.join("scripts");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("data.txt"), "данные").unwrap();
        let path = write_script(
            &nested,
            "main.os",
            "Перем Чтение;\n\
             Перем Текст;\n\
             Чтение = Новый ЧтениеТекста(\"data.txt\");\n\
             Текст = Чтение.ПрочитатьСтроку();\n\
             Чтение.Закрыть();\n\
             Сообщить(Текст);\n",
        );
        let run = run_script_file(&path).expect("run nested script");
        assert_eq!(run.output, "данные\n");
        assert_eq!(run.outcome, ScriptOutcome::Success);
        let _ = fs::remove_dir_all(&root);
    });
}
