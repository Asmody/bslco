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
            "bslco_build_cli_{name}_{}_{}",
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

fn default_exe(dir: &Path, stem: &str) -> PathBuf {
    if cfg!(windows) {
        dir.join(format!("{stem}.exe"))
    } else {
        dir.join(stem)
    }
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
            eprintln!("skipping bslco build test: toolchain unavailable: {error}");
            false
        }
    }
}

#[test]
fn build_command_builds_and_runs_executable() {
    if !require_build_support() {
        return;
    }
    let dir = TempDir::new("runnable");
    let script = write_script(dir.path(), "hello.os", "Сообщить(\"сборка ок\");\n");
    let exe = dir.path().join(if cfg!(windows) {
        "hello_built.exe"
    } else {
        "hello_built"
    });
    let output = bslco()
        .args([
            "build",
            script.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run bslco build");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains(exe.file_name().unwrap().to_str().unwrap()),
        "success should print built path, stdout: {stdout}"
    );
    assert!(stderr.is_empty(), "stderr: {stderr}");
    assert!(exe.is_file(), "executable missing: {}", exe.display());

    let run = Command::new(&exe).output().expect("run built exe");
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "сборка ок\n");
    assert_eq!(String::from_utf8_lossy(&run.stderr), "");
}

#[test]
fn build_command_default_output_and_emit_llvm_dir() {
    if !require_build_support() {
        return;
    }
    let dir = TempDir::new("defaults");
    let script = write_script(
        dir.path(),
        "default_name.os",
        "Сообщить(\"по умолчанию\");\n",
    );
    let llvm_dir = dir.path().join("ir");
    let output = bslco()
        .current_dir(dir.path())
        .args([
            "build",
            script.to_str().unwrap(),
            "--emit-llvm",
            llvm_dir.to_str().unwrap(),
        ])
        .output()
        .expect("run bslco build");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );

    let exe = default_exe(dir.path(), "default_name");
    assert!(exe.is_file(), "default output missing: {}", exe.display());
    let run = Command::new(&exe).output().expect("run built exe");
    assert_eq!(run.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "по умолчанию\n");

    assert!(llvm_dir.join("main.ll").is_file());
    let module_ir = fs::read_dir(&llvm_dir)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.starts_with("module_0_") && name.ends_with(".ll"))
                .unwrap_or(false)
        })
        .unwrap_or_else(|| panic!("module IR missing in {}", llvm_dir.display()));
    let main_ir = fs::read_to_string(llvm_dir.join("main.ll")).unwrap();
    assert!(main_ir.contains("define i32 @main()"));
    let module_text = fs::read_to_string(module_ir).unwrap();
    assert!(module_text.contains("@bsl_fn_m0_f0"));
}

#[test]
fn build_command_reports_compile_error_to_stderr() {
    let dir = TempDir::new("invalid");
    let script = write_script(dir.path(), "broken.os", "Процедура Сломан(\n");
    let output = bslco()
        .args(["build", script.to_str().unwrap()])
        .current_dir(dir.path())
        .output()
        .expect("run bslco build");
    assert!(!output.status.success(), "invalid source must fail");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Ошибки на этапе"),
        "stderr should include diagnostics: {stderr}"
    );
    assert!(output.stdout.is_empty(), "stdout: {:?}", output.stdout);
    assert!(!default_exe(dir.path(), "broken").exists());
}

#[test]
fn build_usage_help_and_bad_arguments() {
    let help = bslco().arg("--help").output().unwrap();
    assert!(help.status.success());
    let help_stdout = String::from_utf8_lossy(&help.stdout);
    assert!(
        help_stdout.contains("bslco build <script.os> [-o <exe>] [--emit-llvm <dir>]"),
        "help: {help_stdout}"
    );

    let no_args = bslco().arg("build").output().unwrap();
    assert_eq!(no_args.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&no_args.stderr);
    assert!(stderr.contains("usage: bslco build"), "stderr: {stderr}");

    let unknown = bslco().args(["build", "x.os", "--bogus"]).output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("usage: bslco build"), "stderr: {stderr}");

    let missing_value = bslco().args(["build", "x.os", "-o"]).output().unwrap();
    assert_eq!(missing_value.status.code(), Some(2));
}

fn passing_test_script() -> &'static str {
    r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПростой");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестПростой() Экспорт
    юТест.ПроверитьРавенство(1 + 1, 2);
КонецПроцедуры
"#
}

#[test]
fn aot_test_command_runs_passing_script_without_path_line() {
    if !require_build_support() {
        return;
    }
    let dir = TempDir::new("aot_test_pass");
    let script = write_script(dir.path(), "passing.os", passing_test_script());
    let exe = dir.path().join(if cfg!(windows) {
        "passing_built.exe"
    } else {
        "passing_built"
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
    assert_eq!(
        stdout,
        "AOT-REPORT total=1 passed=1 failed=0 checks=1\n",
        "stdout must contain only child output"
    );
    assert!(stderr.is_empty(), "stderr: {stderr}");
    assert!(
        !stdout.contains("passing_built"),
        "stdout must not print the built path: {stdout}"
    );
    assert!(exe.is_file(), "executable missing: {}", exe.display());
}

#[test]
fn aot_test_command_resolves_relative_output_before_changing_child_cwd() {
    if !require_build_support() {
        return;
    }
    let root = TempDir::new("aot_test_relative");
    let nested = root.path().join("nested");
    fs::create_dir_all(&nested).unwrap();
    let script = nested.join("main.os");
    fs::write(&script, passing_test_script()).unwrap();
    let relative_exe = if cfg!(windows) {
        "relative_out.exe"
    } else {
        "relative_out"
    };
    let output = bslco()
        .current_dir(root.path())
        .args(["aot-test", "nested/main.os", "-o", relative_exe])
        .output()
        .expect("run bslco aot-test with relative output");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(
        stdout,
        "AOT-REPORT total=1 passed=1 failed=0 checks=1\n",
        "stdout must contain only child output"
    );
    assert!(stderr.is_empty(), "stderr: {stderr}");
    assert!(
        root.path().join(relative_exe).is_file(),
        "relative output missing: {}",
        root.path().join(relative_exe).display()
    );
}

#[test]
fn aot_test_command_runs_script_in_its_own_directory_for_relative_fixtures() {
    if !require_build_support() {
        return;
    }
    let root = TempDir::new("aot_test_cwd");
    let script_dir = root.path().join("script_dir");
    fs::create_dir_all(&script_dir).unwrap();
    fs::write(script_dir.join("data.txt"), "данные").unwrap();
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
    fs::write(script_dir.join("cwd_test.os"), script).unwrap();
    let output = bslco()
        .current_dir(root.path())
        .args(["aot-test", "script_dir/cwd_test.os"])
        .output()
        .expect("run bslco aot-test with cwd fixture");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(
        stdout,
        "AOT-REPORT total=1 passed=1 failed=0 checks=2\n",
        "stdout must contain only child output"
    );
    assert!(stderr.is_empty(), "stderr: {stderr}");
    let default_exe = default_exe(root.path(), "cwd_test");
    assert!(
        default_exe.is_file(),
        "default output missing: {}",
        default_exe.display()
    );
}

#[test]
fn aot_test_command_propagates_child_failures_and_exit_codes() {
    if !require_build_support() {
        return;
    }
    let dir = TempDir::new("aot_test_fail");
    let failing = r#"Перем юТест;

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
    let script = write_script(dir.path(), "failing.os", failing);
    let exe = dir.path().join(if cfg!(windows) {
        "failing_built.exe"
    } else {
        "failing_built"
    });
    let output = bslco()
        .args([
            "aot-test",
            script.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run bslco aot-test failure");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert_eq!(
        stdout,
        "AOT-FAIL ТестПровал: сообщение: ожидалось '1', получено '2'\n\
         AOT-REPORT total=1 passed=0 failed=1 checks=1\n",
        "stdout must contain only child report"
    );
    assert!(stderr.is_empty(), "stderr: {stderr}");
    assert!(!stdout.contains("failing_built"));

    let internal_script = write_script(
        dir.path(),
        "internal.os",
        "Процедура ТестНекий() Экспорт\nКонецПроцедуры\n",
    );
    let internal_exe = dir.path().join(if cfg!(windows) {
        "internal_built.exe"
    } else {
        "internal_built"
    });
    let output = bslco()
        .args([
            "aot-test",
            internal_script.to_str().unwrap(),
            "-o",
            internal_exe.to_str().unwrap(),
        ])
        .output()
        .expect("run bslco aot-test internal failure");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(2),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.is_empty(), "stdout: {stdout}");
    assert_eq!(
        stderr,
        "В таблице экспортов не найден метод 'ПолучитьСписокТестов'\n",
        "stderr must forward child stderr exactly"
    );
}

#[test]
fn aot_test_command_usage_and_build_errors() {
    let help = bslco().arg("--help").output().unwrap();
    assert!(help.status.success());
    let help_stdout = String::from_utf8_lossy(&help.stdout);
    assert!(
        help_stdout.contains("bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]"),
        "help: {help_stdout}"
    );
    let command_help = bslco().args(["aot-test", "--help"]).output().unwrap();
    assert!(command_help.status.success());
    let command_help_stdout = String::from_utf8_lossy(&command_help.stdout);
    assert!(
        command_help_stdout.contains("usage: bslco aot-test"),
        "help: {command_help_stdout}"
    );

    let no_args = bslco().arg("aot-test").output().unwrap();
    assert_eq!(no_args.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&no_args.stderr);
    assert!(stderr.contains("usage: bslco aot-test"), "stderr: {stderr}");

    let unknown = bslco().args(["aot-test", "x.os", "--bogus"]).output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("usage: bslco aot-test"), "stderr: {stderr}");

    let missing_value = bslco().args(["aot-test", "x.os", "-o"]).output().unwrap();
    assert_eq!(missing_value.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&missing_value.stderr);
    assert!(stderr.contains("usage: bslco aot-test"), "stderr: {stderr}");

    let dir = TempDir::new("aot_test_error");
    let broken = write_script(dir.path(), "broken.os", "Процедура Сломан(\n");
    let output = bslco()
        .args(["aot-test", broken.to_str().unwrap()])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error:"), "stderr: {stderr}");
    assert!(stderr.contains("Ошибки на этапе"), "stderr: {stderr}");
    assert!(output.stdout.is_empty(), "stdout: {:?}", output.stdout);
    assert!(!default_exe(dir.path(), "broken").exists());
}
