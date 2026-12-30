//! VM reference parity suite for v1.2 script-runtime compatibility.
//!
//! Reference files are only read, never modified, and no internet access is
//! required.

use std::path::Path;

use bsl_conformance::{
    run_test_file_from, run_test_file_with_gc_stress_from, RunError, TestReport,
};

const TARGETS: &[(&str, usize, bool)] = &[
    ("environment-variables.os", 4, true),
    // Requires the OneScript .NET build (oscript.dll) next to the corpus
    // checkout (or BSLCO_OSCRIPT_DIR): the fixtures spawn oscript itself.
    // CI runs the corpus without a runtime, so the file is skipped there.
    ("process.os", 11, true),
    ("sysinfo.os", 24, true),
    ("driveinfo.os", 10, true),
    ("timezones.os", 10, true),
];

fn expected_tests(file: &str, declared: usize) -> usize {
    if file == "sysinfo.os" && !cfg!(windows) {
        14
    } else {
        declared
    }
}

/// True when the OneScript runtime build is available for `process.os`
/// (Windows-only fixtures that spawn `cmd /c` and oscript itself).
fn process_runtime_available(root: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    std::env::var_os("BSLCO_OSCRIPT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            root.parent()
                .map(|parent| parent.join("src/oscript/bin/Release/net8.0"))
                .unwrap_or_default()
        })
        .join("oscript.dll")
        .is_file()
}

fn format_report(report: &TestReport) -> String {
    let failures = report
        .failures
        .iter()
        .map(|failure| format!("  test={:?} message={:?}", failure.test, failure.message))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "file={:?} module={:?} total={} passed={} failed={} checks={}\nfailures:\n{}",
        report.file,
        report.module,
        report.total_tests,
        report.passed_tests,
        report.failed_tests,
        report.checks,
        failures
    )
}

fn format_outcome(file: &str, result: &Result<TestReport, RunError>) -> String {
    let body = match result {
        Ok(report) => format_report(report),
        Err(error) => format!("error={error}"),
    };
    format!("{file}: {body}")
}

fn run_vm_pair(path: &Path, file: &str, expected_tests: usize, require_checks: bool) {
    let root = path
        .ancestors()
        .nth(file.matches('/').count() + 1)
        .unwrap_or_else(|| Path::new("."));
    let previous_program_dir = std::env::var_os("BSLCO_PROGRAM_DIR");
    let mut set_program_dir = false;
    if file == "process.os" {
        let candidate = std::env::var_os("BSLCO_OSCRIPT_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                root.parent()
                    .map(|parent| parent.join("src/oscript/bin/Release/net8.0"))
                    .unwrap_or_default()
            });
        if candidate.join("oscript.dll").is_file() {
            std::env::set_var("BSLCO_PROGRAM_DIR", &candidate);
            set_program_dir = true;
        }
    }
    let normal = run_test_file_from(path, root);
    let stress = run_test_file_with_gc_stress_from(path, root);
    if set_program_dir {
        match previous_program_dir {
            Some(value) => std::env::set_var("BSLCO_PROGRAM_DIR", value),
            None => std::env::remove_var("BSLCO_PROGRAM_DIR"),
        }
    }
    let context = format!(
        "normal:\n{}\nstress:\n{}",
        format_outcome(file, &normal),
        format_outcome(file, &stress)
    );
    let normal = normal.unwrap_or_else(|error| panic!("{file}: run failed: {error}\n{context}"));
    let stress = stress.unwrap_or_else(|error| panic!("{file}: stress failed: {error}\n{context}"));
    assert_eq!(
        normal.total_tests, expected_tests,
        "{file}: total\n{context}"
    );
    assert_eq!(normal.failed_tests, 0, "{file}: failures\n{context}");
    assert!(normal.ok(), "{file}: report not ok\n{context}");
    if require_checks {
        assert!(normal.checks > 0, "{file}: expected checks\n{context}");
    }
    assert_eq!(
        stress.total_tests, normal.total_tests,
        "{file}: stress total\n{context}"
    );
    assert_eq!(
        stress.passed_tests, normal.passed_tests,
        "{file}: stress passed\n{context}"
    );
    assert_eq!(stress.failed_tests, 0, "{file}: stress failures\n{context}");
    assert_eq!(
        stress.checks, normal.checks,
        "{file}: stress checks\n{context}"
    );
    assert!(stress.ok(), "{file}: stress not ok\n{context}");
}

#[test]
#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at OneScript tests directory"]
fn v12_script_reference_tests_pass_on_vm_normal_and_gc_stress() {
    let root = std::env::var("BSLCO_REFERENCE_TESTS").expect("BSLCO_REFERENCE_TESTS");
    let root = Path::new(&root);
    // process.os needs the OneScript runtime build (see process_runtime_available);
    // when it is absent (CI runs the corpus without a runtime) the file is skipped
    // and the declared count drops out of the total.
    let process_runtime = process_runtime_available(root);
    if !process_runtime {
        eprintln!(
            "process.os: OneScript runtime not found, skipping (set BSLCO_OSCRIPT_DIR to enable)"
        );
    }
    let expected_total: usize = TARGETS
        .iter()
        .map(|(file, count, _)| {
            if *file == "process.os" && !process_runtime {
                0
            } else {
                expected_tests(file, *count)
            }
        })
        .sum();
    let mut total = 0usize;
    for (file, declared, require_checks) in TARGETS {
        if *file == "process.os" && !process_runtime {
            continue;
        }
        let count = expected_tests(file, *declared);
        run_vm_pair(&root.join(file), file, count, *require_checks && count > 0);
        total += count;
    }
    assert_eq!(total, expected_total);
}
