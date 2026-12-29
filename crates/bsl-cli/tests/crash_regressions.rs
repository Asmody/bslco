//! Regression harness for the crash scenarios found by the independent audits
//! (`архитектурный аудит и code review.md`, `bslco-audit-review.md`,
//! `bslco-review-slice-a2.md`).
//!
//! Every scenario currently aborts the process (stack overflow / OOM kill),
//! so each test runs `bslco` in a child process and is `#[ignore]`d until the
//! corresponding fix lands. Un-ignore a test in the same PR that fixes it:
//!
//! - VM call-depth limit → tests 1-2
//! - JSON serializer cycle detection → test 3
//! - parser guards for annotations and infix chains → tests 4-6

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
    path.push(format!("bslco_crash_{name}_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write_script(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

/// A crash shows up as a signal death on Unix (`status.code() == None`) or a
/// non-exception status code on Windows (STATUS_STACK_OVERFLOW /
/// STATUS_STACK_BUFFER_OVERRUN). A fixed build must exit with 1 or 2 and print
/// a diagnostic instead.
fn assert_clean_failure(output: &std::process::Output) {
    let code = output.status.code();
    assert!(
        matches!(code, Some(1) | Some(2)),
        "expected a clean exit code 1 or 2, got {code:?} ({}); \
         the process was likely killed by the crash under test",
        output.status,
    );
    assert!(
        !output.status.success(),
        "crash scenario must not report success"
    );
}

fn stderr_text(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

// 1. Unbounded recursion from a function aborts (SIGABRT / segfault in AOT).
//    Post-fix: BSL exception, exit 1 with a diagnostic.
#[test]
#[ignore = "crashes until the VM call-depth limit lands (PR-3)"]
fn infinite_recursion_returns_bsl_exception() {
    let dir = temp_dir("recur");
    let path = write_script(
        &dir,
        "recur.os",
        "Функция Ф(n)\n    Возврат Ф(n + 1);\nКонецФункции\n\nПерем х;\nх = Ф(0);\n",
    );
    let output = bslco()
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_clean_failure(&output);
    assert!(
        stderr_text(&output).contains("error"),
        "expected an error diagnostic, got: {}",
        stderr_text(&output),
    );
}

// 2. The same recursion wrapped in Попытка must be catchable, not abort.
#[test]
#[ignore = "crashes until the VM call-depth limit lands (PR-3)"]
fn infinite_recursion_inside_try_is_caught() {
    let dir = temp_dir("recur_try");
    let path = write_script(
        &dir,
        "recur_try.os",
        "Функция Ф(n)\n    Возврат Ф(n + 1);\nКонецФункции\n\nПопытка\n    Ф(0);\nИсключение\n    Сообщить(\"перехвачено\");\nКонецПопытки;\n",
    );
    let output = bslco()
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Попытка must catch the depth-limit exception, got {} (stderr: {})",
        output.status,
        stderr_text(&output),
    );
    assert!(
        stdout.contains("перехвачено"),
        "expected the handler output, got: {stdout}",
    );
}

// 3. ЗаписатьJSON of a self-referencing array aborts (VM and AOT alike).
//    Post-fix: BSL exception, exit 1.
#[test]
#[ignore = "crashes until JSON cycle detection lands (PR-2)"]
fn json_write_of_self_referencing_array_returns_bsl_exception() {
    let dir = temp_dir("json_cycle");
    let out_path = dir.join("out.json");
    let out_str = out_path.to_string_lossy().replace('\\', "/");
    let script = format!(
        "Перем а, з;\nа = Новый Массив;\nа.Добавить(а);\nз = Новый ЗаписьJSON;\nз.ОткрытьФайл(\"{out_str}\");\nЗаписатьJSON(з, а);\nз.Закрыть();\n"
    );
    let path = write_script(&dir, "json_cycle.os", &script);
    let output = bslco()
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_clean_failure(&output);
}

// 4. Nested annotations (&A( × 5000) overflow the parser stack.
//    Post-fix: parse diagnostic via check, exit 1.
#[test]
#[ignore = "crashes until the parser annotation depth guard lands (PR-2)"]
fn nested_annotations_check_reports_parse_error() {
    let dir = temp_dir("annot");
    let content = "&A(".repeat(5000) + "1" + &")".repeat(5000);
    let path = write_script(&dir, "annot.os", &content);
    let output = bslco()
        .args(["check", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_clean_failure(&output);
}

// 5. A 100k-term left-associative chain aborts `check` on recursive AST drop.
//    Post-fix: parser-level chain diagnostic, exit 1.
#[test]
#[ignore = "crashes until the parser infix-chain limit lands (PR-2)"]
fn long_infix_chain_check_reports_error_without_abort() {
    let dir = temp_dir("chain");
    let expr = "1 + ".repeat(100_000) + "1";
    let script = format!("Перем х;\nх = {expr};\n");
    let path = write_script(&dir, "chain.os", &script);
    let output = bslco()
        .args(["check", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_clean_failure(&output);
}

// 6. Вычислить of the same chain prints the result, then aborts on drop.
//    Post-fix: bounded behavior (either a BSL exception or a clean result),
//    never a signal death.
#[test]
#[ignore = "crashes until the parser infix-chain limit lands (PR-2)"]
fn eval_long_infix_chain_does_not_abort() {
    let dir = temp_dir("chain_eval");
    let expr = "1 + ".repeat(100_000) + "1";
    let script = format!("Сообщить(Вычислить(\"{expr}\"));\n");
    let path = write_script(&dir, "chain_eval.os", &script);
    let output = bslco()
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();
    let code = output.status.code();
    assert!(
        matches!(code, Some(0) | Some(1) | Some(2)),
        "expected a clean exit, got {code:?} ({})",
        output.status,
    );
}
