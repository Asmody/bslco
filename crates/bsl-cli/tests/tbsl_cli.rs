use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn bslco() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bslco"))
}

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let mut path = std::env::temp_dir();
        path.push(format!(
            "bslco_tbsl_cli_{name}_{}_{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_script(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).expect("write script");
    path
}

fn require_build_support() -> bool {
    match bsl_llvm::discover_toolchain() {
        Ok(_) => {
            if let Err(error) = bsl_llvm::find_runtime_staticlib() {
                panic!(
                    "AOT toolchain is present but the runtime static library is unavailable: {error}. \
                     Build it first with `cargo build -p bsl-runtime`."
                );
            }
            true
        }
        Err(error) => {
            eprintln!("skipping tbsl CLI build test: toolchain unavailable: {error}");
            false
        }
    }
}

#[test]
fn run_tbsl_script_with_literals_and_spreads() {
    let dir = TempDir::new("run");
    let script = write_script(
        dir.path(),
        "run.tbsl",
        "Перем A, S;\nA = [1, 2];\nS = {Имя: \"Тест\"};\n/* комментарий */\nСообщить(A.Количество());\nСообщить(S.Имя);\n",
    );
    let output = bslco()
        .args(["run", script.to_str().unwrap()])
        .output()
        .expect("run bslco run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(stdout, "2\nТест\n");
    assert!(stderr.is_empty(), "stderr: {stderr}");
}

#[test]
fn check_scans_os_and_tbsl_extensions() {
    let dir = TempDir::new("check");
    write_script(dir.path(), "ok.os", "Перем А;\nА = 1;\n");
    write_script(
        dir.path(),
        "ok.tbsl",
        "Перем А, Б;\nА = [1, 2];\n/* block comment */\nБ = {X: А};\n",
    );
    let output = bslco()
        .args(["check", dir.path().to_str().unwrap()])
        .output()
        .expect("run bslco check");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains("2 files checked, 0 errors"),
        "stdout: {stdout}"
    );
}

#[test]
fn aot_test_runs_tbsl_literals() {
    if !require_build_support() {
        return;
    }
    let dir = TempDir::new("aot_test");
    let script = write_script(
        dir.path(),
        "literals.tbsl",
        r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    Тесты = Новый Массив;
    Тесты.Добавить("ТестЛитералы");
    Возврат Тесты;
КонецФункции

Процедура ТестЛитералы() Экспорт
    A = [1, 2];
    B = [...A, 3];
    S = {X: 10, ...{Y: 20}};
    юТест.ПроверитьРавенство(B.Количество(), 3);
    юТест.ПроверитьРавенство(S.Y, 20);
КонецПроцедуры
"#,
    );
    let exe = dir.path().join(if cfg!(windows) {
        "literals.exe"
    } else {
        "literals"
    });
    let output = bslco()
        .args([
            "aot-test",
            script.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run bslco aot-test");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("AOT-REPORT total=1 passed=1 failed=0 checks=2"),
        "stdout: {stdout}"
    );
    assert!(stderr.is_empty(), "stderr: {stderr}");
}

#[test]
fn tbsl_import_prefers_tbsl_over_os() {
    let dir = TempDir::new("imports");
    write_script(
        dir.path(),
        "lib.os",
        "Функция Сделать() Экспорт
    Возврат [1];
КонецФункции
",
    );
    write_script(
        dir.path(),
        "lib.tbsl",
        "Функция Сделать() Экспорт
    Возврат [1, 2, 3];
КонецФункции
",
    );
    let main = write_script(
        dir.path(),
        "main.tbsl",
        "#Использовать lib
Перем Данные;
Данные = lib.Сделать();
Сообщить(Данные.Количество());
",
    );
    let output = bslco()
        .args(["run", main.to_str().unwrap()])
        .output()
        .expect("run bslco run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}
stderr: {stderr}"
    );
    assert_eq!(
        stdout,
        "3
"
    );
    assert!(stderr.is_empty(), "stderr: {stderr}");
}
