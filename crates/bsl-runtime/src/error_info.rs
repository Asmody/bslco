use crate::decode_utf16;
use crate::encode_utf16;
use crate::heap::{Heap, HeapObject};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};
use crate::error::RuntimeError;

/// Source location attached to an explicitly raised error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorLocation {
    pub module: String,
    pub line: u32,
    pub source_line: String,
}

/// Heap state of an `ИнформацияОбОшибке` object.
#[derive(Debug, Clone, PartialEq)]
pub struct ErrorInfoState {
    pub description: Vec<u16>,
    pub cause: Option<Value>,
    pub location: Option<ErrorLocation>,
}

impl Default for ErrorInfoState {
    fn default() -> Self {
        Self {
            description: Vec::new(),
            cause: None,
            location: None,
        }
    }
}

/// Returns a fresh empty error-info state (empty description, no cause/location).
pub fn empty_error_info() -> ErrorInfoState {
    ErrorInfoState::default()
}

/// Computes the 1-based line number and source line text for a byte offset.
///
/// The offset is clamped to the source length; line boundaries are ASCII
/// newlines and a trailing carriage return is stripped from the line text.
pub fn source_line_at(source: &str, offset: usize) -> (u32, String) {
    let bytes = source.as_bytes();
    let offset = offset.min(bytes.len());
    let line_start = bytes[..offset]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let line_end = bytes[offset..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map(|index| offset + index)
        .unwrap_or(bytes.len());
    let line = bytes[..offset]
        .iter()
        .filter(|&&byte| byte == b'\n')
        .count() as u32
        + 1;
    let mut line_text = String::from_utf8_lossy(&bytes[line_start..line_end]).into_owned();
    if line_text.ends_with('\r') {
        line_text.pop();
    }
    (line, line_text)
}

/// Builds a location for `module` at byte `offset` within `source`.
pub fn location_from_source(module: &str, source: &str, offset: usize) -> ErrorLocation {
    let (line, source_line) = source_line_at(source, offset);
    ErrorLocation {
        module: module.to_string(),
        line,
        source_line,
    }
}

/// Returns the error-info heap state if `value` is an `ИнформацияОбОшибке`.
pub fn error_info_state<'a>(heap: &'a Heap, value: Value) -> Option<&'a ErrorInfoState> {
    if value.tag() != ValueTag::Obj {
        return None;
    }
    let id = value.as_obj()?;
    match heap.get(id).ok()? {
        HeapObject::ErrorInfo(state) => Some(state),
        _ => None,
    }
}

/// Returns true if `value` is an `ИнформацияОбОшибке` object.
pub fn is_error_info(heap: &Heap, value: Value) -> bool {
    error_info_state(heap, value).is_some()
}

fn error_info_description(state: &ErrorInfoState) -> String {
    decode_utf16(&state.description)
}

/// Short error description: ErrorInfo description, legacy Structure
/// `.Описание` fallback, else the value's string form.
pub fn short_description(heap: &Heap, value: Value) -> String {
    if let Some(state) = error_info_state(heap, value) {
        return error_info_description(state);
    }
    if value.tag() == ValueTag::Obj {
        if let Some(id) = value.as_obj() {
            if let Ok(HeapObject::Structure(fields) | HeapObject::FixedStructure(fields)) =
                heap.get(id)
            {
                if let Some((_, description)) = fields
                    .iter()
                    .find(|(key, _)| key.to_lowercase() == "описание")
                {
                    return ops::value_to_string(heap, *description).unwrap_or_default();
                }
            }
        }
    }
    ops::value_to_string(heap, value).unwrap_or_default()
}

fn format_rich(location: &ErrorLocation, description: &str) -> String {
    format!(
        "{{Модуль {}, Ошибка в строке: {}, {}}}",
        location.module, location.line, description
    )
}

fn format_detailed(location: &ErrorLocation, description: &str) -> String {
    format!(
        "{{Модуль {}, Ошибка в строке: {}\n{}\n{}}}",
        location.module, location.line, location.source_line, description
    )
}

/// Rich error description used by `ОписаниеОшибки`.
///
/// Located ErrorInfo values are rendered with module/line framing and no
/// source snippet; everything else falls back to the short description.
pub fn rich_description(heap: &Heap, value: Value) -> String {
    if let Some(state) = error_info_state(heap, value) {
        let description = error_info_description(state);
        if let Some(location) = &state.location {
            return format_rich(location, &description);
        }
        return description;
    }
    short_description(heap, value)
}

/// Detailed error description used by `ПодробноеПредставлениеОшибки`.
///
/// Includes the same module/line framing plus the source line text.
pub fn detailed_description(heap: &Heap, value: Value) -> String {
    if let Some(state) = error_info_state(heap, value) {
        let description = error_info_description(state);
        if let Some(location) = &state.location {
            return format_detailed(location, &description);
        }
        return description;
    }
    short_description(heap, value)
}

/// Applies BSL explicit-raise semantics to `value`:
///
/// * non-ErrorInfo values become a new ErrorInfo with the value's string form
///   as description, no cause and the supplied location;
/// * ErrorInfo values that already have a cause are returned unchanged,
///   preserving identity and cause;
/// * ErrorInfo values without a cause are wrapped with the original as cause
///   and the new location while preserving the original description.
pub fn prepare_raise(
    runtime: &mut Runtime,
    value: Value,
    location: Option<ErrorLocation>,
) -> Result<Value, RuntimeError> {
    let existing = if value.tag() == ValueTag::Obj {
        match value.as_obj().map(|id| runtime.heap.get(id)) {
            Some(Ok(HeapObject::ErrorInfo(state))) => Some(state.clone()),
            _ => None,
        }
    } else {
        None
    };
    if let Some(state) = existing {
        if state.cause.is_some() {
            return Ok(value);
        }
        let wrapper = ErrorInfoState {
            description: state.description,
            cause: Some(value),
            location,
        };
        return Ok(runtime.alloc_error_info_state(wrapper));
    }
    let description = ops::value_to_string(&runtime.heap, value)?;
    let state = ErrorInfoState {
        description: encode_utf16(&description),
        cause: None,
        location,
    };
    Ok(runtime.alloc_error_info_state(state))
}
