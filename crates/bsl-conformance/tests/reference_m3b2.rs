use std::path::Path;

use bsl_conformance::run_test_file;

#[test]
#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at OneScript tests directory"]
fn m3b2_reference_tests_pass_on_vm() {
    let root = std::env::var("BSLCO_REFERENCE_TESTS").expect("BSLCO_REFERENCE_TESTS");
    let targets = [
        ("value-list.os", 23usize),
        ("valuetable.os", 59),
        ("valuetree.os", 15),
        ("find-in-collections.os", 14),
    ];

    for (file, expected_tests) in targets {
        let report = run_test_file(&Path::new(&root).join(file))
            .unwrap_or_else(|error| panic!("{file}: run_test_file failed: {error}"));
        assert_eq!(
            report.total_tests, expected_tests,
            "{file}: unexpected test count: {report:?}"
        );
        assert_eq!(
            report.failed_tests, 0,
            "{file}: reference tests failed: {report:?}"
        );
        assert!(report.ok(), "{file}: report is not ok: {report:?}");
        assert!(
            report.checks > 0,
            "{file}: expected at least one assertion check: {report:?}"
        );
    }
}
