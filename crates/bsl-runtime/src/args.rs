//! Shared coercion helpers for runtime argument values.

use crate::error::RuntimeError;
use crate::heap::{Heap, HeapObject};
use crate::ops;
use crate::value::{ObjId, Value, ValueTag};

pub(crate) fn bsl(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(message.into())
}

pub(crate) fn is_missing(value: Value) -> bool {
    matches!(
        value.tag(),
        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
    )
}

pub(crate) fn string_arg(heap: &Heap, value: Value) -> Result<String, RuntimeError> {
    if value.tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(heap, value),
        });
    }
    ops::decode_string(heap, value)
}

pub(crate) fn optional_string(
    heap: &Heap,
    value: Option<Value>,
) -> Result<Option<String>, RuntimeError> {
    match value {
        None => Ok(None),
        Some(value) if is_missing(value) => Ok(None),
        Some(value) => Ok(Some(string_arg(heap, value)?)),
    }
}

pub(crate) fn bool_arg(
    heap: &Heap,
    value: Option<Value>,
    default: bool,
) -> Result<bool, RuntimeError> {
    match value {
        None => Ok(default),
        Some(value) if is_missing(value) => Ok(default),
        Some(value) if value.tag() == ValueTag::Bool => Ok(value.as_bool().unwrap_or(default)),
        Some(value) => Err(RuntimeError::TypeMismatch {
            expected: "Булево",
            actual: ops::type_name(heap, value),
        }),
    }
}

pub(crate) fn enum_value_name(heap: &Heap, value: Value, expected: &str) -> Option<String> {
    let id = value.as_obj()?;
    match heap.get(id).ok()? {
        HeapObject::EnumValue {
            enum_name,
            value_name,
        } if enum_name.eq_ignore_ascii_case(expected) => Some(value_name.clone()),
        _ => None,
    }
}

pub(crate) fn structure_get(heap: &Heap, id: ObjId, name: &str) -> Option<Value> {
    match heap.get(id).ok()? {
        HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => fields
            .iter()
            .find(|(key, _)| ops::names_equal_ci(key, name))
            .map(|(_, value)| *value),
        _ => None,
    }
}

pub(crate) fn single_builtin_arg(name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > 1 {
        return Err(RuntimeError::TypeMismatch {
            expected: "1 аргумент",
            actual: args.len().to_string(),
        });
    }
    Ok(args[0])
}
