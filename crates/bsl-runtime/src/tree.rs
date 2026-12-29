use crate::collections::{index_range_error, invalid_argument_type_error};
use crate::error::RuntimeError;
use crate::heap::{
    Heap, HeapObject, TableColumnState, TreeColumnsState, TreeRowState, TreeRowsState,
    ValueTreeState,
};
use crate::ops::{self, decode_string, values_equal};
use crate::runtime::Runtime;
use crate::table::{
    coerce_cell, default_cell, duplicate_column_error, missing_column_error, names_equal,
    parse_index_arg, parse_strict_index, table_sort_key, validate_column_name, validate_type_desc,
    SortKey,
};
use crate::tabular;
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

fn tree_column_handles(heap: &Heap, tree_id: ObjId) -> Result<Vec<Value>, RuntimeError> {
    Ok(tree_state(heap, tree_id)?.columns.clone())
}

fn column_info(
    heap: &Heap,
    column: Value,
) -> Result<(String, Value, i64, Option<ObjId>), RuntimeError> {
    let id = column.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    let state = column_state(heap, id)?;
    Ok((
        state.name.clone(),
        state.type_desc,
        state.width,
        state.owner,
    ))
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
    let id = runtime
        .heap
        .alloc(HeapObject::TreeColumn(Box::new(TableColumnState {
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
    let id = runtime
        .heap
        .alloc(HeapObject::TreeRow(Box::new(TreeRowState {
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
    let id = runtime
        .heap
        .alloc(HeapObject::ValueTree(Box::new(ValueTreeState {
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
    let id = runtime
        .heap
        .alloc(HeapObject::TreeColumns(TreeColumnsState { tree: tree_id }));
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

#[derive(Clone, Copy)]
struct RowCollection {
    tree: ObjId,
    parent: Option<ObjId>,
}

impl RowCollection {
    fn from_rows_id(heap: &Heap, rows_id: ObjId) -> Result<Self, RuntimeError> {
        match heap.get(rows_id)? {
            HeapObject::TreeRows(state) => Ok(Self {
                tree: state.tree,
                parent: state.parent,
            }),
            _ => Err(RuntimeError::InvalidOperand(
                "Ожидалась коллекция строк дерева значений".to_string(),
            )),
        }
    }

    fn rows<'a>(&self, heap: &'a Heap) -> Result<&'a [Value], RuntimeError> {
        match self.parent {
            Some(row_id) => Ok(row_state(heap, row_id)?.children.as_slice()),
            None => Ok(tree_state(heap, self.tree)?.rows.as_slice()),
        }
    }

    fn len(&self, heap: &Heap) -> Result<usize, RuntimeError> {
        Ok(self.rows(heap)?.len())
    }

    fn push(&self, runtime: &mut Runtime, row: Value) -> Result<(), RuntimeError> {
        match self.parent {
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
                tree_state_mut(&mut runtime.heap, self.tree)?.rows.push(row);
                Ok(())
            }
        }
    }

    fn insert(
        &self,
        runtime: &mut Runtime,
        position: usize,
        row: Value,
    ) -> Result<(), RuntimeError> {
        match self.parent {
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
                let state = tree_state_mut(&mut runtime.heap, self.tree)?;
                let position = position.min(state.rows.len());
                state.rows.insert(position, row);
                Ok(())
            }
        }
    }

    fn remove(&self, runtime: &mut Runtime, position: usize) -> Result<Value, RuntimeError> {
        match self.parent {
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
                let state = tree_state_mut(&mut runtime.heap, self.tree)?;
                if position >= state.rows.len() {
                    return Err(index_range_error());
                }
                Ok(state.rows.remove(position))
            }
        }
    }

    fn replace(&self, runtime: &mut Runtime, rows: Vec<Value>) -> Result<(), RuntimeError> {
        match self.parent {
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
                tree_state_mut(&mut runtime.heap, self.tree)?.rows = rows;
                Ok(())
            }
        }
    }

    fn reindex(&self, runtime: &mut Runtime) -> Result<(), RuntimeError> {
        let count = self.len(&runtime.heap)?;
        for index in 0..count {
            let handle = match self.parent {
                Some(row_id) => row_state(&runtime.heap, row_id)?
                    .children
                    .get(index)
                    .copied(),
                None => tree_state(&runtime.heap, self.tree)?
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
}

fn tree_columns_tree_id(heap: &Heap, columns_id: ObjId) -> Result<ObjId, RuntimeError> {
    match heap.get(columns_id)? {
        HeapObject::TreeColumns(state) => Ok(state.tree),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась коллекция колонок дерева".to_string(),
        )),
    }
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
    let tree_id = tree_columns_tree_id(&runtime.heap, id)?;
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
        (
            state.name.clone(),
            state.type_desc,
            state.width,
            state.owner,
        )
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
        return Ok(Some(ensure_rows_collection(runtime, tree_id, Some(id))?));
    }
    if names_equal(name, "родитель") {
        let parent = row_state(&runtime.heap, id)?.parent;
        return Ok(Some(parent.map(Value::obj).unwrap_or(Value::undefined())));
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
    let tree_id = tree_columns_tree_id(&runtime.heap, columns_id)?;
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
    let collection = RowCollection::from_rows_id(&runtime.heap, rows_id)?;
    let rows = collection.rows(&runtime.heap)?;
    let position = parse_index_arg(&runtime.heap, index)?;
    if position < 0 || position as u128 >= rows.len() as u128 {
        return Err(index_range_error());
    }
    Ok(rows[position as usize])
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
    tabular::parse_sort_spec_with(text, |name| {
        find_tree_column_index(&runtime.heap, tree_id, name)
    })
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
            let rows = RowCollection {
                tree: tree_id,
                parent,
            }
            .rows(&runtime.heap)?;
            if rows.get(index).copied() == Some(arg) {
                Ok(index)
            } else {
                Err(RuntimeError::Bsl(NOT_IN_TREE_ROWS_MESSAGE.to_string()))
            }
        }
        ValueTag::Int | ValueTag::Decimal | ValueTag::Str => {
            let position = parse_index_arg(&runtime.heap, arg)?;
            let len = RowCollection {
                tree: tree_id,
                parent,
            }
            .len(&runtime.heap)?;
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
    let rows = RowCollection {
        tree: tree_id,
        parent,
    }
    .rows(&runtime.heap)?;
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
    let rows = RowCollection {
        tree: tree_id,
        parent,
    }
    .rows(&runtime.heap)?;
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
    let collection = RowCollection {
        tree: tree_id,
        parent,
    };
    let rows = collection.rows(&runtime.heap)?.to_vec();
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
        keyed.sort_by(|left, right| tabular::compare_sort_key_lists(&left.1, &right.1, keys));
        let sorted: Vec<Value> = keyed.into_iter().map(|(handle, _)| handle).collect();
        collection.replace(runtime, sorted)?;
        collection.reindex(runtime)?;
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
    let rows = RowCollection {
        tree: tree_id,
        parent,
    }
    .rows(heap)?;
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
        let source_id = source_handle.as_obj().ok_or(RuntimeError::InvalidHandle)?;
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
    let args = args.as_ref();
    let tree_id = tree_columns_tree_id(&runtime.heap, columns_id)?;
    match crate::ops::lower_name(name).as_str() {
        "добавить" => tree_columns_cmd_add(runtime, tree_id, name, args),
        "вставить" => tree_columns_cmd_insert(runtime, tree_id, name, args),
        "удалить" => tree_columns_cmd_delete(runtime, tree_id, name, args),
        "сдвинуть" => tree_columns_cmd_shift(runtime, tree_id, name, args),
        "найти" => tree_columns_cmd_find(runtime, tree_id, name, args),
        "индекс" => tree_columns_cmd_index(runtime, tree_id, name, args),
        "получить" => tree_columns_cmd_get(runtime, tree_id, name, args),
        "количество" => tree_columns_cmd_count(runtime, tree_id, args),
        "очистить" => tree_columns_cmd_clear(runtime, tree_id, args),
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn for_each_tree_row_values_mut(
    runtime: &mut Runtime,
    tree_id: ObjId,
    mut update: impl FnMut(&mut Vec<Value>),
) -> Result<(), RuntimeError> {
    let row_ids = collect_row_ids(&mut runtime.heap, tree_id)?;
    for row_id in row_ids {
        if let HeapObject::TreeRow(state) = runtime.heap.get_mut(row_id)? {
            update(&mut state.values);
        }
    }
    Ok(())
}

fn tree_columns_cmd_add(
    runtime: &mut Runtime,
    tree_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(tabular::insufficient_arguments_error(name));
    }
    if args.len() > 2 {
        return Err(tabular::too_many_arguments_error());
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
    let column = alloc_tree_column(runtime, tree_id, &column_name, type_desc, 0);
    for_each_tree_row_values_mut(runtime, tree_id, |values| values.push(default))?;
    {
        let state = tree_state_mut(&mut runtime.heap, tree_id)?;
        state.columns.push(column);
        state.column_name_cache.borrow_mut().take();
    }
    Ok(column)
}

fn tree_columns_cmd_insert(
    runtime: &mut Runtime,
    tree_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() < 2 {
        return Err(tabular::insufficient_arguments_error(name));
    }
    if args.len() > 3 {
        return Err(tabular::too_many_arguments_error());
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
    let column = alloc_tree_column(runtime, tree_id, &column_name, type_desc, 0);
    let position = {
        let state = tree_state_mut(&mut runtime.heap, tree_id)?;
        let position = (raw_index as usize).min(state.columns.len());
        state.columns.insert(position, column);
        state.column_name_cache.borrow_mut().take();
        position
    };
    for_each_tree_row_values_mut(runtime, tree_id, |values| {
        let position = position.min(values.len());
        values.insert(position, default);
    })?;
    Ok(column)
}

fn tree_columns_cmd_delete(
    runtime: &mut Runtime,
    tree_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(tabular::insufficient_arguments_error(name));
    }
    let position = resolve_tree_column_spec(runtime, tree_id, args[0])?;
    let _removed_column = tree_column_handles(&runtime.heap, tree_id)?
        .get(position)
        .copied()
        .ok_or_else(index_range_error)?;
    {
        let state = tree_state_mut(&mut runtime.heap, tree_id)?;
        state.columns.remove(position);
        state.column_name_cache.borrow_mut().take();
    }
    for_each_tree_row_values_mut(runtime, tree_id, |values| {
        if position < values.len() {
            values.remove(position);
        }
    })?;
    Ok(Value::undefined())
}

fn tree_columns_cmd_shift(
    runtime: &mut Runtime,
    tree_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 2 {
        return Err(tabular::insufficient_arguments_error(name));
    }
    let source = resolve_tree_column_spec(runtime, tree_id, args[0])? as i64;
    let offset = parse_index_arg(&runtime.heap, args[1])?;
    let len = tree_state(&runtime.heap, tree_id)?.columns.len() as i64;
    if len == 0 {
        return Err(RuntimeError::Bsl(BAD_MOVE_MESSAGE.to_string()));
    }
    let target = (source as i128 + offset as i128).rem_euclid(len as i128) as usize;
    let source = source as usize;
    {
        let state = tree_state_mut(&mut runtime.heap, tree_id)?;
        let column = state.columns.remove(source);
        state.columns.insert(target, column);
        state.column_name_cache.borrow_mut().take();
    }
    for_each_tree_row_values_mut(runtime, tree_id, |values| {
        if source < values.len() {
            let value = values.remove(source);
            let target_position = target.min(values.len());
            values.insert(target_position, value);
        }
    })?;
    Ok(Value::undefined())
}

fn tree_columns_cmd_find(
    runtime: &mut Runtime,
    tree_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(tabular::insufficient_arguments_error(name));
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

fn tree_columns_cmd_index(
    runtime: &mut Runtime,
    tree_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(tabular::insufficient_arguments_error(name));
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

fn tree_columns_cmd_get(
    runtime: &mut Runtime,
    tree_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(tabular::insufficient_arguments_error(name));
    }
    let position = parse_strict_index(&runtime.heap, args[0])?;
    let columns = tree_column_handles(&runtime.heap, tree_id)?;
    if position < 0 || position as u128 >= columns.len() as u128 {
        return Err(index_range_error());
    }
    Ok(columns[position as usize])
}

fn tree_columns_cmd_count(
    runtime: &mut Runtime,
    tree_id: ObjId,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(tabular::too_many_arguments_error());
    }
    Ok(Value::int(
        tree_column_handles(&runtime.heap, tree_id)?.len() as i64,
    ))
}

fn tree_columns_cmd_clear(
    runtime: &mut Runtime,
    tree_id: ObjId,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(tabular::too_many_arguments_error());
    }
    {
        let state = tree_state_mut(&mut runtime.heap, tree_id)?;
        state.columns.clear();
        state.column_name_cache.borrow_mut().take();
    }
    for_each_tree_row_values_mut(runtime, tree_id, |values| values.clear())?;
    Ok(Value::undefined())
}

pub(crate) fn call_tree_rows_method(
    runtime: &mut Runtime,
    rows_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args_cow(args)?;
    let args = args.as_ref();
    let collection = RowCollection::from_rows_id(&runtime.heap, rows_id)?;
    match crate::ops::lower_name(name).as_str() {
        "добавить" => tree_rows_cmd_add(runtime, collection, name, args),
        "вставить" => tree_rows_cmd_insert(runtime, collection, name, args),
        "удалить" => tree_rows_cmd_delete(runtime, collection, name, args),
        "сдвинуть" => tree_rows_cmd_shift(runtime, collection, name, args),
        "индекс" => tree_rows_cmd_index(runtime, collection, name, args),
        "получить" => tree_rows_cmd_get(runtime, rows_id, name, args),
        "количество" => tree_rows_cmd_count(runtime, collection, args),
        "очистить" => tree_rows_cmd_clear(runtime, collection, args),
        "выгрузитьколонку" => {
            tree_rows_cmd_unload_column(runtime, collection, name, args)
        }
        "загрузитьколонку" => {
            tree_rows_cmd_load_column(runtime, collection, name, args)
        }
        "найти" => tree_rows_cmd_find(runtime, collection, name, args),
        "найтистроки" => tree_rows_cmd_find_rows(runtime, collection, name, args),
        "сортировать" => tree_rows_cmd_sort(runtime, collection, name, args),
        "итог" => tree_rows_cmd_total(runtime, collection, name, args),
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn tree_rows_cmd_add(
    runtime: &mut Runtime,
    collection: RowCollection,
    _name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(tabular::too_many_arguments_error());
    }
    let values = default_values_for_tree(runtime, collection.tree)?;
    let position = collection.len(&runtime.heap)?;
    let row = alloc_tree_row(
        runtime,
        collection.tree,
        collection.parent,
        position,
        values,
    )?;
    collection.push(runtime, row)?;
    Ok(row)
}

fn tree_rows_cmd_insert(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(tabular::insufficient_arguments_error(name));
    }
    if args.len() > 1 {
        return Err(tabular::too_many_arguments_error());
    }
    let raw_index = parse_index_arg(&runtime.heap, args[0])?;
    if raw_index < 0 {
        return Err(index_range_error());
    }
    let values = default_values_for_tree(runtime, collection.tree)?;
    let row_count = collection.len(&runtime.heap)?;
    let position = (raw_index as usize).min(row_count);
    let row = alloc_tree_row(
        runtime,
        collection.tree,
        collection.parent,
        position,
        values,
    )?;
    collection.insert(runtime, position, row)?;
    collection.reindex(runtime)?;
    Ok(row)
}

fn tree_rows_cmd_delete(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(tabular::insufficient_arguments_error(name));
    }
    let position = resolve_rows_position(runtime, collection.tree, collection.parent, args[0])?;
    collection.remove(runtime, position)?;
    collection.reindex(runtime)?;
    Ok(Value::undefined())
}

fn tree_rows_cmd_shift(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 2 {
        return Err(tabular::insufficient_arguments_error(name));
    }
    let source =
        resolve_rows_position(runtime, collection.tree, collection.parent, args[0])? as i64;
    let offset = parse_index_arg(&runtime.heap, args[1])?;
    let len = collection.len(&runtime.heap)? as i64;
    if len == 0 {
        return Err(RuntimeError::Bsl(BAD_MOVE_MESSAGE.to_string()));
    }
    let target = (source as i128 + offset as i128).rem_euclid(len as i128) as usize;
    let row = collection.remove(runtime, source as usize)?;
    collection.insert(runtime, target, row)?;
    collection.reindex(runtime)?;
    Ok(Value::undefined())
}

fn tree_rows_cmd_index(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(tabular::insufficient_arguments_error(name));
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
            if row_tree != collection.tree || row_parent != collection.parent {
                return Ok(Value::int(-1));
            }
            let rows = collection.rows(&runtime.heap)?;
            if rows.get(row_index).copied() == Some(args[0]) {
                Ok(Value::int(row_index as i64))
            } else {
                Ok(Value::int(-1))
            }
        }
        _ => Err(invalid_argument_type_error()),
    }
}

fn tree_rows_cmd_get(
    runtime: &mut Runtime,
    rows_id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(tabular::insufficient_arguments_error(name));
    }
    tree_rows_index_get(runtime, rows_id, args[0])
}

fn tree_rows_cmd_count(
    runtime: &mut Runtime,
    collection: RowCollection,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(tabular::too_many_arguments_error());
    }
    Ok(Value::int(collection.len(&runtime.heap)? as i64))
}

fn tree_rows_cmd_clear(
    runtime: &mut Runtime,
    collection: RowCollection,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(tabular::too_many_arguments_error());
    }
    collection.replace(runtime, Vec::new())?;
    Ok(Value::undefined())
}

fn tree_rows_cmd_unload_column(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 1 {
        return Err(tabular::insufficient_arguments_error(name));
    }
    let column_index = resolve_tree_column_spec(runtime, collection.tree, args[0])?;
    let rows = collection.rows(&runtime.heap)?.to_vec();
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

fn tree_rows_cmd_load_column(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() != 2 {
        return Err(tabular::insufficient_arguments_error(name));
    }
    let column_index = resolve_tree_column_spec(runtime, collection.tree, args[1])?;
    let items = tabular::array_items_from_value(runtime, args[0])?;
    let rows = collection.rows(&runtime.heap)?.to_vec();
    if items.len() != rows.len() {
        return Err(RuntimeError::Bsl(
            "Количество значений не совпадает с количеством строк дерева".to_string(),
        ));
    }
    let type_desc = column_type_desc_at(&runtime.heap, collection.tree, column_index)?;
    let values = tabular::coerce_column_values(runtime, type_desc, items)?;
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

fn tree_rows_cmd_find(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(tabular::insufficient_arguments_error(name));
    }
    if args.len() > 3 {
        return Err(tabular::too_many_arguments_error());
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
        Some(arg) => Some(resolve_tree_column_spec(runtime, collection.tree, arg)?),
    };
    let recursive = parse_bool_optional(runtime, args.get(2).copied())?;
    let found = find_row_recursive(
        runtime,
        collection.tree,
        collection.parent,
        needle,
        column_filter,
        recursive,
    )?;
    Ok(found.unwrap_or(Value::undefined()))
}

fn tree_rows_cmd_find_rows(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(tabular::insufficient_arguments_error(name));
    }
    if args.len() > 2 {
        return Err(tabular::too_many_arguments_error());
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
        let column_index = find_tree_column_index(&runtime.heap, collection.tree, &key)?
            .ok_or_else(|| missing_column_error(&key))?;
        filters.push((column_index, value));
    }
    let recursive = parse_bool_optional(runtime, args.get(1).copied())?;
    let mut out = Vec::new();
    collect_matching_rows(
        runtime,
        collection.tree,
        collection.parent,
        &filters,
        recursive,
        &mut out,
    )?;
    Ok(runtime.alloc_array(out))
}

fn tree_rows_cmd_sort(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(tabular::insufficient_arguments_error(name));
    }
    if args.len() > 2 {
        return Err(tabular::too_many_arguments_error());
    }
    if args[0].tag() != ValueTag::Str {
        return Err(invalid_argument_type_error());
    }
    let text = decode_string(&runtime.heap, args[0])?;
    let sort_keys = parse_sort_spec(runtime, collection.tree, &text)?;
    if sort_keys.is_empty() {
        return Ok(Value::undefined());
    }
    let recursive = parse_bool_optional(runtime, args.get(1).copied())?;
    sort_rows_recursive(
        runtime,
        collection.tree,
        collection.parent,
        &sort_keys,
        recursive,
    )?;
    Ok(Value::undefined())
}

fn tree_rows_cmd_total(
    runtime: &mut Runtime,
    collection: RowCollection,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(tabular::insufficient_arguments_error(name));
    }
    if args.len() > 2 {
        return Err(tabular::too_many_arguments_error());
    }
    let column_index = resolve_tree_column_spec(runtime, collection.tree, args[0])?;
    let type_desc = column_type_desc_at(&runtime.heap, collection.tree, column_index)?;
    let include_children = parse_bool_optional(runtime, args.get(1).copied())?;
    let mut values = Vec::new();
    collect_column_values(
        &runtime.heap,
        collection.tree,
        collection.parent,
        column_index,
        include_children,
        &mut values,
    )?;
    tabular::total_for_column(runtime, type_desc, &values)
}

pub(crate) fn tree_rows_items(
    runtime: &Runtime,
    rows_id: ObjId,
) -> Result<Vec<Value>, RuntimeError> {
    let collection = RowCollection::from_rows_id(&runtime.heap, rows_id)?;
    Ok(collection.rows(&runtime.heap)?.to_vec())
}

fn collect_rows_for_presentation(
    heap: &Heap,
    tree_id: ObjId,
    parent: Option<ObjId>,
    recursive: bool,
    out: &mut Vec<Value>,
) -> Result<(), RuntimeError> {
    let rows = RowCollection {
        tree: tree_id,
        parent,
    }
    .rows(heap)?;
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
    let collection = RowCollection::from_rows_id(&runtime.heap, rows_id)?;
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
