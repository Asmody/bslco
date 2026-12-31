//! Runtime core model (stage 3.6, increment 2): pure values, the heap state
//! machine, allocation helpers and operations with no dependency on the
//! runtime facade or any domain module.
//!
//! The runtime split (audit 2026-12-29/30) is: this crate holds the value
//! model (`Value`/`ObjId` re-exported from `bsl-abi`), the heap and every
//! heap-object state struct (including the state structs whose inherent impls
//! belong to the state itself: XML streaming state, process state, error
//! info), `ops`/`args`/`encoding`, the pure date arithmetic, the regex engine
//! and the re-exported decimal/error/literal contracts from `bsl-literal`.
//! `bsl-rt-stdlib` owns the `Runtime` facade,
//! its dispatchers and the domain modules; `bsl-runtime` stays the FFI shell
//! and keeps producing the `bsl_runtime.lib`/`libbsl_runtime.a` artifact.
pub mod args;
pub mod datetime;
pub mod decimal;
pub mod drive_info;
pub mod encoding;
pub mod error;
pub mod error_info;
pub mod hashing;
pub mod heap;
pub mod ops;
pub mod process;
pub mod regex;
pub mod value;
pub mod xml_stream;

pub use bsl_literal::{decode_string_literal, encode_string_literal};
pub use decimal::Decimal;
pub use error::RuntimeError;

/// Encodes a Rust string as UTF-16 code units.
pub fn encode_utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Decodes UTF-16 code units into a Rust string, replacing lone surrogates.
pub fn decode_utf16(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}
