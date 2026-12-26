use crate::error::RuntimeError;
use crate::heap::{Heap, HeapObject};
use crate::ops::{
    decode_string, index_to_i64, values_equal, zero_based_position,
};
use crate::runtime::Runtime;
use crate::value::{ObjId, Value};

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

pub(crate) fn is_structure_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "вставить" | "удалить" | "свойство" | "количество"
    )
}

pub(crate) fn is_map_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "вставить" | "получить" | "удалить" | "количество" | "очистить"
    )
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

fn find_field_index(fields: &[(String, Value)], name: &str) -> Option<usize> {
    if let Some(position) = fields.iter().position(|(field, _)| field == name) {
        return Some(position);
    }
    let key = name.to_lowercase();
    fields
        .iter()
        .position(|(field, _)| field.to_lowercase() == key)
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
    Ok(find_field_index(fields, name).map(|position| fields[position].1))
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
    match find_field_index(fields, name) {
        Some(position) => fields[position].1 = value,
        None => fields.push((name.to_string(), value)),
    }
    Ok(())
}

pub(crate) fn array_index_get(
    heap: &Heap,
    id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let numeric_index = index_to_i64(heap, index)?;
    let items = match heap.get(id)? {
        HeapObject::Array(items) => items,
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
    let items = match heap.get_mut(id)? {
        HeapObject::Array(items) => items,
        _ => return Err(RuntimeError::InvalidOperand("Ожидался массив".to_string())),
    };
    let position = zero_based_position(numeric_index, items.len())?;
    items[position] = value;
    Ok(())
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

fn map_position(heap: &Heap, id: ObjId, key: Value) -> Result<Option<usize>, RuntimeError> {
    let entries = match heap.get(id)? {
        HeapObject::Map(entries) => entries,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалось соответствие".to_string(),
            ))
        }
    };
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
            let entries = match heap.get(id)? {
                HeapObject::Map(entries) => entries,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалось соответствие".to_string(),
                    ))
                }
            };
            Ok(Some(entries[position].1))
        }
        None => Ok(None),
    }
}

pub(crate) fn map_set(
    heap: &mut Heap,
    id: ObjId,
    key: Value,
    value: Value,
) -> Result<(), RuntimeError> {
    let position = map_position(heap, id, key)?;
    let entries = match heap.get_mut(id)? {
        HeapObject::Map(entries) => entries,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалось соответствие".to_string(),
            ))
        }
    };
    match position {
        Some(position) => entries[position].1 = value,
        None => entries.push((key, value)),
    }
    Ok(())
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
            let entries = match runtime.heap.get(map_id)? {
                HeapObject::Map(entries) => entries,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалось соответствие".to_string(),
                    ))
                }
            };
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
