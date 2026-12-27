use crate::error::RuntimeError;
use crate::filesystem;
use crate::heap::{
    BinaryDataState, DataWriterState, HeapObject, MemoryStreamInner, MemoryStreamState,
};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

pub(crate) const CLOSED_STREAM_MESSAGE: &str = "Ошибка обращения к закрытому потоку";
pub(crate) const READ_ONLY_STREAM_MESSAGE: &str =
    "Попытка записи в поток не поддерживающий запись";

fn closed_stream_error() -> RuntimeError {
    RuntimeError::Bsl(CLOSED_STREAM_MESSAGE.to_string())
}

fn read_only_stream_error() -> RuntimeError {
    RuntimeError::Bsl(READ_ONLY_STREAM_MESSAGE.to_string())
}

pub(crate) fn is_memory_stream_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "перейти"
            | "seek"
            | "размер"
            | "size"
            | "закрыть"
            | "close"
            | "получитьпотоктолькодлячтения"
            | "getreadonlystream"
    )
}

pub(crate) fn is_data_writer_method(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "записать" | "write")
}

pub(crate) fn new_memory_stream(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(RuntimeError::Bsl(
            "Слишком много фактических параметров для конструктора ПотокВПамяти".to_string(),
        ));
    }
    let state = MemoryStreamState {
        inner: std::rc::Rc::new(std::cell::RefCell::new(MemoryStreamInner {
            data: Vec::new(),
            pos: 0,
            closed: false,
        })),
        writable: true,
    };
    let id = runtime.heap.alloc(HeapObject::MemoryStream(state));
    Ok(Value::obj(id))
}

pub(crate) fn new_binary_data(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::Bsl(
            "Недостаточно фактических параметров: не указан путь файла".to_string(),
        ));
    }
    if args.len() > 1 {
        return Err(RuntimeError::Bsl(
            "Слишком много фактических параметров для конструктора ДвоичныеДанные".to_string(),
        ));
    }
    let arg = args[0];
    if arg.tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&runtime.heap, arg),
        });
    }
    let raw = ops::decode_string(&runtime.heap, arg)?;
    let data = filesystem::read_binary_file(&raw)?;
    let id = runtime.heap.alloc(HeapObject::BinaryData(BinaryDataState { data }));
    Ok(Value::obj(id))
}

fn memory_stream_from_value(
    runtime: &Runtime,
    value: Value,
) -> Result<MemoryStreamState, RuntimeError> {
    if value.tag() == ValueTag::Obj {
        if let Some(id) = value.as_obj() {
            if let Ok(HeapObject::MemoryStream(state)) = runtime.heap.get(id) {
                return Ok(state.clone());
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "ПотокВПамяти",
        actual: ops::type_name(&runtime.heap, value),
    })
}

pub(crate) fn new_data_writer(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::InsufficientArguments("ЗаписьДанных".to_string()));
    }
    if args.len() > 2 {
        return Err(RuntimeError::TypeMismatch {
            expected: "2 аргумента",
            actual: args.len().to_string(),
        });
    }
    let stream = memory_stream_from_value(runtime, args[0])?;
    if let Some(encoding) = args.get(1).copied() {
        match encoding.tag() {
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {}
            ValueTag::Str => {
                let _ = ops::decode_string(&runtime.heap, encoding)?;
            }
            ValueTag::Obj => match encoding.as_obj().map(|id| runtime.heap.get(id)) {
                Some(Ok(HeapObject::EnumValue { .. })) => {}
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&runtime.heap, encoding),
                    })
                }
            },
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&runtime.heap, encoding),
                })
            }
        }
    }
    let id = runtime
        .heap
        .alloc(HeapObject::DataWriter(DataWriterState { stream }));
    Ok(Value::obj(id))
}

fn memory_stream_state(runtime: &Runtime, id: ObjId) -> Result<MemoryStreamState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::MemoryStream(state) => Ok(state.clone()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ПотокВПамяти".to_string(),
        )),
    }
}

fn data_writer_state(runtime: &Runtime, id: ObjId) -> Result<DataWriterState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::DataWriter(state) => Ok(state.clone()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ЗаписьДанных".to_string(),
        )),
    }
}

fn expect_arg_count(name: &str, args: &[Value], expected: usize) -> Result<(), RuntimeError> {
    if args.len() < expected {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > expected {
        let expected_label = match expected {
            0 => "0 аргументов",
            1 => "1 аргумент",
            2 => "2 аргумента",
            _ => "аргументы",
        };
        return Err(RuntimeError::TypeMismatch {
            expected: expected_label,
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamPosition {
    Beginning,
    End,
    Current,
}

fn stream_position_from_value(
    runtime: &Runtime,
    value: Value,
) -> Result<StreamPosition, RuntimeError> {
    if value.tag() == ValueTag::Obj {
        if let Some(id) = value.as_obj() {
            if let Ok(HeapObject::EnumValue {
                enum_name,
                value_name,
            }) = runtime.heap.get(id)
            {
                if enum_name.eq_ignore_ascii_case("ПозицияВПотоке") {
                    return match value_name.to_lowercase().as_str() {
                        "начало" | "beginning" | "begin" => Ok(StreamPosition::Beginning),
                        "конец" | "end" => Ok(StreamPosition::End),
                        "текущая" | "current" => Ok(StreamPosition::Current),
                        _ => Err(RuntimeError::TypeMismatch {
                            expected: "ПозицияВПотоке",
                            actual: value_name.clone(),
                        }),
                    };
                }
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "ПозицияВПотоке",
        actual: ops::type_name(&runtime.heap, value),
    })
}

pub(crate) fn call_memory_stream_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let state = memory_stream_state(runtime, id)?;
    match name.to_lowercase().as_str() {
        "перейти" | "seek" => {
            expect_arg_count(name, &args, 2)?;
            let offset = ops::index_to_i64(&runtime.heap, args[0])?;
            let kind = stream_position_from_value(runtime, args[1])?;
            let mut inner = state.inner.borrow_mut();
            if inner.closed {
                return Err(closed_stream_error());
            }
            let base = match kind {
                StreamPosition::Beginning => 0i128,
                StreamPosition::End => inner.data.len() as i128,
                StreamPosition::Current => inner.pos as i128,
            };
            let target = base + i128::from(offset);
            if target < 0 {
                return Err(RuntimeError::Bsl("Недопустимая позиция в потоке".to_string()));
            }
            let target = usize::try_from(target)
                .map_err(|_| RuntimeError::Bsl("Недопустимая позиция в потоке".to_string()))?;
            inner.pos = target;
            Ok(Value::undefined())
        }
        "размер" | "size" => {
            expect_arg_count(name, &args, 0)?;
            let inner = state.inner.borrow();
            Ok(Value::int(inner.data.len() as i64))
        }
        "закрыть" | "close" => {
            expect_arg_count(name, &args, 0)?;
            state.inner.borrow_mut().closed = true;
            Ok(Value::undefined())
        }
        "получитьпотоктолькодлячтения" | "getreadonlystream" => {
            expect_arg_count(name, &args, 0)?;
            let view = MemoryStreamState {
                inner: state.inner.clone(),
                writable: false,
            };
            let view_id = runtime.heap.alloc(HeapObject::MemoryStream(view));
            Ok(Value::obj(view_id))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_data_writer_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let state = data_writer_state(runtime, id)?;
    match name.to_lowercase().as_str() {
        "записать" | "write" => {
            expect_arg_count(name, &args, 1)?;
            let data = match args[0].tag() {
                ValueTag::Obj => args[0]
                    .as_obj()
                    .and_then(|data_id| runtime.heap.get(data_id).ok())
                    .and_then(|object| match object {
                        HeapObject::BinaryData(state) => Some(state.data.clone()),
                        _ => None,
                    }),
                _ => None,
            };
            let Some(data) = data else {
                return Err(RuntimeError::TypeMismatch {
                    expected: "ДвоичныеДанные",
                    actual: ops::type_name(&runtime.heap, args[0]),
                });
            };
            write_bytes(&state.stream, &data)?;
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

/// Reads up to `limit` bytes (or all remaining bytes) from the shared stream
/// position, advancing the position past the returned bytes.
pub fn read_bytes(
    state: &MemoryStreamState,
    limit: Option<usize>,
) -> Result<Vec<u8>, RuntimeError> {
    let mut inner = state.inner.borrow_mut();
    if inner.closed {
        return Err(closed_stream_error());
    }
    let start = inner.pos.min(inner.data.len());
    let end = match limit {
        Some(limit) => start.saturating_add(limit).min(inner.data.len()),
        None => inner.data.len(),
    };
    let bytes = inner.data[start..end].to_vec();
    inner.pos = end;
    Ok(bytes)
}

pub(crate) fn write_bytes(state: &MemoryStreamState, bytes: &[u8]) -> Result<(), RuntimeError> {
    let mut inner = state.inner.borrow_mut();
    if inner.closed {
        return Err(closed_stream_error());
    }
    if !state.writable {
        return Err(read_only_stream_error());
    }
    let start = inner.pos;
    if start > inner.data.len() {
        inner.data.resize(start, 0);
    }
    let end = start
        .checked_add(bytes.len())
        .ok_or_else(|| RuntimeError::Bsl("Недопустимый размер данных потока".to_string()))?;
    if end > inner.data.len() {
        inner.data.resize(end, 0);
    }
    inner.data[start..end].copy_from_slice(bytes);
    inner.pos = end;
    Ok(())
}

/// Returns whether the shared stream state has been closed.
pub fn is_closed(state: &MemoryStreamState) -> bool {
    state.inner.borrow().closed
}

/// Returns the byte length of the shared stream data buffer.
pub fn size(state: &MemoryStreamState) -> usize {
    state.inner.borrow().data.len()
}
