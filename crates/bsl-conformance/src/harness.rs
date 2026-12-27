//! Compatibility re-exports for the shared runtime test host.
//!
//! The host objects live in `bsl_runtime::test_host` so static AOT runners
//! can share them without depending on the VM or compiler.

pub use bsl_runtime::test_host::{AssertRootHost, AssertionHost, UnitTestHost, UnitTestState};
