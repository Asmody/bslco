mod args;
pub mod aot;
pub mod aot_test;
pub mod builtins;
pub mod binary_buffer;
pub mod bitwise;
pub mod collections;
pub mod datetime;
pub mod decimal;
pub mod encoding;
pub mod error;
pub mod error_info;
pub mod filesystem;
pub mod format;
pub mod hashing;
pub mod heap;
pub mod http;
pub mod json;
pub mod gzip;
pub mod events;
pub mod drive_info;
pub mod system_info;
pub mod process;
pub mod console;
pub mod json_state;
pub mod math;
pub mod ops;
pub mod regex;
pub mod runtime;
pub mod streams;
pub mod strings;
pub mod table;
mod tabular;
pub mod test_host;
pub mod text_document;
pub mod tree;
pub mod value;
pub mod xml;
pub mod xml_stream;

pub use aot::{
    bsl_rt_internal_error, bsl_rt_output_capture, AotFrame, AotRuntime, ModuleState,
};
pub use aot_test::bsl_run_test_module;
pub use decimal::Decimal;
pub use encoding::{base64_decode, base64_encode, format_uuid, parse_uuid};
pub use error::RuntimeError;
pub use error_info::{ErrorInfoState, ErrorLocation};
pub use heap::{
    CallableValue, Heap, HeapObject, HostId, IteratorState, MapState, RefTarget,
};
pub use ops::{
    parse_date_literal, parse_number_literal, to_bool, type_name, value_to_string, values_equal,
    BinOp, DateLiteral, NumberLiteral, UnOp,
};
pub use runtime::{HostObject, Runtime};
pub use value::{ObjId, Value, ValueTag};

/// Encodes a Rust string as UTF-16 code units.
pub fn encode_utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Decodes UTF-16 code units into a Rust string, replacing lone surrogates.
pub fn decode_utf16(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

fn invalid_literal(message: &str) -> RuntimeError {
    RuntimeError::InvalidOperand(format!("Некорректный строковый литерал: {message}"))
}

fn skip_trivia(bytes: &[u8], mut pos: usize) -> usize {
    loop {
        if pos >= bytes.len() {
            return pos;
        }
        match bytes[pos] {
            b' ' | b'\t' | b'\r' | b'\n' => pos += 1,
            b'/' if bytes.get(pos + 1) == Some(&b'/') => {
                pos += 2;
                while pos < bytes.len() && bytes[pos] != b'\n' && bytes[pos] != b'\r' {
                    pos += 1;
                }
            }
            _ => return pos,
        }
    }
}

/// Mirrors the lexer's multiline continuation scan: from a newline, skip line
/// endings, indentation, blank lines and comment-only lines until a line that
/// starts with `|`. Returns the position right after `|`.
fn find_multiline_continuation(bytes: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        if pos >= bytes.len() {
            return None;
        }
        if bytes[pos] == b'\r' {
            pos += 1;
        }
        if bytes.get(pos) == Some(&b'\n') {
            pos += 1;
        }
        if pos >= bytes.len() {
            return None;
        }
        while matches!(bytes.get(pos), Some(b' ') | Some(b'\t')) {
            pos += 1;
        }
        match bytes.get(pos) {
            Some(b'|') => return Some(pos + 1),
            Some(b'/') if bytes.get(pos + 1) == Some(&b'/') => {
                while pos < bytes.len() && bytes[pos] != b'\n' && bytes[pos] != b'\r' {
                    pos += 1;
                }
            }
            Some(b'\r') | Some(b'\n') => {}
            _ => return None,
        }
    }
}

/// Decodes a raw BSL string literal (one or more adjacent string tokens as
/// sliced from source, including trivia between them). Segment quotes are
/// stripped, doubled quotes become a single quote, adjacent string tokens are
/// joined with `\n`, and multiline `|` continuations keep a single `\n` with
/// the pipe marker and indentation removed.
pub fn decode_string_literal(raw: &str) -> Result<String, RuntimeError> {
    let bytes = raw.as_bytes();
    let mut pos = skip_trivia(bytes, 0);
    if bytes.get(pos) != Some(&b'"') {
        return Err(invalid_literal("ожидалась открывающая кавычка"));
    }
    let mut result = String::new();
    loop {
        if bytes.get(pos) != Some(&b'"') {
            return Err(invalid_literal("ожидалась открывающая кавычка"));
        }
        pos += 1;
        loop {
            if pos >= bytes.len() {
                return Err(invalid_literal("незавершённый литерал"));
            }
            match bytes[pos] {
                b'"' => {
                    if bytes.get(pos + 1) == Some(&b'"') {
                        result.push('"');
                        pos += 2;
                    } else {
                        pos += 1;
                        break;
                    }
                }
                b'\r' | b'\n' => {
                    if let Some(next) = find_multiline_continuation(bytes, pos) {
                        result.push('\n');
                        pos = next;
                    } else {
                        return Err(invalid_literal("незавершённый литерал"));
                    }
                }
                _ => {
                    let ch = raw[pos..]
                        .chars()
                        .next()
                        .ok_or_else(|| invalid_literal("неожиданный конец литерала"))?;
                    result.push(ch);
                    pos += ch.len_utf8();
                }
            }
        }
        pos = skip_trivia(bytes, pos);
        if pos >= bytes.len() {
            break;
        }
        if bytes[pos] == b'"' {
            result.push('\n');
            continue;
        }
        return Err(invalid_literal("неожиданные символы после литерала"));
    }
    Ok(result)
}
