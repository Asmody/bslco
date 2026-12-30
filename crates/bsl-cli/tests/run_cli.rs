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
    path.push(format!("bslco_run_cli_{name}_{}_{id}", std::process::id()));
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
fn run_success_prints_output_and_exits_zero() {
    let dir = temp_dir("success");
    let path = write_script(
        &dir,
        "hello.os",
        "Сообщить(\"привет\");\nСообщить(2 + 2);\n",
    );
    let output = bslco()
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(stdout, "привет\n4\n");
    assert_eq!(stderr, "");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn run_bsl_exception_prints_stdout_error_and_exits_one() {
    let dir = temp_dir("exception");
    let path = write_script(
        &dir,
        "boom.os",
        "Сообщить(\"до\");\nВызватьИсключение(\"бум\");\n",
    );
    let output = bslco()
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(stdout, "до\n");
    assert!(stderr.contains("error: бум"), "stderr: {stderr}");
    assert!(stderr.contains("\n    в "), "stderr: {stderr}");
    assert!(stderr.contains("(модуль boom, pc "), "stderr: {stderr}");
    assert!(stderr.ends_with('\n'), "stderr: {stderr}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn run_compile_error_prints_diagnostics_to_stderr_and_exits_one() {
    let dir = temp_dir("compile_error");
    let path = write_script(&dir, "broken.os", "Процедура Сломан(\n");
    let output = bslco()
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(stdout, "");
    assert!(stderr.starts_with("error: "), "stderr: {stderr}");
    assert!(stderr.contains("Ошибки на этапе"), "stderr: {stderr}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn run_missing_file_exits_one_with_error() {
    let dir = temp_dir("missing_file");
    let missing = dir.join("missing.os");
    let output = bslco()
        .args(["run", missing.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(stdout, "");
    assert!(stderr.starts_with("error: "), "stderr: {stderr}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn run_usage_errors_exit_two() {
    let no_args = bslco().arg("run").output().unwrap();
    assert_eq!(no_args.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&no_args.stderr);
    assert!(stderr.contains("usage: bslco run"), "stderr: {stderr}");

    // Arguments after the script path are passed to the script, so an
    // unknown option is only a CLI usage error before the script.
    let unknown = bslco().args(["run", "--bogus", "a.os"]).output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("usage: bslco run"), "stderr: {stderr}");
}

#[test]
fn run_help_and_global_help_mention_run() {
    let command_help = bslco().args(["run", "--help"]).output().unwrap();
    assert!(command_help.status.success());
    let stdout = String::from_utf8_lossy(&command_help.stdout);
    assert!(
        stdout.contains("usage: bslco run <script.os>"),
        "stdout: {stdout}"
    );

    let short_help = bslco().args(["run", "-h"]).output().unwrap();
    assert!(short_help.status.success());
    let stdout = String::from_utf8_lossy(&short_help.stdout);
    assert!(
        stdout.contains("usage: bslco run <script.os>"),
        "stdout: {stdout}"
    );

    let help = bslco().arg("--help").output().unwrap();
    assert!(help.status.success());
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("bslco run <script.os>"), "stdout: {stdout}");
}

#[test]
fn exit_code_is_clamped_into_the_byte_range() {
    // Audit item 3.8: ЗавершитьРаботу(256) must not silently become exit 0.
    for (argument, expected) in [(0usize, 0usize), (255, 255), (256, 255), (1000, 255)] {
        let dir = temp_dir("exit");
        let path = write_script(&dir, "exit.os", &format!("ЗавершитьРаботу({argument});\n"));
        let output = bslco()
            .args(["run", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(expected as i32),
            "ЗавершитьРаботу({argument}) exit code"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
