use std::cmp::Ordering;
use std::collections::HashMap;

use crate::decimal::Decimal;
use crate::error::RuntimeError;
use crate::heap::{
    DateQualifiersState, Heap, HeapObject, MapState, NumberQualifiersState, StringQualifiersState,
    TypeDescriptionState, ValueListItemState, ValueListState,
};
use crate::ops::{
    canonical_type_name, canonical_type_name_ref, days_from_civil, days_in_month,
    decimal_from_value, decode_string, index_to_i64, parse_number_text,
    type_name as value_type_name, value_to_string, values_equal, zero_based_position, ParsedNumber,
};
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

pub(crate) const READ_ONLY_COLLECTION_MESSAGE: &str =
    "Индексированное значение доступно только для чтения";
pub(crate) const FIXED_MAP_MISSING_KEY_MESSAGE: &str =
    "Значение, соответствующее ключу, не задано";
pub(crate) const INDEX_RANGE_MESSAGE: &str =
    "Значение индекса выходит за пределы диапазона";
pub(crate) const ELEMENT_NOT_IN_LIST_MESSAGE: &str =
    "Элемент не принадлежит списку значений";
pub(crate) const INVALID_ARGUMENT_TYPE_MESSAGE: &str = "Неверный тип аргумента";

pub(crate) const DATE_PART_DATE: i64 = 0;
pub(crate) const DATE_PART_DATETIME: i64 = 1;
pub(crate) const DATE_PART_TIME: i64 = 2;
pub(crate) const SORT_DIRECTION_ASCENDING: i64 = 0;
pub(crate) const SORT_DIRECTION_DESCENDING: i64 = 1;

pub(crate) fn read_only_error() -> RuntimeError {
    RuntimeError::Bsl(READ_ONLY_COLLECTION_MESSAGE.to_string())
}

pub(crate) fn fixed_map_missing_key_error() -> RuntimeError {
    RuntimeError::Bsl(FIXED_MAP_MISSING_KEY_MESSAGE.to_string())
}

pub(crate) fn index_range_error() -> RuntimeError {
    RuntimeError::Bsl(INDEX_RANGE_MESSAGE.to_string())
}

pub(crate) fn element_not_in_list_error() -> RuntimeError {
    RuntimeError::Bsl(ELEMENT_NOT_IN_LIST_MESSAGE.to_string())
}

pub(crate) fn invalid_argument_type_error() -> RuntimeError {
    RuntimeError::Bsl(INVALID_ARGUMENT_TYPE_MESSAGE.to_string())
}

pub(crate) fn invalid_argument_value_error(index: usize) -> RuntimeError {
    RuntimeError::Bsl(format!("Неверное значение аргумента номер {}", index + 1))
}

pub(crate) fn invalid_argument_type_number_error(index: usize) -> RuntimeError {
    RuntimeError::Bsl(format!("Неверный тип аргумента номер {}", index + 1))
}

pub(crate) fn is_array_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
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
    matches!(crate::ops::lower_name(name).as_str(), "количество" | "вграница" | "найти")
}

pub(crate) fn is_structure_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "вставить" | "удалить" | "свойство" | "количество" | "очистить"
    )
}

pub(crate) fn is_fixed_structure_method(name: &str) -> bool {
    matches!(crate::ops::lower_name(name).as_str(), "количество" | "свойство")
}

pub(crate) fn is_map_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "вставить" | "получить" | "удалить" | "количество" | "очистить"
    )
}

pub(crate) fn is_fixed_map_method(name: &str) -> bool {
    matches!(crate::ops::lower_name(name).as_str(), "количество" | "получить")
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
    fields
        .iter()
        .position(|(field, _)| crate::ops::names_equal_ci(field, name))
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
    match crate::ops::lower_name(name).as_str() {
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
    match crate::ops::lower_name(name).as_str() {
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
        "найти" => {
            expect_args(name, args, 1)?;
            let needle = runtime.deref_value(args[0])?;
            let heap = &runtime.heap;
            let items = fixed_array_items(heap, array_id)?;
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

pub(crate) fn call_structure_method(
    runtime: &mut Runtime,
    structure_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match crate::ops::lower_name(name).as_str() {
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
    match crate::ops::lower_name(name).as_str() {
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

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn hash_bytes(state: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *state ^= u64::from(*byte);
        *state = state.wrapping_mul(FNV_PRIME);
    }
}

fn hash_u64(state: &mut u64, value: u64) {
    hash_bytes(state, &value.to_le_bytes());
}

fn hash_lowercase(state: &mut u64, text: &str) {
    let mut buffer = [0u8; 4];
    for ch in text.chars().flat_map(char::to_lowercase) {
        hash_bytes(state, ch.encode_utf8(&mut buffer).as_bytes());
    }
}

/// Computes a hash consistent with BSL value equality (`values_equal`).
///
/// Equal values always produce equal hashes: integers and integral decimals
/// share the integer hash, types/enums compare case-insensitively, strings
/// hash exact UTF-16 code units, and other objects hash by identity.
pub(crate) fn map_key_hash(heap: &Heap, key: Value) -> Result<u64, RuntimeError> {
    let mut hash = FNV_OFFSET;
    match key.tag() {
        ValueTag::Undefined => hash_bytes(&mut hash, &[1]),
        ValueTag::Null => hash_bytes(&mut hash, &[2]),
        ValueTag::Omitted => hash_bytes(&mut hash, &[3]),
        ValueTag::EmptyDate => hash_bytes(&mut hash, &[4]),
        ValueTag::Bool => {
            hash_bytes(&mut hash, &[5]);
            hash_bytes(&mut hash, &[u8::from(key.as_bool().unwrap_or(false))]);
        }
        ValueTag::Int => {
            hash_bytes(&mut hash, &[6]);
            hash_u64(&mut hash, key.as_int().unwrap_or(0) as u64);
        }
        ValueTag::Decimal => {
            let decimal = decimal_from_value(heap, key)?;
            let (mantissa, scale) = decimal.normalized_parts();
            if scale == 0 && mantissa >= i128::from(i64::MIN) && mantissa <= i128::from(i64::MAX) {
                hash_bytes(&mut hash, &[6]);
                hash_u64(&mut hash, mantissa as i64 as u64);
            } else {
                hash_bytes(&mut hash, &[7]);
                hash_bytes(&mut hash, &mantissa.to_le_bytes());
                hash_bytes(&mut hash, &[scale]);
            }
        }
        ValueTag::Str => {
            let units = crate::ops::string_units(heap, key)?;
            hash_bytes(&mut hash, &[8]);
            hash_u64(&mut hash, units.len() as u64);
            for unit in units {
                hash_bytes(&mut hash, &unit.to_le_bytes());
            }
        }
        ValueTag::Date => {
            hash_bytes(&mut hash, &[9]);
            hash_u64(&mut hash, key.as_date_ticks().unwrap_or(0) as u64);
        }
        ValueTag::Obj => {
            let id = key.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match heap.get(id)? {
                HeapObject::Type { name } => {
                    hash_bytes(&mut hash, &[10]);
                    let canonical = canonical_type_name_ref(name);
                    hash_lowercase(&mut hash, canonical.as_ref());
                }
                HeapObject::Uuid { bytes } => {
                    hash_bytes(&mut hash, &[11]);
                    hash_bytes(&mut hash, bytes);
                }
                HeapObject::BinaryData(state) => {
                    hash_bytes(&mut hash, &[12]);
                    hash_u64(&mut hash, state.data.len() as u64);
                    hash_bytes(&mut hash, &state.data);
                }
                HeapObject::EnumValue {
                    enum_name,
                    value_name,
                } => {
                    hash_bytes(&mut hash, &[13]);
                    hash_lowercase(&mut hash, enum_name);
                    hash_bytes(&mut hash, &[0]);
                    hash_lowercase(&mut hash, value_name);
                }
                _ => {
                    hash_bytes(&mut hash, &[14]);
                    hash_u64(&mut hash, u64::from(id.index));
                    hash_u64(&mut hash, u64::from(id.generation));
                }
            }
        }
        ValueTag::Ref => {
            let id = key.heap_obj().ok_or(RuntimeError::InvalidHandle)?;
            hash_bytes(&mut hash, &[14]);
            hash_u64(&mut hash, u64::from(id.index));
            hash_u64(&mut hash, u64::from(id.generation));
        }
    }
    Ok(hash)
}

fn map_lookup_in_state(
    heap: &Heap,
    state: &MapState,
    key: Value,
    hash: u64,
) -> Result<Option<usize>, RuntimeError> {
    let mut cursor = state.buckets.get(&hash).copied();
    while let Some(index) = cursor {
        if values_equal(heap, state.entries[index].0, key)? {
            return Ok(Some(index));
        }
        cursor = state.next[index];
    }
    Ok(None)
}

/// Builds a valid indexed mutable map from entries, preserving insertion order
/// and collapsing duplicate equal keys like repeated `Вставить`.
pub(crate) fn build_map_state(
    heap: &Heap,
    entries: Vec<(Value, Value)>,
) -> Result<MapState, RuntimeError> {
    map_state_from_entries(heap, entries)
}

/// Public entry-building helper used by runtime constructors and tests.
pub fn map_state_from_entries(
    heap: &Heap,
    entries: Vec<(Value, Value)>,
) -> Result<MapState, RuntimeError> {
    let mut state = MapState::new();
    state.entries.reserve(entries.len());
    state.alive.reserve(entries.len());
    state.hashes.reserve(entries.len());
    state.next.reserve(entries.len());
    state.buckets.reserve(entries.len());
    for (key, value) in entries {
        let hash = map_key_hash(heap, key)?;
        match map_lookup_in_state(heap, &state, key, hash)? {
            Some(index) => state.entries[index].1 = value,
            None => state.push_new(key, value, hash),
        }
    }
    Ok(state)
}

fn map_len(heap: &Heap, id: ObjId) -> Result<usize, RuntimeError> {
    match heap.get(id)? {
        HeapObject::Map(state) => Ok(state.len()),
        HeapObject::FixedMap(entries) => Ok(entries.len()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалось соответствие".to_string(),
        )),
    }
}

fn map_position_with_hash(
    heap: &Heap,
    id: ObjId,
    key: Value,
    hash: u64,
) -> Result<Option<usize>, RuntimeError> {
    match heap.get(id)? {
        HeapObject::Map(state) => map_lookup_in_state(heap, state, key, hash),
        HeapObject::FixedMap(entries) => {
            for (position, (existing, _)) in entries.iter().enumerate() {
                if values_equal(heap, *existing, key)? {
                    return Ok(Some(position));
                }
            }
            Ok(None)
        }
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалось соответствие".to_string(),
        )),
    }
}

fn map_position(
    heap: &Heap,
    id: ObjId,
    key: Value,
) -> Result<(Option<usize>, u64), RuntimeError> {
    let hash = map_key_hash(heap, key)?;
    let position = map_position_with_hash(heap, id, key, hash)?;
    Ok((position, hash))
}

pub(crate) fn map_find(
    heap: &Heap,
    id: ObjId,
    key: Value,
) -> Result<Option<Value>, RuntimeError> {
    let hash = map_key_hash(heap, key)?;
    match heap.get(id)? {
        HeapObject::Map(state) => {
            Ok(map_lookup_in_state(heap, state, key, hash)?.map(|index| state.entries[index].1))
        }
        HeapObject::FixedMap(entries) => {
            for (existing, value) in entries {
                if values_equal(heap, *existing, key)? {
                    return Ok(Some(*value));
                }
            }
            Ok(None)
        }
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалось соответствие".to_string(),
        )),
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
    let hash = map_key_hash(heap, key)?;
    let position = map_position_with_hash(heap, id, key, hash)?;
    match heap.get_mut(id)? {
        HeapObject::Map(state) => {
            match position {
                Some(position) => state.entries[position].1 = value,
                None => state.push_new(key, value, hash),
            }
            Ok(())
        }
        HeapObject::FixedMap(_) => Err(read_only_error()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалось соответствие".to_string(),
        )),
    }
}

fn map_remove(heap: &mut Heap, id: ObjId, key: Value) -> Result<bool, RuntimeError> {
    let (position, _) = map_position(heap, id, key)?;
    let Some(position) = position else {
        return Ok(false);
    };
    match heap.get_mut(id)? {
        HeapObject::Map(state) => {
            state.remove_slot(position);
            Ok(true)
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
    match crate::ops::lower_name(name).as_str() {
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
            map_remove(&mut runtime.heap, map_id, key)?;
            Ok(Value::undefined())
        }
        "количество" => {
            expect_args(name, args, 0)?;
            Ok(Value::int(map_len(&runtime.heap, map_id)? as i64))
        }
        "очистить" => {
            expect_args(name, args, 0)?;
            let state = match runtime.heap.get_mut(map_id)? {
                HeapObject::Map(state) => state,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалось соответствие".to_string(),
                    ))
                }
            };
            state.entries.clear();
            state.alive.clear();
            state.hashes.clear();
            state.buckets.clear();
            state.next.clear();
            state.len = 0;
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
    match crate::ops::lower_name(name).as_str() {
        "получить" => {
            expect_args(name, args, 1)?;
            let key = runtime.deref_value(args[0])?;
            Ok(map_find(&runtime.heap, map_id, key)?.unwrap_or(Value::undefined()))
        }
        "количество" => {
            expect_args(name, args, 0)?;
            Ok(Value::int(map_len(&runtime.heap, map_id)? as i64))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FillReceiverKind {
    Structure,
    TableRow,
}

fn fill_type_error(heap: &Heap, expected: &'static str, value: Value) -> RuntimeError {
    RuntimeError::TypeMismatch {
        expected,
        actual: crate::ops::type_name(heap, value),
    }
}

fn fill_names_equal(left: &str, right: &str) -> bool {
    crate::ops::names_equal_ci(left, right)
}

fn parse_fill_name_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_optional_fill_list(
    runtime: &Runtime,
    value: Option<Value>,
) -> Result<Option<Vec<String>>, RuntimeError> {
    match value {
        None => Ok(None),
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            Ok(None)
        }
        Some(value) if value.tag() == ValueTag::Str => {
            let text = decode_string(&runtime.heap, value)?;
            Ok(Some(parse_fill_name_list(&text)))
        }
        Some(value) => Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: value_type_name(&runtime.heap, value),
        }),
    }
}

fn missing_fill_property(name: &str) -> RuntimeError {
    RuntimeError::Bsl(format!("Свойство не найдено: {name}"))
}

fn assign_filled_property(
    runtime: &mut Runtime,
    receiver_id: ObjId,
    kind: FillReceiverKind,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    match kind {
        FillReceiverKind::Structure => {
            structure_set_field(&mut runtime.heap, receiver_id, name, value)
        }
        FillReceiverKind::TableRow => {
            crate::table::table_row_member_set(runtime, receiver_id, name, value)
        }
    }
}

/// Copies matching fields from a `Структура`, `ФиксированнаяСтруктура` or
/// `СтрокаТаблицыЗначений` source into a mutable `Структура` or
/// `СтрокаТаблицыЗначений` receiver.
///
/// An explicit property list copies only named properties and ignores the
/// exclusion list; otherwise the source/receiver intersection is copied
/// excluding the named properties. Missing explicit properties raise an error,
/// and source `Структура` keys are always validated.
pub(crate) fn fill_properties(
    runtime: &mut Runtime,
    receiver: Value,
    source: Value,
    property_list: Option<Value>,
    exclusion_list: Option<Value>,
) -> Result<(), RuntimeError> {
    let receiver_id = match receiver.tag() {
        ValueTag::Obj => receiver.as_obj().ok_or(RuntimeError::InvalidHandle)?,
        _ => {
            return Err(fill_type_error(
                &runtime.heap,
                "Структура или СтрокаТаблицыЗначений",
                receiver,
            ))
        }
    };
    let receiver_kind = match runtime.heap.get(receiver_id)? {
        HeapObject::Structure(_) => FillReceiverKind::Structure,
        HeapObject::TableRow(_) => FillReceiverKind::TableRow,
        _ => {
            return Err(fill_type_error(
                &runtime.heap,
                "Структура или СтрокаТаблицыЗначений",
                receiver,
            ))
        }
    };

    let source_fields: Vec<(String, Value)> = match source.tag() {
        ValueTag::Obj => {
            let source_id = source.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match runtime.heap.get(source_id)? {
                HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
                    for (key, _) in fields {
                        validate_structure_key(key)?;
                    }
                    fields.clone()
                }
                HeapObject::TableRow(_) => crate::table::table_row_fields(runtime, source_id)?,
                _ => {
                    return Err(fill_type_error(
                        &runtime.heap,
                        "Структура, ФиксированнаяСтруктура или СтрокаТаблицыЗначений",
                        source,
                    ))
                }
            }
        }
        _ => {
            return Err(fill_type_error(
                &runtime.heap,
                "Структура, ФиксированнаяСтруктура или СтрокаТаблицыЗначений",
                source,
            ))
        }
    };

    let receiver_names: Vec<String> = match receiver_kind {
        FillReceiverKind::Structure => match runtime.heap.get(receiver_id)? {
            HeapObject::Structure(fields) => {
                fields.iter().map(|(name, _)| name.clone()).collect()
            }
            _ => return Err(RuntimeError::InvalidHandle),
        },
        FillReceiverKind::TableRow => crate::table::table_row_fields(runtime, receiver_id)?
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
    };

    let requested = parse_optional_fill_list(runtime, property_list)?;
    let exclusions = parse_optional_fill_list(runtime, exclusion_list)?;

    const FILL_INDEX_THRESHOLD: usize = 8;
    let receiver_index: Option<HashMap<String, usize>> =
        if receiver_names.len() > FILL_INDEX_THRESHOLD {
            Some(
                receiver_names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| (crate::ops::lower_name(name).into_owned(), index))
                    .collect(),
            )
        } else {
            None
        };
    let receiver_position = |name: &str| -> Option<usize> {
        match &receiver_index {
            Some(index) => index.get(crate::ops::lower_name(name).as_str()).copied(),
            None => receiver_names
                .iter()
                .position(|candidate| fill_names_equal(candidate, name)),
        }
    };

    if let Some(requested) = requested {
        let source_index: Option<HashMap<String, usize>> =
            if source_fields.len() > FILL_INDEX_THRESHOLD {
                Some(
                    source_fields
                        .iter()
                        .enumerate()
                        .map(|(index, (name, _))| {
                            (crate::ops::lower_name(name).into_owned(), index)
                        })
                        .collect(),
                )
            } else {
                None
            };
        let source_position = |name: &str| -> Option<usize> {
            match &source_index {
                Some(index) => index.get(crate::ops::lower_name(name).as_str()).copied(),
                None => source_fields
                    .iter()
                    .position(|(candidate, _)| fill_names_equal(candidate, name)),
            }
        };
        for requested_name in requested {
            let receiver_name = receiver_position(&requested_name)
                .and_then(|index| receiver_names.get(index))
                .ok_or_else(|| missing_fill_property(&requested_name))?;
            let value = source_position(&requested_name)
                .and_then(|index| source_fields.get(index))
                .map(|(_, value)| *value)
                .ok_or_else(|| missing_fill_property(&requested_name))?;
            assign_filled_property(runtime, receiver_id, receiver_kind, receiver_name, value)?;
        }
        return Ok(());
    }

    let exclusions = exclusions.unwrap_or_default();
    for (source_name, value) in source_fields {
        if exclusions
            .iter()
            .any(|excluded| fill_names_equal(excluded, &source_name))
        {
            continue;
        }
        let Some(receiver_name) = receiver_position(&source_name)
            .and_then(|index| receiver_names.get(index))
        else {
            continue;
        };
        assign_filled_property(
            runtime,
            receiver_id,
            receiver_kind,
            receiver_name,
            value,
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// СписокЗначений / ЭлементСпискаЗначений
// ---------------------------------------------------------------------------

pub(crate) fn is_value_list_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "добавить"
            | "вставить"
            | "удалить"
            | "сдвинуть"
            | "сортироватьпозначению"
            | "сортироватьпопредставлению"
            | "найтипозначению"
            | "индекс"
            | "получить"
            | "количество"
            | "очистить"
            | "выгрузитьзначения"
            | "загрузитьзначения"
    )
}

pub(crate) fn is_value_list_item_method(name: &str) -> bool {
    matches!(crate::ops::lower_name(name).as_str(), "получитьидентификатор")
}

fn list_state<'a>(heap: &'a Heap, id: ObjId) -> Result<&'a ValueListState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::ValueList(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался список значений".to_string(),
        )),
    }
}

fn list_state_mut<'a>(
    heap: &'a mut Heap,
    id: ObjId,
) -> Result<&'a mut ValueListState, RuntimeError> {
    match heap.get_mut(id)? {
        HeapObject::ValueList(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался список значений".to_string(),
        )),
    }
}

fn item_state<'a>(
    heap: &'a Heap,
    id: ObjId,
) -> Result<&'a ValueListItemState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::ValueListItem(item) => Ok(item),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался элемент списка значений".to_string(),
        )),
    }
}

fn item_state_mut<'a>(
    heap: &'a mut Heap,
    id: ObjId,
) -> Result<&'a mut ValueListItemState, RuntimeError> {
    match heap.get_mut(id)? {
        HeapObject::ValueListItem(item) => Ok(item),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался элемент списка значений".to_string(),
        )),
    }
}

pub(crate) fn value_list_get_property(
    heap: &Heap,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = list_state(heap, id)?;
    match crate::ops::lower_name(name).as_str() {
        "типзначения" => Ok(Some(state.type_desc.unwrap_or(Value::undefined()))),
        "доступныезначения" => Ok(Some(
            state.available_values.unwrap_or(Value::undefined()),
        )),
        _ => Ok(None),
    }
}

pub(crate) fn value_list_item_get_property(
    heap: &Heap,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let item = item_state(heap, id)?;
    match crate::ops::lower_name(name).as_str() {
        "значение" => Ok(Some(item.value)),
        "представление" => Ok(Some(item.presentation)),
        "пометка" => Ok(Some(Value::bool(item.mark))),
        "картинка" => Ok(Some(item.picture)),
        _ => Ok(None),
    }
}

pub(crate) fn value_list_member_set(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    let value = runtime.deref_value(value)?;
    match crate::ops::lower_name(name).as_str() {
        "типзначения" => {
            let normalized = if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) {
                None
            } else {
                let valid = match value.as_obj() {
                    Some(object_id) => matches!(
                        runtime.heap.get(object_id)?,
                        HeapObject::TypeDescription(_)
                    ),
                    None => false,
                };
                if !valid {
                    return Err(invalid_argument_type_error());
                }
                Some(value)
            };
            let state = list_state_mut(&mut runtime.heap, id)?;
            state.type_desc = normalized;
            state.type_desc_cache = None;
            Ok(())
        }
        "доступныезначения" => {
            let normalized = if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) {
                None
            } else {
                Some(value)
            };
            list_state_mut(&mut runtime.heap, id)?.available_values = normalized;
            Ok(())
        }
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}

pub(crate) fn value_list_item_member_set(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    let value = runtime.deref_value(value)?;
    match crate::ops::lower_name(name).as_str() {
        "значение" => {
            item_state_mut(&mut runtime.heap, id)?.value = value;
            Ok(())
        }
        "представление" => {
            let normalized = if matches!(value.tag(), ValueTag::Undefined | ValueTag::Omitted) {
                runtime.alloc_string("")
            } else {
                value
            };
            item_state_mut(&mut runtime.heap, id)?.presentation = normalized;
            Ok(())
        }
        "пометка" => {
            let flag = runtime.to_bool(value)?;
            item_state_mut(&mut runtime.heap, id)?.mark = flag;
            Ok(())
        }
        "картинка" => {
            item_state_mut(&mut runtime.heap, id)?.picture = value;
            Ok(())
        }
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}

pub(crate) fn alloc_value_list_item(
    runtime: &mut Runtime,
    owner: Option<ObjId>,
    value: Value,
    presentation: Option<Value>,
    mark: bool,
    picture: Value,
    id: u64,
) -> Result<Value, RuntimeError> {
    let presentation = match presentation {
        Some(value) if !matches!(value.tag(), ValueTag::Undefined | ValueTag::Omitted) => value,
        _ => runtime.alloc_string(""),
    };
    let item_id = runtime.heap.alloc(HeapObject::ValueListItem(Box::new(ValueListItemState {
        value,
        presentation,
        mark,
        picture,
        id,
        owner,
    })));
    Ok(Value::obj(item_id))
}

pub(crate) fn new_value_list_object(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() > 1 {
        return Err(RuntimeError::Bsl(
            "Недопустимое количество аргументов конструктора СписокЗначений".to_string(),
        ));
    }
    let mut type_desc = None;
    if let Some(arg) = args.first().copied() {
        let ignored = matches!(
            arg.tag(),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
        );
        if !ignored {
            let valid = match arg.as_obj() {
                Some(object_id) => matches!(
                    runtime.heap.get(object_id)?,
                    HeapObject::TypeDescription(_)
                ),
                None => false,
            };
            if !valid {
                return Err(invalid_argument_type_error());
            }
            type_desc = Some(arg);
        }
    }
    let id = runtime.heap.alloc(HeapObject::ValueList(Box::new(ValueListState {
        items: Vec::new(),
        next_id: 0,
        type_desc,
        available_values: None,
        type_desc_cache: None,
    })));
    Ok(Value::obj(id))
}

pub(crate) fn new_value_list_item_object(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() > 4 {
        return Err(RuntimeError::Bsl(
            "Недопустимое количество аргументов конструктора ЭлементСпискаЗначений".to_string(),
        ));
    }
    let mut value = args.first().copied().unwrap_or(Value::undefined());
    if value.tag() == ValueTag::Omitted {
        value = Value::undefined();
    }
    let presentation = args.get(1).copied();
    let mark = match args.get(2).copied() {
        Some(arg) if !matches!(arg.tag(), ValueTag::Undefined | ValueTag::Omitted) => {
            runtime.to_bool(arg)?
        }
        _ => false,
    };
    let mut picture = args.get(3).copied().unwrap_or(Value::undefined());
    if picture.tag() == ValueTag::Omitted {
        picture = Value::undefined();
    }
    alloc_value_list_item(runtime, None, value, presentation, mark, picture, 0)
}

fn item_value_of(heap: &Heap, item_handle: Value) -> Value {
    if let Some(id) = item_handle.as_obj() {
        if let Ok(HeapObject::ValueListItem(item)) = heap.get(id) {
            return item.value;
        }
    }
    Value::undefined()
}

fn item_presentation_of(heap: &Heap, item_handle: Value) -> Value {
    if let Some(id) = item_handle.as_obj() {
        if let Ok(HeapObject::ValueListItem(item)) = heap.get(id) {
            return item.presentation;
        }
    }
    Value::undefined()
}

fn parse_index_string(heap: &Heap, value: Value) -> Result<i64, RuntimeError> {
    let raw = decode_string(heap, value)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(invalid_argument_type_error());
    }
    trimmed
        .parse::<i64>()
        .map_err(|_| invalid_argument_type_error())
}

fn parse_index_value(
    heap: &Heap,
    value: Value,
    allow_string: bool,
) -> Result<i64, RuntimeError> {
    match value.tag() {
        ValueTag::Int => Ok(value.as_int().unwrap_or(0)),
        ValueTag::Decimal => decimal_from_value(heap, value)?
            .to_i64_exact()
            .ok_or_else(invalid_argument_type_error),
        ValueTag::Str if allow_string => parse_index_string(heap, value),
        _ => Err(invalid_argument_type_error()),
    }
}

pub(crate) fn value_list_index_get(
    heap: &Heap,
    id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let numeric = parse_index_value(heap, index, true)?;
    let items = &list_state(heap, id)?.items;
    if numeric < 0 || numeric as u128 >= items.len() as u128 {
        return Err(index_range_error());
    }
    Ok(items[numeric as usize])
}

fn resolve_list_position(
    runtime: &Runtime,
    list_id: ObjId,
    arg: Value,
) -> Result<usize, RuntimeError> {
    let len = list_state(&runtime.heap, list_id)?.items.len();
    match arg.tag() {
        ValueTag::Obj => {
            let object_id = arg.as_obj().ok_or_else(invalid_argument_type_error)?;
            let owner = match runtime.heap.get(object_id)? {
                HeapObject::ValueListItem(item) => Some(item.owner),
                _ => None,
            };
            let Some(owner) = owner else {
                return Err(invalid_argument_type_error());
            };
            if owner != Some(list_id) {
                return Err(element_not_in_list_error());
            }
            let items = &list_state(&runtime.heap, list_id)?.items;
            items
                .iter()
                .position(|value| *value == arg)
                .ok_or_else(element_not_in_list_error)
        }
        ValueTag::Int | ValueTag::Decimal | ValueTag::Str => {
            let numeric = parse_index_value(&runtime.heap, arg, true)?;
            if numeric < 0 || numeric as u128 >= len as u128 {
                return Err(index_range_error());
            }
            Ok(numeric as usize)
        }
        _ => Err(invalid_argument_type_error()),
    }
}

fn parse_sort_direction(heap: &Heap, value: Value) -> Result<bool, RuntimeError> {
    match value.tag() {
        ValueTag::Int => match value.as_int().unwrap_or(0) {
            SORT_DIRECTION_ASCENDING => Ok(false),
            SORT_DIRECTION_DESCENDING => Ok(true),
            _ => Err(invalid_argument_value_error(0)),
        },
        ValueTag::Decimal => {
            let number = decimal_from_value(heap, value)?
                .to_i64_exact()
                .ok_or_else(|| invalid_argument_value_error(0))?;
            match number {
                SORT_DIRECTION_ASCENDING => Ok(false),
                SORT_DIRECTION_DESCENDING => Ok(true),
                _ => Err(invalid_argument_value_error(0)),
            }
        }
        ValueTag::Str => {
            let text = decode_string(heap, value)?;
            match crate::ops::lower_name(text.trim()).as_str() {
                "возр" => Ok(false),
                "убыв" => Ok(true),
                _ => Err(invalid_argument_type_error()),
            }
        }
        ValueTag::Undefined | ValueTag::Omitted => Ok(false),
        ValueTag::Obj => {
            let id = value.as_obj().ok_or_else(invalid_argument_type_error)?;
            match heap.get(id)? {
                HeapObject::EnumValue {
                    enum_name,
                    value_name,
                } if crate::ops::lower_name(enum_name).as_str() == "направлениесортировки" => {
                    match crate::ops::lower_name(value_name).as_str() {
                        "возр" => Ok(false),
                        "убыв" => Ok(true),
                        _ => Err(invalid_argument_value_error(0)),
                    }
                }
                _ => Err(invalid_argument_type_error()),
            }
        }
        _ => Err(invalid_argument_type_error()),
    }
}

pub(crate) fn call_value_list_item_method(
    runtime: &mut Runtime,
    item_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "получитьидентификатор" => {
            expect_args(name, &args, 0)?;
            let item = item_state(&runtime.heap, item_id)?;
            Ok(Value::int(item.id as i64))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_value_list_method(
    runtime: &mut Runtime,
    list_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "добавить" => {
            if args.len() > 4 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let mut value = args.first().copied().unwrap_or(Value::undefined());
            if value.tag() == ValueTag::Omitted {
                value = Value::undefined();
            }
            let presentation = args.get(1).copied();
            let mark = match args.get(2).copied() {
                Some(arg) if !matches!(arg.tag(), ValueTag::Undefined | ValueTag::Omitted) => {
                    runtime.to_bool(arg)?
                }
                _ => false,
            };
            let mut picture = args.get(3).copied().unwrap_or(Value::undefined());
            if picture.tag() == ValueTag::Omitted {
                picture = Value::undefined();
            }
            let (available_values, next_id) = {
                let state = list_state(&runtime.heap, list_id)?;
                (state.available_values, state.next_id)
            };
            let description = list_type_description(runtime, list_id)?;
            let coerced = coerce_list_value_with_description(
                runtime,
                description.as_deref(),
                available_values,
                value,
            )?;
            let item = alloc_value_list_item(
                runtime,
                Some(list_id),
                coerced,
                presentation,
                mark,
                picture,
                next_id,
            )?;
            let state = list_state_mut(&mut runtime.heap, list_id)?;
            state.next_id = next_id + 1;
            state.items.push(item);
            Ok(item)
        }
        "вставить" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 5 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let index = parse_index_value(&runtime.heap, args[0], true)?;
            let len = list_state(&runtime.heap, list_id)?.items.len();
            if index < 0 || index as u128 > len as u128 {
                return Err(index_range_error());
            }
            let position = usize::try_from(index).map_err(|_| index_range_error())?;
            let mut value = args.get(1).copied().unwrap_or(Value::undefined());
            if value.tag() == ValueTag::Omitted {
                value = Value::undefined();
            }
            let presentation = args.get(2).copied();
            let mark = match args.get(3).copied() {
                Some(arg) if !matches!(arg.tag(), ValueTag::Undefined | ValueTag::Omitted) => {
                    runtime.to_bool(arg)?
                }
                _ => false,
            };
            let mut picture = args.get(4).copied().unwrap_or(Value::undefined());
            if picture.tag() == ValueTag::Omitted {
                picture = Value::undefined();
            }
            let (available_values, next_id) = {
                let state = list_state(&runtime.heap, list_id)?;
                (state.available_values, state.next_id)
            };
            let description = list_type_description(runtime, list_id)?;
            let coerced = coerce_list_value_with_description(
                runtime,
                description.as_deref(),
                available_values,
                value,
            )?;
            let item = alloc_value_list_item(
                runtime,
                Some(list_id),
                coerced,
                presentation,
                mark,
                picture,
                next_id,
            )?;
            let state = list_state_mut(&mut runtime.heap, list_id)?;
            state.next_id = next_id + 1;
            state.items.insert(position, item);
            Ok(item)
        }
        "удалить" => {
            expect_args(name, &args, 1)?;
            let position = resolve_list_position(runtime, list_id, args[0])?;
            list_state_mut(&mut runtime.heap, list_id)?.items.remove(position);
            Ok(Value::undefined())
        }
        "сдвинуть" => {
            expect_args(name, &args, 2)?;
            let source = resolve_list_position(runtime, list_id, args[0])?;
            let offset = parse_index_value(&runtime.heap, args[1], true)?;
            let len = list_state(&runtime.heap, list_id)?.items.len();
            let target = source as i128 + offset as i128;
            if target < 0 || target >= len as i128 {
                return Err(invalid_argument_value_error(1));
            }
            let target = target as usize;
            let state = list_state_mut(&mut runtime.heap, list_id)?;
            let item = state.items.remove(source);
            state.items.insert(target, item);
            Ok(Value::undefined())
        }
        "сортироватьпозначению" => {
            if args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "не более 1 аргумента",
                    actual: args.len().to_string(),
                });
            }
            let descending = match args.first().copied() {
                Some(value) => parse_sort_direction(&runtime.heap, value)?,
                None => false,
            };
            let items = std::mem::take(&mut list_state_mut(&mut runtime.heap, list_id)?.items);
            let mut keyed: Vec<(Value, ListSortKey)> = items
                .into_iter()
                .map(|handle| {
                    let value = item_value_of(&runtime.heap, handle);
                    (handle, ListSortKey::new(&runtime.heap, value))
                })
                .collect();
            keyed.sort_by(|(_, left), (_, right)| {
                let ordering = left.compare(right);
                if descending {
                    ordering.reverse()
                } else {
                    ordering
                }
            });
            list_state_mut(&mut runtime.heap, list_id)?.items =
                keyed.into_iter().map(|(handle, _)| handle).collect();
            Ok(Value::undefined())
        }
        "сортироватьпопредставлению" => {
            if args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "не более 1 аргумента",
                    actual: args.len().to_string(),
                });
            }
            let descending = match args.first().copied() {
                Some(value) => parse_sort_direction(&runtime.heap, value)?,
                None => false,
            };
            let items = std::mem::take(&mut list_state_mut(&mut runtime.heap, list_id)?.items);
            let mut keyed: Vec<(Value, String)> = items
                .into_iter()
                .map(|handle| {
                    let presentation = item_presentation_of(&runtime.heap, handle);
                    let text = presentation_sort_text(&runtime.heap, presentation);
                    (handle, text)
                })
                .collect();
            keyed.sort_by(|(_, left), (_, right)| {
                let ordering = compare_sort_strings(left, right);
                if descending {
                    ordering.reverse()
                } else {
                    ordering
                }
            });
            list_state_mut(&mut runtime.heap, list_id)?.items =
                keyed.into_iter().map(|(handle, _)| handle).collect();
            Ok(Value::undefined())
        }
        "найтипозначению" => {
            expect_args(name, &args, 1)?;
            let needle = args[0];
            let count = list_state(&runtime.heap, list_id)?.items.len();
            for index in 0..count {
                let handle = list_state(&runtime.heap, list_id)?
                    .items
                    .get(index)
                    .copied()
                    .unwrap_or(Value::undefined());
                let value = item_value_of(&runtime.heap, handle);
                if values_equal(&runtime.heap, value, needle)? {
                    return Ok(handle);
                }
            }
            Ok(Value::undefined())
        }
        "индекс" => {
            expect_args(name, &args, 1)?;
            let target = args[0];
            let items = &list_state(&runtime.heap, list_id)?.items;
            if target.tag() != ValueTag::Obj {
                return Ok(Value::int(-1));
            }
            let position = items
                .iter()
                .position(|value| *value == target)
                .map(|position| position as i64)
                .unwrap_or(-1);
            Ok(Value::int(position))
        }
        "получить" => {
            expect_args(name, &args, 1)?;
            value_list_index_get(&runtime.heap, list_id, args[0])
        }
        "количество" => {
            expect_args(name, &args, 0)?;
            let len = list_state(&runtime.heap, list_id)?.items.len();
            Ok(Value::int(len as i64))
        }
        "очистить" => {
            expect_args(name, &args, 0)?;
            list_state_mut(&mut runtime.heap, list_id)?
                .items
                .clear();
            Ok(Value::undefined())
        }
        "выгрузитьзначения" => {
            expect_args(name, &args, 0)?;
            let values: Vec<Value> = {
                let items = &list_state(&runtime.heap, list_id)?.items;
                items
                    .iter()
                    .map(|handle| item_value_of(&runtime.heap, *handle))
                    .collect()
            };
            Ok(runtime.alloc_array(values))
        }
        "загрузитьзначения" => {
            expect_args(name, &args, 1)?;
            let source = args[0];
            let values = if source.tag() == ValueTag::Obj {
                let object_id = source.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match runtime.heap.get(object_id)? {
                    HeapObject::Array(items) | HeapObject::FixedArray(items) => items.clone(),
                    _ => return Err(invalid_argument_type_error()),
                }
            } else {
                return Err(invalid_argument_type_error());
            };
            let (available_values, next_id) = {
                let state = list_state(&runtime.heap, list_id)?;
                (state.available_values, state.next_id)
            };
            let description = list_type_description(runtime, list_id)?;
            let mut new_items = Vec::with_capacity(values.len());
            let mut next = next_id;
            for value in values {
                let coerced = coerce_list_value_with_description(
                    runtime,
                    description.as_deref(),
                    available_values,
                    value,
                )?;
                let item =
                    alloc_value_list_item(runtime, Some(list_id), coerced, None, false, Value::undefined(), next)?;
                new_items.push(item);
                next += 1;
            }
            let state = list_state_mut(&mut runtime.heap, list_id)?;
            state.items = new_items;
            state.next_id = next;
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

// ---------------------------------------------------------------------------
// ОписаниеТипов / квалификаторы и приведение значений
// ---------------------------------------------------------------------------

pub(crate) fn alloc_number_qualifiers(
    runtime: &mut Runtime,
    state: NumberQualifiersState,
) -> Value {
    let id = runtime.heap.alloc(HeapObject::NumberQualifiers(state));
    Value::obj(id)
}

pub(crate) fn alloc_string_qualifiers(
    runtime: &mut Runtime,
    state: StringQualifiersState,
) -> Value {
    let id = runtime.heap.alloc(HeapObject::StringQualifiers(state));
    Value::obj(id)
}

pub(crate) fn alloc_date_qualifiers(runtime: &mut Runtime, state: DateQualifiersState) -> Value {
    let id = runtime.heap.alloc(HeapObject::DateQualifiers(state));
    Value::obj(id)
}

fn qualifier_number_arg(
    heap: &Heap,
    value: Value,
    index: usize,
) -> Result<i64, RuntimeError> {
    match value.tag() {
        ValueTag::Int => Ok(value.as_int().unwrap_or(0)),
        ValueTag::Decimal => decimal_from_value(heap, value)?
            .to_i64_exact()
            .ok_or_else(|| invalid_argument_value_error(index)),
        ValueTag::Bool => Ok(if value.as_bool().unwrap_or(false) { 1 } else { 0 }),
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => Ok(0),
        _ => Err(invalid_argument_type_number_error(index)),
    }
}

fn enum_sign_value(heap: &Heap, value: Value) -> Option<i64> {
    let object_id = value.as_obj()?;
    match heap.get(object_id).ok()? {
        HeapObject::EnumValue {
            enum_name,
            value_name,
        } if enum_name.eq_ignore_ascii_case("ДопустимыйЗнак") => {
            match crate::ops::lower_name(value_name).as_str() {
                "любой" => Some(0),
                "неотрицательный" => Some(1),
                _ => None,
            }
        }
        _ => None,
    }
}

const MAX_NUMBER_QUALIFIER_DIGITS: u32 = 1024;
const MAX_NUMBER_QUALIFIER_FRACTION: u32 = 1024;
const MAX_STRING_QUALIFIER_LENGTH: u32 = 1_000_000;

fn qualifier_u32(number: i64, index: usize, maximum: u32) -> Result<u32, RuntimeError> {
    if number <= 0 {
        return Ok(0);
    }
    let value = u32::try_from(number).map_err(|_| invalid_argument_value_error(index))?;
    if value > maximum {
        return Err(invalid_argument_value_error(index));
    }
    Ok(value)
}

pub(crate) fn new_number_qualifiers(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let mut digits = 0u32;
    let mut fraction = 0u32;
    let mut sign = 0i64;
    for (index, arg) in args.iter().copied().enumerate() {
        if matches!(
            arg.tag(),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
        ) {
            continue;
        }
        let number = if index == 2 {
            match enum_sign_value(&runtime.heap, arg) {
                Some(value) => value,
                None => qualifier_number_arg(&runtime.heap, arg, index)?,
            }
        } else {
            qualifier_number_arg(&runtime.heap, arg, index)?
        };
        match index {
            0 => digits = qualifier_u32(number, index, MAX_NUMBER_QUALIFIER_DIGITS)?,
            1 => fraction = qualifier_u32(number, index, MAX_NUMBER_QUALIFIER_FRACTION)?,
            2 => sign = number,
            _ => {}
        }
    }
    Ok(alloc_number_qualifiers(
        runtime,
        NumberQualifiersState {
            digits,
            fraction,
            sign,
        },
    ))
}

pub(crate) fn new_string_qualifiers(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let mut length = 0u32;
    let mut length_mode = 0i64;
    for (index, arg) in args.iter().copied().enumerate() {
        if matches!(
            arg.tag(),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
        ) {
            continue;
        }
        if index == 1 {
            if let Some(mode) = enum_value_name(runtime, arg, "ДопустимаяДлина") {
                length_mode = match mode.as_str() {
                    "фиксированная" | "fixed" => 1,
                    _ => 0,
                };
                continue;
            }
        }
        let number = qualifier_number_arg(&runtime.heap, arg, index)?;
        match index {
            0 => length = qualifier_u32(number, index, MAX_STRING_QUALIFIER_LENGTH)?,
            1 => length_mode = number,
            _ => {}
        }
    }
    Ok(alloc_string_qualifiers(
        runtime,
        StringQualifiersState {
            length,
            length_mode,
        },
    ))
}

pub(crate) fn new_binary_qualifiers(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let mut length = 0u32;
    let mut length_mode = 0i64;
    for (index, arg) in args.iter().copied().enumerate() {
        if matches!(
            arg.tag(),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
        ) {
            continue;
        }
        if index == 1 {
            if let Some(mode) = enum_value_name(runtime, arg, "ДопустимаяДлина") {
                length_mode = match mode.as_str() {
                    "фиксированная" | "fixed" => 1,
                    _ => 0,
                };
                continue;
            }
        }
        let number = qualifier_number_arg(&runtime.heap, arg, index)?;
        match index {
            0 => length = qualifier_u32(number, index, MAX_STRING_QUALIFIER_LENGTH)?,
            1 => length_mode = number,
            _ => {}
        }
    }
    let id = runtime.heap.alloc(HeapObject::BinaryQualifiers(
        crate::heap::BinaryQualifiersState {
            length,
            length_mode,
        },
    ));
    Ok(Value::obj(id))
}

pub(crate) fn new_date_qualifiers(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let mut mode = DATE_PART_DATETIME;
    for (index, arg) in args.iter().copied().enumerate() {
        if matches!(
            arg.tag(),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
        ) {
            continue;
        }
        let number = qualifier_number_arg(&runtime.heap, arg, index)?;
        if index == 0 {
            mode = number;
        }
    }
    Ok(alloc_date_qualifiers(runtime, DateQualifiersState { mode }))
}

pub(crate) fn binary_qualifiers_get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = match runtime.heap.get(id)? {
        HeapObject::BinaryQualifiers(state) => *state,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидались квалификаторы двоичных данных".to_string(),
            ))
        }
    };
    match crate::ops::lower_name(name).as_str() {
        "длина" | "length" => Ok(Some(Value::int(i64::from(state.length)))),
        "допустимаядлина" | "allowedlength" => {
            let value_name = if state.length_mode == 1 {
                "Фиксированная"
            } else {
                "Переменная"
            };
            Ok(Some(
                runtime.alloc_enum_value("ДопустимаяДлина", value_name),
            ))
        }
        _ => Ok(None),
    }
}

fn enum_value_name(runtime: &Runtime, value: Value, expected: &str) -> Option<String> {
    if let Some(id) = value.as_obj() {
        if let Ok(HeapObject::EnumValue {
            enum_name,
            value_name,
        }) = runtime.heap.get(id)
        {
            if enum_name.eq_ignore_ascii_case(expected) {
                return Some(crate::ops::lower_name(value_name).into_owned());
            }
        }
    }
    None
}

fn push_unique_type(types: &mut Vec<String>, name: &str) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return;
    }
    if !types
        .iter()
        .any(|existing| crate::ops::names_equal_ci(existing, trimmed))
    {
        types.push(trimmed.to_string());
    }
}

const KNOWN_DESCRIPTION_TYPES: &[&str] = &[
    "Булево",
    "ДвоичныеДанные",
    "Строка",
    "Дата",
    "Null",
    "Число",
    "Тип",
    "Массив",
    "ФиксированныйМассив",
    "Структура",
    "ФиксированнаяСтруктура",
    "Соответствие",
    "ФиксированноеСоответствие",
    "Неопределено",
    "СписокЗначений",
    "ЭлементСпискаЗначений",
    "ОписаниеТипов",
    "КвалификаторыЧисла",
    "КвалификаторыСтроки",
    "КвалификаторыДаты",
    "КвалификаторыДвоичныхДанных",
    "ТаблицаЗначений",
    "ДеревоЗначений",
    "Файл",
    "ПотокВПамяти",
    "Поток",
    "ФайловыйПоток",
    "ЗаписьДанных",
    "ЧтениеДанных",
    "ЧтениеJSON",
    "ЗаписьJSON",
    "ПараметрыЗаписиJSON",
    "РегулярноеВыражение",
    "УникальныйИдентификатор",
    "HTTPСоединение",
    "HTTPЗапрос",
    "HTTPОтвет",
    "Рефлектор",
    "СистемнаяИнформация",
    "ТекстовыйДокумент",
    "ЗаписьТекста",
    "ЧтениеТекста",
    "Объект",
    "Ссылка",
    "Сценарий",
    "ИнформацияОбОшибке",
    "КлючИЗначение",
    "БуферДвоичныхДанных",
    "ХешированиеДанных",
];

fn known_type_name(raw: &str) -> Option<String> {
    let canonical = canonical_type_name_ref(raw.trim());
    KNOWN_DESCRIPTION_TYPES
        .iter()
        .find(|known| crate::ops::names_equal_ci(known, canonical.as_ref()))
        .map(|known| (*known).to_string())
}

fn parse_type_list(
    runtime: &Runtime,
    value: Value,
    arg_number: usize,
    allow_null: bool,
) -> Result<Vec<String>, RuntimeError> {
    let invalid_type = || {
        RuntimeError::Bsl(format!("Неверный тип аргумента номер {arg_number}"))
    };
    match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted => Ok(Vec::new()),
        ValueTag::Null => {
            if allow_null {
                Ok(Vec::new())
            } else {
                Err(invalid_type())
            }
        }
        ValueTag::Str => {
            let text = decode_string(&runtime.heap, value)?;
            let mut types = Vec::new();
            for segment in text.split(',') {
                let trimmed = segment.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let lower = crate::ops::lower_name(trimmed);
                if lower.as_str() == "неопределено" || lower.as_str() == "undefined" {
                    continue;
                }
                let canonical = known_type_name(trimmed).ok_or_else(|| {
                    RuntimeError::Bsl(format!("Тип не зарегистрирован ({trimmed})"))
                })?;
                push_unique_type(&mut types, &canonical);
            }
            Ok(types)
        }
        ValueTag::Obj => {
            let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match runtime.heap.get(id)? {
                HeapObject::Type { name } => {
                    let lower = crate::ops::lower_name(name);
                    if lower.as_str() == "неопределено" || lower.as_str() == "undefined" {
                        return Ok(Vec::new());
                    }
                    let canonical = known_type_name(name).ok_or_else(|| {
                        RuntimeError::Bsl(format!("Тип не зарегистрирован ({name})"))
                    })?;
                    Ok(vec![canonical])
                }
                HeapObject::Array(items) | HeapObject::FixedArray(items) => {
                    let items = items.clone();
                    let mut types = Vec::new();
                    for item in items {
                        match item.tag() {
                            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => continue,
                            ValueTag::Str => {
                                let text = decode_string(&runtime.heap, item)?;
                                let trimmed = text.trim();
                                if trimmed.is_empty() {
                                    continue;
                                }
                                let lower = crate::ops::lower_name(trimmed);
                                if lower.as_str() == "неопределено"
                                    || lower.as_str() == "undefined"
                                {
                                    continue;
                                }
                                let canonical = known_type_name(trimmed).ok_or_else(|| {
                                    RuntimeError::Bsl(format!(
                                        "Тип не зарегистрирован ({trimmed})"
                                    ))
                                })?;
                                push_unique_type(&mut types, &canonical);
                            }
                            ValueTag::Obj => {
                                if let Some(item_id) = item.as_obj() {
                                    if let HeapObject::Type { name } = runtime.heap.get(item_id)? {
                                        let lower = crate::ops::lower_name(name);
                                        if lower.as_str() == "неопределено"
                                            || lower.as_str() == "undefined"
                                        {
                                            continue;
                                        }
                                        let canonical = known_type_name(name).ok_or_else(|| {
                                            RuntimeError::Bsl(format!(
                                                "Тип не зарегистрирован ({name})"
                                            ))
                                        })?;
                                        push_unique_type(&mut types, &canonical);
                                        continue;
                                    }
                                }
                                return Err(invalid_type());
                            }
                            _ => return Err(invalid_type()),
                        }
                    }
                    Ok(types)
                }
                _ => Err(invalid_type()),
            }
        }
        _ => Err(invalid_type()),
    }
}

fn type_rank(name: &str) -> u8 {
    match crate::ops::lower_name(name).as_str() {
        "булево" => 0,
        "двоичныеданные" => 1,
        "строка" => 2,
        "дата" => 3,
        "null" => 4,
        "число" => 5,
        "тип" => 6,
        _ => 100,
    }
}

fn sort_type_names(types: &mut Vec<String>) {
    types.sort_by_key(|name| type_rank(name));
}

fn has_type(types: &[String], target_lower: &str) -> bool {
    types
        .iter()
        .any(|name| crate::ops::lower_name(name).as_str() == target_lower)
}

pub(crate) fn new_type_description(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let mut types: Vec<String> = Vec::new();
    let mut number_qualifiers: Option<Value> = None;
    let mut string_qualifiers: Option<Value> = None;
    let mut date_qualifiers: Option<Value> = None;
    let mut binary_qualifiers: Option<Value> = None;

    let first = args.first().copied();
    let basis = first.and_then(|value| {
        value
            .as_obj()
            .and_then(|id| match runtime.heap.get(id) {
                Ok(HeapObject::TypeDescription(state)) => Some((**state).clone()),
                _ => None,
            })
    });

    if let Some(basis_state) = basis {
        types = (*basis_state.types).clone();
        number_qualifiers = Some(basis_state.number_qualifiers);
        string_qualifiers = Some(basis_state.string_qualifiers);
        date_qualifiers = Some(basis_state.date_qualifiers);
        binary_qualifiers = Some(basis_state.binary_qualifiers);
        let add = match args.get(1).copied() {
            Some(value) => parse_type_list(runtime, value, 2, false)?,
            None => Vec::new(),
        };
        let remove = match args.get(2).copied() {
            Some(value) => parse_type_list(runtime, value, 3, false)?,
            None => Vec::new(),
        };
        for name in add {
            push_unique_type(&mut types, &name);
        }
        types.retain(|existing| {
            !remove
                .iter()
                .any(|removed| crate::ops::names_equal_ci(existing, removed))
        });
        for arg in args.iter().skip(3).copied() {
            if matches!(
                arg.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) {
                continue;
            }
            if let Some(id) = arg.as_obj() {
                match runtime.heap.get(id)? {
                    HeapObject::NumberQualifiers(_) => number_qualifiers = Some(arg),
                    HeapObject::StringQualifiers(_) => string_qualifiers = Some(arg),
                    HeapObject::DateQualifiers(_) => date_qualifiers = Some(arg),
                    HeapObject::BinaryQualifiers(_) => binary_qualifiers = Some(arg),
                    _ => {
                        return Err(RuntimeError::Bsl(
                            "Неверный тип аргумента в конструкторе ОписаниеТипов".to_string(),
                        ))
                    }
                }
            } else {
                return Err(RuntimeError::Bsl(
                    "Неверный тип аргумента в конструкторе ОписаниеТипов".to_string(),
                ));
            }
        }
    } else if let Some(first_value) = first {
        match first_value.tag() {
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {}
            _ => {
                types = parse_type_list(runtime, first_value, 1, false)?;
            }
        }
        for arg in args.iter().skip(1).copied() {
            if matches!(
                arg.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) {
                continue;
            }
            if let Some(id) = arg.as_obj() {
                match runtime.heap.get(id)? {
                    HeapObject::NumberQualifiers(_) => number_qualifiers = Some(arg),
                    HeapObject::StringQualifiers(_) => string_qualifiers = Some(arg),
                    HeapObject::DateQualifiers(_) => date_qualifiers = Some(arg),
                    HeapObject::BinaryQualifiers(_) => binary_qualifiers = Some(arg),
                    _ => {}
                }
            }
        }
    }

    sort_type_names(&mut types);
    let default_number = alloc_number_qualifiers(
        runtime,
        NumberQualifiersState {
            digits: 0,
            fraction: 0,
            sign: 0,
        },
    );
    let default_string = alloc_string_qualifiers(
        runtime,
        StringQualifiersState {
            length: 0,
            length_mode: 0,
        },
    );
    let default_date = alloc_date_qualifiers(
        runtime,
        DateQualifiersState {
            mode: DATE_PART_DATETIME,
        },
    );
    let default_binary = Value::obj(runtime.heap.alloc(HeapObject::BinaryQualifiers(
        crate::heap::BinaryQualifiersState {
            length: 0,
            length_mode: 0,
        },
    )));
    let number_qualifiers = if has_type(&types, "число") {
        number_qualifiers.unwrap_or(default_number)
    } else {
        default_number
    };
    let string_qualifiers = if has_type(&types, "строка") {
        string_qualifiers.unwrap_or(default_string)
    } else {
        default_string
    };
    let date_qualifiers = if has_type(&types, "дата") {
        date_qualifiers.unwrap_or(default_date)
    } else {
        default_date
    };
    let binary_qualifiers = if has_type(&types, "двоичныеданные") {
        binary_qualifiers.unwrap_or(default_binary)
    } else {
        default_binary
    };
    let id = runtime.heap.alloc(HeapObject::TypeDescription(Box::new(TypeDescriptionState {
        types: std::rc::Rc::new(types),
        number_qualifiers,
        string_qualifiers,
        date_qualifiers,
        binary_qualifiers,
    })));
    Ok(Value::obj(id))
}

pub(crate) fn type_description_get_property(
    heap: &Heap,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    match heap.get(id)? {
        HeapObject::TypeDescription(state) => match crate::ops::lower_name(name).as_str() {
            "квалификаторычисла" => Ok(Some(state.number_qualifiers)),
            "квалификаторыстроки" => Ok(Some(state.string_qualifiers)),
            "квалификаторыдаты" => Ok(Some(state.date_qualifiers)),
            "квалификаторыдвоичныхданных" => Ok(Some(state.binary_qualifiers)),
            _ => Ok(None),
        },
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалось описание типов".to_string(),
        )),
    }
}

pub(crate) fn is_type_description_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "типы" | "types" | "содержиттип" | "containstype" | "привестизначение" | "castvalue"
    )
}

pub(crate) fn call_type_description_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let state = match runtime.heap.get(id)? {
        HeapObject::TypeDescription(state) => (**state).clone(),
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалось описание типов".to_string(),
            ))
        }
    };
    match crate::ops::lower_name(name).as_str() {
        "типы" | "types" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl("Метод Типы не принимает аргументов".into()));
            }
            let mut values = Vec::with_capacity(state.types.len());
            for type_name in state.types.iter() {
                let type_id = runtime.heap.alloc(HeapObject::Type {
                    name: type_name.clone(),
                });
                values.push(Value::obj(type_id));
            }
            Ok(runtime.alloc_array(values))
        }
        "содержиттип" | "containstype" => {
            if args.len() != 1 {
                return Err(RuntimeError::Bsl("Метод СодержитТип ожидает 1 аргумент".into()));
            }
            let type_name = if let Some(type_id) = args[0].as_obj() {
                match runtime.heap.get(type_id)? {
                    HeapObject::Type { name } => name.clone(),
                    _ => {
                        return Err(RuntimeError::TypeMismatch {
                            expected: "Тип",
                            actual: value_type_name(&runtime.heap, args[0]),
                        })
                    }
                }
            } else {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Тип",
                    actual: value_type_name(&runtime.heap, args[0]),
                });
            };
            if state.types.is_empty() {
                return Ok(Value::bool(false));
            }
            let lower = crate::ops::lower_name(&type_name);
            if lower.as_str() == "неопределено" || lower.as_str() == "undefined" {
                return Ok(Value::bool(true));
            }
            let contains = state
                .types
                .iter()
                .any(|existing| crate::ops::names_equal_ci(existing, &type_name));
            Ok(Value::bool(contains))
        }
        "привестизначение" | "castvalue" => {
            if args.len() > 1 {
                return Err(RuntimeError::Bsl(
                    "Метод ПривестиЗначение ожидает 0 или 1 аргумент".into(),
                ));
            }
            let value = args.first().copied().unwrap_or_else(Value::undefined);
            let description = TypeDescriptionData {
                types: state.types.clone(),
                number: read_number_qualifiers(&runtime.heap, state.number_qualifiers),
                string: read_string_qualifiers(&runtime.heap, state.string_qualifiers),
                date: read_date_qualifiers(&runtime.heap, state.date_qualifiers),
            };
            coerce_to_description(runtime, &description, value)
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn number_qualifiers_get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let (digits, fraction, sign) = match runtime.heap.get(id)? {
        HeapObject::NumberQualifiers(state) => (state.digits, state.fraction, state.sign),
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидались квалификаторы числа".to_string(),
            ))
        }
    };
    match crate::ops::lower_name(name).as_str() {
        "допустимыйзнак" => {
            let value_name = if sign == 1 {
                "Неотрицательный"
            } else {
                "Любой"
            };
            Ok(Some(
                runtime.alloc_enum_value("ДопустимыйЗнак", value_name),
            ))
        }
        "разрядность" => Ok(Some(Value::int(digits as i64))),
        "разрядностьдробнойчасти" => Ok(Some(Value::int(fraction as i64))),
        _ => Ok(None),
    }
}

pub(crate) fn string_qualifiers_get_property(
    heap: &Heap,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    match heap.get(id)? {
        HeapObject::StringQualifiers(state) => match crate::ops::lower_name(name).as_str() {
            "длина" => Ok(Some(Value::int(state.length as i64))),
            "допустимаядлина" => Ok(Some(Value::int(state.length_mode))),
            _ => Ok(None),
        },
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидались квалификаторы строки".to_string(),
        )),
    }
}

pub(crate) fn date_qualifiers_get_property(
    heap: &Heap,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    match heap.get(id)? {
        HeapObject::DateQualifiers(state) => match crate::ops::lower_name(name).as_str() {
            "частидаты" => Ok(Some(Value::int(state.mode))),
            _ => Ok(None),
        },
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидались квалификаторы даты".to_string(),
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NumberQualifiersData {
    digits: u32,
    fraction: u32,
    allow_negative: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StringQualifiersData {
    length: u32,
    fixed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DateQualifiersData {
    mode: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TypeDescriptionData {
    types: std::rc::Rc<Vec<String>>,
    number: NumberQualifiersData,
    string: StringQualifiersData,
    date: DateQualifiersData,
}

impl Default for NumberQualifiersData {
    fn default() -> Self {
        Self {
            digits: 0,
            fraction: 0,
            allow_negative: true,
        }
    }
}

impl Default for StringQualifiersData {
    fn default() -> Self {
        Self {
            length: 0,
            fixed: false,
        }
    }
}

impl Default for DateQualifiersData {
    fn default() -> Self {
        Self {
            mode: DATE_PART_DATETIME,
        }
    }
}

fn read_number_qualifiers(heap: &Heap, value: Value) -> NumberQualifiersData {
    if let Some(object_id) = value.as_obj() {
        if let Ok(HeapObject::NumberQualifiers(state)) = heap.get(object_id) {
            return NumberQualifiersData {
                digits: state.digits,
                fraction: state.fraction,
                allow_negative: state.sign != 1,
            };
        }
    }
    NumberQualifiersData::default()
}

fn read_string_qualifiers(heap: &Heap, value: Value) -> StringQualifiersData {
    if let Some(object_id) = value.as_obj() {
        if let Ok(HeapObject::StringQualifiers(state)) = heap.get(object_id) {
            return StringQualifiersData {
                length: state.length,
                fixed: state.length_mode != 0,
            };
        }
    }
    StringQualifiersData::default()
}

fn read_date_qualifiers(heap: &Heap, value: Value) -> DateQualifiersData {
    if let Some(object_id) = value.as_obj() {
        if let Ok(HeapObject::DateQualifiers(state)) = heap.get(object_id) {
            return DateQualifiersData { mode: state.mode };
        }
    }
    DateQualifiersData::default()
}

fn list_type_description(
    runtime: &mut Runtime,
    list_id: ObjId,
) -> Result<Option<std::rc::Rc<TypeDescriptionData>>, RuntimeError> {
    let (type_desc, cached) = {
        let state = list_state(&runtime.heap, list_id)?;
        (state.type_desc, state.type_desc_cache.clone())
    };
    if let Some(cached) = cached {
        return Ok(Some(cached));
    }
    let Some(type_desc) = type_desc else {
        return Ok(None);
    };
    let Some(description) = read_type_description(&runtime.heap, type_desc) else {
        return Ok(None);
    };
    let description = std::rc::Rc::new(description);
    if let HeapObject::ValueList(state) = runtime.heap.get_mut(list_id)? {
        if state.type_desc == Some(type_desc) {
            state.type_desc_cache = Some(description.clone());
        }
    }
    Ok(Some(description))
}

fn read_type_description(heap: &Heap, value: Value) -> Option<TypeDescriptionData> {
    let object_id = value.as_obj()?;
    let state = match heap.get(object_id).ok()? {
        HeapObject::TypeDescription(state) => state,
        _ => return None,
    };
    if state.types.is_empty() {
        return Some(TypeDescriptionData {
            types: std::rc::Rc::clone(&state.types),
            number: NumberQualifiersData::default(),
            string: StringQualifiersData::default(),
            date: DateQualifiersData::default(),
        });
    }
    Some(TypeDescriptionData {
        types: std::rc::Rc::clone(&state.types),
        number: read_number_qualifiers(heap, state.number_qualifiers),
        string: read_string_qualifiers(heap, state.string_qualifiers),
        date: read_date_qualifiers(heap, state.date_qualifiers),
    })
}

fn allowed_values_contains(
    heap: &Heap,
    value: Value,
    needle: Value,
) -> Result<bool, RuntimeError> {
    if value.tag() != ValueTag::Obj {
        return Ok(false);
    }
    let Some(object_id) = value.as_obj() else {
        return Ok(false);
    };
    match heap.get(object_id)? {
        HeapObject::ValueList(state) => {
            for &handle in &state.items {
                let candidate = item_value_of(heap, handle);
                if values_equal(heap, needle, candidate)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        HeapObject::Array(items) | HeapObject::FixedArray(items) => {
            for &candidate in items {
                if values_equal(heap, needle, candidate)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Ok(false),
    }
}

fn coerce_number_from_value(runtime: &Runtime, value: Value) -> Decimal {
    match value.tag() {
        ValueTag::Int => Decimal::from_i64(value.as_int().unwrap_or(0)),
        ValueTag::Decimal => {
            decimal_from_value(&runtime.heap, value).unwrap_or(Decimal::from_i64(0))
        }
        ValueTag::Str => {
            let text = decode_string(&runtime.heap, value).unwrap_or_default();
            match parse_number_text(text.trim()) {
                Ok(ParsedNumber::Int(number)) => Decimal::from_i64(number),
                Ok(ParsedNumber::Decimal(decimal)) => decimal,
                Err(_) => Decimal::from_i64(0),
            }
        }
        ValueTag::Bool => Decimal::from_i64(if value.as_bool().unwrap_or(false) { 1 } else { 0 }),
        _ => Decimal::from_i64(0),
    }
}

fn pow10_i128(exp: u32) -> Option<i128> {
    if exp > 38 {
        return None;
    }
    let mut value: i128 = 1;
    for _ in 0..exp {
        value = value.checked_mul(10)?;
    }
    Some(value)
}

fn decimal_to_value(runtime: &mut Runtime, decimal: Decimal) -> Result<Value, RuntimeError> {
    if decimal.scale() == 0 {
        if let Some(number) = decimal.to_i64_exact() {
            return Ok(Value::int(number));
        }
    }
    Ok(runtime.alloc_decimal(decimal))
}

fn apply_number_qualifiers(
    runtime: &mut Runtime,
    decimal: Decimal,
    qualifiers: &NumberQualifiersData,
) -> Result<Value, RuntimeError> {
    let mut mantissa = decimal.mantissa();
    if !qualifiers.allow_negative && mantissa < 0 {
        return Ok(Value::int(0));
    }
    if qualifiers.digits == 0 && qualifiers.fraction == 0 {
        return decimal_to_value(runtime, decimal);
    }
    let target_scale = qualifiers.fraction.min(28);
    let mut scale = decimal.scale() as u32;
    if scale > target_scale {
        let drop = scale - target_scale;
        let divisor = pow10_i128(drop).unwrap_or(i128::MAX);
        let negative = mantissa < 0;
        let magnitude = mantissa.unsigned_abs();
        let divisor_u = divisor as u128;
        let mut quotient = magnitude / divisor_u;
        let remainder = magnitude % divisor_u;
        if remainder.saturating_mul(2) >= divisor_u {
            quotient = quotient.saturating_add(1);
        }
        mantissa = if negative {
            -(quotient.min(i128::MAX as u128) as i128)
        } else {
            quotient.min(i128::MAX as u128) as i128
        };
        scale = target_scale;
    } else if scale < target_scale {
        if let Some(factor) = pow10_i128(target_scale - scale) {
            mantissa = mantissa.checked_mul(factor).unwrap_or(if mantissa < 0 {
                i128::MIN + 1
            } else {
                i128::MAX
            });
        }
        scale = target_scale;
    }
    if qualifiers.digits > 0 {
        if let Some(max_mantissa) = pow10_i128(qualifiers.digits).and_then(|value| value.checked_sub(1))
        {
            if mantissa > max_mantissa {
                mantissa = max_mantissa;
            } else if mantissa < -max_mantissa {
                mantissa = -max_mantissa;
            }
        }
    }
    let decimal = Decimal::from_parts(mantissa, scale as u8)?;
    decimal_to_value(runtime, decimal)
}

fn apply_string_qualifiers(
    runtime: &mut Runtime,
    value: Value,
    qualifiers: &StringQualifiersData,
) -> Result<Value, RuntimeError> {
    let text = match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => String::new(),
        ValueTag::Str => decode_string(&runtime.heap, value)?,
        _ => value_to_string(&runtime.heap, value)?,
    };
    if qualifiers.length > 0 {
        let mut units = crate::encode_utf16(&text);
        let limit = qualifiers.length as usize;
        if units.len() > limit {
            units.truncate(limit);
        } else if qualifiers.fixed && units.len() < limit {
            units.resize(limit, b' ' as u16);
        }
        return Ok(runtime.alloc_string_utf16(units));
    }
    if value.tag() == ValueTag::Str {
        Ok(value)
    } else {
        Ok(runtime.alloc_string(&text))
    }
}

fn coerce_bool_value(runtime: &Runtime, value: Value) -> Result<Value, RuntimeError> {
    match value.tag() {
        ValueTag::Bool => Ok(value),
        ValueTag::Int => Ok(Value::bool(value.as_int().unwrap_or(0) != 0)),
        ValueTag::Decimal => {
            let decimal = decimal_from_value(&runtime.heap, value)?;
            Ok(Value::bool(!decimal.is_zero()))
        }
        ValueTag::Str => {
            let text = decode_string(&runtime.heap, value)?;
            let text = text.trim();
            let flag = crate::ops::names_equal_ci(text, "истина")
                || crate::ops::names_equal_ci(text, "true")
                || crate::ops::names_equal_ci(text, "да");
            Ok(Value::bool(flag))
        }
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => Ok(Value::bool(false)),
        _ => Ok(Value::bool(false)),
    }
}

fn type_matches(descriptor_type: &str, value: Value, label: &str) -> bool {
    match crate::ops::lower_name(descriptor_type).as_str() {
        "число" => matches!(value.tag(), ValueTag::Int | ValueTag::Decimal),
        "строка" => value.tag() == ValueTag::Str,
        "булево" => value.tag() == ValueTag::Bool,
        "дата" => matches!(value.tag(), ValueTag::Date | ValueTag::EmptyDate),
        "неопределено" => matches!(value.tag(), ValueTag::Undefined | ValueTag::Omitted),
        "null" => value.tag() == ValueTag::Null,
        other => {
            crate::ops::names_equal_ci(other, label)
                || crate::ops::names_equal_ci(
                    canonical_type_name_ref(descriptor_type).as_ref(),
                    label,
                )
        }
    }
}

fn parse_date_text(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if !matches!(bytes.len(), 8 | 12 | 14) || !bytes.iter().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if bytes.iter().all(|&byte| byte == b'0') {
        return None;
    }
    let number = |start: usize, end: usize| -> i64 {
        bytes[start..end]
            .iter()
            .fold(0i64, |value, &byte| value * 10 + i64::from(byte - b'0'))
    };
    let year = number(0, 4);
    let month = number(4, 6);
    let day = number(6, 8);
    let (hour, minute, second) = match bytes.len() {
        8 => (0, 0, 0),
        12 => (number(8, 10), number(10, 12), 0),
        _ => (number(8, 10), number(10, 12), number(12, 14)),
    };
    if year == 0
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    days.checked_mul(86_400)?
        .checked_add(hour * 3_600 + minute * 60 + second)
}

fn coerce_date_value(
    runtime: &Runtime,
    value: Value,
    qualifiers: &DateQualifiersData,
) -> Result<Value, RuntimeError> {
    const TICKS_PER_SECOND: i64 = crate::datetime::TICKS_PER_SECOND;
    const TICKS_PER_DAY: i64 = 86_400 * TICKS_PER_SECOND;
    let ticks = match value.tag() {
        ValueTag::EmptyDate => return Ok(Value::empty_date()),
        ValueTag::Date => value.as_date_ticks().ok_or(RuntimeError::InvalidHandle)?,
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
            return Ok(Value::empty_date())
        }
        ValueTag::Str => {
            let text = decode_string(&runtime.heap, value)?;
            match parse_date_text(&text) {
                Some(seconds) => seconds.saturating_mul(TICKS_PER_SECOND),
                None => return Ok(Value::empty_date()),
            }
        }
        _ => return Ok(Value::empty_date()),
    };
    let adjusted = match qualifiers.mode {
        DATE_PART_DATE => ticks
            .div_euclid(TICKS_PER_DAY)
            .saturating_mul(TICKS_PER_DAY),
        DATE_PART_TIME => {
            let time_of_day = ticks.rem_euclid(TICKS_PER_DAY);
            days_from_civil(1, 1, 1)
                .saturating_mul(TICKS_PER_DAY)
                .saturating_add(time_of_day)
        }
        _ => ticks,
    };
    Ok(Value::date_ticks(adjusted))
}

fn coerce_to_target_type(
    runtime: &mut Runtime,
    target: &str,
    value: Value,
    description: &TypeDescriptionData,
) -> Result<Value, RuntimeError> {
    match crate::ops::lower_name(target).as_str() {
        "число" => {
            let decimal = coerce_number_from_value(runtime, value);
            apply_number_qualifiers(runtime, decimal, &description.number)
        }
        "строка" => apply_string_qualifiers(runtime, value, &description.string),
        "булево" => coerce_bool_value(runtime, value),
        "дата" => coerce_date_value(runtime, value, &description.date),
        "неопределено" => Ok(Value::undefined()),
        "null" => Ok(Value::null()),
        _ => Ok(value),
    }
}

fn apply_qualifiers_for_type(
    runtime: &mut Runtime,
    target: &str,
    value: Value,
    description: &TypeDescriptionData,
) -> Result<Value, RuntimeError> {
    match crate::ops::lower_name(target).as_str() {
        "число" => {
            let decimal = coerce_number_from_value(runtime, value);
            apply_number_qualifiers(runtime, decimal, &description.number)
        }
        "строка" => apply_string_qualifiers(runtime, value, &description.string),
        "дата" => coerce_date_value(runtime, value, &description.date),
        _ => Ok(value),
    }
}

fn coerce_to_description(
    runtime: &mut Runtime,
    description: &TypeDescriptionData,
    value: Value,
) -> Result<Value, RuntimeError> {
    if description.types.is_empty() {
        return Ok(value);
    }
    let label = value_type_name(&runtime.heap, value);
    let matching = description
        .types
        .iter()
        .find(|descriptor_type| type_matches(descriptor_type, value, &label));
    if let Some(target) = matching {
        return apply_qualifiers_for_type(runtime, target, value, description);
    }
    let undefined_like = matches!(value.tag(), ValueTag::Undefined | ValueTag::Omitted);
    let is_null = value.tag() == ValueTag::Null;
    if undefined_like || is_null {
        if description.types.len() == 1 {
            return coerce_to_target_type(runtime, &description.types[0], value, description);
        }
        return Ok(value);
    }
    if description.types.len() == 1 {
        return coerce_to_target_type(runtime, &description.types[0], value, description);
    }
    coerce_to_target_type(runtime, &description.types[0], value, description)
}

fn default_for_description(
    runtime: &mut Runtime,
    description: &TypeDescriptionData,
) -> Result<Value, RuntimeError> {
    if description.types.len() == 1 {
        coerce_to_target_type(
            runtime,
            &description.types[0],
            Value::undefined(),
            description,
        )
    } else {
        Ok(Value::undefined())
    }
}

pub(crate) fn coerce_list_value(
    runtime: &mut Runtime,
    type_desc: Option<Value>,
    available_values: Option<Value>,
    value: Value,
) -> Result<Value, RuntimeError> {
    let description = type_desc.and_then(|value| read_type_description(&runtime.heap, value));
    coerce_list_value_with_description(runtime, description.as_ref(), available_values, value)
}

fn coerce_list_value_with_description(
    runtime: &mut Runtime,
    description: Option<&TypeDescriptionData>,
    available_values: Option<Value>,
    value: Value,
) -> Result<Value, RuntimeError> {
    let mut result = match description {
        Some(description) => coerce_to_description(runtime, description, value)?,
        None => value,
    };
    if let Some(allowed) = available_values {
        if !matches!(
            allowed.tag(),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
        ) {
            let found = allowed_values_contains(&runtime.heap, allowed, result)?;
            if !found {
                result = match description {
                    Some(description) => default_for_description(runtime, description)?,
                    None => Value::undefined(),
                };
            }
        }
    }
    Ok(result)
}

// ---------------------------------------------------------------------------
// Sorting helpers (shared by lists and later collections)
// ---------------------------------------------------------------------------

fn normalize_fullwidth(character: char) -> char {
    let code = character as u32;
    if (0xFF21..=0xFF3A).contains(&code) {
        char::from_u32(code - 0xFF21 + 0x41).unwrap_or(character)
    } else if (0xFF41..=0xFF5A).contains(&code) {
        char::from_u32(code - 0xFF41 + 0x61).unwrap_or(character)
    } else {
        character
    }
}

fn char_primary_weight(character: char) -> (u8, u32) {
    let normalized = normalize_fullwidth(character);
    let mapped = match normalized {
        'ё' | 'Ё' => 'е',
        _ => normalized,
    };
    let lower = if mapped.is_ascii() {
        mapped.to_ascii_lowercase()
    } else {
        mapped.to_lowercase().next().unwrap_or(mapped)
    };
    let category = if lower.is_ascii_digit() {
        1
    } else if lower.is_ascii_alphabetic() {
        2
    } else if ('\u{0370}'..='\u{03FF}').contains(&lower) {
        3
    } else if ('\u{0400}'..='\u{04FF}').contains(&lower) {
        4
    } else if lower.is_alphanumeric() {
        5
    } else {
        0
    };
    (category, lower as u32)
}

pub(crate) fn compare_sort_strings(left: &str, right: &str) -> Ordering {
    let mut left_chars = left.chars();
    let mut right_chars = right.chars();
    loop {
        match (left_chars.next(), right_chars.next()) {
            (None, None) => break,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(left_char), Some(right_char)) => {
                let left_weight = char_primary_weight(left_char);
                let right_weight = char_primary_weight(right_char);
                if left_weight != right_weight {
                    return left_weight.cmp(&right_weight);
                }
            }
        }
    }
    left.chars().cmp(right.chars())
}

fn string_value_text(heap: &Heap, value: Value) -> String {
    match value.tag() {
        ValueTag::Str => decode_string(heap, value).unwrap_or_default(),
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => String::new(),
        _ => value_to_string(heap, value).unwrap_or_default(),
    }
}

fn presentation_sort_text(heap: &Heap, presentation: Value) -> String {
    string_value_text(heap, presentation)
}

fn value_sort_rank(heap: &Heap, value: Value) -> u8 {
    match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted => 0,
        ValueTag::Null => 1,
        ValueTag::Bool => 2,
        ValueTag::Int | ValueTag::Decimal => 3,
        ValueTag::Date | ValueTag::EmptyDate => 4,
        ValueTag::Str => 5,
        ValueTag::Obj => {
            if let Some(object_id) = value.as_obj() {
                if matches!(heap.get(object_id), Ok(HeapObject::Type { .. })) {
                    7
                } else {
                    6
                }
            } else {
                6
            }
        }
        ValueTag::Ref => 8,
    }
}

/// Precomputed comparison key for list sorting: type rank, scalar value and
/// string/type text are computed once per element instead of on every
/// comparison.
pub(crate) struct ListSortKey {
    rank: u8,
    bool_value: bool,
    number: Decimal,
    date_key: (u8, i64),
    text: String,
}

impl ListSortKey {
    pub(crate) fn new(heap: &Heap, value: Value) -> ListSortKey {
        let rank = value_sort_rank(heap, value);
        let mut key = ListSortKey {
            rank,
            bool_value: false,
            number: Decimal::from_i64(0),
            date_key: (1, 0),
            text: String::new(),
        };
        match rank {
            2 => key.bool_value = value.as_bool().unwrap_or(false),
            3 => {
                if let Some(int_value) = value.as_int() {
                    key.number = Decimal::from_i64(int_value);
                } else {
                    key.number = decimal_from_value(heap, value).unwrap_or(Decimal::from_i64(0));
                }
            }
            4 => {
                key.date_key = match value.tag() {
                    ValueTag::EmptyDate => (0, 0),
                    ValueTag::Date => (1, value.as_date_ticks().unwrap_or(0)),
                    _ => (1, 0),
                };
            }
            5 => key.text = string_value_text(heap, value),
            6 => key.text = value_type_name(heap, value),
            7 => {
                key.text = match value.as_obj().and_then(|id| heap.get(id).ok()) {
                    Some(HeapObject::Type { name }) => canonical_type_name(name),
                    _ => String::new(),
                };
            }
            _ => {}
        }
        key
    }

    pub(crate) fn compare(&self, other: &ListSortKey) -> Ordering {
        if self.rank != other.rank {
            return self.rank.cmp(&other.rank);
        }
        match self.rank {
            0 | 1 | 8 => Ordering::Equal,
            2 => self.bool_value.cmp(&other.bool_value),
            3 => self.number.cmp(&other.number),
            4 => self.date_key.cmp(&other.date_key),
            5 | 6 | 7 => compare_sort_strings(&self.text, &other.text),
            _ => Ordering::Equal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_part_date_handles_extreme_ticks_without_overflow() {
        let runtime = Runtime::new();
        let qualifiers = DateQualifiersData {
            mode: DATE_PART_DATE,
        };
        for ticks in [i64::MIN, i64::MIN + 1, -1, 0, i64::MAX - 1, i64::MAX] {
            let result = coerce_date_value(&runtime, Value::date_ticks(ticks), &qualifiers)
                .expect("extreme date coercion");
            assert_eq!(result.tag(), ValueTag::Date);
        }

        let day = 86_400 * crate::datetime::TICKS_PER_SECOND;
        let result = coerce_date_value(
            &runtime,
            Value::date_ticks(day + 123),
            &qualifiers,
        )
        .expect("ordinary date truncation");
        assert_eq!(result.as_date_ticks(), Some(day));
    }
}
