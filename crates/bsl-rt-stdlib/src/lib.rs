//! Runtime standard library (stage 3.6): the `Runtime` facade, its
//! dispatchers and every BSL domain module.
//!
//! `bsl-rt-core` provides the pure value, heap and operation model; this
//! crate owns the `Runtime` state (heap + hosts + globals + named builtins)
//! and everything that operates on domain objects. The FFI shell stays in
//! `bsl-runtime`, which re-exports this crate so all public paths keep
//! working and the `bsl_runtime.lib`/`libbsl_runtime.a` artifact name is
//! preserved.
pub mod binary_buffer;
pub mod bitwise;
pub mod builtins;
pub mod collections;
pub mod console;
pub mod datetime;
pub mod drive_info;
pub mod error_info;
pub mod events;
pub mod filesystem;
pub mod format;
pub mod gzip;
pub mod hashing;
pub mod http;
pub mod json;
pub mod json_state;
pub mod math;
pub mod process;
pub mod regex;
pub mod runtime;
pub mod streams;
pub mod strings;
pub mod system_info;
pub mod table;
mod tabular;
pub mod test_host;
pub mod text_document;
pub mod tree;
pub mod xml;
pub mod xml_stream;

// Core model re-exports so the domain modules keep their `crate::...` paths.
pub use bsl_rt_core::args;
pub use bsl_rt_core::decimal;
pub use bsl_rt_core::encoding;
pub use bsl_rt_core::error;
pub use bsl_rt_core::heap;
pub use bsl_rt_core::ops;
pub use bsl_rt_core::value;
pub use bsl_rt_core::{decode_utf16, encode_utf16};

pub use bsl_rt_core::encoding::{base64_decode, base64_encode, format_uuid, parse_uuid};
pub use bsl_rt_core::heap::{
    CallableValue, Heap, HeapObject, HostId, IteratorState, MapState, RefTarget,
};
pub use bsl_rt_core::ops::{
    parse_date_literal, parse_number_literal, to_bool, type_name, value_to_string, values_equal,
    BinOp, DateLiteral, NumberLiteral, UnOp,
};
pub use bsl_rt_core::value::{ObjId, Value, ValueTag};
pub use bsl_rt_core::Decimal;
pub use bsl_rt_core::RuntimeError;
pub use error_info::{ErrorInfoState, ErrorLocation};
pub use runtime::{HostObject, Runtime};
