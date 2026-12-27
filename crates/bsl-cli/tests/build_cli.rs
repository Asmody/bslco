use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn bslc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bslc"))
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
            "bslc_build_cli_{name}_{}_{}",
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
            eprintln!("skipping bslc build test: toolchain unavailable: {error}");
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
    let output = bslc()
        .args([
            "build",
            script.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run bslc build");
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
    let output = bslc()
        .current_dir(dir.path())
        .args([
            "build",
            script.to_str().unwrap(),
            "--emit-llvm",
            llvm_dir.to_str().unwrap(),
        ])
        .output()
        .expect("run bslc build");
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
    let output = bslc()
        .args(["build", script.to_str().unwrap()])
        .output()
        .expect("run bslc build");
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
    let help = bslc().arg("--help").output().unwrap();
    assert!(help.status.success());
    let help_stdout = String::from_utf8_lossy(&help.stdout);
    assert!(
        help_stdout.contains("bslc build <script.os> [-o <exe>] [--emit-llvm <dir>]"),
        "help: {help_stdout}"
    );

    let no_args = bslc().arg("build").output().unwrap();
    assert_eq!(no_args.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&no_args.stderr);
    assert!(stderr.contains("usage: bslc build"), "stderr: {stderr}");

    let unknown = bslc().args(["build", "x.os", "--bogus"]).output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(stderr.contains("usage: bslc build"), "stderr: {stderr}");

    let missing_value = bslc().args(["build", "x.os", "-o"]).output().unwrap();
    assert_eq!(missing_value.status.code(), Some(2));
}
