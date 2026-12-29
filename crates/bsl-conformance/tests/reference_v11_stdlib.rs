//! VM reference parity suite for v1.1 standard library compatibility.
//!
//! Runs the external OneScript stdlib files that are not part of the frozen
//! v1.0 set (505 tests in 36 files), both normally and with GC stress enabled.
//! Together with the frozen v1.0 suites this gives 54 files / 742 tests.
//! Reference files are only read, never modified, and no internet access is
//! required.

use std::path::Path;

use bsl_conformance::{
    run_test_file_from, run_test_file_with_gc_stress_from, RunError, TestReport,
};

const TARGETS: &[(&str, usize, bool)] = &[
    ("ValueTableIndex.os", 8, true),
    ("StrGetLine.os", 4, true),
    ("binarydata.os", 3, true),
    ("BinaryData-global.os", 16, true),
    ("binary-objects.os", 25, true),
    ("hash.os", 12, true),
    ("datahashing-from-stream.os", 3, true),
    ("json/test-json_date.os", 19, true),
    ("json/test-json_reader.os", 21, true),
    ("json/test-json_writer.os", 17, true),
    ("typedescription.os", 27, true),
    ("xmlread.os", 21, true),
    ("xmlwrite.os", 32, true),
    ("global-new.os", 17, true),
    ("random.os", 3, true),
    ("delegate-action.os", 6, true),
    ("customToString.os", 2, true),
    ("message-output.os", 1, false),
];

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
    let normal = run_test_file_from(path, root);
    let stress = run_test_file_with_gc_stress_from(path, root);
    let context = format!(
        "normal:\n{}\nstress:\n{}",
        format_outcome(file, &normal),
        format_outcome(file, &stress)
    );

    let normal =
        normal.unwrap_or_else(|error| panic!("{file}: run_test_file failed: {error}\n{context}"));
    let stress = stress.unwrap_or_else(|error| {
        panic!("{file}: run_test_file_with_gc_stress failed: {error}\n{context}")
    });

    assert_eq!(
        normal.total_tests, expected_tests,
        "{file}: unexpected normal total\n{context}"
    );
    assert_eq!(
        normal.failed_tests, 0,
        "{file}: normal reference tests failed\n{context}"
    );
    assert!(normal.ok(), "{file}: normal report is not ok\n{context}");
    if require_checks {
        assert!(
            normal.checks > 0,
            "{file}: expected at least one normal assertion check\n{context}"
        );
    }

    assert_eq!(
        stress.total_tests, normal.total_tests,
        "{file}: stress total differs from normal\n{context}"
    );
    assert_eq!(
        stress.passed_tests, normal.passed_tests,
        "{file}: stress passed differs from normal\n{context}"
    );
    assert_eq!(
        stress.failed_tests, 0,
        "{file}: stress reference tests failed\n{context}"
    );
    assert_eq!(
        stress.checks, normal.checks,
        "{file}: stress checks differ from normal\n{context}"
    );
    assert!(stress.ok(), "{file}: stress report is not ok\n{context}");
    if require_checks {
        assert!(
            stress.checks > 0,
            "{file}: expected at least one stress assertion check\n{context}"
        );
    }
}

#[test]
#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at OneScript tests directory"]
fn v11_stdlib_reference_tests_pass_on_vm_normal_and_gc_stress() {
    let root = std::env::var("BSLCO_REFERENCE_TESTS").expect("BSLCO_REFERENCE_TESTS");
    let root = Path::new(&root);
    let expected_total: usize = TARGETS.iter().map(|(_, count, _)| *count).sum();
    assert_eq!(
        expected_total, 237,
        "v1.1 target table must total 237 tests"
    );
    const FROZEN_V10_TESTS: usize = 505;
    assert_eq!(
        expected_total + FROZEN_V10_TESTS,
        742,
        "total reference coverage must be 742 tests"
    );

    let mut total = 0usize;
    for (file, expected_tests, require_checks) in TARGETS {
        run_vm_pair(&root.join(file), file, *expected_tests, *require_checks);
        total += *expected_tests;
    }
    assert_eq!(total, expected_total, "unexpected total test count");
}
