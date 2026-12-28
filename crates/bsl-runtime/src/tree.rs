use std::cmp::Ordering;

use crate::collections::{index_range_error, invalid_argument_type_error};
use crate::error::RuntimeError;
use crate::heap::{
    Heap, HeapObject, TableColumnState, TreeColumnsState, TreeRowState, TreeRowsState,
    ValueTreeState,
};
use crate::ops::{self, decode_string, values_equal};
use crate::runtime::Runtime;
use crate::table::{
    coerce_cell, compare_sort_keys, default_cell, duplicate_column_error, missing_column_error,
    names_equal, parse_index_arg, parse_strict_index, sum_numeric_values, table_sort_key,
    type_desc_names, validate_column_name, validate_type_desc, SortKey,
};
use crate::value::{ObjId, Value, ValueTag};

const NOT_IN_TREE_ROWS_MESSAGE: &str = "Строка не принадлежит коллекции строк дерева";
const COLUMN_NOT_IN_TREE_MESSAGE: &str = "Колонка не принадлежит дереву значений";
const PARENT_READ_ONLY_MESSAGE: &str =
    "Свойство \"Родитель\" строки дерева должно быть только на чтение";
const CHILDREN_READ_ONLY_MESSAGE: &str =
    "Свойство \"Строки\" строки дерева должно быть только на чтение";
const INDEX_READ_ONLY_MESSAGE: &str =
    "Свойство \"Индекс\" строки дерева должно быть только на чтение";
const BAD_MOVE_MESSAGE: &str = "Неправильное смещение внутри коллекции";

fn tree_state<'a>(heap: &'a Heap, id: ObjId) -> Result<&'a ValueTreeState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::ValueTree(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалось дерево значений".to_string(),
        )),
    }
}

fn tree_state_mut<'a>(
    heap: &'a mut Heap,
    id: ObjId,
) -> Result<&'a mut ValueTreeState, RuntimeError> {
    match heap.get_mut(id)? {
        HeapObject::ValueTree(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалось дерево значений".to_string(),
        )),
    }
}

fn column_state<'a>(heap: &'a Heap, id: ObjId) -> Result<&'a TableColumnState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::TreeColumn(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась колонка дерева значений".to_string(),
        )),
    }
}

fn row_state<'a>(heap: &'a Heap, id: ObjId) -> Result<&'a TreeRowState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::TreeRow(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась строка дерева значений".to_string(),
        )),
    }
}

fn rows_collection_state(heap: &Heap, id: ObjId) -> Result<TreeRowsState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::TreeRows(state) => Ok(state.clone()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась коллекция строк дерева значений".to_string(),
        )),
    }
}

fn tree_column_handles(heap: &Heap, tree_id: ObjId) -> Result<Vec<Value>, RuntimeError> {
    Ok(tree_state(heap, tree_id)?.columns.clone())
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

fn find_tree_column_index(
    heap: &Heap,
    tree_id: ObjId,
    name: &str,
) -> Result<Option<usize>, RuntimeError> {
    let tree = tree_state(heap, tree_id)?;
    if tree.column_name_cache.borrow().is_none() {
        let mut name_map = std::collections::HashMap::with_capacity(tree.columns.len());
        for (index, handle) in tree.columns.iter().enumerate() {
            let column_id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            let lower = crate::ops::lower_name(&column_state(heap, column_id)?.name).into_owned();
            name_map.entry(lower).or_insert(index);
        }
        *tree.column_name_cache.borrow_mut() = Some(name_map);
    }
    let key = crate::ops::lower_name(name);
    let found = tree
        .column_name_cache
        .borrow()
        .as_ref()
        .and_then(|cache| cache.get(key.as_str()).copied());
    Ok(found)
}

fn column_type_desc_at(
    heap: &Heap,
    tree_id: ObjId,
    column_index: usize,
) -> Result<Value, RuntimeError> {
    let handle = tree_state(heap, tree_id)?
        .columns
        .get(column_index)
        .copied()
        .ok_or_else(index_range_error)?;
    let id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    Ok(column_state(heap, id)?.type_desc)
}

fn alloc_tree_column(
    runtime: &mut Runtime,
    owner: ObjId,
    name: &str,
    type_desc: Value,
    width: i64,
) -> Value {
    let id = runtime.heap.alloc(HeapObject::TreeColumn(Box::new(TableColumnState {
        name: name.to_string(),
        type_desc,
        width,
        owner: Some(owner),
    })));
    Value::obj(id)
}

fn alloc_tree_row(
    runtime: &mut Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
    index: usize,
    values: Vec<Value>,
) -> Result<Value, RuntimeError> {
    let id = runtime.heap.alloc(HeapObject::TreeRow(Box::new(TreeRowState {
        tree: tree_id,
        parent,
        index,
        values,
        children: Vec::new(),
        rows_collection: None,
    })));
    let value = Value::obj(id);
    tree_state_mut(&mut runtime.heap, tree_id)?
        .all_rows
        .push(value);
    Ok(value)
}

pub(crate) fn new_value_tree(runtime: &mut Runtime) -> Value {
    let id = runtime.heap.alloc(HeapObject::ValueTree(Box::new(ValueTreeState {
        columns: Vec::new(),
        rows: Vec::new(),
        all_rows: Vec::new(),
        columns_collection: None,
        rows_collection: None,
        column_name_cache: std::cell::RefCell::new(None),
    })));
    Value::obj(id)
}

fn ensure_columns_collection(runtime: &mut Runtime, tree_id: ObjId) -> Result<Value, RuntimeError> {
    if let Some(value) = tree_state(&runtime.heap, tree_id)?.columns_collection {
        return Ok(value);
    }
    let id = runtime.heap.alloc(HeapObject::TreeColumns(TreeColumnsState {
        tree: tree_id,
    }));
    let value = Value::obj(id);
    tree_state_mut(&mut runtime.heap, tree_id)?.columns_collection = Some(value);
    Ok(value)
}

fn ensure_rows_collection(
    runtime: &mut Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
) -> Result<Value, RuntimeError> {
    if let Some(parent_id) = parent {
        if let Some(value) = row_state(&runtime.heap, parent_id)?.rows_collection {
            return Ok(value);
        }
        let id = runtime.heap.alloc(HeapObject::TreeRows(TreeRowsState {
            tree: tree_id,
            parent: Some(parent_id),
        }));
        let value = Value::obj(id);
        match runtime.heap.get_mut(parent_id)? {
            HeapObject::TreeRow(state) => state.rows_collection = Some(value),
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидалась строка дерева значений".to_string(),
                ))
            }
        }
        Ok(value)
    } else {
        if let Some(value) = tree_state(&runtime.heap, tree_id)?.rows_collection {
            return Ok(value);
        }
        let id = runtime.heap.alloc(HeapObject::TreeRows(TreeRowsState {
            tree: tree_id,
            parent: None,
        }));
        let value = Value::obj(id);
        tree_state_mut(&mut runtime.heap, tree_id)?.rows_collection = Some(value);
        Ok(value)
    }
}

fn collection_rows(
    heap: &Heap,
    tree_id: ObjId,
    parent: Option<ObjId>,
) -> Result<Vec<Value>, RuntimeError> {
    match parent {
        Some(row_id) => Ok(row_state(heap, row_id)?.children.clone()),
        None => Ok(tree_state(heap, tree_id)?.rows.clone()),
    }
}

fn collection_rows_len(
    heap: &Heap,
    tree_id: ObjId,
    parent: Option<ObjId>,
) -> Result<usize, RuntimeError> {
    match parent {
        Some(row_id) => Ok(row_state(heap, row_id)?.children.len()),
        None => Ok(tree_state(heap, tree_id)?.rows.len()),
    }
}

fn push_collection_row(
    runtime: &mut Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
    row: Value,
) -> Result<(), RuntimeError> {
    match parent {
        Some(row_id) => match runtime.heap.get_mut(row_id)? {
            HeapObject::TreeRow(state) => {
                state.children.push(row);
                Ok(())
            }
            _ => Err(RuntimeError::InvalidOperand(
                "Ожидалась строка дерева значений".to_string(),
            )),
        },
        None => {
            tree_state_mut(&mut runtime.heap, tree_id)?
                .rows
                .push(row);
            Ok(())
        }
    }
}

fn insert_collection_row(
    runtime: &mut Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
    position: usize,
    row: Value,
) -> Result<(), RuntimeError> {
    match parent {
        Some(row_id) => match runtime.heap.get_mut(row_id)? {
            HeapObject::TreeRow(state) => {
                let position = position.min(state.children.len());
                state.children.insert(position, row);
                Ok(())
            }
            _ => Err(RuntimeError::InvalidOperand(
                "Ожидалась строка дерева значений".to_string(),
            )),
        },
        None => {
            let state = tree_state_mut(&mut runtime.heap, tree_id)?;
            let position = position.min(state.rows.len());
            state.rows.insert(position, row);
            Ok(())
        }
    }
}

fn remove_collection_row(
    runtime: &mut Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
    position: usize,
) -> Result<Value, RuntimeError> {
    match parent {
        Some(row_id) => match runtime.heap.get_mut(row_id)? {
            HeapObject::TreeRow(state) => {
                if position >= state.children.len() {
                    return Err(index_range_error());
                }
                Ok(state.children.remove(position))
            }
            _ => Err(RuntimeError::InvalidOperand(
                "Ожидалась строка дерева значений".to_string(),
            )),
        },
        None => {
            let state = tree_state_mut(&mut runtime.heap, tree_id)?;
            if position >= state.rows.len() {
                return Err(index_range_error());
            }
            Ok(state.rows.remove(position))
        }
    }
}

fn replace_collection_rows(
    runtime: &mut Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
    rows: Vec<Value>,
) -> Result<(), RuntimeError> {
    match parent {
        Some(row_id) => match runtime.heap.get_mut(row_id)? {
            HeapObject::TreeRow(state) => {
                state.children = rows;
                Ok(())
            }
            _ => Err(RuntimeError::InvalidOperand(
                "Ожидалась строка дерева значений".to_string(),
            )),
        },
        None => {
            tree_state_mut(&mut runtime.heap, tree_id)?.rows = rows;
            Ok(())
        }
    }
}

fn reindex_rows(
    runtime: &mut Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
) -> Result<(), RuntimeError> {
    let count = collection_rows_len(&runtime.heap, tree_id, parent)?;
    for index in 0..count {
        let handle = match parent {
            Some(row_id) => row_state(&runtime.heap, row_id)?
                .children
                .get(index)
                .copied(),
            None => tree_state(&runtime.heap, tree_id)?
                .rows
                .get(index)
                .copied(),
        };
        if let Some(id) = handle.and_then(Value::as_obj) {
            if let HeapObject::TreeRow(state) = runtime.heap.get_mut(id)? {
                state.index = index;
            }
        }
    }
    Ok(())
}

fn collect_row_ids(heap: &mut Heap, tree_id: ObjId) -> Result<Vec<ObjId>, RuntimeError> {
    let all_rows = match heap.get(tree_id)? {
        HeapObject::ValueTree(state) => state.all_rows.clone(),
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалось дерево значений".to_string(),
            ))
        }
    };
    let mut out = Vec::with_capacity(all_rows.len());
    let mut live_handles = Vec::with_capacity(all_rows.len());
    for handle in all_rows.iter().copied() {
        if let Some(id) = handle.as_obj() {
            // Deleted rows are no longer GC roots; drop handles whose objects
            // were collected while keeping still-live detached rows aligned.
            if matches!(heap.get(id), Ok(HeapObject::TreeRow(_))) {
                live_handles.push(handle);
                out.push(id);
            }
        }
    }
    if live_handles.len() != all_rows.len() {
        if let HeapObject::ValueTree(state) = heap.get_mut(tree_id)? {
            state.all_rows = live_handles;
            if state.all_rows.capacity() > state.all_rows.len().saturating_mul(2).max(16) {
                state.all_rows.shrink_to_fit();
            }
        }
    }
    Ok(out)
}

fn default_values_for_tree(
    runtime: &mut Runtime,
    tree_id: ObjId,
) -> Result<Vec<Value>, RuntimeError> {
    let columns = tree_column_handles(&runtime.heap, tree_id)?;
    let mut values = Vec::with_capacity(columns.len());
    for handle in columns {
        let id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        let type_desc = column_state(&runtime.heap, id)?.type_desc;
        values.push(default_cell(runtime, type_desc)?);
    }
    Ok(values)
}

fn set_row_cell(
    runtime: &mut Runtime,
    tree_id: ObjId,
    row_id: ObjId,
    column_index: usize,
    value: Value,
) -> Result<(), RuntimeError> {
    let type_desc = column_type_desc_at(&runtime.heap, tree_id, column_index)?;
    let coerced = coerce_cell(runtime, type_desc, value)?;
    match runtime.heap.get_mut(row_id)? {
        HeapObject::TreeRow(state) => {
            let Some(slot) = state.values.get_mut(column_index) else {
                return Err(index_range_error());
            };
            *slot = coerced;
            Ok(())
        }
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась строка дерева значений".to_string(),
        )),
    }
}

pub(crate) fn is_tree_method(name: &str) -> bool {
    names_equal(name, "скопировать")
}

pub(crate) fn is_tree_columns_method(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "добавить",
        "вставить",
        "удалить",
        "сдвинуть",
        "найти",
        "индекс",
        "получить",
        "количество",
        "очистить",
    ];
    NAMES.iter().any(|candidate| names_equal(name, candidate))
}

pub(crate) fn is_tree_column_method(_name: &str) -> bool {
    false
}

pub(crate) fn is_tree_row_method(name: &str) -> bool {
    names_equal(name, "уровень")
}

pub(crate) fn is_tree_rows_method(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "добавить",
        "вставить",
        "удалить",
        "сдвинуть",
        "получить",
        "количество",
        "очистить",
        "индекс",
        "выгрузитьколонку",
        "загрузитьколонку",
        "найти",
        "найтистроки",
        "сортировать",
        "итог",
    ];
    NAMES.iter().any(|candidate| names_equal(name, candidate))
}

pub(crate) fn tree_get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    if names_equal(name, "колонки") {
        return Ok(Some(ensure_columns_collection(runtime, id)?));
    }
    if names_equal(name, "строки") {
        return Ok(Some(ensure_rows_collection(runtime, id, None)?));
    }
    Ok(None)
}

pub(crate) fn tree_columns_get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let tree_id = match runtime.heap.get(id)? {
        HeapObject::TreeColumns(state) => state.tree,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась коллекция колонок дерева".to_string(),
            ))
        }
    };
    let Some(position) = find_tree_column_index(&runtime.heap, tree_id, name)? else {
        return Ok(None);
    };
    Ok(tree_state(&runtime.heap, tree_id)?
        .columns
        .get(position)
        .copied())
}

pub(crate) fn tree_column_get_property(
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
            if let Some(tree_id) = owner {
                let columns = &tree_state(&runtime.heap, tree_id)?.columns;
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

pub(crate) fn tree_row_get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    if names_equal(name, "строки") {
        let tree_id = row_state(&runtime.heap, id)?.tree;
        return Ok(Some(ensure_rows_collection(
            runtime,
            tree_id,
            Some(id),
        )?));
    }
    if names_equal(name, "родитель") {
        let parent = row_state(&runtime.heap, id)?.parent;
        return Ok(Some(
            parent.map(Value::obj).unwrap_or(Value::undefined()),
        ));
    }
    let state = row_state(&runtime.heap, id)?;
    if let Some(column_index) = find_tree_column_index(&runtime.heap, state.tree, name)? {
        return Ok(Some(
            state
                .values
                .get(column_index)
                .copied()
                .unwrap_or(Value::undefined()),
        ));
    }
    if names_equal(name, "индекс") {
        return Ok(Some(Value::int(state.index as i64)));
    }
    Ok(None)
}

pub(crate) fn tree_row_member_set(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    let value = runtime.deref_value(value)?;
    if names_equal(name, "родитель") {
        return Err(RuntimeError::Bsl(PARENT_READ_ONLY_MESSAGE.to_string()));
    }
    if names_equal(name, "строки") {
        return Err(RuntimeError::Bsl(CHILDREN_READ_ONLY_MESSAGE.to_string()));
    }
    let tree_id = row_state(&runtime.heap, id)?.tree;
    if let Some(column_index) = find_tree_column_index(&runtime.heap, tree_id, name)? {
        return set_row_cell(runtime, tree_id, id, column_index, value);
    }
    if names_equal(name, "индекс") {
        return Err(RuntimeError::Bsl(INDEX_READ_ONLY_MESSAGE.to_string()));
    }
    Err(missing_column_error(name))
}

pub(crate) fn tree_column_member_set(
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
            let owner = column_state(&runtime.heap, id)?.owner;
            if let Some(tree_id) = owner {
                if let Some(existing) = find_tree_column_index(&runtime.heap, tree_id, &new_name)? {
                    let columns = tree_column_handles(&runtime.heap, tree_id)?;
                    if columns.get(existing).copied() != Some(Value::obj(id)) {
                        return Err(duplicate_column_error(&new_name));
                    }
                }
            }
            match runtime.heap.get_mut(id)? {
                HeapObject::TreeColumn(state) => state.name = new_name,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась колонка дерева значений".to_string(),
                    ))
                }
            }
            if let Some(tree_id) = owner {
                if let Ok(HeapObject::ValueTree(state)) = runtime.heap.get_mut(tree_id) {
                    state.column_name_cache.borrow_mut().take();
                }
            }
            Ok(())
        }
        "ширина" => {
            let width = match value.tag() {
                ValueTag::Int => value.as_int().unwrap_or(0),
                ValueTag::Decimal => ops::decimal_from_value(&runtime.heap, value)?
                    .to_i64_exact()
                    .ok_or_else(invalid_argument_type_error)?,
                _ => return Err(invalid_argument_type_error()),
            };
            match runtime.heap.get_mut(id)? {
                HeapObject::TreeColumn(state) => state.width = width,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась колонка дерева значений".to_string(),
                    ))
                }
            }
            Ok(())
        }
        "типзначения" => {
            let normalized = validate_type_desc(runtime, value)?;
            match runtime.heap.get_mut(id)? {
                HeapObject::TreeColumn(state) => state.type_desc = normalized,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась колонка дерева значений".to_string(),
                    ))
                }
            }
            Ok(())
        }
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}

pub(crate) fn tree_member_set(
    _runtime: &mut Runtime,
    _id: ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(RuntimeError::UnknownMember(name.to_string()))
}

pub(crate) fn tree_columns_member_set(
    _runtime: &mut Runtime,
    _id: ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(RuntimeError::UnknownMember(name.to_string()))
}

pub(crate) fn tree_rows_member_set(
    _runtime: &mut Runtime,
    _id: ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    Err(RuntimeError::UnknownMember(name.to_string()))
}

pub(crate) fn tree_rows_member_get(
    _runtime: &mut Runtime,
    _id: ObjId,
    _name: &str,
) -> Result<Option<Value>, RuntimeError> {
    Ok(None)
}

pub(crate) fn tree_columns_index_get(
    runtime: &mut Runtime,
    columns_id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let index = runtime.deref_value(index)?;
    let tree_id = match runtime.heap.get(columns_id)? {
        HeapObject::TreeColumns(state) => state.tree,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась коллекция колонок дерева".to_string(),
            ))
        }
    };
    if index.tag() == ValueTag::Str {
        let name = decode_string(&runtime.heap, index)?;
        let position = find_tree_column_index(&runtime.heap, tree_id, &name)?
            .ok_or_else(|| missing_column_error(&name))?;
        return tree_state(&runtime.heap, tree_id)?
            .columns
            .get(position)
            .copied()
            .ok_or_else(index_range_error);
    }
    let position = parse_strict_index(&runtime.heap, index)?;
    let columns = &tree_state(&runtime.heap, tree_id)?.columns;
    if position < 0 || position as u128 >= columns.len() as u128 {
        return Err(index_range_error());
    }
    Ok(columns[position as usize])
}

pub(crate) fn tree_rows_index_get(
    runtime: &mut Runtime,
    rows_id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let index = runtime.deref_value(index)?;
    let state = rows_collection_state(&runtime.heap, rows_id)?;
    let tree_id = state.tree;
    let parent = state.parent;
    let len = collection_rows_len(&runtime.heap, tree_id, parent)?;
    let position = parse_index_arg(&runtime.heap, index)?;
    if position < 0 || position as u128 >= len as u128 {
        return Err(index_range_error());
    }
    let position = position as usize;
    match parent {
        Some(row_id) => Ok(row_state(&runtime.heap, row_id)?
            .children
            .get(position)
            .copied()
            .ok_or_else(index_range_error)?),
        None => Ok(tree_state(&runtime.heap, tree_id)?
            .rows
            .get(position)
            .copied()
            .ok_or_else(index_range_error)?),
    }
}

pub(crate) fn tree_row_index_get(
    runtime: &mut Runtime,
    row_id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let index = runtime.deref_value(index)?;
    let state = row_state(&runtime.heap, row_id)?;
    let tree_id = state.tree;
    let column_index = match index.tag() {
        ValueTag::Str => {
            let name = decode_string(&runtime.heap, index)?;
            find_tree_column_index(&runtime.heap, tree_id, &name)?
                .ok_or_else(|| missing_column_error(&name))?
        }
        ValueTag::Int | ValueTag::Decimal => {
            let position = parse_strict_index(&runtime.heap, index)?;
            if position < 0 || position as u128 >= state.values.len() as u128 {
                return Err(index_range_error());
            }
            position as usize
        }
        _ => return Err(invalid_argument_type_error()),
    };
    state
        .values
        .get(column_index)
        .copied()
        .ok_or_else(index_range_error)
}

pub(crate) fn tree_row_index_set(
    runtime: &mut Runtime,
    row_id: ObjId,
    index: Value,
    value: Value,
) -> Result<(), RuntimeError> {
    let index = runtime.deref_value(index)?;
    let value = runtime.deref_value(value)?;
    let (tree_id, value_count) = {
        let state = row_state(&runtime.heap, row_id)?;
        (state.tree, state.values.len())
    };
    let column_index = match index.tag() {
        ValueTag::Str => {
            let name = decode_string(&runtime.heap, index)?;
            find_tree_column_index(&runtime.heap, tree_id, &name)?
                .ok_or_else(|| missing_column_error(&name))?
        }
        ValueTag::Int | ValueTag::Decimal => {
            let position = parse_strict_index(&runtime.heap, index)?;
            if position < 0 || position as u128 >= value_count as u128 {
                return Err(index_range_error());
            }
            position as usize
        }
        _ => return Err(invalid_argument_type_error()),
    };
    set_row_cell(runtime, tree_id, row_id, column_index, value)
}

fn parse_sort_spec(
    runtime: &Runtime,
    tree_id: ObjId,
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
        let column_index = find_tree_column_index(&runtime.heap, tree_id, column_token)?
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

fn resolve_tree_column_spec(
    runtime: &Runtime,
    tree_id: ObjId,
    arg: Value,
) -> Result<usize, RuntimeError> {
    match arg.tag() {
        ValueTag::Obj => {
            let Some(id) = arg.as_obj() else {
                return Err(invalid_argument_type_error());
            };
            match runtime.heap.get(id)? {
                HeapObject::TreeColumn(state) => {
                    if state.owner != Some(tree_id) {
                        return Err(RuntimeError::Bsl(COLUMN_NOT_IN_TREE_MESSAGE.to_string()));
                    }
                }
                _ => return Err(invalid_argument_type_error()),
            }
            let columns = &tree_state(&runtime.heap, tree_id)?.columns;
            columns
                .iter()
                .position(|handle| *handle == arg)
                .ok_or_else(|| RuntimeError::Bsl(COLUMN_NOT_IN_TREE_MESSAGE.to_string()))
        }
        ValueTag::Str => {
            let name = decode_string(&runtime.heap, arg)?;
            find_tree_column_index(&runtime.heap, tree_id, &name)?
                .ok_or_else(|| missing_column_error(&name))
        }
        ValueTag::Int | ValueTag::Decimal => {
            let position = parse_strict_index(&runtime.heap, arg)?;
            let count = tree_state(&runtime.heap, tree_id)?.columns.len();
            if position < 0 || position as u128 >= count as u128 {
                return Err(index_range_error());
            }
            Ok(position as usize)
        }
        _ => Err(invalid_argument_type_error()),
    }
}

fn resolve_rows_position(
    runtime: &Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
    arg: Value,
) -> Result<usize, RuntimeError> {
    match arg.tag() {
        ValueTag::Obj => {
            let Some(id) = arg.as_obj() else {
                return Err(invalid_argument_type_error());
            };
            let index = match runtime.heap.get(id)? {
                HeapObject::TreeRow(state) => {
                    if state.tree != tree_id || state.parent != parent {
                        return Err(RuntimeError::Bsl(NOT_IN_TREE_ROWS_MESSAGE.to_string()));
                    }
                    state.index
                }
                _ => return Err(invalid_argument_type_error()),
            };
            let rows = match parent {
                Some(row_id) => &row_state(&runtime.heap, row_id)?.children,
                None => &tree_state(&runtime.heap, tree_id)?.rows,
            };
            if rows.get(index).copied() == Some(arg) {
                Ok(index)
            } else {
                Err(RuntimeError::Bsl(NOT_IN_TREE_ROWS_MESSAGE.to_string()))
            }
        }
        ValueTag::Int | ValueTag::Decimal | ValueTag::Str => {
            let position = parse_index_arg(&runtime.heap, arg)?;
            let len = collection_rows_len(&runtime.heap, tree_id, parent)?;
            if position < 0 || position as u128 >= len as u128 {
                return Err(index_range_error());
            }
            Ok(position as usize)
        }
        _ => Err(invalid_argument_type_error()),
    }
}

fn parse_bool_optional(runtime: &Runtime, value: Option<Value>) -> Result<bool, RuntimeError> {
    match value {
        None => Ok(false),
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            Ok(false)
        }
        Some(value) => ops::to_bool(&runtime.heap, value),
    }
}

fn find_row_recursive(
    runtime: &Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
    needle: Value,
    column_filter: Option<usize>,
    recursive: bool,
) -> Result<Option<Value>, RuntimeError> {
    let rows: &[Value] = match parent {
        Some(row_id) => row_state(&runtime.heap, row_id)?.children.as_slice(),
        None => tree_state(&runtime.heap, tree_id)?.rows.as_slice(),
    };
    for &handle in rows {
        let Some(row_id) = handle.as_obj() else {
            continue;
        };
        let matched = {
            let state = row_state(&runtime.heap, row_id)?;
            match column_filter {
                Some(column_index) => {
                    let cell = state
                        .values
                        .get(column_index)
                        .copied()
                        .unwrap_or(Value::undefined());
                    values_equal(&runtime.heap, cell, needle)?
                }
                None => {
                    let mut found = false;
                    for cell in &state.values {
                        if values_equal(&runtime.heap, *cell, needle)? {
                            found = true;
                            break;
                        }
                    }
                    found
                }
            }
        };
        if matched {
            return Ok(Some(handle));
        }
        if recursive {
            if let Some(found) =
                find_row_recursive(runtime, tree_id, Some(row_id), needle, column_filter, true)?
            {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

fn collect_matching_rows(
    runtime: &Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
    filters: &[(usize, Value)],
    recursive: bool,
    out: &mut Vec<Value>,
) -> Result<(), RuntimeError> {
    let rows: &[Value] = match parent {
        Some(row_id) => row_state(&runtime.heap, row_id)?.children.as_slice(),
        None => tree_state(&runtime.heap, tree_id)?.rows.as_slice(),
    };
    for &handle in rows {
        let Some(row_id) = handle.as_obj() else {
            continue;
        };
        let matched = {
            let state = row_state(&runtime.heap, row_id)?;
            let mut matched = true;
            for (column_index, expected) in filters {
                let actual = state
                    .values
                    .get(*column_index)
                    .copied()
                    .unwrap_or(Value::undefined());
                if !values_equal(&runtime.heap, actual, *expected)? {
                    matched = false;
                    break;
                }
            }
            matched
        };
        if matched {
            out.push(handle);
        }
        if recursive {
            collect_matching_rows(runtime, tree_id, Some(row_id), filters, true, out)?;
        }
    }
    Ok(())
}

fn sort_rows_recursive(
    runtime: &mut Runtime,
    tree_id: ObjId,
    parent: Option<ObjId>,
    keys: &[(usize, bool)],
    recursive: bool,
) -> Result<(), RuntimeError> {
    let rows = collection_rows(&runtime.heap, tree_id, parent)?;
    if rows.len() > 1 {
        let mut keyed: Vec<(Value, Vec<SortKey>)> = Vec::with_capacity(rows.len());
        for handle in rows.iter().copied() {
            let id = handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            let sort_values = {
                let state = row_state(&runtime.heap, id)?;
                keys.iter()
                    .map(|(column_index, _)| {
                        let value = state
                            .values
                            .get(*column_index)
                            .copied()
                            .unwrap_or(Value::undefined());
                        table_sort_key(runtime, value)
                    })
                    .collect()
            };
            keyed.push((handle, sort_values));
        }
        keyed.sort_by(|left, right| {
            for (index, (_, descending)) in keys.iter().enumerate() {
                let (Some(left_key), Some(right_key)) =
                    (left.1.get(index), right.1.get(index))
                else {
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
        });
        let sorted: Vec<Value> = keyed.into_iter().map(|(handle, _)| handle).collect();
        replace_collection_rows(runtime, tree_id, parent, sorted)?;
        reindex_rows(runtime, tree_id, parent)?;
    }
    if recursive {
        for handle in rows {
            if let Some(id) = handle.as_obj() {
                let has_children = !row_state(&runtime.heap, id)?.children.is_empty();
                if has_children {
                    sort_rows_recursive(runtime, tree_id, Some(id), keys, true)?;
                }
            }
        }
    }
    Ok(())
}

fn collect_column_values(
    heap: &Heap,
    tree_id: ObjId,
    parent: Option<ObjId>,
    column_index: usize,
    recursive: bool,
    out: &mut Vec<Value>,
) -> Result<(), RuntimeError> {
    let rows: &[Value] = match parent {
        Some(row_id) => row_state(heap, row_id)?.children.as_slice(),
        None => tree_state(heap, tree_id)?.rows.as_slice(),
    };
    for &handle in rows {
        let Some(row_id) = handle.as_obj() else {
            continue;
        };
        let (value, has_children) = {
            let state = row_state(heap, row_id)?;
            (
                state
                    .values
                    .get(column_index)
                    .copied()
                    .unwrap_or(Value::undefined()),
                !state.children.is_empty(),
            )
        };
        out.push(value);
        if recursive && has_children {
            collect_column_values(heap, tree_id, Some(row_id), column_index, true, out)?;
        }
    }
    Ok(())
}

fn copy_rows_recursive(
    runtime: &mut Runtime,
    source_rows: &[Value],
    target_tree: ObjId,
    target_parent: Option<ObjId>,
) -> Result<Vec<Value>, RuntimeError> {
    let mut result = Vec::with_capacity(source_rows.len());
    for (index, source_handle) in source_rows.iter().copied().enumerate() {
        let source_id = source_handle
            .as_obj()
            .ok_or(RuntimeError::InvalidHandle)?;
        let (values, children) = {
            let state = row_state(&runtime.heap, source_id)?;
            (state.values.clone(), state.children.clone())
        };
        let new_row = alloc_tree_row(runtime, target_tree, target_parent, index, values)?;
        let new_row_id = new_row.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        if !children.is_empty() {
            let new_children =
                copy_rows_recursive(runtime, &children, target_tree, Some(new_row_id))?;
            match runtime.heap.get_mut(new_row_id)? {
                HeapObject::TreeRow(state) => state.children = new_children,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидалась строка дерева значений".to_string(),
                    ))
                }
            }
        }
        result.push(new_row);
    }
    Ok(result)
}

fn copy_tree(runtime: &mut Runtime, source_id: ObjId) -> Result<Value, RuntimeError> {
    let target = new_value_tree(runtime);
    let target_id = target.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    let source_columns = tree_column_handles(&runtime.heap, source_id)?;
    let mut new_columns = Vec::with_capacity(source_columns.len());
    for handle in source_columns {
        let (name, type_desc, width, _) = column_info(&runtime.heap, handle)?;
        let column = alloc_tree_column(runtime, target_id, &name, type_desc, width);
        new_columns.push(column);
    }
    let source_rows = tree_state(&runtime.heap, source_id)?.rows.clone();
    let new_rows = copy_rows_recursive(runtime, &source_rows, target_id, None)?;
    let state = tree_state_mut(&mut runtime.heap, target_id)?;
    state.columns = new_columns;
    state.column_name_cache.borrow_mut().take();
    state.rows = new_rows;
    Ok(target)
}

pub(crate) fn call_tree_method(
    runtime: &mut Runtime,
    tree_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args_cow(args)?;
    match crate::ops::lower_name(name).as_str() {
        "скопировать" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            copy_tree(runtime, tree_id)
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_tree_column_method(
    _runtime: &mut Runtime,
    _column_id: ObjId,
    name: &str,
    _args: &[Value],
) -> Result<Value, RuntimeError> {
    Err(RuntimeError::UnknownMethod(name.to_string()))
}

pub(crate) fn call_tree_row_method(
    runtime: &mut Runtime,
    row_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if !names_equal(name, "уровень") {
        return Err(RuntimeError::UnknownMethod(name.to_string()));
    }
    let args = runtime.deref_args_cow(args)?;
    if !args.is_empty() {
        return Err(RuntimeError::Bsl(
            "Слишком много фактических параметров".to_string(),
        ));
    }
    let mut level = 0i64;
    let mut current = row_state(&runtime.heap, row_id)?.parent;
    while let Some(parent_id) = current {
        level += 1;
        current = match runtime.heap.get(parent_id)? {
            HeapObject::TreeRow(state) => state.parent,
            _ => None,
        };
    }
    Ok(Value::int(level))
}

pub(crate) fn call_tree_columns_method(
    runtime: &mut Runtime,
    columns_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args_cow(args)?;
    let tree_id = match runtime.heap.get(columns_id)? {
        HeapObject::TreeColumns(state) => state.tree,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидалась коллекция колонок дерева".to_string(),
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
            if find_tree_column_index(&runtime.heap, tree_id, &column_name)?.is_some() {
                return Err(duplicate_column_error(&column_name));
            }
            let type_desc = validate_type_desc(
                runtime,
                args.get(1).copied().unwrap_or_else(Value::undefined),
            )?;
            let default = default_cell(runtime, type_desc)?;
            let row_ids = collect_row_ids(&mut runtime.heap, tree_id)?;
            let column = alloc_tree_column(runtime, tree_id, &column_name, type_desc, 0);
            for row_id in row_ids {
                if let HeapObject::TreeRow(state) = runtime.heap.get_mut(row_id)? {
                    state.values.push(default);
                }
            }
            {
                let state = tree_state_mut(&mut runtime.heap, tree_id)?;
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
            if find_tree_column_index(&runtime.heap, tree_id, &column_name)?.is_some() {
                return Err(duplicate_column_error(&column_name));
            }
            let type_desc = validate_type_desc(
                runtime,
                args.get(2).copied().unwrap_or_else(Value::undefined),
            )?;
            let default = default_cell(runtime, type_desc)?;
            let row_ids = collect_row_ids(&mut runtime.heap, tree_id)?;
            let column = alloc_tree_column(runtime, tree_id, &column_name, type_desc, 0);
            let position = {
                let state = tree_state_mut(&mut runtime.heap, tree_id)?;
                let position = (raw_index as usize).min(state.columns.len());
                state.columns.insert(position, column);
                state.column_name_cache.borrow_mut().take();
                position
            };
            for row_id in row_ids {
                if let HeapObject::TreeRow(state) = runtime.heap.get_mut(row_id)? {
                    let position = position.min(state.values.len());
                    state.values.insert(position, default);
                }
            }
            Ok(column)
        }
        "удалить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let position = resolve_tree_column_spec(runtime, tree_id, args[0])?;
            let removed_column = tree_column_handles(&runtime.heap, tree_id)?
                .get(position)
                .copied()
                .ok_or_else(index_range_error)?;
            let _removed_name = column_name_of(&runtime.heap, removed_column)?;
            let row_ids = collect_row_ids(&mut runtime.heap, tree_id)?;
            {
                let state = tree_state_mut(&mut runtime.heap, tree_id)?;
                state.columns.remove(position);
                state.column_name_cache.borrow_mut().take();
            }
            for row_id in row_ids {
                if let HeapObject::TreeRow(state) = runtime.heap.get_mut(row_id)? {
                    if position < state.values.len() {
                        state.values.remove(position);
                    }
                }
            }
            Ok(Value::undefined())
        }
        "сдвинуть" => {
            if args.len() != 2 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let source = resolve_tree_column_spec(runtime, tree_id, args[0])? as i64;
            let offset = parse_index_arg(&runtime.heap, args[1])?;
            let len = tree_state(&runtime.heap, tree_id)?.columns.len() as i64;
            if len == 0 {
                return Err(RuntimeError::Bsl(BAD_MOVE_MESSAGE.to_string()));
            }
            let target = (source as i128 + offset as i128).rem_euclid(len as i128) as usize;
            let source = source as usize;
            let row_ids = collect_row_ids(&mut runtime.heap, tree_id)?;
            {
                let state = tree_state_mut(&mut runtime.heap, tree_id)?;
                let column = state.columns.remove(source);
                state.columns.insert(target, column);
                state.column_name_cache.borrow_mut().take();
            }
            for row_id in row_ids {
                if let HeapObject::TreeRow(state) = runtime.heap.get_mut(row_id)? {
                    if source < state.values.len() {
                        let value = state.values.remove(source);
                        let target_position = target.min(state.values.len());
                        state.values.insert(target_position, value);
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
            match find_tree_column_index(&runtime.heap, tree_id, &column_name)? {
                Some(position) => {
                    let columns = tree_column_handles(&runtime.heap, tree_id)?;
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
                    match find_tree_column_index(&runtime.heap, tree_id, &column_name)? {
                        Some(position) => Ok(Value::int(position as i64)),
                        None => Ok(Value::int(-1)),
                    }
                }
                ValueTag::Obj => {
                    let Some(id) = args[0].as_obj() else {
                        return Err(invalid_argument_type_error());
                    };
                    let is_column = matches!(runtime.heap.get(id)?, HeapObject::TreeColumn(_));
                    if !is_column {
                        return Err(invalid_argument_type_error());
                    }
                    let columns = tree_column_handles(&runtime.heap, tree_id)?;
                    match columns.iter().position(|handle| *handle == args[0]) {
                        Some(position) => Ok(Value::int(position as i64)),
                        None => Ok(Value::int(-1)),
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
            let columns = tree_column_handles(&runtime.heap, tree_id)?;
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
            Ok(Value::int(
                tree_column_handles(&runtime.heap, tree_id)?.len() as i64
            ))
        }
        "очистить" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let row_ids = collect_row_ids(&mut runtime.heap, tree_id)?;
            {
                let state = tree_state_mut(&mut runtime.heap, tree_id)?;
                state.columns.clear();
                state.column_name_cache.borrow_mut().take();
            }
            for row_id in row_ids {
                if let HeapObject::TreeRow(state) = runtime.heap.get_mut(row_id)? {
                    state.values.clear();
                }
            }
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_tree_rows_method(
    runtime: &mut Runtime,
    rows_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args_cow(args)?;
    let collection = rows_collection_state(&runtime.heap, rows_id)?;
    let tree_id = collection.tree;
    let parent = collection.parent;
    match crate::ops::lower_name(name).as_str() {
        "добавить" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let values = default_values_for_tree(runtime, tree_id)?;
            let position = collection_rows_len(&runtime.heap, tree_id, parent)?;
            let row = alloc_tree_row(runtime, tree_id, parent, position, values)?;
            push_collection_row(runtime, tree_id, parent, row)?;
            Ok(row)
        }
        "вставить" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 1 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let raw_index = parse_index_arg(&runtime.heap, args[0])?;
            if raw_index < 0 {
                return Err(index_range_error());
            }
            let values = default_values_for_tree(runtime, tree_id)?;
            let row_count = collection_rows_len(&runtime.heap, tree_id, parent)?;
            let position = (raw_index as usize).min(row_count);
            let row = alloc_tree_row(runtime, tree_id, parent, position, values)?;
            insert_collection_row(runtime, tree_id, parent, position, row)?;
            reindex_rows(runtime, tree_id, parent)?;
            Ok(row)
        }
        "удалить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let position = resolve_rows_position(runtime, tree_id, parent, args[0])?;
            remove_collection_row(runtime, tree_id, parent, position)?;
            reindex_rows(runtime, tree_id, parent)?;
            Ok(Value::undefined())
        }
        "сдвинуть" => {
            if args.len() != 2 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let source = resolve_rows_position(runtime, tree_id, parent, args[0])? as i64;
            let offset = parse_index_arg(&runtime.heap, args[1])?;
            let len = collection_rows_len(&runtime.heap, tree_id, parent)? as i64;
            if len == 0 {
                return Err(RuntimeError::Bsl(BAD_MOVE_MESSAGE.to_string()));
            }
            let target = (source as i128 + offset as i128).rem_euclid(len as i128) as usize;
            let row = remove_collection_row(runtime, tree_id, parent, source as usize)?;
            insert_collection_row(runtime, tree_id, parent, target, row)?;
            reindex_rows(runtime, tree_id, parent)?;
            Ok(Value::undefined())
        }
        "индекс" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            match args[0].tag() {
                ValueTag::Obj => {
                    let Some(id) = args[0].as_obj() else {
                        return Err(invalid_argument_type_error());
                    };
                    if !matches!(runtime.heap.get(id)?, HeapObject::TreeRow(_)) {
                        return Err(invalid_argument_type_error());
                    }
                    let (row_tree, row_parent, row_index) = match runtime.heap.get(id)? {
                        HeapObject::TreeRow(state) => (state.tree, state.parent, state.index),
                        _ => return Ok(Value::int(-1)),
                    };
                    if row_tree != tree_id || row_parent != parent {
                        return Ok(Value::int(-1));
                    }
                    let rows = match parent {
                        Some(row_id) => &row_state(&runtime.heap, row_id)?.children,
                        None => &tree_state(&runtime.heap, tree_id)?.rows,
                    };
                    if rows.get(row_index).copied() == Some(args[0]) {
                        Ok(Value::int(row_index as i64))
                    } else {
                        Ok(Value::int(-1))
                    }
                }
                _ => Err(invalid_argument_type_error()),
            }
        }
        "получить" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            tree_rows_index_get(runtime, rows_id, args[0])
        }
        "количество" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            Ok(Value::int(
                collection_rows_len(&runtime.heap, tree_id, parent)? as i64
            ))
        }
        "очистить" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            replace_collection_rows(runtime, tree_id, parent, Vec::new())?;
            Ok(Value::undefined())
        }
        "выгрузитьколонку" => {
            if args.len() != 1 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let column_index = resolve_tree_column_spec(runtime, tree_id, args[0])?;
            let rows = collection_rows(&runtime.heap, tree_id, parent)?;
            let mut values = Vec::with_capacity(rows.len());
            for handle in rows {
                let value = if let Some(row_id) = handle.as_obj() {
                    row_state(&runtime.heap, row_id)?
                        .values
                        .get(column_index)
                        .copied()
                        .unwrap_or(Value::undefined())
                } else {
                    Value::undefined()
                };
                values.push(value);
            }
            Ok(runtime.alloc_array(values))
        }
        "загрузитьколонку" => {
            if args.len() != 2 {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            let column_index = resolve_tree_column_spec(runtime, tree_id, args[1])?;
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
            let rows = collection_rows(&runtime.heap, tree_id, parent)?;
            if items.len() != rows.len() {
                return Err(RuntimeError::Bsl(
                    "Количество значений не совпадает с количеством строк дерева".to_string(),
                ));
            }
            let type_desc = column_type_desc_at(&runtime.heap, tree_id, column_index)?;
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                values.push(coerce_cell(runtime, type_desc, item)?);
            }
            for (handle, value) in rows.iter().copied().zip(values.into_iter()) {
                let Some(row_id) = handle.as_obj() else {
                    continue;
                };
                if let HeapObject::TreeRow(state) = runtime.heap.get_mut(row_id)? {
                    if let Some(slot) = state.values.get_mut(column_index) {
                        *slot = value;
                    }
                }
            }
            Ok(Value::undefined())
        }
        "найти" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 3 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let needle = args[0];
            let column_filter = match args.get(1).copied() {
                None => None,
                Some(arg)
                    if matches!(
                        arg.tag(),
                        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                    ) =>
                {
                    None
                }
                Some(arg) => Some(resolve_tree_column_spec(runtime, tree_id, arg)?),
            };
            let recursive = parse_bool_optional(runtime, args.get(2).copied())?;
            let found = find_row_recursive(
                runtime,
                tree_id,
                parent,
                needle,
                column_filter,
                recursive,
            )?;
            Ok(found.unwrap_or(Value::undefined()))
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
            let mut filters = Vec::with_capacity(fields.len());
            for (key, value) in fields {
                let column_index = find_tree_column_index(&runtime.heap, tree_id, &key)?
                    .ok_or_else(|| missing_column_error(&key))?;
                filters.push((column_index, value));
            }
            let recursive = parse_bool_optional(runtime, args.get(1).copied())?;
            let mut out = Vec::new();
            collect_matching_rows(runtime, tree_id, parent, &filters, recursive, &mut out)?;
            Ok(runtime.alloc_array(out))
        }
        "сортировать" => {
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
            let text = decode_string(&runtime.heap, args[0])?;
            let sort_keys = parse_sort_spec(runtime, tree_id, &text)?;
            if sort_keys.is_empty() {
                return Ok(Value::undefined());
            }
            let recursive = parse_bool_optional(runtime, args.get(1).copied())?;
            sort_rows_recursive(runtime, tree_id, parent, &sort_keys, recursive)?;
            Ok(Value::undefined())
        }
        "итог" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 2 {
                return Err(RuntimeError::Bsl(
                    "Слишком много фактических параметров".to_string(),
                ));
            }
            let column_index = resolve_tree_column_spec(runtime, tree_id, args[0])?;
            let type_desc = column_type_desc_at(&runtime.heap, tree_id, column_index)?;
            let types = type_desc_names(runtime, type_desc);
            let include_children = parse_bool_optional(runtime, args.get(1).copied())?;
            let mut values = Vec::new();
            collect_column_values(
                &runtime.heap,
                tree_id,
                parent,
                column_index,
                include_children,
                &mut values,
            )?;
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
                return sum_numeric_values(runtime, &values, single_string && !has_number);
            }
            sum_numeric_values(runtime, &values, false)
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn tree_rows_items(
    runtime: &Runtime,
    rows_id: ObjId,
) -> Result<Vec<Value>, RuntimeError> {
    let state = rows_collection_state(&runtime.heap, rows_id)?;
    collection_rows(&runtime.heap, state.tree, state.parent)
}

fn collect_rows_for_presentation(
    heap: &Heap,
    tree_id: ObjId,
    parent: Option<ObjId>,
    recursive: bool,
    out: &mut Vec<Value>,
) -> Result<(), RuntimeError> {
    let rows: &[Value] = match parent {
        Some(row_id) => row_state(heap, row_id)?.children.as_slice(),
        None => tree_state(heap, tree_id)?.rows.as_slice(),
    };
    for &handle in rows {
        out.push(handle);
        if recursive {
            if let Some(id) = handle.as_obj() {
                if !row_state(heap, id)?.children.is_empty() {
                    collect_rows_for_presentation(heap, tree_id, Some(id), true, out)?;
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn tree_rows_sort_presentation_values(
    runtime: &Runtime,
    rows_id: ObjId,
    args: &[Value],
) -> Result<Vec<Value>, RuntimeError> {
    if args.is_empty() || args.len() > 2 || args[0].tag() != ValueTag::Str {
        return Ok(Vec::new());
    }
    let collection = rows_collection_state(&runtime.heap, rows_id)?;
    let tree_id = collection.tree;
    let parent = collection.parent;
    let text = decode_string(&runtime.heap, args[0])?;
    let sort_keys = match parse_sort_spec(runtime, tree_id, &text) {
        Ok(keys) => keys,
        Err(_) => return Ok(Vec::new()),
    };
    let recursive = parse_bool_optional(runtime, args.get(1).copied()).unwrap_or(false);
    let mut rows = Vec::new();
    collect_rows_for_presentation(&runtime.heap, tree_id, parent, recursive, &mut rows)?;
    let mut out = Vec::new();
    for handle in rows {
        let Some(id) = handle.as_obj() else {
            continue;
        };
        let values = row_state(&runtime.heap, id)?.values.clone();
        for (column_index, _) in &sort_keys {
            out.push(
                values
                    .get(*column_index)
                    .copied()
                    .unwrap_or(Value::undefined()),
            );
        }
    }
    Ok(out)
}
