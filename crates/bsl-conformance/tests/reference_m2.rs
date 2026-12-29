use bsl_conformance::run_test_file;
use std::path::Path;

#[test]
#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at OneScript tests directory"]
fn first_reference_tests_pass_on_vm() {
    let root = std::env::var("BSLCO_REFERENCE_TESTS").expect("BSLCO_REFERENCE_TESTS");
    for (file, expected_tests) in [
        ("values-test.os", 1usize),
        ("example-test.os", 1),
        ("goto.os", 10),
    ] {
        let report = run_test_file(&Path::new(&root).join(file)).expect("run test file");
        assert_eq!(report.total_tests, expected_tests, "{file}: {report:?}");
        assert_eq!(report.failed_tests, 0, "{file}: {report:?}");
        assert!(report.ok(), "{file}: {report:?}");
    }
}
