//! Event subscriptions for VM `ДобавитьОбработчик`/`УдалитьОбработчик` and
//! `ВызватьСобытие`.

use crate::error::RuntimeError;
use crate::heap::{Heap, HeapObject};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

fn bsl(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(message.into())
}

pub fn event_ref_parts(heap: &Heap, value: Value) -> Option<(Value, String)> {
    let id = value.as_obj()?;
    let HeapObject::Structure(fields) = heap.get(id).ok()? else {
        return None;
    };
    let mut source = None;
    let mut name = None;
    for (key, field) in fields {
        if ops::names_equal_ci(key, "Источник") {
            source = Some(*field);
        } else if ops::names_equal_ci(key, "Имя") {
            name = Some(*field);
        }
    }
    let source = source?;
    let name_value = name?;
    if name_value.tag() != ValueTag::Str {
        return None;
    }
    let name = ops::decode_string(heap, name_value).ok()?;
    Some((source, name))
}

fn handlers_match(heap: &Heap, left: Value, right: Value) -> bool {
    if left == right {
        return true;
    }
    let (Some(left_id), Some(right_id)) = (left.as_obj(), right.as_obj()) else {
        return false;
    };
    let (Ok(left_obj), Ok(right_obj)) = (heap.get(left_id), heap.get(right_id)) else {
        return false;
    };
    match (left_obj, right_obj) {
        (
            HeapObject::BoundMethod {
                receiver: left_recv,
                name: left_name,
            },
            HeapObject::BoundMethod {
                receiver: right_recv,
                name: right_name,
            },
        ) => {
            left_recv == right_recv && ops::names_equal_ci(left_name, right_name)
        }
        (HeapObject::Callable(left_call), HeapObject::Callable(right_call)) => {
            left_call == right_call
        }
        _ => ops::values_equal(heap, left, right).unwrap_or(false),
    }
}

pub fn add_handler(
    runtime: &mut Runtime,
    event_value: Value,
    handler: Value,
) -> Result<(), RuntimeError> {
    let Some((source, name)) = event_ref_parts(&runtime.heap, event_value) else {
        return Err(bsl("Ожидалась ссылка на событие"));
    };
    let Some(source_id) = source.as_obj() else {
        return Err(bsl("Источник события должен быть объектом"));
    };
    if handler.tag() != ValueTag::Obj {
        return Err(bsl("Обработчик события должен быть вызываемым значением"));
    }
    let is_callable = match runtime.heap.get(handler.as_obj().unwrap())? {
        HeapObject::BoundMethod { .. } | HeapObject::Callable(_) => true,
        _ => false,
    };
    if !is_callable {
        return Err(bsl("Обработчик события должен быть вызываемым значением"));
    }
    runtime
        .event_subscriptions
        .entry((source_id, ops::lower_name(&name).into_owned()))
        .or_default()
        .push(handler);
    Ok(())
}

pub fn remove_handler(
    runtime: &mut Runtime,
    event_value: Value,
    handler: Value,
) -> Result<(), RuntimeError> {
    let Some((source, name)) = event_ref_parts(&runtime.heap, event_value) else {
        return Err(bsl("Ожидалась ссылка на событие"));
    };
    let Some(source_id) = source.as_obj() else {
        return Err(bsl("Источник события должен быть объектом"));
    };
    let key = (source_id, ops::lower_name(&name).into_owned());
    if let Some(list) = runtime.event_subscriptions.get_mut(&key) {
        if let Some(position) = list
            .iter()
            .position(|candidate| handlers_match(&runtime.heap, *candidate, handler))
        {
            list.remove(position);
        }
        if list.is_empty() {
            runtime.event_subscriptions.remove(&key);
        }
    }
    Ok(())
}

pub fn handlers_for(
    runtime: &Runtime,
    source: Value,
    event_name: &str,
) -> Vec<Value> {
    let Some(source_id) = source.as_obj() else {
        return Vec::new();
    };
    runtime
        .event_subscriptions
        .get(&(source_id, ops::lower_name(event_name).into_owned()))
        .cloned()
        .unwrap_or_default()
}

pub fn event_roots(runtime: &Runtime) -> Vec<Value> {
    let mut roots = Vec::new();
    for handlers in runtime.event_subscriptions.values() {
        roots.extend(handlers.iter().copied());
    }
    roots
}
