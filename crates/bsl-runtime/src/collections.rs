use crate::error::RuntimeError;
use crate::heap::{Heap, HeapObject};
use crate::ops::{
    decode_string, index_to_i64, values_equal, zero_based_position,
};
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

pub(crate) const READ_ONLY_COLLECTION_MESSAGE: &str =
    "Индексированное значение доступно только для чтения";
pub(crate) const FIXED_MAP_MISSING_KEY_MESSAGE: &str =
    "Значение, соответствующее ключу, не задано";

pub(crate) fn read_only_error() -> RuntimeError {
    RuntimeError::Bsl(READ_ONLY_COLLECTION_MESSAGE.to_string())
}

pub(crate) fn fixed_map_missing_key_error() -> RuntimeError {
    RuntimeError::Bsl(FIXED_MAP_MISSING_KEY_MESSAGE.to_string())
}

pub(crate) fn is_array_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "добавить"
            | "количество"
            | "очистить"
            | "скопировать"
            | "вставить"
            | "удалить"
            | "найти"
            | "вграница"
    )
}

pub(crate) fn is_fixed_array_method(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "количество" | "вграница")
}

pub(crate) fn is_structure_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "вставить" | "удалить" | "свойство" | "количество" | "очистить"
    )
}

pub(crate) fn is_fixed_structure_method(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "количество" | "свойство")
}

pub(crate) fn is_map_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "вставить" | "получить" | "удалить" | "количество" | "очистить"
    )
}

pub(crate) fn is_fixed_map_method(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "количество" | "получить")
}

fn expect_args(name: &str, args: &[Value], expected: usize) -> Result<(), RuntimeError> {
    if args.len() < expected {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > expected {
        return Err(RuntimeError::TypeMismatch {
            expected: "ожидалось другое число аргументов",
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

/// Parses a `Структура`-style comma-separated key list: trims segments,
/// skips empty segments and rejects keys that are not identifiers.
pub(crate) fn parse_structure_keys(text: &str) -> Result<Vec<String>, RuntimeError> {
    let mut keys = Vec::new();
    for segment in text.split(',') {
        let key = segment.trim();
        if key.is_empty() {
            continue;
        }
        validate_structure_key(key)?;
        keys.push(key.to_string());
    }
    Ok(keys)
}

pub(crate) fn validate_structure_key(key: &str) -> Result<(), RuntimeError> {
    let mut chars = key.chars();
    let first = chars.next().unwrap_or(' ');
    let valid = (first.is_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_alphanumeric() || ch == '_');
    if valid {
        Ok(())
    } else {
        Err(RuntimeError::Bsl(format!(
            "Недопустимое значение ключа Структуры: {key}"
        )))
    }
}

fn find_field_index(fields: &[(String, Value)], name: &str) -> Option<usize> {
    if let Some(position) = fields.iter().position(|(field, _)| field == name) {
        return Some(position);
    }
    let key = name.to_lowercase();
    fields
        .iter()
        .position(|(field, _)| field.to_lowercase() == key)
}

fn lookup_field(fields: &[(String, Value)], name: &str) -> Option<Value> {
    find_field_index(fields, name).map(|position| fields[position].1)
}

pub(crate) fn structure_get_field(
    heap: &Heap,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let fields = match heap.get(id)? {
        HeapObject::Structure(fields) => fields,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась структура".to_string(),
            ))
        }
    };
    Ok(lookup_field(fields, name))
}

pub(crate) fn fixed_structure_get_field(
    heap: &Heap,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let fields = match heap.get(id)? {
        HeapObject::FixedStructure(fields) => fields,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась фиксированная структура".to_string(),
            ))
        }
    };
    Ok(lookup_field(fields, name))
}

/// Validates a Structure field key and inserts or replaces it
/// case-insensitively. Existing key spelling is preserved on replacement.
pub(crate) fn insert_structure_field(
    fields: &mut Vec<(String, Value)>,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    validate_structure_key(name)?;
    match find_field_index(fields, name) {
        Some(position) => fields[position].1 = value,
        None => fields.push((name.to_string(), value)),
    }
    Ok(())
}

pub(crate) fn structure_set_field(
    heap: &mut Heap,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    let fields = match heap.get_mut(id)? {
        HeapObject::Structure(fields) => fields,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась структура".to_string(),
            ))
        }
    };
    insert_structure_field(fields, name, value)
}

pub(crate) fn array_index_get(
    heap: &Heap,
    id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let numeric_index = index_to_i64(heap, index)?;
    let items = match heap.get(id)? {
        HeapObject::Array(items) | HeapObject::FixedArray(items) => items,
        _ => return Err(RuntimeError::InvalidOperand("Ожидался массив".to_string())),
    };
    let position = zero_based_position(numeric_index, items.len())?;
    Ok(items[position])
}

pub(crate) fn array_index_set(
    heap: &mut Heap,
    id: ObjId,
    index: Value,
    value: Value,
) -> Result<(), RuntimeError> {
    let numeric_index = index_to_i64(heap, index)?;
    match heap.get_mut(id)? {
        HeapObject::Array(items) => {
            let position = zero_based_position(numeric_index, items.len())?;
            items[position] = value;
            Ok(())
        }
        HeapObject::FixedArray(_) => Err(read_only_error()),
        _ => Err(RuntimeError::InvalidOperand("Ожидался массив".to_string())),
    }
}

fn array_items<'a>(runtime: &'a Runtime, id: ObjId) -> Result<&'a Vec<Value>, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::Array(items) => Ok(items),
        _ => Err(RuntimeError::InvalidOperand("Ожидался массив".to_string())),
    }
}

fn array_items_mut<'a>(
    runtime: &'a mut Runtime,
    id: ObjId,
) -> Result<&'a mut Vec<Value>, RuntimeError> {
    match runtime.heap.get_mut(id)? {
        HeapObject::Array(items) => Ok(items),
        _ => Err(RuntimeError::InvalidOperand("Ожидался массив".to_string())),
    }
}

fn fixed_array_items<'a>(heap: &'a Heap, id: ObjId) -> Result<&'a Vec<Value>, RuntimeError> {
    match heap.get(id)? {
        HeapObject::FixedArray(items) => Ok(items),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался фиксированный массив".to_string(),
        )),
    }
}

pub(crate) fn call_array_method(
    runtime: &mut Runtime,
    array_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match name.to_lowercase().as_str() {
        "добавить" => {
            expect_args(name, args, 1)?;
            let value = runtime.deref_value(args[0])?;
            array_items_mut(runtime, array_id)?.push(value);
            Ok(Value::undefined())
        }
        "количество" => {
            expect_args(name, args, 0)?;
            let len = array_items(runtime, array_id)?.len();
            Ok(Value::int(len as i64))
        }
        "вграница" => {
            expect_args(name, args, 0)?;
            let len = array_items(runtime, array_id)?.len();
            Ok(Value::int(len as i64 - 1))
        }
        "очистить" => {
            expect_args(name, args, 0)?;
            array_items_mut(runtime, array_id)?.clear();
            Ok(Value::undefined())
        }
        "скопировать" => {
            expect_args(name, args, 0)?;
            let items = array_items(runtime, array_id)?.clone();
            Ok(runtime.alloc_array(items))
        }
        "вставить" => {
            expect_args(name, args, 2)?;
            let index_value = runtime.deref_value(args[0])?;
            let inserted = runtime.deref_value(args[1])?;
            let numeric_index = index_to_i64(&runtime.heap, index_value)?;
            let len = array_items(runtime, array_id)?.len();
            if numeric_index < 0 || numeric_index as u128 > len as u128 {
                return Err(RuntimeError::IndexOutOfBounds(format!(
                    "индекс {numeric_index} вне диапазона 0..={len}"
                )));
            }
            let position = usize::try_from(numeric_index).map_err(|_| {
                RuntimeError::IndexOutOfBounds(format!(
                    "индекс {numeric_index} вне диапазона 0..={len}"
                ))
            })?;
            array_items_mut(runtime, array_id)?.insert(position, inserted);
            Ok(Value::undefined())
        }
        "удалить" => {
            expect_args(name, args, 1)?;
            let index_value = runtime.deref_value(args[0])?;
            let numeric_index = index_to_i64(&runtime.heap, index_value)?;
            let len = array_items(runtime, array_id)?.len();
            let position = zero_based_position(numeric_index, len)?;
            let removed = array_items_mut(runtime, array_id)?.remove(position);
            Ok(removed)
        }
        "найти" => {
            expect_args(name, args, 1)?;
            let needle = runtime.deref_value(args[0])?;
            let heap = &runtime.heap;
            let items = match heap.get(array_id)? {
                HeapObject::Array(items) => items,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался массив".to_string(),
                    ))
                }
            };
            for (position, item) in items.iter().enumerate() {
                if values_equal(heap, *item, needle)? {
                    return Ok(Value::int(position as i64));
                }
            }
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_fixed_array_method(
    runtime: &mut Runtime,
    array_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match name.to_lowercase().as_str() {
        "количество" => {
            expect_args(name, args, 0)?;
            let len = fixed_array_items(&runtime.heap, array_id)?.len();
            Ok(Value::int(len as i64))
        }
        "вграница" => {
            expect_args(name, args, 0)?;
            let len = fixed_array_items(&runtime.heap, array_id)?.len();
            Ok(Value::int(len as i64 - 1))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_structure_method(
    runtime: &mut Runtime,
    structure_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match name.to_lowercase().as_str() {
        "вставить" => {
            expect_args(name, args, 2)?;
            let key_value = runtime.deref_value(args[0])?;
            let field_value = runtime.deref_value(args[1])?;
            let key = decode_string(&runtime.heap, key_value)?;
            structure_set_field(&mut runtime.heap, structure_id, &key, field_value)?;
            Ok(Value::undefined())
        }
        "удалить" => {
            expect_args(name, args, 1)?;
            let key_value = runtime.deref_value(args[0])?;
            let key = decode_string(&runtime.heap, key_value)?;
            let fields = match runtime.heap.get_mut(structure_id)? {
                HeapObject::Structure(fields) => fields,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась структура".to_string(),
                    ))
                }
            };
            if let Some(position) = find_field_index(fields, &key) {
                fields.remove(position);
            }
            Ok(Value::undefined())
        }
        "очистить" => {
            expect_args(name, args, 0)?;
            let fields = match runtime.heap.get_mut(structure_id)? {
                HeapObject::Structure(fields) => fields,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась структура".to_string(),
                    ))
                }
            };
            fields.clear();
            Ok(Value::undefined())
        }
        "свойство" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 2 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "1 или 2 аргумента",
                    actual: args.len().to_string(),
                });
            }
            let key_value = runtime.deref_value(args[0])?;
            let key = decode_string(&runtime.heap, key_value)?;
            let found = structure_get_field(&runtime.heap, structure_id, &key)?;
            let exists = found.is_some();
            if args.len() == 2 {
                let value = found.unwrap_or(Value::undefined());
                runtime.ref_set(args[1], value)?;
            }
            Ok(Value::bool(exists))
        }
        "количество" => {
            expect_args(name, args, 0)?;
            let fields = match runtime.heap.get(structure_id)? {
                HeapObject::Structure(fields) => fields,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась структура".to_string(),
                    ))
                }
            };
            Ok(Value::int(fields.len() as i64))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_fixed_structure_method(
    runtime: &mut Runtime,
    structure_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match name.to_lowercase().as_str() {
        "свойство" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 2 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "1 или 2 аргумента",
                    actual: args.len().to_string(),
                });
            }
            let key_value = runtime.deref_value(args[0])?;
            let key = decode_string(&runtime.heap, key_value)?;
            let found = fixed_structure_get_field(&runtime.heap, structure_id, &key)?;
            let exists = found.is_some();
            if args.len() == 2 {
                let value = found.unwrap_or(Value::undefined());
                runtime.ref_set(args[1], value)?;
            }
            Ok(Value::bool(exists))
        }
        "количество" => {
            expect_args(name, args, 0)?;
            let fields = match runtime.heap.get(structure_id)? {
                HeapObject::FixedStructure(fields) => fields,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась фиксированная структура".to_string(),
                    ))
                }
            };
            Ok(Value::int(fields.len() as i64))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn map_entries<'a>(
    heap: &'a Heap,
    id: ObjId,
) -> Result<&'a Vec<(Value, Value)>, RuntimeError> {
    match heap.get(id)? {
        HeapObject::Map(entries) | HeapObject::FixedMap(entries) => Ok(entries),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалось соответствие".to_string(),
        )),
    }
}

fn map_position(heap: &Heap, id: ObjId, key: Value) -> Result<Option<usize>, RuntimeError> {
    let entries = map_entries(heap, id)?;
    for (position, (existing, _)) in entries.iter().enumerate() {
        if values_equal(heap, *existing, key)? {
            return Ok(Some(position));
        }
    }
    Ok(None)
}

pub(crate) fn map_find(
    heap: &Heap,
    id: ObjId,
    key: Value,
) -> Result<Option<Value>, RuntimeError> {
    match map_position(heap, id, key)? {
        Some(position) => {
            let entries = map_entries(heap, id)?;
            Ok(Some(entries[position].1))
        }
        None => Ok(None),
    }
}

pub(crate) fn fixed_map_index_get(
    heap: &Heap,
    id: ObjId,
    key: Value,
) -> Result<Value, RuntimeError> {
    match map_find(heap, id, key)? {
        Some(value) => Ok(value),
        None => Err(fixed_map_missing_key_error()),
    }
}

pub(crate) fn map_set(
    heap: &mut Heap,
    id: ObjId,
    key: Value,
    value: Value,
) -> Result<(), RuntimeError> {
    let position = map_position(heap, id, key)?;
    match heap.get_mut(id)? {
        HeapObject::Map(entries) => {
            match position {
                Some(position) => entries[position].1 = value,
                None => entries.push((key, value)),
            }
            Ok(())
        }
        HeapObject::FixedMap(_) => Err(read_only_error()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалось соответствие".to_string(),
        )),
    }
}

pub(crate) fn call_map_method(
    runtime: &mut Runtime,
    map_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match name.to_lowercase().as_str() {
        "вставить" => {
            expect_args(name, args, 2)?;
            let key = runtime.deref_value(args[0])?;
            let value = runtime.deref_value(args[1])?;
            map_set(&mut runtime.heap, map_id, key, value)?;
            Ok(Value::undefined())
        }
        "получить" => {
            expect_args(name, args, 1)?;
            let key = runtime.deref_value(args[0])?;
            Ok(map_find(&runtime.heap, map_id, key)?.unwrap_or(Value::undefined()))
        }
        "удалить" => {
            expect_args(name, args, 1)?;
            let key = runtime.deref_value(args[0])?;
            let position = map_position(&runtime.heap, map_id, key)?;
            let entries = match runtime.heap.get_mut(map_id)? {
                HeapObject::Map(entries) => entries,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалось соответствие".to_string(),
                    ))
                }
            };
            if let Some(position) = position {
                entries.remove(position);
            }
            Ok(Value::undefined())
        }
        "количество" => {
            expect_args(name, args, 0)?;
            let entries = map_entries(&runtime.heap, map_id)?;
            Ok(Value::int(entries.len() as i64))
        }
        "очистить" => {
            expect_args(name, args, 0)?;
            let entries = match runtime.heap.get_mut(map_id)? {
                HeapObject::Map(entries) => entries,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалось соответствие".to_string(),
                    ))
                }
            };
            entries.clear();
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_fixed_map_method(
    runtime: &mut Runtime,
    map_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match name.to_lowercase().as_str() {
        "получить" => {
            expect_args(name, args, 1)?;
            let key = runtime.deref_value(args[0])?;
            Ok(map_find(&runtime.heap, map_id, key)?.unwrap_or(Value::undefined()))
        }
        "количество" => {
            expect_args(name, args, 0)?;
            let entries = map_entries(&runtime.heap, map_id)?;
            Ok(Value::int(entries.len() as i64))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

/// Copies fields from a `Структура` or `ФиксированнаяСтруктура` source into
/// a mutable `Структура` receiver, matching keys case-insensitively.
pub(crate) fn fill_properties(
    heap: &mut Heap,
    receiver: Value,
    source: Value,
) -> Result<(), RuntimeError> {
    let receiver_id = match receiver.tag() {
        ValueTag::Obj => receiver.as_obj().ok_or(RuntimeError::InvalidHandle)?,
        _ => {
            return Err(RuntimeError::TypeMismatch {
                expected: "Структура",
                actual: crate::ops::type_name(heap, receiver),
            })
        }
    };
    if !matches!(heap.get(receiver_id)?, HeapObject::Structure(_)) {
        return Err(RuntimeError::TypeMismatch {
            expected: "Структура",
            actual: crate::ops::type_name(heap, receiver),
        });
    }
    let source_fields = match source.tag() {
        ValueTag::Obj => {
            let source_id = source.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match heap.get(source_id)? {
                HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
                    fields.clone()
                }
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Структура или ФиксированнаяСтруктура",
                        actual: crate::ops::type_name(heap, source),
                    })
                }
            }
        }
        _ => {
            return Err(RuntimeError::TypeMismatch {
                expected: "Структура или ФиксированнаяСтруктура",
                actual: crate::ops::type_name(heap, source),
            })
        }
    };
    for (key, value) in source_fields {
        structure_set_field(heap, receiver_id, &key, value)?;
    }
    Ok(())
}
