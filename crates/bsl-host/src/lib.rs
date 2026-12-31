//! Script-execution host: the service layer used by the CLI and reference
//! harnesses (VM session composition, script/test runs, compile helpers).
//!
//! Split from `bsl-conformance` (audit 2026-12-29/30, item 3.3): production
//! launch must not live in a crate named as a test suite. `bsl-conformance`
//! re-exports this surface for its reference suites.

mod compile;
mod report;
mod session;

pub use bsl_runtime::test_host::{AssertRootHost, AssertionHost, UnitTestHost, UnitTestState};
pub use bsl_semantics::standard_registry;
pub use compile::{
    compile_file, compile_file_air, compile_file_air_with_paths, compile_file_air_with_sources,
    compile_source, validate_source, CompileError,
};
pub use report::{
    run_script_file, run_script_file_with_args, run_test_file, run_test_file_from,
    run_test_file_with_gc_stress, run_test_file_with_gc_stress_from, run_test_files, RunError,
    ScriptOutcome, ScriptRun, TestFailure, TestReport,
};
