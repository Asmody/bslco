use std::cmp::Ordering;

use crate::error::RuntimeError;
use crate::heap::HeapObject;
use crate::ops;
use crate::runtime::Runtime;
use crate::table::{
    coerce_cell, compare_sort_keys, names_equal, sum_numeric_values, type_desc_names, SortKey,
};
use crate::value::{Value, ValueTag};

pub(crate) fn too_many_arguments_error() -> RuntimeError {
    RuntimeError::Bsl("Слишком много фактических параметров".to_string())
}

pub(crate) fn insufficient_arguments_error(name: &str) -> RuntimeError {
    RuntimeError::InsufficientArguments(name.to_string())
}

pub(crate) fn parse_sort_spec_with(
    text: &str,
    mut resolve_column: impl FnMut(&str) -> Result<Option<usize>, RuntimeError>,
) -> Result<Vec<(usize, bool)>, RuntimeError> {
    let mut keys = Vec::new();
    for segment in text.split(',') {
        if segment.is_empty() {
            continue;
        }
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            return Err(RuntimeError::Bsl("Неверное имя колонки".to_string()));
        }
        let mut tokens = trimmed.split_whitespace();
        let Some(column_token) = tokens.next() else {
            return Err(RuntimeError::Bsl("Неверное имя колонки".to_string()));
        };
        let column_index = resolve_column(column_token)?
            .ok_or_else(|| crate::table::missing_column_error(column_token))?;
        let direction = tokens.next();
        let extra = tokens.next();
        if extra.is_some() {
            return Err(RuntimeError::Bsl(
                "Неверное значение аргумента номер 1".to_string(),
            ));
        }
        let descending = match direction {
            None => false,
            Some(token) => match ops::lower_name(token).as_str() {
                "возр" | "asc" => false,
                "убыв" | "desc" => true,
                _ => {
                    return Err(RuntimeError::Bsl(
                        "Неверное значение аргумента номер 1".to_string(),
                    ))
                }
            },
        };
        keys.push((column_index, descending));
    }
    Ok(keys)
}

pub(crate) fn compare_sort_key_lists(
    left: &[SortKey],
    right: &[SortKey],
    keys: &[(usize, bool)],
) -> Ordering {
    for (index, (_, descending)) in keys.iter().enumerate() {
        let (Some(left_key), Some(right_key)) = (left.get(index), right.get(index)) else {
            continue;
        };
        let ordering = compare_sort_keys(left_key, right_key);
        if ordering != Ordering::Equal {
            return if *descending {
                ordering.reverse()
            } else {
                ordering
            };
        }
    }
    Ordering::Equal
}

pub(crate) fn total_for_column(
    runtime: &mut Runtime,
    type_desc: Value,
    values: &[Value],
) -> Result<Value, RuntimeError> {
    let types = type_desc_names(runtime, type_desc);
    if !types.is_empty() {
        let has_number = types.iter().any(|name| names_equal(name, "число"));
        let has_date = types.iter().any(|name| names_equal(name, "дата"));
        let single_string = types.len() == 1 && names_equal(&types[0], "строка");
        if !has_number && has_date {
            return Ok(Value::undefined());
        }
        if !has_number && !single_string {
            return Ok(Value::undefined());
        }
        return sum_numeric_values(runtime, values, single_string && !has_number);
    }
    sum_numeric_values(runtime, values, false)
}

pub(crate) fn array_items_from_value(
    runtime: &Runtime,
    value: Value,
) -> Result<Vec<Value>, RuntimeError> {
    if value.tag() != ValueTag::Obj {
        return Err(crate::collections::invalid_argument_type_error());
    }
    let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    match runtime.heap.get(id)? {
        HeapObject::Array(items) | HeapObject::FixedArray(items) => Ok(items.clone()),
        _ => Err(crate::collections::invalid_argument_type_error()),
    }
}

pub(crate) fn coerce_column_values(
    runtime: &mut Runtime,
    type_desc: Value,
    items: Vec<Value>,
) -> Result<Vec<Value>, RuntimeError> {
    let mut values = Vec::with_capacity(items.len());
    for item in items {
        values.push(coerce_cell(runtime, type_desc, item)?);
    }
    Ok(values)
}
