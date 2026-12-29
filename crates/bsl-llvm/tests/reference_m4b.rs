//! Static reference AOT parity suite for M4b.
//!
//! Runs the dynamic-free reference test files on the VM (normal and GC
//! stress), builds each file into a native static AOT test executable, runs
//! the executable from the test file's canonical parent directory (the same
//! working directory as `bsl_conformance::run_test_file`) with and without
//! `BSLCO_GC_STRESS=1`, and asserts exact parity of test counts, checks and
//! output. Reference files are only read, never modified.
//!
//! Toolchain-dependent parts skip cleanly only when clang/linker discovery
//! fails; a missing runtime static library panics loudly, matching
//! `aot_e2e.rs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use bsl_conformance::{run_test_file, run_test_file_with_gc_stress, TestReport};
use bsl_llvm::{
    build_test_executable, discover_toolchain, find_runtime_staticlib, AotTarget, BuildOptions,
};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let mut path = std::env::temp_dir();
        path.push(format!(
            "bslco_ref_m4b_{name}_{}_{}_{}",
            std::process::id(),
            id,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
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

enum BuildSupportError {
    Toolchain(String),
    RuntimeLib(String),
}

static BUILD_SUPPORT: OnceLock<Result<(), BuildSupportError>> = OnceLock::new();

/// Returns `true` when the local toolchain and runtime static library are
/// available; skips only when clang/linker discovery fails.
fn require_build_support() -> bool {
    match BUILD_SUPPORT.get_or_init(|| {
        discover_toolchain()
            .map(|_| ())
            .map_err(|error| BuildSupportError::Toolchain(error.to_string()))?;
        find_runtime_staticlib()
            .map(|_| ())
            .map_err(|error| BuildSupportError::RuntimeLib(error.to_string()))
    }) {
        Ok(()) => true,
        Err(BuildSupportError::Toolchain(message)) => {
            eprintln!("skipping AOT reference suite: toolchain unavailable: {message}");
            false
        }
        Err(BuildSupportError::RuntimeLib(message)) => panic!(
            "AOT toolchain is present but the runtime static library is unavailable: {message}. \
             Build it first with `cargo build -p bsl-runtime`."
        ),
    }
}

/// Fixed static reference target table: 26 files, 297 tests on Windows /
/// 294 on Linux (`formatting.os` has 16 Windows / 13 Linux tests).
fn static_reference_targets() -> Vec<(&'static str, usize)> {
    let formatting = if cfg!(windows) { 16 } else { 13 };
    vec![
        ("values-test.os", 1),
        ("example-test.os", 1),
        ("goto.os", 10),
        ("structure.os", 11),
        ("collections.os", 9),
        ("bitwise.os", 6),
        ("global-json.os", 30),
        ("stringoperations.os", 48),
        ("array.os", 4),
        ("fixed-array.os", 4),
        ("fixed-structure.os", 10),
        ("fixed-map.os", 8),
        ("value-list.os", 23),
        ("valuetree.os", 15),
        ("find-in-collections.os", 14),
        ("formatting.os", formatting),
        ("file-object.os", 16),
        ("temp-files.os", 5),
        ("encodings.os", 1),
        ("null-character-handling.os", 3),
        ("text-read.os", 11),
        ("symbols.os", 4),
        ("date-behavior.os", 20),
        ("math.os", 1),
        ("regex.os", 10),
        ("text-document.os", 16),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AotReport {
    total: usize,
    passed: usize,
    failed: usize,
    checks: usize,
}

fn parse_aot_report(stdout: &str) -> Option<AotReport> {
    let line = stdout
        .lines()
        .rev()
        .find(|line| line.trim_end_matches('\r').starts_with("AOT-REPORT "))?;
    let mut total = None;
    let mut passed = None;
    let mut failed = None;
    let mut checks = None;
    for token in line.split_whitespace().skip(1) {
        let (key, value) = token.split_once('=')?;
        let parsed = value.parse::<usize>().ok()?;
        match key {
            "total" => total = Some(parsed),
            "passed" => passed = Some(parsed),
            "failed" => failed = Some(parsed),
            "checks" => checks = Some(parsed),
            _ => return None,
        }
    }
    Some(AotReport {
        total: total?,
        passed: passed?,
        failed: failed?,
        checks: checks?,
    })
}

#[derive(Debug, Clone)]
struct AotOutcome {
    stdout: String,
    stderr: String,
    exit_code: i32,
}

fn run_exe(exe: &Path, cwd: &Path, gc_stress: bool, context: &str) -> AotOutcome {
    let mut command = Command::new(exe);
    command.current_dir(cwd);
    command.env_remove("BSLCO_GC_STRESS");
    if gc_stress {
        command.env("BSLCO_GC_STRESS", "1");
    }
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("failed to run {}: {error}", exe.display()));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let Some(exit_code) = output.status.code() else {
        panic!(
            "AOT executable terminated without an exit code\n{context}\nexe={}\ncwd={}\nraw status: {} ({:?})\nstdout:\n{}\nstderr:\n{}",
            exe.display(),
            cwd.display(),
            output.status,
            output.status,
            stdout,
            stderr
        );
    };
    AotOutcome {
        stdout,
        stderr,
        exit_code,
    }
}

fn report_summary(report: &TestReport) -> String {
    format!(
        "file={:?} module={:?} total={} passed={} failed={} checks={} failures={:?}",
        report.file,
        report.module,
        report.total_tests,
        report.passed_tests,
        report.failed_tests,
        report.checks,
        report.failures
    )
}

fn check_file(reference_root: &Path, file: &str, expected_tests: usize, skip_build: bool) {
    let path = reference_root.join(file);
    let canonical = fs::canonicalize(&path).unwrap_or_else(|error| {
        panic!(
            "cannot canonicalize reference test {file} at {}: {error}",
            path.display()
        )
    });
    let cwd = canonical
        .parent()
        .unwrap_or_else(|| panic!("reference test {file} has no parent directory"));

    let vm_normal = run_test_file(&path)
        .unwrap_or_else(|error| panic!("VM run_test_file failed for {file}: {error}"));
    let vm_stress = run_test_file_with_gc_stress(&path).unwrap_or_else(|error| {
        panic!("VM run_test_file_with_gc_stress failed for {file}: {error}")
    });

    assert_eq!(
        vm_normal.total_tests,
        expected_tests,
        "VM total mismatch for {file}: {}",
        report_summary(&vm_normal)
    );
    assert_eq!(
        vm_normal.failed_tests,
        0,
        "VM failures for {file}: {}",
        report_summary(&vm_normal)
    );
    assert!(
        vm_normal.ok(),
        "VM report not ok for {file}: {}",
        report_summary(&vm_normal)
    );
    assert_eq!(
        vm_stress.total_tests,
        vm_normal.total_tests,
        "VM stress total mismatch for {file}: stress={} normal={}",
        report_summary(&vm_stress),
        report_summary(&vm_normal)
    );
    assert_eq!(
        vm_stress.passed_tests,
        vm_normal.passed_tests,
        "VM stress passed mismatch for {file}: stress={} normal={}",
        report_summary(&vm_stress),
        report_summary(&vm_normal)
    );
    assert_eq!(
        vm_stress.failed_tests,
        0,
        "VM stress failures for {file}: {}",
        report_summary(&vm_stress)
    );
    assert_eq!(
        vm_stress.checks,
        vm_normal.checks,
        "VM stress checks mismatch for {file}: stress={} normal={}",
        report_summary(&vm_stress),
        report_summary(&vm_normal)
    );
    assert!(
        vm_stress.ok(),
        "VM stress report not ok for {file}: {}",
        report_summary(&vm_stress)
    );

    if skip_build {
        return;
    }

    let temp = TempDir::new(
        Path::new(file)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("reference"),
    );
    let exe_name = if cfg!(windows) {
        format!(
            "{}.exe",
            Path::new(file)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("reference")
        )
    } else {
        Path::new(file)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("reference")
            .to_string()
    };
    let exe = temp.path().join(exe_name);
    build_test_executable(
        &canonical,
        &exe,
        BuildOptions {
            target: AotTarget::host(),
            emit_llvm_dir: None,
            optimize: true,
        },
    )
    .unwrap_or_else(|error| panic!("build_test_executable failed for {file}: {error}"));
    assert!(
        exe.is_file(),
        "AOT test executable was not created for {file}: {}",
        exe.display()
    );

    let vm_context = format!(
        "file={file}\nVM report: {}\nVM stress report: {}",
        report_summary(&vm_normal),
        report_summary(&vm_stress)
    );
    let normal = run_exe(&exe, cwd, false, &vm_context);
    let stress = run_exe(&exe, cwd, true, &vm_context);

    let context = format!(
        "{vm_context}\nAOT normal exit={} stderr={:?}\nAOT normal stdout:\n{}\nAOT stress exit={} stderr={:?}\nAOT stress stdout:\n{}",
        normal.exit_code,
        normal.stderr,
        normal.stdout,
        stress.exit_code,
        stress.stderr,
        stress.stdout
    );

    assert_eq!(
        normal.exit_code, 0,
        "AOT normal exit code mismatch\n{context}"
    );
    assert!(
        normal.stderr.is_empty(),
        "AOT normal stderr must be empty\n{context}"
    );
    assert!(
        !normal
            .stdout
            .lines()
            .any(|line| line.starts_with("AOT-FAIL ")),
        "AOT normal run reported failures\n{context}"
    );
    let normal_report = parse_aot_report(&normal.stdout)
        .unwrap_or_else(|| panic!("AOT normal output has no AOT-REPORT line\n{context}"));
    assert_eq!(
        normal_report,
        AotReport {
            total: vm_normal.total_tests,
            passed: vm_normal.passed_tests,
            failed: vm_normal.failed_tests,
            checks: vm_normal.checks,
        },
        "AOT normal report mismatch\n{context}"
    );
    if vm_normal.checks > 0 {
        assert!(
            normal_report.checks > 0,
            "AOT report must retain non-zero checks reported by VM\n{context}"
        );
    }
    assert_eq!(
        normal_report.passed + normal_report.failed,
        normal_report.total,
        "AOT report counts must be consistent\n{context}"
    );

    assert_eq!(
        stress.exit_code, 0,
        "AOT GC-stress exit code mismatch\n{context}"
    );
    assert!(
        stress.stderr.is_empty(),
        "AOT GC-stress stderr must be empty\n{context}"
    );
    assert!(
        !stress
            .stdout
            .lines()
            .any(|line| line.starts_with("AOT-FAIL ")),
        "AOT GC-stress run reported failures\n{context}"
    );
    let stress_report = parse_aot_report(&stress.stdout)
        .unwrap_or_else(|| panic!("AOT GC-stress output has no AOT-REPORT line\n{context}"));
    assert_eq!(
        stress_report, normal_report,
        "AOT GC-stress report differs from normal run\n{context}"
    );
    assert_eq!(
        stress.stdout, normal.stdout,
        "AOT stdout differs between normal and GC-stress runs\n{context}"
    );
    assert_eq!(
        stress.stderr, normal.stderr,
        "AOT stderr differs between normal and GC-stress runs\n{context}"
    );
}

#[test]
#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at OneScript tests directory"]
fn static_reference_tests_pass_on_vm_and_aot_with_parity_and_gc_stress() {
    let reference_root = PathBuf::from(
        std::env::var("BSLCO_REFERENCE_TESTS")
            .expect("BSLCO_REFERENCE_TESTS must point at the OneScript tests directory"),
    );
    let targets = static_reference_targets();
    assert_eq!(
        targets.len(),
        26,
        "static reference target table must list 26 files"
    );
    let expected_total = if cfg!(windows) { 297 } else { 294 };
    let table_total: usize = targets.iter().map(|(_, count)| count).sum();
    assert_eq!(
        table_total, expected_total,
        "static reference target counts must sum to {expected_total}"
    );

    let skip_build = !require_build_support();
    let mut total_tests = 0usize;
    for (file, expected_tests) in &targets {
        check_file(&reference_root, file, *expected_tests, skip_build);
        total_tests += *expected_tests;
    }
    assert_eq!(
        total_tests, expected_total,
        "unexpected total test count across static reference files"
    );
}
