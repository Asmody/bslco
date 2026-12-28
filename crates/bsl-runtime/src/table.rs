use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::collections::{
    coerce_list_value, compare_sort_strings, invalid_argument_type_error, index_range_error,
};
use crate::decimal::Decimal;
use crate::error::RuntimeError;
use crate::heap::{
    Heap, HeapObject, IndexKey, TableColumnState, TableColumnsState, TableIndexState,
    TableIndicesState, TableRowState, ValueTableState,
};
use crate::ops::{
    self, decimal_from_value, decode_string, parse_number_text, values_equal, BinOp, ParsedNumber,
};
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

const NOT_IN_TABLE_MESSAGE: &str = "Строка не принадлежит таблице значений";
const BAD_MOVE_MESSAGE: &str = "Неправильное смещение внутри коллекции";

fn invalid_move_error() -> RuntimeError {
    RuntimeError::Bsl(BAD_MOVE_MESSAGE.to_string())
}

fn not_in_table_error() -> RuntimeError {
    RuntimeError::Bsl(NOT_IN_TABLE_MESSAGE.to_string())
}

pub(crate) fn missing_column_error(name: &str) -> RuntimeError {
    RuntimeError::Bsl(format!("Колонка не найдена: {name}"))
}

fn invalid_column_name_error(name: &str) -> RuntimeError {
    RuntimeError::Bsl(format!("Недопустимое имя колонки: {name}"))
}

pub(crate) fn duplicate_column_error(name: &str) -> RuntimeError {
    RuntimeError::Bsl(format!("Колонка с именем '{name}' уже существует"))
}

pub fn names_equal(left: &str, right: &str) -> bool {
    if left == right || left.eq_ignore_ascii_case(right) {
        return true;
    }
    left.chars()
        .flat_map(char::to_lowercase)
        .eq(right.chars().flat_map(char::to_lowercase))
}

pub(crate) fn validate_column_name(name: &str) -> Result<(), RuntimeError> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(invalid_column_name_error(name));
    };
    if !(first.is_alphabetic() || first == '_') {
        return Err(invalid_column_name_error(name));
    }
    if !chars.all(|character| character.is_alphanumeric() || character == '_') {
        return Err(invalid_column_name_error(name));
    }
    Ok(())
}

pub(crate) fn new_value_table(runtime: &mut Runtime) -> Value {
    let id = runtime.heap.alloc(HeapObject::ValueTable(Box::new(ValueTableState {
        columns: Vec::new(),
        rows: Vec::new(),
        all_rows: Vec::new(),
        columns_collection: None,
        indices_collection: None,
        indices: Vec::new(),
        column_name_cache: std::cell::RefCell::new(None),
    })));
    Value::obj(id)
}

fn name_in(name: &str, names: &[&str]) -> bool {
    names.iter().any(|candidate| names_equal(name, candidate))
}

pub(crate) fn is_table_method(name: &str) -> bool {
    name_in(
        name,
        &[
            "добавить",
            "вставить",
            "удалить",
            "сдвинуть",
            "получить",
            "количество",
            "очистить",
            "индекс",
            "скопировать",
            "скопироватьколонки",
            "выгрузитьколонку",
            "загрузитьколонку",
            "найти",
            "найтистроки",
            "сортировать",
            "свернуть",
            "заполнитьзначения",
            "итог",
        ],
    )
}

pub(crate) fn is_table_columns_method(name: &str) -> bool {
    name_in(
        name,
        &[
            "добавить",
            "вставить",
            "удалить",
            "сдвинуть",
            "найти",
            "индекс",
            "получить",
            "количество",
            "очистить",
        ],
    )
}

pub(crate) fn is_table_column_method(_name: &str) -> bool {
    false
}

pub(crate) fn is_table_row_method(name: &str) -> bool {
    name_in(name, &["получить", "владелец"])
}

pub(crate) fn is_table_indices_method(name: &str) -> bool {
    name_in(name, &["добавить", "удалить", "количество", "очистить"])
}

pub(crate) fn is_table_index_method(_name: &str) -> bool {
    false
}

fn table_state<'a>(heap: &'a Heap, id: ObjId) -> Result<&'a ValueTableState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::ValueTable(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась таблица значений".to_string(),
        )),
    }
}

fn table_state_mut<'a>(
    heap: &'a mut Heap,
    id: ObjId,
) -> Result<&'a mut ValueTableState, RuntimeError> {
    match heap.get_mut(id)? {
        HeapObject::ValueTable(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась таблица значений".to_string(),
        )),
    }
}

fn column_state<'a>(heap: &'a Heap, id: ObjId) -> Result<&'a TableColumnState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::TableColumn(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась колонка таблицы значений".to_string(),
        )),
    }
}

fn row_state<'a>(heap: &'a Heap, id: ObjId) -> Result<&'a TableRowState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::TableRow(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась строка таблицы значений".to_string(),
        )),
    }
}

fn index_state<'a>(heap: &'a Heap, id: ObjId) -> Result<&'a TableIndexState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::TableIndex(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался индекс таблицы значений".to_string(),
        )),
    }
}

fn column_handles(heap: &Heap, table_id: ObjId) -> Result<Vec<Value>, RuntimeError> {
    Ok(table_state(heap, table_id)?.columns.clone())
}

fn row_handles(heap: &Heap, table_id: ObjId) -> Result<Vec<Value>, RuntimeError> {
    Ok(table_state(heap, table_id)?.rows.clone())
}

fn column_name_of(heap: &Heap, column: Value) -> Result<String, RuntimeError> {
    let id = column.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    Ok(column_state(heap, id)?.name.clone())
}

fn column_info(
    heap: &Heap,
    column: Value,
) -> Result<(String, Value, i64, Option<ObjId>), RuntimeError> {
    let id = column.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    let state = column_state(heap, id)?;
    Ok((state.name.clone(), state.type_desc, state.width, state.owner))
}

fn find_column_index(
    heap: &Heap,
    table_id: ObjId,
    name: &str,
) -> Result<Option<usize>, RuntimeError> {
    let table = table_state(heap, table_id)?;
    if table.column_name_cache.borrow().is_none() {
        let mut cache = HashMap::with_capacity(table.columns.len());
        for (index, handle) in table.columns.iter().enumerate() {
            let column_id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            let lower = crate::ops::lower_name(&column_state(heap, column_id)?.name).into_owned();
            cache.entry(lower).or_insert(index);
        }
        *table.column_name_cache.borrow_mut() = Some(cache);
    }
    let key = crate::ops::lower_name(name);
    let found = table
        .column_name_cache
        .borrow()
        .as_ref()
        .and_then(|cache| cache.get(key.as_str()).copied());
    Ok(found)
}

fn invalidate_column_cache(heap: &mut Heap, table_id: ObjId) {
    if let Ok(HeapObject::ValueTable(state)) = heap.get_mut(table_id) {
        state.column_name_cache.borrow_mut().take();
    }
}

fn column_count(heap: &Heap, table_id: ObjId) -> Result<usize, RuntimeError> {
    Ok(table_state(heap, table_id)?.columns.len())
}

fn column_name_at(heap: &Heap, table_id: ObjId, column_index: usize) -> Result<String, RuntimeError> {
    let handle = table_state(heap, table_id)?
        .columns
        .get(column_index)
        .copied()
        .ok_or_else(index_range_error)?;
    column_name_of(heap, handle)
}

fn column_type_desc_at(
    heap: &Heap,
    table_id: ObjId,
    column_index: usize,
) -> Result<Value, RuntimeError> {
    let handle = table_state(heap, table_id)?
        .columns
        .get(column_index)
        .copied()
        .ok_or_else(index_range_error)?;
    let id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    Ok(column_state(heap, id)?.type_desc)
}

fn is_type_description(heap: &Heap, value: Value) -> bool {
    value
        .as_obj()
        .map(|id| matches!(heap.get(id), Ok(HeapObject::TypeDescription(_))))
        .unwrap_or(false)
}

pub(crate) fn validate_type_desc(runtime: &mut Runtime, value: Value) -> Result<Value, RuntimeError> {
    if matches!(
        value.tag(),
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
    ) {
        return crate::collections::new_type_description(runtime, &[]);
    }
    if value.tag() != ValueTag::Obj || !is_type_description(&runtime.heap, value) {
        return Err(invalid_argument_type_error());
    }
    Ok(value)
}

pub(crate) fn coerce_cell(
    runtime: &mut Runtime,
    type_desc: Value,
    value: Value,
) -> Result<Value, RuntimeError> {
    if type_desc.tag() != ValueTag::Obj {
        return Ok(value);
    }
    let Some(id) = type_desc.as_obj() else {
        return Ok(value);
    };
    match runtime.heap.get(id) {
        Ok(HeapObject::TypeDescription(state)) if state.types.is_empty() => Ok(value),
        Ok(HeapObject::TypeDescription(_)) => {
            coerce_list_value(runtime, Some(type_desc), None, value)
        }
        _ => Ok(value),
    }
}

pub(crate) fn default_cell(runtime: &mut Runtime, type_desc: Value) -> Result<Value, RuntimeError> {
    coerce_cell(runtime, type_desc, Value::undefined())
}

fn alloc_column(
    runtime: &mut Runtime,
    owner: ObjId,
    name: &str,
    type_desc: Value,
    width: i64,
) -> Value {
    let id = runtime.heap.alloc(HeapObject::TableColumn(Box::new(TableColumnState {
        name: name.to_string(),
        type_desc,
        width,
        owner: Some(owner),
    })));
    Value::obj(id)
}

fn alloc_row(
    runtime: &mut Runtime,
    owner: ObjId,
    columns: &[Value],
    index: usize,
    values: &[Value],
) -> Result<Value, RuntimeError> {
    let mut cells = values.to_vec();
    cells.resize(columns.len(), Value::undefined());
    let id = runtime.heap.alloc(HeapObject::TableRow(Box::new(TableRowState {
        owner,
        index,
        cells,
    })));
    let value = Value::obj(id);
    table_state_mut(&mut runtime.heap, owner)?
        .all_rows
        .push(value);
    Ok(value)
}

fn ensure_columns_collection(runtime: &mut Runtime, table_id: ObjId) -> Result<Value, RuntimeError> {
    if let Some(value) = table_state(&runtime.heap, table_id)?.columns_collection {
        return Ok(value);
    }
    let id = runtime.heap.alloc(HeapObject::TableColumns(TableColumnsState {
        table: table_id,
    }));
    let value = Value::obj(id);
    table_state_mut(&mut runtime.heap, table_id)?.columns_collection = Some(value);
    Ok(value)
}

fn ensure_indices_collection(runtime: &mut Runtime, table_id: ObjId) -> Result<Value, RuntimeError> {
    if let Some(value) = table_state(&runtime.heap, table_id)?.indices_collection {
        return Ok(value);
    }
    let id = runtime.heap.alloc(HeapObject::TableIndices(TableIndicesState {
        table: table_id,
    }));
    let value = Value::obj(id);
    table_state_mut(&mut runtime.heap, table_id)?.indices_collection = Some(value);
    Ok(value)
}

pub(crate) fn table_get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    if names_equal(name, "колонки") {
        return Ok(Some(ensure_columns_collection(runtime, id)?));
    }
    if names_equal(name, "индексы") {
        return Ok(Some(ensure_indices_collection(runtime, id)?));
    }
    Ok(None)
}

pub(crate) fn table_columns_get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let table_id = match runtime.heap.get(id)? {
        HeapObject::TableColumns(state) => state.table,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась коллекция колонок".to_string(),
            ))
        }
    };
    let table = table_state(&runtime.heap, table_id)?;
    for handle in &table.columns {
        let column_id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        if names_equal(&column_state(&runtime.heap, column_id)?.name, name) {
            return Ok(Some(*handle));
        }
    }
    Ok(None)
}

pub(crate) fn table_column_get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let (column_name, type_desc, width, owner) = {
        let state = column_state(&runtime.heap, id)?;
        (state.name.clone(), state.type_desc, state.width, state.owner)
    };
    match crate::ops::lower_name(name).as_str() {
        "имя" => Ok(Some(runtime.alloc_string(&column_name))),
        "типзначения" => Ok(Some(type_desc)),
        "ширина" => Ok(Some(Value::int(width))),
        "индекс" => {
            if let Some(table_id) = owner {
                let columns = &table_state(&runtime.heap, table_id)?.columns;
                let target = Value::obj(id);
                if let Some(position) = columns.iter().position(|handle| *handle == target) {
                    return Ok(Some(Value::int(position as i64)));
                }
            }
            Ok(Some(Value::int(-1)))
        }
        _ => Ok(None),
    }
}

fn row_cell_at_index(
    runtime: &mut Runtime,
    row_id: ObjId,
    column_index: usize,
) -> Result<Value, RuntimeError> {
    let (owner, value) = {
        let row = row_state(&runtime.heap, row_id)?;
        (row.owner, row.cells.get(column_index).copied())
    };
    if let Some(value) = value {
        return Ok(value);
    }
    let type_desc = column_type_desc_at(&runtime.heap, owner, column_index)?;
    default_cell(runtime, type_desc)
}

fn collect_table_row_ids(heap: &mut Heap, table_id: ObjId) -> Result<Vec<ObjId>, RuntimeError> {
    let all_rows = match heap.get(table_id)? {
        HeapObject::ValueTable(state) => state.all_rows.clone(),
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась таблица значений".to_string(),
            ))
        }
    };
    let mut out = Vec::with_capacity(all_rows.len());
    let mut live_handles = Vec::with_capacity(all_rows.len());
    for handle in all_rows.iter().copied() {
        if let Some(id) = handle.as_obj() {
            if matches!(heap.get(id), Ok(HeapObject::TableRow(_))) {
                live_handles.push(handle);
                out.push(id);
            }
        }
    }
    if live_handles.len() != all_rows.len() {
        if let HeapObject::ValueTable(state) = heap.get_mut(table_id)? {
            state.all_rows = live_handles;
            if state.all_rows.capacity() > state.all_rows.len().saturating_mul(2).max(16) {
                state.all_rows.shrink_to_fit();
            }
        }
    }
    Ok(out)
}

/// Snapshot of a table row's column names and cell values in column order.
pub(crate) fn table_row_fields(
    runtime: &Runtime,
    row_id: ObjId,
) -> Result<Vec<(String, Value)>, RuntimeError> {
    let (owner, cells) = match runtime.heap.get(row_id)? {
        HeapObject::TableRow(state) => (state.owner, &state.cells),
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась строка таблицы значений".to_string(),
            ))
        }
    };
    let columns = &table_state(&runtime.heap, owner)?.columns;
    let mut fields = Vec::with_capacity(columns.len());
    for (index, handle) in columns.iter().enumerate() {
        let column_id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        let name = column_state(&runtime.heap, column_id)?.name.clone();
        let value = cells.get(index).copied().unwrap_or(Value::undefined());
        fields.push((name, value));
    }
    Ok(fields)
}

pub(crate) fn table_row_get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let (owner, index) = {
        let state = row_state(&runtime.heap, id)?;
        (state.owner, state.index)
    };
    if let Some(column_index) = find_column_index(&runtime.heap, owner, name)? {
        return Ok(Some(row_cell_at_index(runtime, id, column_index)?));
    }
    if names_equal(name, "индекс") {
        return Ok(Some(Value::int(index as i64)));
    }
    Ok(None)
}

pub(crate) fn table_row_member_set(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    let value = runtime.deref_value(value)?;
    let owner = row_state(&runtime.heap, id)?.owner;
    let Some(column_index) = find_column_index(&runtime.heap, owner, name)? else {
        return Err(missing_column_error(name));
    };
    set_row_cell(runtime, owner, id, column_index, value)?;
    Ok(())
}

pub(crate) fn table_column_member_set(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    let value = runtime.deref_value(value)?;
    match crate::ops::lower_name(name).as_str() {
        "имя" => {
            if value.tag() != ValueTag::Str {
                return Err(invalid_argument_type_error());
            }
            let new_name = decode_string(&runtime.heap, value)?;
            validate_column_name(&new_name)?;
            let (owner, old_name) = {
                let state = column_state(&runtime.heap, id)?;
                (state.owner, state.name.clone())
            };
            if let Some(table_id) = owner {
                if let Some(existing) = find_column_index(&runtime.heap, table_id, &new_name)? {
                    let columns = column_handles(&runtime.heap, table_id)?;
                    if columns.get(existing).copied() != Some(Value::obj(id)) {
                        return Err(duplicate_column_error(&new_name));
                    }
                }
                match runtime.heap.get_mut(id)? {
                    HeapObject::TableColumn(state) => state.name = new_name.clone(),
                    _ => {
                        return Err(RuntimeError::InvalidOperand(
                            "Ожидалась колонка таблицы значений".to_string(),
                        ))
                    }
                }
                invalidate_column_cache(&mut runtime.heap, table_id);
                let index_handles = table_state(&runtime.heap, table_id)?.indices.clone();
                for handle in index_handles {
                    if let Some(index_id) = handle.as_obj() {
                        if let Ok(HeapObject::TableIndex(state)) = runtime.heap.get_mut(index_id) {
                            for column in &mut state.columns {
                                if names_equal(column, &old_name) {
                                    *column = new_name.clone();
                                }
                            }
                        }
                    }
                }
            } else {
                match runtime.heap.get_mut(id)? {
                    HeapObject::TableColumn(state) => state.name = new_name,
                    _ => {
                        return Err(RuntimeError::InvalidOperand(
                            "Ожидалась колонка таблицы значений".to_string(),
                        ))
                    }
                }
            }
            Ok(())
        }
        "ширина" => {
            let width = match value.tag() {
                ValueTag::Int => value.as_int().unwrap_or(0),
                ValueTag::Decimal => decimal_from_value(&runtime.heap, value)?
                    .to_i64_exact()
                    .ok_or_else(invalid_argument_type_error)?,
                _ => return Err(invalid_argument_type_error()),
            };
            match runtime.heap.get_mut(id)? {
                HeapObject::TableColumn(state) => state.width = width,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась колонка таблицы значений".to_string(),
                    ))
                }
            }
            Ok(())
        }
        "типзначения" => {
            let normalized = validate_type_desc(runtime, value)?;
            match runtime.heap.get_mut(id)? {
                HeapObject::TableColumn(state) => state.type_desc = normalized,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась колонка таблицы значений".to_string(),
                    ))
                }
            }
            Ok(())
        }
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}

fn set_row_cell(
    runtime: &mut Runtime,
    table_id: ObjId,
    row_id: ObjId,
    column_index: usize,
    value: Value,
) -> Result<(), RuntimeError> {
    let handle = table_state(&runtime.heap, table_id)?
        .columns
        .get(column_index)
        .copied()
        .ok_or_else(index_range_error)?;
    let column_id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    let type_desc = column_state(&runtime.heap, column_id)?.type_desc;
    let coerced = coerce_cell(runtime, type_desc, value)?;
    let old = match runtime.heap.get_mut(row_id)? {
        HeapObject::TableRow(state) => {
            if state.cells.len() <= column_index {
                state.cells.resize(column_index + 1, Value::undefined());
            }
            std::mem::replace(&mut state.cells[column_index], coerced)
        }
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась строка таблицы значений".to_string(),
            ))
        }
    };
    update_index_after_cell_change(
        runtime,
        table_id,
        column_index,
        Value::obj(row_id),
        old,
        coerced,
    )?;
    Ok(())
}

pub(crate) fn table_index_get(
    runtime: &mut Runtime,
    table_id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let index = runtime.deref_value(index)?;
    let position = parse_index_arg(&runtime.heap, index)?;
    let rows = &table_state(&runtime.heap, table_id)?.rows;
    if position < 0 || position as u128 >= rows.len() as u128 {
        return Err(index_range_error());
    }
    Ok(rows[position as usize])
}

pub(crate) fn table_columns_index_get(
    runtime: &mut Runtime,
    columns_id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let index = runtime.deref_value(index)?;
    let table_id = match runtime.heap.get(columns_id)? {
        HeapObject::TableColumns(state) => state.table,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась коллекция колонок".to_string(),
            ))
        }
    };
    if index.tag() == ValueTag::Str {
        let name = decode_string(&runtime.heap, index)?;
        let position = find_column_index(&runtime.heap, table_id, &name)?
            .ok_or_else(|| missing_column_error(&name))?;
        let table = table_state(&runtime.heap, table_id)?;
        return table
            .columns
            .get(position)
            .copied()
            .ok_or_else(index_range_error);
    }
    let position = parse_index_arg(&runtime.heap, index)?;
    let columns = &table_state(&runtime.heap, table_id)?.columns;
    if position < 0 || position as u128 >= columns.len() as u128 {
        return Err(index_range_error());
    }
    Ok(columns[position as usize])
}

pub(crate) fn table_row_index_get(
    runtime: &mut Runtime,
    row_id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let index = runtime.deref_value(index)?;
    let owner = row_state(&runtime.heap, row_id)?.owner;
    let column_index = match index.tag() {
        ValueTag::Str => {
            let name = decode_string(&runtime.heap, index)?;
            find_column_index(&runtime.heap, owner, &name)?
                .ok_or_else(|| missing_column_error(&name))?
        }
        ValueTag::Int | ValueTag::Decimal => {
            let position = parse_index_arg(&runtime.heap, index)?;
            let count = column_count(&runtime.heap, owner)?;
            if position < 0 || position as u128 >= count as u128 {
                return Err(index_range_error());
            }
            position as usize
        }
        _ => return Err(invalid_argument_type_error()),
    };
    row_cell_at_index(runtime, row_id, column_index)
}

pub(crate) fn table_row_index_set(
    runtime: &mut Runtime,
    row_id: ObjId,
    index: Value,
    value: Value,
) -> Result<(), RuntimeError> {
    let index = runtime.deref_value(index)?;
    let value = runtime.deref_value(value)?;
    let owner = row_state(&runtime.heap, row_id)?.owner;
    let column_index = match index.tag() {
        ValueTag::Str => {
            let name = decode_string(&runtime.heap, index)?;
            find_column_index(&runtime.heap, owner, &name)?
                .ok_or_else(|| missing_column_error(&name))?
        }
        ValueTag::Int | ValueTag::Decimal => {
            let position = parse_index_arg(&runtime.heap, index)?;
            let count = column_count(&runtime.heap, owner)?;
            if position < 0 || position as u128 >= count as u128 {
                return Err(index_range_error());
            }
            position as usize
        }
        _ => return Err(invalid_argument_type_error()),
    };
    set_row_cell(runtime, owner, row_id, column_index, value)
}

pub(crate) fn parse_index_arg(heap: &Heap, value: Value) -> Result<i64, RuntimeError> {
    match value.tag() {
        ValueTag::Int => Ok(value.as_int().unwrap_or(0)),
        ValueTag::Decimal => decimal_from_value(heap, value)?
            .to_i64_exact()
            .ok_or_else(invalid_argument_type_error),
        ValueTag::Str => {
            let text = decode_string(heap, value)?;
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(invalid_argument_type_error());
            }
            trimmed
                .parse::<i64>()
                .map_err(|_| invalid_argument_type_error())
        }
        _ => Err(invalid_argument_type_error()),
    }
}

pub(crate) fn parse_strict_index(heap: &Heap, value: Value) -> Result<i64, RuntimeError> {
    match value.tag() {
        ValueTag::Int => Ok(value.as_int().unwrap_or(0)),
        ValueTag::Decimal => decimal_from_value(heap, value)?
            .to_i64_exact()
            .ok_or_else(invalid_argument_type_error),
        _ => Err(invalid_argument_type_error()),
    }
}

fn parse_column_spec_list(
    runtime: &Runtime,
    table_id: ObjId,
    text: &str,
) -> Result<Vec<usize>, RuntimeError> {
    let mut out = Vec::new();
    for segment in text.split(',') {
        if segment.is_empty() {
            continue;
        }
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            return Err(RuntimeError::Bsl("Неверное имя колонки".to_string()));
        }
        let index = find_column_index(&runtime.heap, table_id, trimmed)?
            .ok_or_else(|| missing_column_error(trimmed))?;
        out.push(index);
    }
    Ok(out)
}

fn resolve_column_spec(
    runtime: &Runtime,
    table_id: ObjId,
    arg: Value,
) -> Result<usize, RuntimeError> {
    match arg.tag() {
        ValueTag::Obj => {
            let Some(id) = arg.as_obj() else {
                return Err(invalid_argument_type_error());
            };
            match runtime.heap.get(id)? {
                HeapObject::TableColumn(state) => {
                    if state.owner != Some(table_id) {
                        return Err(RuntimeError::Bsl(
                            "Колонка не принадлежит таблице значений".to_string(),
                        ));
                    }
                    let columns = column_handles(&runtime.heap, table_id)?;
                    columns
                        .iter()
                        .position(|handle| *handle == arg)
                        .ok_or_else(|| {
                            RuntimeError::Bsl(
                                "Колонка не принадлежит таблице значений".to_string(),
                            )
                        })
                }
                _ => Err(invalid_argument_type_error()),
            }
        }
        ValueTag::Str => {
            let name = decode_string(&runtime.heap, arg)?;
            find_column_index(&runtime.heap, table_id, &name)?
                .ok_or_else(|| missing_column_error(&name))
        }
        ValueTag::Int | ValueTag::Decimal => {
            let position = parse_strict_index(&runtime.heap, arg)?;
            let count = column_count(&runtime.heap, table_id)?;
            if position < 0 || position as u128 >= count as u128 {
                return Err(index_range_error());
            }
            Ok(position as usize)
        }
        _ => Err(invalid_argument_type_error()),
    }
}

fn parse_sort_spec(
    runtime: &Runtime,
    table_id: ObjId,
    text: &str,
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
        let column_index = find_column_index(&runtime.heap, table_id, column_token)?
            .ok_or_else(|| missing_column_error(column_token))?;
        let direction = tokens.next();
        let extra = tokens.next();
        if extra.is_some() {
            return Err(RuntimeError::Bsl(
                "Неверное значение аргумента номер 1".to_string(),
            ));
        }
        let descending = match direction {
            None => false,
            Some(token) => match crate::ops::lower_name(token).as_str() {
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

fn row_values_snapshot(runtime: &Runtime, row_handle: Value) -> Result<Vec<Value>, RuntimeError> {
    let id = row_handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    let row = row_state(&runtime.heap, id)?;
    let column_count = table_state(&runtime.heap, row.owner)?.columns.len();
    let mut values = row.cells.clone();
    values.resize(column_count, Value::undefined());
    Ok(values)
}

fn reindex_rows(runtime: &mut Runtime, table_id: ObjId) -> Result<(), RuntimeError> {
    reindex_rows_from(runtime, table_id, 0)
}

fn reindex_rows_from(
    runtime: &mut Runtime,
    table_id: ObjId,
    start: usize,
) -> Result<(), RuntimeError> {
    let row_count = table_state(&runtime.heap, table_id)?.rows.len();
    for index in start..row_count {
        let handle = table_state(&runtime.heap, table_id)?
            .rows
            .get(index)
            .copied();
        let Some(handle) = handle else {
            continue;
        };
        if let Some(id) = handle.as_obj() {
            if let HeapObject::TableRow(state) = runtime.heap.get_mut(id)? {
                state.index = index;
            }
        }
    }
    Ok(())
}

fn add_row_values_to_indices(
    runtime: &mut Runtime,
    table_id: ObjId,
    row_value: Value,
    values: &[Value],
) -> Result<(), RuntimeError> {
    let index_ids: Vec<ObjId> = {
        let state = table_state(&runtime.heap, table_id)?;
        if state.indices.is_empty() {
            return Ok(());
        }
        state
            .indices
            .iter()
            .filter_map(|handle| handle.as_obj())
            .collect()
    };
    for index_id in index_ids {
        let column_name = {
            let state = index_state(&runtime.heap, index_id)?;
            if state.columns.len() != 1 || state.map.is_none() {
                continue;
            }
            state.columns[0].clone()
        };
        let Some(column_index) = find_column_index(&runtime.heap, table_id, &column_name)? else {
            continue;
        };
        let value = values
            .get(column_index)
            .copied()
            .unwrap_or(Value::undefined());
        if is_skipped_index_value(value) {
            continue;
        }
        let key = index_key(&runtime.heap, value);
        if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
            match (&mut state.map, key) {
                (Some(map), Some(key)) => {
                    let bucket = map.entry(key).or_default();
                    if !bucket.contains(&row_value) {
                        bucket.push(row_value);
                    }
                }
                (Some(_), None) => state.map = None,
                (None, _) => {}
            }
        }
    }
    Ok(())
}

fn remove_row_from_indexes(
    runtime: &mut Runtime,
    table_id: ObjId,
    row_value: Value,
) -> Result<(), RuntimeError> {
    let index_handles = {
        let state = table_state(&runtime.heap, table_id)?;
        if state.indices.is_empty() {
            return Ok(());
        }
        state.indices.clone()
    };
    for handle in index_handles {
        let Some(index_id) = handle.as_obj() else {
            continue;
        };
        if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
            if let Some(map) = &mut state.map {
                map.retain(|_, bucket| {
                    bucket.retain(|value| *value != row_value);
                    !bucket.is_empty()
                });
            }
        }
    }
    Ok(())
}

fn index_key(heap: &Heap, value: Value) -> Option<IndexKey> {
    match value.tag() {
        ValueTag::Str => {
            let units = ops::string_units(heap, value).ok()?.to_vec();
            Some(IndexKey::Str(units))
        }
        ValueTag::Int => Some(IndexKey::Int(value.as_int().unwrap_or(0))),
        ValueTag::Decimal => {
            let decimal = ops::decimal_from_value(heap, value).ok()?;
            let (mantissa, scale) = decimal.normalized_parts();
            if scale == 0 && mantissa >= i128::from(i64::MIN) && mantissa <= i128::from(i64::MAX) {
                Some(IndexKey::Int(mantissa as i64))
            } else {
                Some(IndexKey::Decimal(mantissa, scale))
            }
        }
        ValueTag::Bool => Some(IndexKey::Bool(value.as_bool().unwrap_or(false))),
        ValueTag::Date => Some(IndexKey::Date(value.as_date_ticks().unwrap_or(0))),
        _ => None,
    }
}

fn is_skipped_index_value(value: Value) -> bool {
    matches!(
        value.tag(),
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null | ValueTag::EmptyDate
    )
}

#[derive(PartialEq, Eq)]
enum IndexValueState {
    Skipped,
    Key(IndexKey),
    Unkeyable,
}

fn index_value_state(heap: &Heap, value: Value) -> IndexValueState {
    if is_skipped_index_value(value) {
        IndexValueState::Skipped
    } else if let Some(key) = index_key(heap, value) {
        IndexValueState::Key(key)
    } else {
        IndexValueState::Unkeyable
    }
}

fn row_belongs_to_table(
    runtime: &Runtime,
    table_id: ObjId,
    row_value: Value,
) -> Result<bool, RuntimeError> {
    let Some(id) = row_value.as_obj() else {
        return Ok(false);
    };
    let (owner, index) = match runtime.heap.get(id)? {
        HeapObject::TableRow(state) => (state.owner, state.index),
        _ => return Ok(false),
    };
    if owner != table_id {
        return Ok(false);
    }
    let table = table_state(&runtime.heap, table_id)?;
    Ok(table.rows.get(index).copied() == Some(row_value))
}

fn row_cell_at(
    heap: &Heap,
    _table_id: ObjId,
    row_handle: Value,
    column_index: usize,
) -> Result<Value, RuntimeError> {
    let id = row_handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    let state = row_state(heap, id)?;
    Ok(state
        .cells
        .get(column_index)
        .copied()
        .unwrap_or(Value::undefined()))
}

fn build_index_map(
    runtime: &Runtime,
    table_id: ObjId,
    column_index: usize,
) -> Result<Option<HashMap<IndexKey, Vec<Value>>>, RuntimeError> {
    let rows = row_handles(&runtime.heap, table_id)?;
    let mut map: HashMap<IndexKey, Vec<Value>> = HashMap::new();
    for handle in rows {
        let value = row_cell_at(&runtime.heap, table_id, handle, column_index)?;
        if is_skipped_index_value(value) {
            continue;
        }
        let Some(key) = index_key(&runtime.heap, value) else {
            return Ok(None);
        };
        map.entry(key).or_default().push(handle);
    }
    Ok(Some(map))
}

fn rebuild_index_maps(runtime: &mut Runtime, table_id: ObjId) -> Result<(), RuntimeError> {
    let index_handles = table_state(&runtime.heap, table_id)?.indices.clone();
    for handle in index_handles {
        let Some(index_id) = handle.as_obj() else {
            continue;
        };
        let columns = index_state(&runtime.heap, index_id)?.columns.clone();
        let new_map = if columns.len() == 1 {
            match find_column_index(&runtime.heap, table_id, &columns[0])? {
                Some(column_index) => build_index_map(runtime, table_id, column_index)?,
                None => None,
            }
        } else {
            None
        };
        if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
            state.map = new_map;
        }
    }
    Ok(())
}

fn remove_field_from_indexes(
    runtime: &mut Runtime,
    table_id: ObjId,
    field_name: &str,
) -> Result<(), RuntimeError> {
    let index_handles = table_state(&runtime.heap, table_id)?.indices.clone();
    for handle in index_handles {
        let Some(index_id) = handle.as_obj() else {
            continue;
        };
        if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
            let before = state.columns.len();
            state
                .columns
                .retain(|column| !names_equal(column, field_name));
            if state.columns.len() != before {
                state.map = None;
            }
        }
    }
    Ok(())
}

fn update_index_after_cell_change(
    runtime: &mut Runtime,
    table_id: ObjId,
    column_index: usize,
    row_value: Value,
    old_value: Value,
    new_value: Value,
) -> Result<(), RuntimeError> {
    // A detached row must not mutate the table's index buckets.
    if !row_belongs_to_table(runtime, table_id, row_value)? {
        return Ok(());
    }
    let index_handles = {
        let state = table_state(&runtime.heap, table_id)?;
        if state.indices.is_empty() {
            return Ok(());
        }
        state.indices.clone()
    };
    let column_name = column_name_at(&runtime.heap, table_id, column_index)?;
    let matching_indexes: Vec<ObjId> = {
        let mut matched = Vec::new();
        for handle in index_handles {
            let Some(index_id) = handle.as_obj() else {
                continue;
            };
            let state = index_state(&runtime.heap, index_id)?;
            if state.columns.len() == 1 && names_equal(&state.columns[0], &column_name) {
                matched.push(index_id);
            }
        }
        matched
    };
    if matching_indexes.is_empty() {
        return Ok(());
    }
    let old_state = index_value_state(&runtime.heap, old_value);
    let new_state = index_value_state(&runtime.heap, new_value);
    if old_state == new_state {
        return Ok(());
    }
    let new_unkeyable = matches!(new_state, IndexValueState::Unkeyable);
    for index_id in matching_indexes {
        if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
            if new_unkeyable {
                // Decimals and other non-keyable values require the linear
                // equality fallback; old buckets must not be consulted.
                state.map = None;
                continue;
            }
            let Some(map) = state.map.as_mut() else {
                continue;
            };
            if let IndexValueState::Key(old_key) = &old_state {
                if let Some(bucket) = map.get_mut(old_key) {
                    bucket.retain(|value| *value != row_value);
                    if bucket.is_empty() {
                        map.remove(old_key);
                    }
                }
            }
            if let IndexValueState::Key(new_key) = &new_state {
                let bucket = map.entry(new_key.clone()).or_default();
                if !bucket.contains(&row_value) {
                    bucket.push(row_value);
                }
            }
        }
    }
    Ok(())
}

enum IndexedLookup {
    /// No usable index or index map; caller may fall back to a linear scan.
    NoIndex,
    /// The index map is authoritative and has no matching row.
    NotFound,
    Row(Value),
}

fn lookup_indexed_row(
    runtime: &mut Runtime,
    table_id: ObjId,
    column_index: usize,
    needle: Value,
) -> Result<IndexedLookup, RuntimeError> {
    let column_name = column_name_at(&runtime.heap, table_id, column_index)?;
    let matched_index: Option<ObjId> = {
        let table = table_state(&runtime.heap, table_id)?;
        let mut found = None;
        for handle in &table.indices {
            let Some(index_id) = handle.as_obj() else {
                continue;
            };
            let state = index_state(&runtime.heap, index_id)?;
            if state.columns.len() == 1 && names_equal(&state.columns[0], &column_name) {
                found = Some(index_id);
                break;
            }
        }
        found
    };
    let Some(index_id) = matched_index else {
        return Ok(IndexedLookup::NoIndex);
    };
    let Some(needle_key) = index_key(&runtime.heap, needle) else {
        return Ok(IndexedLookup::NoIndex);
    };
    let bucket: &[Value] = match &index_state(&runtime.heap, index_id)?.map {
        None => return Ok(IndexedLookup::NoIndex),
        Some(map) => match map.get(&needle_key) {
            None => return Ok(IndexedLookup::NotFound),
            Some(bucket) => bucket.as_slice(),
        },
    };
    let mut best: Option<(usize, Value)> = None;
    for &candidate in bucket {
        if !row_belongs_to_table(runtime, table_id, candidate)? {
            continue;
        }
        let cell = row_cell_at(&runtime.heap, table_id, candidate, column_index)?;
        if !values_equal(&runtime.heap, cell, needle)? {
            continue;
        }
        let Some(id) = candidate.as_obj() else {
            continue;
        };
        let index = row_state(&runtime.heap, id)?.index;
        match best {
            Some((best_index, _)) if best_index <= index => {}
            _ => best = Some((index, candidate)),
        }
    }
    match best {
        Some((_, row)) => Ok(IndexedLookup::Row(row)),
        None => Ok(IndexedLookup::NoIndex),
    }
}

pub(crate) fn sum_numeric_values(
    runtime: &mut Runtime,
    values: &[Value],
    convert_strings: bool,
) -> Result<Value, RuntimeError> {
    let mut total = Value::int(0);
    for value in values.iter().copied() {
        let number = match value.tag() {
            ValueTag::Int | ValueTag::Decimal => Some(value),
            ValueTag::Bool => Some(Value::int(if value.as_bool().unwrap_or(false) {
                1
            } else {
                0
            })),
            ValueTag::Str if convert_strings => {
                let text = decode_string(&runtime.heap, value).unwrap_or_default();
                match parse_number_text(text.trim()) {
                    Ok(ParsedNumber::Int(number)) => Some(Value::int(number)),
                    Ok(ParsedNumber::Decimal(decimal)) => Some(runtime.alloc_decimal(decimal)),
                    Err(_) => None,
                }
            }
            _ => None,
        };
        if let Some(number) = number {
            total = runtime.binary(BinOp::Add, total, number)?;
        }
    }
    Ok(total)
}

pub(crate) fn type_desc_names(runtime: &Runtime, type_desc: Value) -> Vec<String> {
    if let Some(id) = type_desc.as_obj() {
        if let Ok(HeapObject::TypeDescription(state)) = runtime.heap.get(id) {
            return state.types.as_ref().clone();
        }
    }
    Vec::new()
}

fn collect_rows_argument(
    runtime: &Runtime,
    table_id: ObjId,
    argument: Value,
) -> Result<Vec<Value>, RuntimeError> {
    let items: &[Value] = match argument.tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
            return Ok(table_state(&runtime.heap, table_id)?.rows.clone());
        }
        ValueTag::Obj => {
            let id = argument.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match runtime.heap.get(id)? {
                HeapObject::Array(items) | HeapObject::FixedArray(items) => items.as_slice(),
                HeapObject::Structure(fields) => {
                    return filter_rows_by_structure(runtime, table_id, fields, None);
                }
                HeapObject::FixedStructure(fields) => {
                    return filter_rows_by_structure(runtime, table_id, fields, None);
                }
                _ => return Err(invalid_argument_type_error()),
            }
        }
        _ => return Err(invalid_argument_type_error()),
    };
    let row_ids: HashSet<ObjId> = table_state(&runtime.heap, table_id)?
        .rows
        .iter()
        .filter_map(|value| value.as_obj())
        .collect();
    let mut selected = Vec::with_capacity(items.len());
    for &item in items {
        let Some(id) = item.as_obj() else {
            return Err(invalid_argument_type_error());
        };
        match runtime.heap.get(id)? {
            HeapObject::TableRow(state) if state.owner == table_id => {}
            _ => return Err(not_in_table_error()),
        }
        if !row_ids.contains(&id) {
            return Err(not_in_table_error());
        }
        selected.push(item);
    }
    Ok(selected)
}

fn filter_rows_by_structure(
    runtime: &Runtime,
    table_id: ObjId,
    fields: &[(String, Value)],
    allowed_columns: Option<&[usize]>,
) -> Result<Vec<Value>, RuntimeError> {
    let mut resolved = Vec::with_capacity(fields.len());
    for (key, value) in fields {
        let column_index = find_column_index(&runtime.heap, table_id, key)?
            .ok_or_else(|| missing_column_error(key))?;
        if let Some(allowed) = allowed_columns {
            if !allowed.contains(&column_index) {
                continue;
            }
        }
        resolved.push((column_index, *value));
    }
    let mut rows = Vec::new();
    for handle in row_handles(&runtime.heap, table_id)? {
        let mut matches = true;
        for (column_index, expected) in &resolved {
            let actual = row_cell_at(&runtime.heap, table_id, handle, *column_index)?;
            if !values_equal(&runtime.heap, actual, *expected)? {
                matches = false;
                break;
            }
        }
        if matches {
            rows.push(handle);
        }
    }
    Ok(rows)
}

fn copy_table_from(
    runtime: &mut Runtime,
    source_id: ObjId,
    selected_columns: Option<Vec<usize>>,
    selected_rows: Vec<Value>,
) -> Result<Value, RuntimeError> {
    let target = new_value_table(runtime);
    let target_id = target.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    let source_columns = column_handles(&runtime.heap, source_id)?;
    let column_indices: Vec<usize> = match selected_columns {
        Some(list) => list,
        None => (0..source_columns.len()).collect(),
    };
    let mut new_columns = Vec::with_capacity(column_indices.len());
    for index in &column_indices {
        let handle = source_columns
            .get(*index)
            .copied()
            .ok_or_else(index_range_error)?;
        let (name, type_desc, width, _) = column_info(&runtime.heap, handle)?;
        let column = alloc_column(runtime, target_id, &name, type_desc, width);
        new_columns.push(column);
    }
    let mut new_rows = Vec::with_capacity(selected_rows.len());
    for (position, source_row) in selected_rows.iter().copied().enumerate() {
        let source_id = source_row.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        let mut copied_values = Vec::with_capacity(column_indices.len());
        {
            let state = row_state(&runtime.heap, source_id)?;
            for index in &column_indices {
                copied_values.push(state.cells.get(*index).copied().unwrap_or(Value::undefined()));
            }
        }
        let row = alloc_row(runtime, target_id, &new_columns, position, &copied_values)?;
        new_rows.push(row);
    }
    {
        let state = table_state_mut(&mut runtime.heap, target_id)?;
        state.columns = new_columns;
        state.column_name_cache.borrow_mut().take();
        state.rows = new_rows;
    }
    Ok(target)
}

pub(crate) fn call_table_method(
    runtime: &mut Runtime,
    table_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args_cow(args)?;
    match crate::ops::lower_name(name).as_str() {
        "добавить" => {
            if args.len() > 1 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let values = if let Some(arg) = args.first().copied() {
                if matches!(arg.tag(), ValueTag::Undefined | ValueTag::Omitted) {
                    default_values(runtime, table_id)?
                } else {
                    copy_row_values(runtime, table_id, arg)?
                }
            } else {
                default_values(runtime, table_id)?
            };
            let position = table_state(&runtime.heap, table_id)?.rows.len();
            let columns = column_handles(&runtime.heap, table_id)?;
            let row = alloc_row(runtime, table_id, &columns, position, &values)?;
            table_state_mut(&mut runtime.heap, table_id)?
                .rows
                .push(row);
            add_row_values_to_indices(runtime, table_id, row, &values)?;
            Ok(row)
        }
        "вставить" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 2 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let raw_index = parse_index_arg(&runtime.heap, args[0])?;
            if raw_index < 0 {
                return Err(index_range_error());
            }
            let len = table_state(&runtime.heap, table_id)?.rows.len();
            let position = (raw_index as usize).min(len);
            let values = if let Some(arg) = args.get(1).copied() {
                if matches!(arg.tag(), ValueTag::Undefined | ValueTag::Omitted) {
                    default_values(runtime, table_id)?
                } else {
                    copy_row_values(runtime, table_id, arg)?
                }
            } else {
                default_values(runtime, table_id)?
            };
            let columns = column_handles(&runtime.heap, table_id)?;
            let row = alloc_row(runtime, table_id, &columns, position, &values)?;
            {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                state.rows.insert(position, row);
            }
            reindex_rows_from(runtime, table_id, position)?;
            add_row_values_to_indices(runtime, table_id, row, &values)?;
            Ok(row)
        }
        "удалить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let position = resolve_row_position(runtime, table_id, args[0])?;
            let removed = {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                state.rows.remove(position)
            };
            reindex_rows_from(runtime, table_id, position)?;
            remove_row_from_indexes(runtime, table_id, removed)?;
            Ok(Value::undefined())
        }
        "сдвинуть" => {
            if args.len() != 2 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let source = resolve_row_position(runtime, table_id, args[0])? as i64;
            let offset = parse_index_arg(&runtime.heap, args[1])?;
            let len = table_state(&runtime.heap, table_id)?.rows.len() as i64;
            let target = source as i128 + offset as i128;
            if target < 0 || target >= len as i128 {
                return Err(invalid_move_error());
            }
            let target = target as usize;
            let start = (source as usize).min(target);
            {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                let row = state.rows.remove(source as usize);
                state.rows.insert(target, row);
            }
            reindex_rows_from(runtime, table_id, start)?;
            Ok(Value::undefined())
        }
        "получить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            table_index_get(runtime, table_id, args[0])
        }
        "количество" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            Ok(Value::int(table_state(&runtime.heap, table_id)?.rows.len() as i64))
        }
        "очистить" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let removed_indices = {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                state.rows.clear();
                std::mem::take(&mut state.indices)
            };
            for handle in removed_indices {
                if let Some(index_id) = handle.as_obj() {
                    if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
                        state.map = None;
                    }
                }
            }
            Ok(Value::undefined())
        }
        "индекс" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let arg = args[0];
            if arg.tag() != ValueTag::Obj {
                return Err(invalid_argument_type_error());
            }
            let Some(id) = arg.as_obj() else {
                return Err(invalid_argument_type_error());
            };
            if !matches!(runtime.heap.get(id)?, HeapObject::TableRow(_)) {
                return Err(invalid_argument_type_error());
            }
            let rows = &table_state(&runtime.heap, table_id)?.rows;
            match rows.iter().position(|handle| *handle == arg) {
                Some(position) => Ok(Value::int(position as i64)),
                None => Ok(Value::int(-1)),
            }
        }
        "скопировать" => {
            if args.len() > 2 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let row_arg = args.first().copied().unwrap_or(Value::undefined());
            let selected_rows = collect_rows_argument(runtime, table_id, row_arg)?;
            let selected_columns = if args.len() >= 2 {
                match args[1].tag() {
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => None,
                    ValueTag::Str => {
                        let text = decode_string(&runtime.heap, args[1])?;
                        let list = parse_column_spec_list(runtime, table_id, &text)?;
                        if list.is_empty() {
                            None
                        } else {
                            Some(list)
                        }
                    }
                    _ => return Err(invalid_argument_type_error()),
                }
            } else {
                None
            };
            copy_table_from(runtime, table_id, selected_columns, selected_rows)
        }
        "скопироватьколонки" => {
            if args.len() > 1 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let selected_columns = if let Some(arg) = args.first().copied() {
                match arg.tag() {
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => None,
                    ValueTag::Str => {
                        let text = decode_string(&runtime.heap, arg)?;
                        let list = parse_column_spec_list(runtime, table_id, &text)?;
                        if list.is_empty() {
                            None
                        } else {
                            Some(list)
                        }
                    }
                    _ => return Err(invalid_argument_type_error()),
                }
            } else {
                None
            };
            copy_table_from(runtime, table_id, selected_columns, Vec::new())
        }
        "выгрузитьколонку" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let column_index = resolve_column_spec(runtime, table_id, args[0])?;
            let rows = row_handles(&runtime.heap, table_id)?;
            let mut values = Vec::with_capacity(rows.len());
            for handle in rows {
                values.push(row_cell_at(&runtime.heap, table_id, handle, column_index)?);
            }
            Ok(runtime.alloc_array(values))
        }
        "загрузитьколонку" => {
            if args.len() != 2 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let column_index = resolve_column_spec(runtime, table_id, args[1])?;
            let source = args[0];
            let items = match source.tag() {
                ValueTag::Obj => {
                    let id = source.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                    match runtime.heap.get(id)? {
                        HeapObject::Array(items) | HeapObject::FixedArray(items) => items.clone(),
                        _ => return Err(invalid_argument_type_error()),
                    }
                }
                _ => return Err(invalid_argument_type_error()),
            };
            let rows = row_handles(&runtime.heap, table_id)?;
            if items.len() != rows.len() {
                return Err(RuntimeError::Bsl(
                    "Количество значений не совпадает с количеством строк таблицы".to_string(),
                ));
            }
            let type_desc = column_type_desc_at(&runtime.heap, table_id, column_index)?;
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                values.push(coerce_cell(runtime, type_desc, item)?);
            }
            for (handle, value) in rows.iter().copied().zip(values.into_iter()) {
                let Some(id) = handle.as_obj() else {
                    continue;
                };
                if let HeapObject::TableRow(state) = runtime.heap.get_mut(id)? {
                    if state.cells.len() <= column_index {
                        state.cells.resize(column_index + 1, Value::undefined());
                    }
                    state.cells[column_index] = value;
                }
            }
            rebuild_index_maps(runtime, table_id)?;
            Ok(Value::undefined())
        }
        "найти" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 2 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let needle = args[0];
            let table_columns = column_count(&runtime.heap, table_id)?;
            let selected_columns: Vec<usize> = if args.len() < 2
                || matches!(
                    args[1].tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                )
            {
                (0..table_columns).collect()
            } else if args[1].tag() == ValueTag::Str {
                let text = decode_string(&runtime.heap, args[1])?;
                let list = parse_column_spec_list(runtime, table_id, &text)?;
                if list.is_empty() {
                    (0..table_columns).collect()
                } else {
                    list
                }
            } else {
                return Err(invalid_argument_type_error());
            };
            if selected_columns.len() == 1 {
                match lookup_indexed_row(runtime, table_id, selected_columns[0], needle)? {
                    IndexedLookup::Row(row) => return Ok(row),
                    IndexedLookup::NotFound => return Ok(Value::undefined()),
                    IndexedLookup::NoIndex => {}
                }
            }
            let table_columns = column_count(&runtime.heap, table_id)?;
            if selected_columns.iter().any(|index| *index >= table_columns) {
                return Err(index_range_error());
            }
            let row_count = table_state(&runtime.heap, table_id)?.rows.len();
            for row_index in 0..row_count {
                let handle = table_state(&runtime.heap, table_id)?.rows[row_index];
                let Some(row_id) = handle.as_obj() else {
                    continue;
                };
                let mut matched = false;
                {
                    let state = row_state(&runtime.heap, row_id)?;
                    for column_index in &selected_columns {
                        let actual = state
                            .cells
                            .get(*column_index)
                            .copied()
                            .unwrap_or(Value::undefined());
                        if values_equal(&runtime.heap, actual, needle)? {
                            matched = true;
                            break;
                        }
                    }
                }
                if matched {
                    return Ok(handle);
                }
            }
            Ok(Value::undefined())
        }
        "найтистроки" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 2 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let fields = match args[0].tag() {
                ValueTag::Obj => {
                    let id = args[0].as_obj().ok_or(RuntimeError::InvalidHandle)?;
                    match runtime.heap.get(id)? {
                        HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
                            fields.clone()
                        }
                        _ => return Err(invalid_argument_type_error()),
                    }
                }
                _ => return Err(invalid_argument_type_error()),
            };
            let selected_columns = if args.len() == 2
                && !matches!(
                    args[1].tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                )
            {
                if args[1].tag() != ValueTag::Str {
                    return Err(invalid_argument_type_error());
                }
                let text = decode_string(&runtime.heap, args[1])?;
                let list = parse_column_spec_list(runtime, table_id, &text)?;
                if list.is_empty() {
                    None
                } else {
                    Some(list)
                }
            } else {
                None
            };
            let rows = filter_rows_by_structure(
                runtime,
                table_id,
                &fields,
                selected_columns.as_deref(),
            )?;
            Ok(runtime.alloc_array(rows))
        }
        "сортировать" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args[0].tag() != ValueTag::Str {
                return Err(invalid_argument_type_error());
            }
            let text = decode_string(&runtime.heap, args[0])?;
            let sort_keys = parse_sort_spec(runtime, table_id, &text)?;
            if sort_keys.is_empty() {
                return Ok(Value::undefined());
            }
            let rows = row_handles(&runtime.heap, table_id)?;
            let mut keyed: Vec<(Value, Vec<SortKey>)> = Vec::with_capacity(rows.len());
            for handle in rows {
                let values = row_values_snapshot(runtime, handle)?;
                let sort_values = sort_keys
                    .iter()
                    .map(|(column_index, _)| {
                        let value = values
                            .get(*column_index)
                            .copied()
                            .unwrap_or(Value::undefined());
                        table_sort_key(runtime, value)
                    })
                    .collect();
                keyed.push((handle, sort_values));
            }
            keyed.sort_by(|left, right| {
                for (index, (_, descending)) in sort_keys.iter().enumerate() {
                    let (Some(left_key), Some(right_key)) =
                        (left.1.get(index), right.1.get(index))
                    else {
                        continue;
                    };
                    let ordering = compare_sort_keys(left_key, right_key);
                    if ordering != Ordering::Equal {
                        return if *descending { ordering.reverse() } else { ordering };
                    }
                }
                Ordering::Equal
            });
            {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                state.rows = keyed.into_iter().map(|(handle, _)| handle).collect();
            }
            reindex_rows(runtime, table_id)?;
            Ok(Value::undefined())
        }
        "свернуть" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 2 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            if args[0].tag() != ValueTag::Str {
                return Err(invalid_argument_type_error());
            }
            let key_text = decode_string(&runtime.heap, args[0])?;
            let key_indices = parse_column_spec_list(runtime, table_id, &key_text)?;
            let sum_indices = if args.len() >= 2
                && !matches!(
                    args[1].tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                )
            {
                if args[1].tag() != ValueTag::Str {
                    return Err(invalid_argument_type_error());
                }
                let text = decode_string(&runtime.heap, args[1])?;
                parse_column_spec_list(runtime, table_id, &text)?
            } else {
                Vec::new()
            };
            collapse_table(runtime, table_id, &key_indices, &sum_indices)?;
            Ok(Value::undefined())
        }
        "заполнитьзначения" => {
            if args.len() != 2 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let value = args[0];
            let selected_columns: Vec<usize> = match args[1].tag() {
                ValueTag::Str => {
                    let text = decode_string(&runtime.heap, args[1])?;
                    let list = parse_column_spec_list(runtime, table_id, &text)?;
                    if list.is_empty() {
                        (0..column_handles(&runtime.heap, table_id)?.len()).collect()
                    } else {
                        list
                    }
                }
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
                    (0..column_handles(&runtime.heap, table_id)?.len()).collect()
                }
                _ => return Err(invalid_argument_type_error()),
            };
            let rows = row_handles(&runtime.heap, table_id)?;
            for column_index in selected_columns {
                let columns = column_handles(&runtime.heap, table_id)?;
                let column_id = columns
                    .get(column_index)
                    .copied()
                    .ok_or_else(index_range_error)?
                    .as_obj()
                    .ok_or(RuntimeError::InvalidHandle)?;
                let type_desc = column_state(&runtime.heap, column_id)?.type_desc;
                let coerced = coerce_cell(runtime, type_desc, value)?;
                for handle in &rows {
                    if let Some(id) = handle.as_obj() {
                        if let HeapObject::TableRow(state) = runtime.heap.get_mut(id)? {
                            if state.cells.len() <= column_index {
                                state.cells.resize(column_index + 1, Value::undefined());
                            }
                            state.cells[column_index] = coerced;
                        }
                    }
                }
            }
            rebuild_index_maps(runtime, table_id)?;
            Ok(Value::undefined())
        }
        "итог" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let column_index = resolve_column_spec(runtime, table_id, args[0])?;
            let type_desc = column_type_desc_at(&runtime.heap, table_id, column_index)?;
            let types = type_desc_names(runtime, type_desc);
            if !types.is_empty() {
                let has_number = types.iter().any(|name| names_equal(name, "число"));
                let has_date = types.iter().any(|name| names_equal(name, "дата"));
                let single_string = types.len() == 1 && names_equal(&types[0], "строка");
                if !has_number && has_date {
                    return Ok(Value::undefined());
                }
                if !has_number && !single_string && !types.is_empty() {
                    return Ok(Value::undefined());
                }
                let rows = row_handles(&runtime.heap, table_id)?;
                let mut values = Vec::with_capacity(rows.len());
                for handle in rows {
                    values.push(row_cell_at(&runtime.heap, table_id, handle, column_index)?);
                }
                return sum_numeric_values(runtime, &values, single_string && !has_number);
            }
            let rows = row_handles(&runtime.heap, table_id)?;
            let mut values = Vec::with_capacity(rows.len());
            for handle in rows {
                values.push(row_cell_at(&runtime.heap, table_id, handle, column_index)?);
            }
            sum_numeric_values(runtime, &values, false)
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn default_values(runtime: &mut Runtime, table_id: ObjId) -> Result<Vec<Value>, RuntimeError> {
    let columns = column_handles(&runtime.heap, table_id)?;
    let mut values = Vec::with_capacity(columns.len());
    for handle in columns {
        let id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        let type_desc = column_state(&runtime.heap, id)?.type_desc;
        values.push(default_cell(runtime, type_desc)?);
    }
    Ok(values)
}

fn copy_row_values(
    runtime: &mut Runtime,
    table_id: ObjId,
    row_value: Value,
) -> Result<Vec<Value>, RuntimeError> {
    let Some(id) = row_value.as_obj() else {
        return Err(invalid_argument_type_error());
    };
    struct CopyCell {
        value: Option<Value>,
        source_column: Option<ObjId>,
        target_type: Value,
    }
    let cells: Vec<CopyCell> = {
        let source = match runtime.heap.get(id)? {
            HeapObject::TableRow(state) => state,
            _ => return Err(invalid_argument_type_error()),
        };
        let target_columns = &table_state(&runtime.heap, table_id)?.columns;
        let source_columns = &table_state(&runtime.heap, source.owner)?.columns;
        let mut source_names: HashMap<String, usize> =
            HashMap::with_capacity(source_columns.len());
        for (index, handle) in source_columns.iter().enumerate() {
            let column_id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            let name = column_state(&runtime.heap, column_id)?.name.to_lowercase();
            source_names.entry(name).or_insert(index);
        }
        let mut result = Vec::with_capacity(target_columns.len());
        for handle in target_columns {
            let target_id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            let target_name = column_state(&runtime.heap, target_id)?.name.to_lowercase();
            let target_type = column_state(&runtime.heap, target_id)?.type_desc;
            if let Some(index) = source_names.get(&target_name).copied() {
                let source_handle = source_columns
                    .get(index)
                    .copied()
                    .ok_or_else(index_range_error)?;
                let source_column = source_handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                result.push(CopyCell {
                    value: source.cells.get(index).copied(),
                    source_column: Some(source_column),
                    target_type,
                });
            } else {
                result.push(CopyCell {
                    value: None,
                    source_column: None,
                    target_type,
                });
            }
        }
        result
    };
    let mut values = Vec::with_capacity(cells.len());
    for cell in cells {
        let value = match cell.value {
            Some(value) => value,
            None => {
                if let Some(source_column) = cell.source_column {
                    let type_desc = column_state(&runtime.heap, source_column)?.type_desc;
                    default_cell(runtime, type_desc)?
                } else {
                    default_cell(runtime, cell.target_type)?
                }
            }
        };
        values.push(coerce_cell(runtime, cell.target_type, value)?);
    }
    Ok(values)
}

fn resolve_row_position(
    runtime: &mut Runtime,
    table_id: ObjId,
    arg: Value,
) -> Result<usize, RuntimeError> {
    match arg.tag() {
        ValueTag::Obj => {
            let Some(id) = arg.as_obj() else {
                return Err(invalid_argument_type_error());
            };
            let index = match runtime.heap.get(id)? {
                HeapObject::TableRow(state) => {
                    if state.owner != table_id {
                        return Err(not_in_table_error());
                    }
                    state.index
                }
                _ => return Err(invalid_argument_type_error()),
            };
            let table = table_state(&runtime.heap, table_id)?;
            if table.rows.get(index).copied() == Some(arg) {
                return Ok(index);
            }
            Err(not_in_table_error())
        }
        ValueTag::Int | ValueTag::Decimal | ValueTag::Str => {
            let position = parse_index_arg(&runtime.heap, arg)?;
            let rows = row_handles(&runtime.heap, table_id)?;
            if position < 0 || position as u128 >= rows.len() as u128 {
                return Err(index_range_error());
            }
            Ok(position as usize)
        }
        _ => Err(invalid_argument_type_error()),
    }
}

#[derive(Clone)]
pub(crate) enum SortKey {
    Undefined,
    Null,
    Bool(bool),
    Number(Decimal),
    EmptyDate,
    Date(i64),
    Str(String),
    Object(String),
    Type(String),
    Ref,
}

impl SortKey {
    fn rank(&self) -> u8 {
        match self {
            SortKey::Undefined => 0,
            SortKey::Null => 1,
            SortKey::Bool(_) => 2,
            SortKey::Number(_) => 3,
            SortKey::EmptyDate | SortKey::Date(_) => 4,
            SortKey::Str(_) => 5,
            SortKey::Object(_) => 6,
            SortKey::Type(_) => 7,
            SortKey::Ref => 8,
        }
    }
}

pub(crate) fn compare_sort_keys(left: &SortKey, right: &SortKey) -> Ordering {
    let left_rank = left.rank();
    let right_rank = right.rank();
    if left_rank != right_rank {
        return left_rank.cmp(&right_rank);
    }
    match (left, right) {
        (SortKey::Undefined, SortKey::Undefined)
        | (SortKey::Null, SortKey::Null)
        | (SortKey::Ref, SortKey::Ref) => Ordering::Equal,
        (SortKey::Bool(left), SortKey::Bool(right)) => left.cmp(right),
        (SortKey::Number(left), SortKey::Number(right)) => left.cmp(right),
        (SortKey::EmptyDate, SortKey::EmptyDate) => Ordering::Equal,
        (SortKey::EmptyDate, SortKey::Date(_)) => Ordering::Less,
        (SortKey::Date(_), SortKey::EmptyDate) => Ordering::Greater,
        (SortKey::Date(left), SortKey::Date(right)) => left.cmp(right),
        (SortKey::Str(left), SortKey::Str(right))
        | (SortKey::Object(left), SortKey::Object(right))
        | (SortKey::Type(left), SortKey::Type(right)) => compare_sort_strings(left, right),
        _ => Ordering::Equal,
    }
}

pub(crate) fn table_sort_key(runtime: &Runtime, value: Value) -> SortKey {
    match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted => SortKey::Undefined,
        ValueTag::Null => SortKey::Null,
        ValueTag::Bool => SortKey::Bool(value.as_bool().unwrap_or(false)),
        ValueTag::Int | ValueTag::Decimal => SortKey::Number(
            decimal_from_value(&runtime.heap, value).unwrap_or(Decimal::from_i64(0)),
        ),
        ValueTag::EmptyDate => SortKey::EmptyDate,
        ValueTag::Date => SortKey::Date(value.as_date_ticks().unwrap_or(0)),
        ValueTag::Str => SortKey::Str(decode_string(&runtime.heap, value).unwrap_or_default()),
        ValueTag::Obj => {
            let is_type = value
                .as_obj()
                .and_then(|id| runtime.heap.get(id).ok())
                .map(|object| matches!(object, HeapObject::Type { .. }))
                .unwrap_or(false);
            if is_type {
                let name = match value.as_obj().and_then(|id| runtime.heap.get(id).ok()) {
                    Some(HeapObject::Type { name }) => ops::canonical_type_name(name),
                    _ => String::new(),
                };
                SortKey::Type(name)
            } else {
                let text = match runtime.script_presentation(value) {
                    Some(text) => text.to_string(),
                    None => ops::type_name(&runtime.heap, value),
                };
                SortKey::Object(text)
            }
        }
        ValueTag::Ref => SortKey::Ref,
    }
}

fn keys_equal(heap: &Heap, left: &[Value], right: &[Value]) -> Result<bool, RuntimeError> {
    if left.len() != right.len() {
        return Ok(false);
    }
    for (a, b) in left.iter().zip(right.iter()) {
        if !values_equal(heap, *a, *b)? {
            return Ok(false);
        }
    }
    Ok(true)
}

struct CollapseGroup {
    key_values: Vec<Value>,
    sums: Vec<Value>,
}

fn collapse_table(
    runtime: &mut Runtime,
    table_id: ObjId,
    key_indices: &[usize],
    sum_indices: &[usize],
) -> Result<(), RuntimeError> {
    let old_columns = column_handles(&runtime.heap, table_id)?;
    let old_rows = row_handles(&runtime.heap, table_id)?;
    let mut column_metadata = Vec::with_capacity(old_columns.len());
    for handle in &old_columns {
        column_metadata.push(column_info(&runtime.heap, *handle)?);
    }
    let mut groups: Vec<CollapseGroup> = Vec::new();
    let mut buckets: HashMap<u64, Vec<usize>> = HashMap::new();
    for handle in &old_rows {
        let row_id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        let (key_values, sum_values) = {
            let state = row_state(&runtime.heap, row_id)?;
            let key_values: Vec<Value> = key_indices
                .iter()
                .map(|index| state.cells.get(*index).copied().unwrap_or(Value::undefined()))
                .collect();
            let sum_values: Vec<Value> = sum_indices
                .iter()
                .map(|index| state.cells.get(*index).copied().unwrap_or(Value::undefined()))
                .collect();
            (key_values, sum_values)
        };
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for value in &key_values {
            let key_hash = crate::collections::map_key_hash(&runtime.heap, *value)?;
            hash ^= key_hash;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        let mut found = None;
        if let Some(bucket) = buckets.get(&hash) {
            for &position in bucket {
                if keys_equal(&runtime.heap, &groups[position].key_values, &key_values)? {
                    found = Some(position);
                    break;
                }
            }
        }
        let position = match found {
            Some(position) => position,
            None => {
                groups.push(CollapseGroup {
                    key_values,
                    sums: vec![Value::int(0); sum_indices.len()],
                });
                let position = groups.len() - 1;
                buckets.entry(hash).or_default().push(position);
                position
            }
        };
        for (sum_slot, value) in sum_values.into_iter().enumerate() {
            if matches!(value.tag(), ValueTag::Int | ValueTag::Decimal) {
                let current = groups[position].sums[sum_slot];
                groups[position].sums[sum_slot] = runtime.binary(BinOp::Add, current, value)?;
            }
        }
    }
    let mut target_indices = Vec::with_capacity(key_indices.len() + sum_indices.len());
    target_indices.extend(key_indices.iter().copied());
    target_indices.extend(sum_indices.iter().copied());
    // Reuse the existing column handles for retained fields, keys then sums.
    let mut new_columns = Vec::with_capacity(target_indices.len());
    for index in &target_indices {
        let handle = old_columns
            .get(*index)
            .copied()
            .ok_or_else(index_range_error)?;
        let (_, type_desc, _, _) = column_metadata
            .get(*index)
            .cloned()
            .ok_or_else(index_range_error)?;
        new_columns.push((handle, type_desc));
    }
    let new_column_handles: Vec<Value> = new_columns.iter().map(|(handle, _)| *handle).collect();
    let mut new_names = Vec::with_capacity(new_column_handles.len());
    for handle in &new_column_handles {
        new_names.push(column_name_of(&runtime.heap, *handle)?);
    }
    let key_count = key_indices.len();
    let group_count = groups.len();
    for (position, group) in groups.into_iter().enumerate() {
        let Some(row_handle) = old_rows.get(position).copied() else {
            break;
        };
        let row_id = row_handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        let mut cells = Vec::with_capacity(new_columns.len());
        for (slot, (_handle, type_desc)) in new_columns.iter().enumerate() {
            let value = if slot < key_count {
                group
                    .key_values
                    .get(slot)
                    .copied()
                    .unwrap_or(Value::undefined())
            } else {
                let sum_slot = slot - key_count;
                let sum = group.sums.get(sum_slot).copied().unwrap_or(Value::int(0));
                coerce_cell(runtime, *type_desc, sum)?
            };
            cells.push(value);
        }
        if let HeapObject::TableRow(state) = runtime.heap.get_mut(row_id)? {
            state.cells = cells;
            state.index = position;
        }
    }
    let new_rows: Vec<Value> = old_rows.iter().copied().take(group_count).collect();
    for metadata in &column_metadata {
        let name = &metadata.0;
        if !new_names
            .iter()
            .any(|candidate| names_equal(candidate, name))
        {
            remove_field_from_indexes(runtime, table_id, name)?;
        }
    }
    {
        let state = table_state_mut(&mut runtime.heap, table_id)?;
        state.columns = new_column_handles;
        state.column_name_cache.borrow_mut().take();
        state.rows = new_rows;
    }
    rebuild_index_maps(runtime, table_id)?;
    Ok(())
}

pub(crate) fn call_table_columns_method(
    runtime: &mut Runtime,
    columns_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args_cow(args)?;
    let table_id = match runtime.heap.get(columns_id)? {
        HeapObject::TableColumns(state) => state.table,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась коллекция колонок".to_string(),
            ))
        }
    };
    match crate::ops::lower_name(name).as_str() {
        "добавить" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 2 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            if args[0].tag() != ValueTag::Str {
                return Err(invalid_argument_type_error());
            }
            let column_name = decode_string(&runtime.heap, args[0])?;
            validate_column_name(&column_name)?;
            if find_column_index(&runtime.heap, table_id, &column_name)?.is_some() {
                return Err(duplicate_column_error(&column_name));
            }
            let type_desc = if let Some(arg) = args.get(1).copied() {
                validate_type_desc(runtime, arg)?
            } else {
                validate_type_desc(runtime, Value::undefined())?
            };
            let default = default_cell(runtime, type_desc)?;
            let column = alloc_column(runtime, table_id, &column_name, type_desc, 0);
            let row_ids = collect_table_row_ids(&mut runtime.heap, table_id)?;
            for row_id in row_ids {
                if let HeapObject::TableRow(state) = runtime.heap.get_mut(row_id)? {
                    state.cells.push(default);
                }
            }
            {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                state.columns.push(column);
                state.column_name_cache.borrow_mut().take();
            }
            Ok(column)
        }
        "вставить" => {
            if args.len() < 2 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 3 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let raw_index = parse_strict_index(&runtime.heap, args[0])?;
            if raw_index < 0 {
                return Err(index_range_error());
            }
            if args[1].tag() != ValueTag::Str {
                return Err(invalid_argument_type_error());
            }
            let column_name = decode_string(&runtime.heap, args[1])?;
            validate_column_name(&column_name)?;
            if find_column_index(&runtime.heap, table_id, &column_name)?.is_some() {
                return Err(duplicate_column_error(&column_name));
            }
            let type_desc = if let Some(arg) = args.get(2).copied() {
                validate_type_desc(runtime, arg)?
            } else {
                validate_type_desc(runtime, Value::undefined())?
            };
            let default = default_cell(runtime, type_desc)?;
            let column = alloc_column(runtime, table_id, &column_name, type_desc, 0);
            let position = {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                let position = (raw_index as usize).min(state.columns.len());
                state.columns.insert(position, column);
                state.column_name_cache.borrow_mut().take();
                position
            };
            let row_ids = collect_table_row_ids(&mut runtime.heap, table_id)?;
            for row_id in row_ids {
                if let HeapObject::TableRow(state) = runtime.heap.get_mut(row_id)? {
                    let position = position.min(state.cells.len());
                    state.cells.insert(position, default);
                }
            }
            Ok(column)
        }
        "удалить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let position = resolve_column_spec(runtime, table_id, args[0])?;
            let removed_column = column_handles(&runtime.heap, table_id)?
                .get(position)
                .copied()
                .ok_or_else(index_range_error)?;
            let removed_name = column_name_of(&runtime.heap, removed_column)?;
            {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                state.columns.remove(position);
                state.column_name_cache.borrow_mut().take();
            }
            let row_ids = collect_table_row_ids(&mut runtime.heap, table_id)?;
            for row_id in row_ids {
                if let HeapObject::TableRow(state) = runtime.heap.get_mut(row_id)? {
                    if position < state.cells.len() {
                        state.cells.remove(position);
                    }
                }
            }
            remove_field_from_indexes(runtime, table_id, &removed_name)?;
            rebuild_index_maps(runtime, table_id)?;
            Ok(Value::undefined())
        }
        "сдвинуть" => {
            if args.len() != 2 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let source = resolve_column_spec(runtime, table_id, args[0])? as i64;
            let offset = parse_index_arg(&runtime.heap, args[1])?;
            let len = column_count(&runtime.heap, table_id)? as i64;
            let target = source as i128 + offset as i128;
            if target < 0 || target >= len as i128 {
                return Err(invalid_move_error());
            }
            let target = target as usize;
            {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                let column = state.columns.remove(source as usize);
                state.columns.insert(target, column);
                state.column_name_cache.borrow_mut().take();
            }
            let row_ids = collect_table_row_ids(&mut runtime.heap, table_id)?;
            for row_id in row_ids {
                if let HeapObject::TableRow(state) = runtime.heap.get_mut(row_id)? {
                    let source = source as usize;
                    if source < state.cells.len() {
                        let value = state.cells.remove(source);
                        let target = target.min(state.cells.len());
                        state.cells.insert(target, value);
                    }
                }
            }
            Ok(Value::undefined())
        }
        "найти" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args[0].tag() != ValueTag::Str {
                return Err(invalid_argument_type_error());
            }
            let column_name = decode_string(&runtime.heap, args[0])?;
            match find_column_index(&runtime.heap, table_id, &column_name)? {
                Some(position) => {
                    let columns = column_handles(&runtime.heap, table_id)?;
                    Ok(columns.get(position).copied().unwrap_or(Value::undefined()))
                }
                None => Ok(Value::undefined()),
            }
        }
        "индекс" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            match args[0].tag() {
                ValueTag::Str => {
                    let column_name = decode_string(&runtime.heap, args[0])?;
                    match find_column_index(&runtime.heap, table_id, &column_name)? {
                        Some(position) => Ok(Value::int(position as i64)),
                        None => Ok(Value::int(-1)),
                    }
                }
                ValueTag::Obj => {
                    let Some(id) = args[0].as_obj() else {
                        return Err(invalid_argument_type_error());
                    };
                    let is_column = matches!(runtime.heap.get(id)?, HeapObject::TableColumn(_));
                    if !is_column {
                        return Err(invalid_argument_type_error());
                    }
                    let columns = column_handles(&runtime.heap, table_id)?;
                    match columns.iter().position(|handle| *handle == args[0]) {
                        Some(position) => Ok(Value::int(position as i64)),
                        None => Err(invalid_argument_type_error()),
                    }
                }
                _ => Err(invalid_argument_type_error()),
            }
        }
        "получить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let position = parse_strict_index(&runtime.heap, args[0])?;
            let columns = column_handles(&runtime.heap, table_id)?;
            if position < 0 || position as u128 >= columns.len() as u128 {
                return Err(index_range_error());
            }
            Ok(columns[position as usize])
        }
        "количество" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            Ok(Value::int(column_handles(&runtime.heap, table_id)?.len() as i64))
        }
        "очистить" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                state.columns.clear();
                state.column_name_cache.borrow_mut().take();
            }
            let row_ids = collect_table_row_ids(&mut runtime.heap, table_id)?;
            for row_id in row_ids {
                if let HeapObject::TableRow(state) = runtime.heap.get_mut(row_id)? {
                    state.cells.clear();
                }
            }
            let index_handles = table_state(&runtime.heap, table_id)?.indices.clone();
            for handle in index_handles {
                if let Some(index_id) = handle.as_obj() {
                    if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
                        state.columns.clear();
                        state.map = None;
                    }
                }
            }
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_table_column_method(
    _runtime: &mut Runtime,
    _column_id: ObjId,
    name: &str,
    _args: &[Value],
) -> Result<Value, RuntimeError> {
    Err(RuntimeError::UnknownMethod(name.to_string()))
}

pub(crate) fn call_table_row_method(
    runtime: &mut Runtime,
    row_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args_cow(args)?;
    let owner = row_state(&runtime.heap, row_id)?.owner;
    match crate::ops::lower_name(name).as_str() {
        "получить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let arg = args[0];
            let columns = column_handles(&runtime.heap, owner)?;
            let column_index = match arg.tag() {
                ValueTag::Int | ValueTag::Decimal => {
                    let position = parse_strict_index(&runtime.heap, arg)?;
                    if position < 0 || position as u128 >= columns.len() as u128 {
                        return Err(index_range_error());
                    }
                    position as usize
                }
                ValueTag::Str => {
                    let column_name = decode_string(&runtime.heap, arg)?;
                    find_column_index(&runtime.heap, owner, &column_name)?
                        .ok_or_else(|| missing_column_error(&column_name))?
                }
                _ => return Err(invalid_argument_type_error()),
            };
            row_cell_at_index(runtime, row_id, column_index)
        }
        "владелец" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            Ok(Value::obj(owner))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_table_indices_method(
    runtime: &mut Runtime,
    indices_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args_cow(args)?;
    let table_id = match runtime.heap.get(indices_id)? {
        HeapObject::TableIndices(state) => state.table,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась коллекция индексов".to_string(),
            ))
        }
    };
    match crate::ops::lower_name(name).as_str() {
        "добавить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args[0].tag() != ValueTag::Str {
                return Err(invalid_argument_type_error());
            }
            let text = decode_string(&runtime.heap, args[0])?;
            let indices = parse_column_spec_list(runtime, table_id, &text)?;
            if indices.is_empty() {
                return Err(invalid_argument_type_error());
            }
            let mut column_names = Vec::with_capacity(indices.len());
            for index in indices {
                column_names.push(column_name_at(&runtime.heap, table_id, index)?);
            }
            let index_id = runtime.heap.alloc(HeapObject::TableIndex(Box::new(TableIndexState {
                table: table_id,
                columns: column_names,
                map: None,
            })));
            let index = Value::obj(index_id);
            table_state_mut(&mut runtime.heap, table_id)?
                .indices
                .push(index);
            rebuild_index_maps(runtime, table_id)?;
            Ok(index)
        }
        "удалить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            match args[0].tag() {
                ValueTag::Obj => {
                    let indices = table_state(&runtime.heap, table_id)?.indices.clone();
                    let Some(position) = indices.iter().position(|handle| *handle == args[0]) else {
                        return Err(invalid_argument_type_error());
                    };
                    let removed = table_state_mut(&mut runtime.heap, table_id)?
                        .indices
                        .remove(position);
                    if let Some(index_id) = removed.as_obj() {
                        if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
                            state.map = None;
                        }
                    }
                }
                ValueTag::Int | ValueTag::Decimal => {
                    let position = parse_strict_index(&runtime.heap, args[0])?;
                    let len = table_state(&runtime.heap, table_id)?.indices.len();
                    if position < 0 || position as u128 >= len as u128 {
                        return Err(index_range_error());
                    }
                    let removed = table_state_mut(&mut runtime.heap, table_id)?
                        .indices
                        .remove(position as usize);
                    if let Some(index_id) = removed.as_obj() {
                        if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
                            state.map = None;
                        }
                    }
                }
                _ => return Err(invalid_argument_type_error()),
            }
            Ok(Value::undefined())
        }
        "количество" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            Ok(Value::int(
                table_state(&runtime.heap, table_id)?.indices.len() as i64,
            ))
        }
        "очистить" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let removed = {
                let state = table_state_mut(&mut runtime.heap, table_id)?;
                std::mem::take(&mut state.indices)
            };
            for handle in removed {
                if let Some(index_id) = handle.as_obj() {
                    if let HeapObject::TableIndex(state) = runtime.heap.get_mut(index_id)? {
                        state.map = None;
                    }
                }
            }
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_table_index_method(
    _runtime: &mut Runtime,
    _index_id: ObjId,
    name: &str,
    _args: &[Value],
) -> Result<Value, RuntimeError> {
    Err(RuntimeError::UnknownMethod(name.to_string()))
}

pub(crate) fn table_indices_index_get(
    runtime: &mut Runtime,
    indices_id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let index = runtime.deref_value(index)?;
    let table_id = match runtime.heap.get(indices_id)? {
        HeapObject::TableIndices(state) => state.table,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась коллекция индексов".to_string(),
            ))
        }
    };
    let position = parse_strict_index(&runtime.heap, index)?;
    let handles = table_state(&runtime.heap, table_id)?.indices.clone();
    if position < 0 || position as u128 >= handles.len() as u128 {
        return Err(index_range_error());
    }
    Ok(handles[position as usize])
}

pub(crate) fn table_index_index_get(
    runtime: &mut Runtime,
    index_id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let index = runtime.deref_value(index)?;
    let columns = index_state(&runtime.heap, index_id)?.columns.clone();
    let position = parse_strict_index(&runtime.heap, index)?;
    if position < 0 || position as u128 >= columns.len() as u128 {
        return Err(index_range_error());
    }
    Ok(runtime.alloc_string(&columns[position as usize]))
}

pub(crate) fn table_sort_presentation_values(
    runtime: &Runtime,
    table_id: ObjId,
    args: &[Value],
) -> Result<Vec<Value>, RuntimeError> {
    if args.len() != 1 || args[0].tag() != ValueTag::Str {
        return Ok(Vec::new());
    }
    let text = decode_string(&runtime.heap, args[0])?;
    let sort_keys = match parse_sort_spec(runtime, table_id, &text) {
        Ok(keys) => keys,
        Err(_) => return Ok(Vec::new()),
    };
    let mut out = Vec::new();
    for handle in row_handles(&runtime.heap, table_id)? {
        for (column_index, _) in &sort_keys {
            out.push(row_cell_at(&runtime.heap, table_id, handle, *column_index)?);
        }
    }
    Ok(out)
}

pub(crate) fn table_column_index_set(
    _runtime: &mut Runtime,
    _column_id: ObjId,
    _index: Value,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(invalid_argument_type_error())
}

pub(crate) fn table_columns_index_set(
    _runtime: &mut Runtime,
    _columns_id: ObjId,
    _index: Value,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(invalid_argument_type_error())
}

pub(crate) fn table_table_index_set(
    _runtime: &mut Runtime,
    _table_id: ObjId,
    _index: Value,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(invalid_argument_type_error())
}

pub(crate) fn table_indices_index_set(
    _runtime: &mut Runtime,
    _indices_id: ObjId,
    _index: Value,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(invalid_argument_type_error())
}

pub(crate) fn table_index_index_set(
    _runtime: &mut Runtime,
    _index_id: ObjId,
    _index: Value,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(invalid_argument_type_error())
}

pub(crate) fn table_indices_member_get(
    _runtime: &mut Runtime,
    _id: ObjId,
    _name: &str,
) -> Result<Option<Value>, RuntimeError> {
    Ok(None)
}

pub(crate) fn table_index_member_get(
    _runtime: &mut Runtime,
    _id: ObjId,
    _name: &str,
) -> Result<Option<Value>, RuntimeError> {
    Ok(None)
}

pub(crate) fn table_member_set(
    _runtime: &mut Runtime,
    _id: ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(RuntimeError::UnknownMember(name.to_string()))
}

pub(crate) fn table_index_member_set(
    _runtime: &mut Runtime,
    _id: ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(RuntimeError::UnknownMember(name.to_string()))
}

pub(crate) fn table_indices_member_set(
    _runtime: &mut Runtime,
    _id: ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(RuntimeError::UnknownMember(name.to_string()))
}

pub(crate) fn table_columns_member_set(
    _runtime: &mut Runtime,
    _id: ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(RuntimeError::UnknownMember(name.to_string()))
}

pub(crate) fn table_row_iterator_items(
    runtime: &Runtime,
    table_id: ObjId,
) -> Result<Vec<Value>, RuntimeError> {
    row_handles(&runtime.heap, table_id)
}

pub(crate) fn table_index_items(runtime: &Runtime, table_id: ObjId) -> Result<Vec<Value>, RuntimeError> {
    Ok(table_state(&runtime.heap, table_id)?.indices.clone())
}
