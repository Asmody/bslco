//! Reference (OneScript corpus) harness layer.
//!
//! Since the 2026-12 audits (item 3.3) the script-execution service layer —
//! VM session composition, script/test runs, compile helpers — lives in
//! [`bsl-host`]; this crate keeps the reference suites and re-exports the
//! host surface so existing suites and tests keep their import paths.
pub use bsl_host::*;
