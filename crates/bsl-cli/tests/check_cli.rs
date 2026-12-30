use std::process::Command;

fn bslco() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bslco"))
}

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn check_valid_file_exits_zero() {
    let output = bslco()
        .args(["check", &fixture("valid.os")])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("1 files checked, 0 errors"),
        "stdout: {stdout}"
    );
}

#[test]
fn check_invalid_file_reports_position_and_exits_one() {
    let output = bslco()
        .args(["check", &fixture("invalid.os")])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("invalid.os:3:1: error["),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("1 files checked,"), "stdout: {stdout}");
}

#[test]
fn check_directory_recursively_finds_os_files() {
    let dir = fixture("")
        .trim_end_matches(|c: char| c == '/' || c == '\\')
        .to_string();
    let output = bslco().args(["check", &dir]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("2 files checked"), "stdout: {stdout}");
    assert!(stdout.contains("valid.os") || stdout.contains("invalid.os"));
}

#[test]
fn version_and_unknown_command() {
    let version = bslco().arg("--version").output().unwrap();
    assert!(version.status.success());
    let expected = format!("bslco {}", env!("CARGO_PKG_VERSION"));
    assert!(
        String::from_utf8_lossy(&version.stdout).contains(&expected),
        "expected version line: {expected}"
    );

    let unknown = bslco().arg("bogus").output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
}

#[test]
fn check_reports_semantic_errors_like_run() {
    let dir = std::env::temp_dir().join(format!("bslco_check_sem_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("unknown.os");
    std::fs::write(&script, "Сообщить(Неизвестно);\n").unwrap();
    let output = bslco()
        .args(["check", script.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains("error[sem.unknown_identifier]"),
        "check must report the same bind error run fails on: {stdout}"
    );
    assert!(
        stdout.contains("1 files checked, 1 errors"),
        "stdout: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
