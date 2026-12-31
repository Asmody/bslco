//! FFI shell for the AOT runtime (stage 3.6): owns the C ABI surface and
//! the `bsl_runtime` staticlib artifact. The pure runtime model lives in
//! `bsl-rt-core` and the `Runtime` facade with every domain module in
//! `bsl-rt-stdlib`; both are re-exported here, so every existing path keeps
//! working.
pub mod aot;
pub mod aot_test;

pub use bsl_rt_core::Decimal;
pub mod decimal {
    pub use bsl_rt_core::decimal::{Decimal, MAX_SCALE};
}
pub use bsl_rt_core::RuntimeError;
pub mod error {
    pub use bsl_rt_core::RuntimeError;
}

pub use bsl_rt_core::encoding;
pub use bsl_rt_core::heap;
pub use bsl_rt_core::ops;
pub use bsl_rt_core::value;

pub use bsl_rt_stdlib::binary_buffer;
pub use bsl_rt_stdlib::bitwise;
pub use bsl_rt_stdlib::builtins;
pub use bsl_rt_stdlib::collections;
pub use bsl_rt_stdlib::console;
pub use bsl_rt_stdlib::datetime;
pub use bsl_rt_stdlib::drive_info;
pub use bsl_rt_stdlib::error_info;
pub use bsl_rt_stdlib::events;
pub use bsl_rt_stdlib::filesystem;
pub use bsl_rt_stdlib::format;
pub use bsl_rt_stdlib::gzip;
pub use bsl_rt_stdlib::hashing;
pub use bsl_rt_stdlib::http;
pub use bsl_rt_stdlib::json;
pub use bsl_rt_stdlib::json_state;
pub use bsl_rt_stdlib::math;
pub use bsl_rt_stdlib::process;
pub use bsl_rt_stdlib::regex;
pub use bsl_rt_stdlib::runtime;
pub use bsl_rt_stdlib::streams;
pub use bsl_rt_stdlib::strings;
pub use bsl_rt_stdlib::system_info;
pub use bsl_rt_stdlib::table;
pub use bsl_rt_stdlib::test_host;
pub use bsl_rt_stdlib::text_document;
pub use bsl_rt_stdlib::tree;
pub use bsl_rt_stdlib::xml;
pub use bsl_rt_stdlib::xml_stream;

pub use aot::{bsl_rt_internal_error, bsl_rt_output_capture, AotFrame, AotRuntime, ModuleState};
pub use aot_test::bsl_run_test_module;

pub use bsl_rt_core::encoding::{base64_decode, base64_encode, format_uuid, parse_uuid};

pub use bsl_rt_core::heap::{
    CallableValue, Heap, HeapObject, HostId, IteratorState, MapState, RefTarget,
};
pub use bsl_rt_core::ops::{
    parse_date_literal, parse_number_literal, to_bool, type_name, value_to_string, values_equal,
    BinOp, DateLiteral, NumberLiteral, UnOp,
};
pub use bsl_rt_core::value::{ObjId, Value, ValueTag};
pub use bsl_rt_core::{decode_utf16, encode_utf16};
pub use bsl_rt_stdlib::error_info::{ErrorInfoState, ErrorLocation};
pub use bsl_rt_stdlib::runtime::{HostObject, Runtime};

pub use bsl_rt_core::decode_string_literal;
