use std::io::{Read, Seek, SeekFrom, Write};

use crate::args::string_arg;
use crate::error::RuntimeError;
use crate::filesystem;
use crate::heap::{
    BinaryDataState, DataReaderState, DataWriterState, FileStreamState, HeapObject,
    MemoryStreamInner, MemoryStreamState, SharedFileHandle, TextEncoding, TextReaderSource,
    TextReaderState, TextWriterState, TextWriterTarget,
};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

pub(crate) const CLOSED_STREAM_MESSAGE: &str = "Ошибка обращения к закрытому потоку";
pub(crate) const READ_ONLY_STREAM_MESSAGE: &str = "Попытка записи в поток не поддерживающий запись";

fn closed_stream_error() -> RuntimeError {
    RuntimeError::Bsl(CLOSED_STREAM_MESSAGE.to_string())
}

fn read_only_stream_error() -> RuntimeError {
    RuntimeError::Bsl(READ_ONLY_STREAM_MESSAGE.to_string())
}

pub(crate) fn is_memory_stream_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "перейти"
            | "seek"
            | "размер"
            | "size"
            | "закрыть"
            | "close"
            | "получитьпотоктолькодлячтения"
            | "getreadonlystream"
            | "записать"
            | "write"
            | "прочитать"
            | "read"
            | "закрытьиполучитьдвоичныеданные"
            | "установитьразмер"
            | "скопироватьв"
            | "копироватьв"
            | "текущаяпозиция"
            | "currentposition"
    )
}

pub(crate) fn is_file_stream_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "перейти"
            | "seek"
            | "размер"
            | "size"
            | "закрыть"
            | "close"
            | "записать"
            | "write"
            | "прочитать"
            | "read"
            | "закрытьиполучитьдвоичныеданные"
            | "текущаяпозиция"
            | "currentposition"
    )
}

pub(crate) fn is_data_reader_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "прочитатьбайт"
            | "readbyte"
            | "прочитатьстроку"
            | "readline"
            | "прочитатьсимволы"
            | "readchars"
            | "пропустить"
            | "skip"
            | "закрыть"
            | "close"
    )
}

pub(crate) fn is_file_streams_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "открыть" | "open" | "создать" | "create"
    )
}

pub(crate) fn is_data_writer_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "записать"
            | "write"
            | "записатьсимволы"
            | "writechars"
            | "записатьстроку"
            | "writeline"
            | "закрыть"
            | "close"
    )
}

pub(crate) fn is_binary_data_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "размер" | "size" | "записать" | "write" | "открытьпотокдлячтения" | "openreadstream"
    )
}

pub(crate) fn call_builtin(
    runtime: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Option<Result<Value, RuntimeError>> {
    match name {
        "base64строка" | "base64string" => Some(base64_string_builtin(runtime, args)),
        "base64значение" | "base64value" => Some(base64_value_builtin(runtime, args)),
        "получитьдвоичныеданныеизстроки" | "getbinarydatafromstring" => {
            Some(binary_data_from_string_builtin(runtime, name, args))
        }
        "получитьстрокуиздвоичныхданных" | "getstringfrombinarydata" => {
            Some(string_from_binary_data_builtin(runtime, name, args))
        }
        _ => crate::binary_buffer::call_builtin(runtime, name, args),
    }
}

fn base64_string_builtin(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    expect_exact_arg_count("Base64Строка", args, 1)?;
    let encoded = crate::encoding::base64_encode(binary_data_slice(runtime, args[0])?);
    Ok(runtime.alloc_string(&encoded))
}

fn base64_value_builtin(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    expect_exact_arg_count("Base64Значение", args, 1)?;
    let text = string_arg(&runtime.heap, args[0])?;
    let data = crate::encoding::base64_decode(&text)?;
    let id = runtime
        .heap
        .alloc(HeapObject::BinaryData(BinaryDataState { data }));
    Ok(Value::obj(id))
}

pub(crate) fn new_memory_stream(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    expect_arg_range("ПотокВПамяти", args, 0, 1)?;
    let mut data = Vec::new();
    if let Some(arg) = args.first().copied() {
        match arg.tag() {
            ValueTag::Int | ValueTag::Decimal => {
                let capacity = ops::index_to_i64(&runtime.heap, arg)?;
                if capacity < 0 {
                    return Err(RuntimeError::Bsl("Недопустимый размер потока".into()));
                }
                data.reserve(capacity as usize);
            }
            ValueTag::Obj => {
                if let Some(id) = arg.as_obj() {
                    match runtime.heap.get(id)? {
                        HeapObject::BinaryBuffer(_) => {
                            data = crate::binary_buffer::value_bytes(runtime, arg)?;
                        }
                        HeapObject::BinaryData(state) => data = state.data.clone(),
                        _ => {
                            return Err(RuntimeError::TypeMismatch {
                                expected: "БуферДвоичныхДанных",
                                actual: ops::type_name(&runtime.heap, arg),
                            })
                        }
                    }
                }
            }
            ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted => {}
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "БуферДвоичныхДанных",
                    actual: ops::type_name(&runtime.heap, arg),
                })
            }
        }
    }
    let state = MemoryStreamState {
        inner: std::rc::Rc::new(std::cell::RefCell::new(MemoryStreamInner {
            data,
            pos: 0,
            closed: false,
        })),
        writable: true,
    };
    let id = runtime.heap.alloc(HeapObject::MemoryStream(state));
    Ok(Value::obj(id))
}

pub(crate) fn new_binary_data(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    expect_arg_range("ДвоичныеДанные", args, 1, 1)?;
    let raw = string_arg(&runtime.heap, args[0])?;
    let data = filesystem::read_binary_file(&raw)?;
    let id = runtime
        .heap
        .alloc(HeapObject::BinaryData(BinaryDataState { data }));
    Ok(Value::obj(id))
}

fn binary_data_slice<'a>(runtime: &'a Runtime, value: Value) -> Result<&'a [u8], RuntimeError> {
    if value.tag() == ValueTag::Obj {
        if let Some(id) = value.as_obj() {
            if let Ok(HeapObject::BinaryData(state)) = runtime.heap.get(id) {
                return Ok(state.data.as_slice());
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "ДвоичныеДанные",
        actual: ops::type_name(&runtime.heap, value),
    })
}

fn binary_data_slice_by_id<'a>(runtime: &'a Runtime, id: ObjId) -> Result<&'a [u8], RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::BinaryData(state) => Ok(state.data.as_slice()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ДвоичныеДанные".to_string(),
        )),
    }
}

pub(crate) fn call_binary_data_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "размер" | "size" => {
            expect_exact_arg_count(name, &args, 0)?;
            let length = match runtime.heap.get(id)? {
                HeapObject::BinaryData(state) => state.data.len(),
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался объект ДвоичныеДанные".to_string(),
                    ))
                }
            };
            Ok(Value::int(i64::try_from(length).unwrap_or(i64::MAX)))
        }
        "записать" | "write" => {
            expect_exact_arg_count(name, &args, 1)?;
            let path = path_value(runtime, args[0])?;
            let data = binary_data_slice_by_id(runtime, id)?;
            filesystem::write_binary_file(&path, data)?;
            Ok(Value::undefined())
        }
        "открытьпотокдлячтения" | "openreadstream" => {
            expect_exact_arg_count(name, &args, 0)?;
            let data = binary_data_slice_by_id(runtime, id)?.to_vec();
            let state = MemoryStreamState {
                inner: std::rc::Rc::new(std::cell::RefCell::new(MemoryStreamInner {
                    data,
                    pos: 0,
                    closed: false,
                })),
                writable: false,
            };
            let stream_id = runtime.heap.alloc(HeapObject::MemoryStream(state));
            Ok(Value::obj(stream_id))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn encoding_from_value(runtime: &Runtime, value: Value) -> Result<String, RuntimeError> {
    match value.tag() {
        ValueTag::Str => {
            let raw = string_arg(&runtime.heap, value)?;
            filesystem::text_encoding_info(&raw)
                .map(|(name, _)| name.to_string())
                .ok_or_else(|| RuntimeError::Bsl(format!("Недопустимая кодировка текста: {raw}")))
        }
        ValueTag::Obj => {
            if let Some(id) = value.as_obj() {
                if let Ok(HeapObject::EnumValue {
                    enum_name,
                    value_name,
                }) = runtime.heap.get(id)
                {
                    if enum_name.eq_ignore_ascii_case("КодировкаТекста") {
                        return filesystem::text_encoding_info(value_name)
                            .map(|(name, _)| name.to_string())
                            .ok_or_else(|| {
                                RuntimeError::Bsl(format!(
                                    "Недопустимая кодировка текста: {value_name}"
                                ))
                            });
                    }
                    return Err(RuntimeError::TypeMismatch {
                        expected: "КодировкаТекста или Строка",
                        actual: ops::type_name(&runtime.heap, value),
                    });
                }
            }
            Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&runtime.heap, value),
            })
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&runtime.heap, value),
        }),
    }
}

pub(crate) fn optional_text_encoding(
    runtime: &Runtime,
    value: Option<Value>,
) -> Result<Option<TextEncoding>, RuntimeError> {
    let Some(value) = value else {
        return Ok(None);
    };
    if matches!(
        value.tag(),
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
    ) {
        return Ok(None);
    }
    let name = encoding_from_value(runtime, value)?;
    filesystem::text_encoding_from_name(&name)
        .map(Some)
        .ok_or_else(|| RuntimeError::Bsl(format!("Недопустимая кодировка текста: {name}")))
}

pub(crate) fn parse_bom_flag(
    runtime: &Runtime,
    value: Option<Value>,
) -> Result<bool, RuntimeError> {
    let Some(value) = value else {
        return Ok(false);
    };
    match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => Ok(false),
        ValueTag::Bool => Ok(value.as_bool().unwrap_or(false)),
        ValueTag::Obj => {
            if let Some(id) = value.as_obj() {
                if let Ok(HeapObject::EnumValue {
                    enum_name,
                    value_name,
                }) = runtime.heap.get(id)
                {
                    if enum_name.eq_ignore_ascii_case("ИспользованиеByteOrderMark") {
                        return match crate::ops::lower_name(value_name).as_str() {
                            "использовать" | "use" => Ok(true),
                            "неиспользовать" | "donotuse" | "do not use" | "none" => {
                                Ok(false)
                            }
                            _ => Err(RuntimeError::TypeMismatch {
                                expected: "ИспользованиеByteOrderMark",
                                actual: value_name.clone(),
                            }),
                        };
                    }
                }
            }
            Err(RuntimeError::TypeMismatch {
                expected: "Булево или ИспользованиеByteOrderMark",
                actual: ops::type_name(&runtime.heap, value),
            })
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected: "Булево или ИспользованиеByteOrderMark",
            actual: ops::type_name(&runtime.heap, value),
        }),
    }
}

pub(crate) fn string_to_binary_bytes(
    text: &str,
    encoding: Option<TextEncoding>,
    add_bom: bool,
) -> Vec<u8> {
    filesystem::encode_binary_text(text, encoding.unwrap_or(TextEncoding::Utf8NoBom), add_bom)
}

pub(crate) fn binary_bytes_to_string(bytes: &[u8], encoding: Option<TextEncoding>) -> String {
    filesystem::decode_binary_text(bytes, encoding)
}

fn binary_data_from_string_builtin(
    runtime: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    expect_arg_range(name, args, 1, 3)?;
    let text = string_arg(&runtime.heap, args[0])?;
    let encoding = optional_text_encoding(runtime, args.get(1).copied())?;
    let add_bom = parse_bom_flag(runtime, args.get(2).copied())?;
    let data = string_to_binary_bytes(&text, encoding, add_bom);
    let id = runtime
        .heap
        .alloc(HeapObject::BinaryData(BinaryDataState { data }));
    Ok(Value::obj(id))
}

fn string_from_binary_data_builtin(
    runtime: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    expect_arg_range(name, args, 1, 2)?;
    let encoding = optional_text_encoding(runtime, args.get(1).copied())?;
    let text = binary_bytes_to_string(binary_data_slice(runtime, args[0])?, encoding);
    Ok(runtime.alloc_string(&text))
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

pub(crate) fn new_data_writer(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    expect_arg_range("ЗаписьДанных", args, 1, 2)?;
    let stream = memory_stream_from_value(runtime, args[0])?;
    let encoding = match args.get(1).copied() {
        None => None,
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            None
        }
        Some(value) => Some(encoding_from_value(runtime, value)?),
    };
    let id = runtime
        .heap
        .alloc(HeapObject::DataWriter(DataWriterState { stream, encoding }));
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

fn arg_count_label(required: usize, max: usize) -> &'static str {
    match (required, max) {
        (0, 0) => "0 аргументов",
        (1, 1) => "1 аргумент",
        (2, 2) => "2 аргумента",
        (1, 2) => "от 1 до 2 аргументов",
        _ => "аргументы",
    }
}

fn expect_arg_range(
    name: &str,
    args: &[Value],
    required: usize,
    max: usize,
) -> Result<(), RuntimeError> {
    if args.len() < required {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > max {
        return Err(RuntimeError::TypeMismatch {
            expected: arg_count_label(required, max),
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

fn expect_exact_arg_count(name: &str, args: &[Value], expected: usize) -> Result<(), RuntimeError> {
    expect_arg_range(name, args, expected, expected)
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
                    return match crate::ops::lower_name(value_name).as_str() {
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

pub(crate) fn memory_stream_get_property(
    runtime: &Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = match runtime.heap.get(id)? {
        HeapObject::MemoryStream(state) => state,
        _ => return Ok(None),
    };
    let inner = state.inner.borrow();
    match ops::lower_name(name).as_str() {
        "доступназапись" | "canwrite" => {
            Ok(Some(Value::bool(state.writable && !inner.closed)))
        }
        "доступноизменениепозиции" | "canseek" => {
            Ok(Some(Value::bool(!inner.closed)))
        }
        "доступночтение" | "canread" => Ok(Some(Value::bool(!inner.closed))),
        _ => Ok(None),
    }
}

pub(crate) fn file_stream_get_property(
    runtime: &Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = match runtime.heap.get(id)? {
        HeapObject::FileStream(state) => state,
        _ => return Ok(None),
    };
    match ops::lower_name(name).as_str() {
        "доступназапись" | "canwrite" => {
            Ok(Some(Value::bool(state.writable && !state.closed)))
        }
        "доступноизменениепозиции" | "canseek" => {
            Ok(Some(Value::bool(!state.closed)))
        }
        "доступночтение" | "canread" => {
            Ok(Some(Value::bool(state.readable && !state.closed)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn stream_value_bytes(
    runtime: &mut Runtime,
    value: Value,
    limit: Option<usize>,
) -> Result<Vec<u8>, RuntimeError> {
    if let Some(id) = value.as_obj() {
        match runtime.heap.get(id)? {
            HeapObject::MemoryStream(state) => return read_bytes(&state, limit),
            HeapObject::FileStream(state) => {
                if state.closed {
                    return Err(closed_stream_error());
                }
                if !state.readable {
                    return Err(RuntimeError::Bsl("Поток не поддерживает чтение".into()));
                }
                let mut file = state
                    .file
                    .as_ref()
                    .ok_or_else(closed_stream_error)?
                    .try_clone()
                    .map_err(|error| {
                        RuntimeError::Bsl(format!("Ошибка чтения файлового потока: {error}"))
                    })?;
                let mut buffer = Vec::new();
                match limit {
                    Some(limit) => {
                        let mut bytes = vec![0u8; limit];
                        let read = file.read(&mut bytes).map_err(|error| {
                            RuntimeError::Bsl(format!("Ошибка чтения файлового потока: {error}"))
                        })?;
                        buffer.extend_from_slice(&bytes[..read]);
                    }
                    None => {
                        file.read_to_end(&mut buffer).map_err(|error| {
                            RuntimeError::Bsl(format!("Ошибка чтения файлового потока: {error}"))
                        })?;
                    }
                }
                return Ok(buffer);
            }
            HeapObject::BinaryBuffer(_) => {
                return crate::binary_buffer::value_bytes(runtime, value);
            }
            HeapObject::BinaryData(state) => {
                let bytes = state.data.clone();
                let count = limit.unwrap_or(bytes.len()).min(bytes.len());
                return Ok(bytes[..count].to_vec());
            }
            _ => {}
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "Поток",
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
    match crate::ops::lower_name(name).as_str() {
        "перейти" | "seek" => {
            expect_arg_range(name, &args, 1, 2)?;
            let offset = ops::index_to_i64(&runtime.heap, args[0])?;
            let kind = match args.get(1).copied() {
                Some(value) => stream_position_from_value(runtime, value)?,
                None => StreamPosition::Beginning,
            };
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
                return Err(RuntimeError::Bsl(
                    "Недопустимая позиция в потоке".to_string(),
                ));
            }
            let target = usize::try_from(target)
                .map_err(|_| RuntimeError::Bsl("Недопустимая позиция в потоке".to_string()))?;
            inner.pos = target;
            Ok(Value::undefined())
        }
        "размер" | "size" => {
            expect_exact_arg_count(name, &args, 0)?;
            Ok(Value::int(size(&state)? as i64))
        }
        "текущаяпозиция" | "currentposition" => {
            expect_exact_arg_count(name, &args, 0)?;
            let inner = state.inner.borrow();
            if inner.closed {
                return Err(closed_stream_error());
            }
            Ok(Value::int(inner.pos as i64))
        }
        "закрыть" | "close" => {
            expect_exact_arg_count(name, &args, 0)?;
            state.inner.borrow_mut().closed = true;
            Ok(Value::undefined())
        }
        "получитьпотоктолькодлячтения" | "getreadonlystream" => {
            expect_exact_arg_count(name, &args, 0)?;
            // A view may be created for an already-closed shared stream; the
            // view inherits the closed state and all content operations on it
            // raise the same closed-stream error.
            let view = MemoryStreamState {
                inner: state.inner.clone(),
                writable: false,
            };
            let view_id = runtime.heap.alloc(HeapObject::MemoryStream(view));
            Ok(Value::obj(view_id))
        }
        "записать" | "write" => {
            expect_exact_arg_count(name, &args, 3)?;
            let bytes = crate::binary_buffer::read_buffer_slice(
                runtime,
                args[0],
                ops::index_to_i64(&runtime.heap, args[1])? as usize,
                ops::index_to_i64(&runtime.heap, args[2])? as usize,
            )?;
            write_bytes(&state, &bytes)?;
            Ok(Value::undefined())
        }
        "прочитать" | "read" => {
            expect_exact_arg_count(name, &args, 3)?;
            let offset = ops::index_to_i64(&runtime.heap, args[1])?;
            let length = ops::index_to_i64(&runtime.heap, args[2])?;
            if offset < 0 || length < 0 {
                return Err(RuntimeError::Bsl("Недопустимый диапазон чтения".into()));
            }
            let bytes = {
                let mut inner = state.inner.borrow_mut();
                if inner.closed {
                    return Err(closed_stream_error());
                }
                let start = inner.pos.min(inner.data.len());
                let end = start.saturating_add(length as usize).min(inner.data.len());
                let bytes = inner.data[start..end].to_vec();
                inner.pos = end;
                bytes
            };
            crate::binary_buffer::write_buffer_slice(runtime, args[0], offset as usize, &bytes)?;
            Ok(Value::int(bytes.len() as i64))
        }
        "закрытьиполучитьдвоичныеданные" => {
            expect_exact_arg_count(name, &args, 0)?;
            let mut inner = state.inner.borrow_mut();
            if inner.closed {
                return Err(closed_stream_error());
            }
            inner.closed = true;
            let data = inner.data.clone();
            Ok(Value::obj(
                runtime
                    .heap
                    .alloc(HeapObject::BinaryData(BinaryDataState { data })),
            ))
        }
        "установитьразмер" => {
            expect_exact_arg_count(name, &args, 1)?;
            if !state.writable {
                return Err(read_only_stream_error());
            }
            let size = ops::index_to_i64(&runtime.heap, args[0])?;
            if size < 0 {
                return Err(RuntimeError::Bsl("Недопустимый размер потока".into()));
            }
            let mut inner = state.inner.borrow_mut();
            if inner.closed {
                return Err(closed_stream_error());
            }
            inner.data.resize(size as usize, 0);
            if inner.pos > inner.data.len() {
                inner.pos = inner.data.len();
            }
            Ok(Value::undefined())
        }
        "скопироватьв" | "копироватьв" => {
            expect_exact_arg_count(name, &args, 1)?;
            let target = args[0];
            let bytes = read_bytes(&state, None)?;
            if let Some(target_id) = target.as_obj() {
                match runtime.heap.get(target_id)? {
                    HeapObject::MemoryStream(target_state) => {
                        write_bytes(&target_state, &bytes)?;
                        return Ok(Value::undefined());
                    }
                    HeapObject::FileStream(_) => {
                        if bytes.is_empty() {
                            return Ok(Value::undefined());
                        }
                        let mut file = match runtime.heap.get_mut(target_id)? {
                            HeapObject::FileStream(state) => {
                                if state.closed {
                                    return Err(closed_stream_error());
                                }
                                if !state.writable {
                                    return Err(RuntimeError::Bsl(
                                        "Поток не поддерживает запись".into(),
                                    ));
                                }
                                state
                                    .file
                                    .as_ref()
                                    .ok_or_else(closed_stream_error)?
                                    .try_clone()
                                    .map_err(|error| {
                                        RuntimeError::Bsl(format!(
                                            "Ошибка записи файлового потока: {error}"
                                        ))
                                    })?
                            }
                            _ => unreachable!(),
                        };
                        file.write_all(&bytes).map_err(|error| {
                            RuntimeError::Bsl(format!("Ошибка записи файлового потока: {error}"))
                        })?;
                        if let HeapObject::FileStream(state) = runtime.heap.get_mut(target_id)? {
                            if let Some(file) = state.file.as_mut() {
                                let _ = file.seek(SeekFrom::Current(bytes.len() as i64));
                            }
                        }
                        return Ok(Value::undefined());
                    }
                    _ => {}
                }
            }
            Err(RuntimeError::TypeMismatch {
                expected: "Поток",
                actual: ops::type_name(&runtime.heap, target),
            })
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn data_writer_text_encoding(
    runtime: &Runtime,
    default_encoding: Option<&str>,
    argument: Option<Value>,
) -> Result<TextEncoding, RuntimeError> {
    if let Some(value) = argument {
        if !matches!(
            value.tag(),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
        ) {
            let parsed = optional_text_encoding(runtime, Some(value))?;
            return parsed
                .ok_or_else(|| RuntimeError::Bsl("Недопустимая кодировка текста".to_string()));
        }
    }
    match default_encoding {
        None => Ok(TextEncoding::Utf8NoBom),
        Some(name) => filesystem::text_encoding_from_name(name)
            .ok_or_else(|| RuntimeError::Bsl(format!("Недопустимая кодировка текста: {name}"))),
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
    match crate::ops::lower_name(name).as_str() {
        "записать" | "write" => {
            expect_exact_arg_count(name, &args, 1)?;
            let data = binary_data_slice(runtime, args[0])?;
            write_bytes(&state.stream, data)?;
            Ok(Value::undefined())
        }
        "записатьсимволы" | "writechars" => {
            expect_arg_range(name, &args, 1, 2)?;
            let text = string_arg(&runtime.heap, args[0])?;
            let encoding = data_writer_text_encoding(
                runtime,
                state.encoding.as_deref(),
                args.get(1).copied(),
            )?;
            let bytes = filesystem::encode_text(&text, encoding);
            write_bytes(&state.stream, &bytes)?;
            Ok(Value::undefined())
        }
        "записатьстроку" | "writeline" => {
            expect_arg_range(name, &args, 1, 3)?;
            let text = string_arg(&runtime.heap, args[0])?;
            let encoding = data_writer_text_encoding(
                runtime,
                state.encoding.as_deref(),
                args.get(1).copied(),
            )?;
            let splitter = match args.get(2).copied() {
                None => "\r\n".to_string(),
                Some(value)
                    if matches!(
                        value.tag(),
                        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                    ) =>
                {
                    "\r\n".to_string()
                }
                Some(value) => string_arg(&runtime.heap, value)?,
            };
            let mut bytes = filesystem::encode_text(&text, encoding);
            bytes.extend_from_slice(&filesystem::encode_text(&splitter, encoding));
            write_bytes(&state.stream, &bytes)?;
            Ok(Value::undefined())
        }
        "закрыть" | "close" => {
            expect_exact_arg_count(name, &args, 0)?;
            // The writer uses the shared underlying stream directly and leaves
            // it open; closing is idempotent and preserves the stream position.
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

/// Reads up to `limit` bytes (or all remaining bytes) from the shared stream
/// position, advancing the position past the returned bytes.
///
/// A position past the end yields an empty result and remains unchanged; a
/// position exactly at the end remains at the end.
pub fn read_bytes(
    state: &MemoryStreamState,
    limit: Option<usize>,
) -> Result<Vec<u8>, RuntimeError> {
    let mut inner = state.inner.borrow_mut();
    if inner.closed {
        return Err(closed_stream_error());
    }
    if inner.pos > inner.data.len() {
        return Ok(Vec::new());
    }
    let start = inner.pos;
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

/// Returns the byte length of the shared stream data buffer. Reading the size
/// of a closed stream raises the closed-stream error.
pub fn size(state: &MemoryStreamState) -> Result<usize, RuntimeError> {
    let inner = state.inner.borrow();
    if inner.closed {
        return Err(closed_stream_error());
    }
    Ok(inner.data.len())
}

fn enum_value_of(runtime: &Runtime, value: Value, expected: &str) -> Option<String> {
    if let Some(id) = value.as_obj() {
        if let Ok(HeapObject::EnumValue {
            enum_name,
            value_name,
        }) = runtime.heap.get(id)
        {
            if enum_name.eq_ignore_ascii_case(expected) {
                return Some(ops::lower_name(value_name).into_owned());
            }
        }
    }
    None
}

fn path_value(runtime: &Runtime, value: Value) -> Result<String, RuntimeError> {
    match value.tag() {
        ValueTag::Str => ops::decode_string(&runtime.heap, value),
        ValueTag::Obj => {
            if let Some(id) = value.as_obj() {
                if let Ok(HeapObject::File(state)) = runtime.heap.get(id) {
                    return Ok(state.source.clone());
                }
            }
            Err(RuntimeError::TypeMismatch {
                expected: "Строка или Файл",
                actual: ops::type_name(&runtime.heap, value),
            })
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected: "Строка или Файл",
            actual: ops::type_name(&runtime.heap, value),
        }),
    }
}

fn open_file_stream_value(
    runtime: &mut Runtime,
    path: String,
    mode: &str,
    access: &str,
    _buffer_size: Option<usize>,
) -> Result<Value, RuntimeError> {
    let want_read = access != "запись";
    let want_write = access != "чтение";
    let mut options = std::fs::OpenOptions::new();
    match mode {
        "создать" => {
            options.create(true).truncate(true).write(true);
            if want_read {
                options.read(true);
            }
        }
        "открытьилисоздать" => {
            options.create(true).write(want_write);
            if want_read {
                options.read(true);
            }
        }
        "обрезать" => {
            options.truncate(true).write(true);
            if want_read {
                options.read(true);
            }
        }
        _ => {
            if want_write {
                options.read(true).write(true);
            } else {
                options.read(true);
            }
        }
    }
    let file = options
        .open(filesystem::os_path(&path))
        .or_else(|_| {
            if access == "чтениеизапись" || mode == "открыть" {
                std::fs::OpenOptions::new()
                    .read(true)
                    .open(filesystem::os_path(&path))
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "open failed",
                ))
            }
        })
        .map_err(|error| RuntimeError::Bsl(format!("Ошибка открытия файла '{path}': {error}")))?;
    let writable = want_write;
    let state = FileStreamState {
        path,
        file: Some(file),
        readable: want_read,
        writable,
        closed: false,
    };
    let id = runtime.heap.alloc(HeapObject::FileStream(state));
    Ok(Value::obj(id))
}

pub(crate) fn new_file_stream(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    expect_arg_range("ФайловыйПоток", args, 1, 4)?;
    let path = path_value(runtime, args[0])?;
    let mut mode = "открыть".to_string();
    let mut access = "чтениеизапись".to_string();
    let mut buffer_size = None;
    for arg in args.iter().skip(1).copied() {
        if let Some(value) = enum_value_of(runtime, arg, "РежимОткрытияФайла") {
            mode = value;
        } else if let Some(value) = enum_value_of(runtime, arg, "ДоступКФайлу") {
            access = value;
        } else if matches!(arg.tag(), ValueTag::Int | ValueTag::Decimal) {
            buffer_size = Some(ops::index_to_i64(&runtime.heap, arg)?.max(0) as usize);
        }
    }
    open_file_stream_value(runtime, path, &mode, &access, buffer_size)
}

pub(crate) fn new_file_streams_object(runtime: &mut Runtime) -> Value {
    let id = runtime.heap.alloc(HeapObject::FileStreams);
    Value::obj(id)
}

pub(crate) fn call_file_streams_method(
    runtime: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    match ops::lower_name(name).as_str() {
        "создать" | "create" => {
            expect_arg_range(name, &args, 1, 2)?;
            let path = path_value(runtime, args[0])?;
            open_file_stream_value(runtime, path, "создать", "чтениеизапись", None)
        }
        "открыть" | "open" => {
            expect_arg_range(name, &args, 2, 4)?;
            let mut mode = "открыть".to_string();
            let mut access = "чтениеизапись".to_string();
            let mut path = None;
            let mut buffer_size = None;
            for arg in args.iter().copied() {
                if let Some(value) = enum_value_of(runtime, arg, "РежимОткрытияФайла")
                {
                    mode = value;
                } else if let Some(value) = enum_value_of(runtime, arg, "ДоступКФайлу")
                {
                    access = value;
                } else if arg.tag() == ValueTag::Str || arg.tag() == ValueTag::Obj {
                    if path.is_none() {
                        path = path_value(runtime, arg).ok();
                    }
                } else if matches!(arg.tag(), ValueTag::Int | ValueTag::Decimal) {
                    buffer_size = Some(ops::index_to_i64(&runtime.heap, arg)?.max(0) as usize);
                }
            }
            let path = path.ok_or_else(|| RuntimeError::Bsl("Не указан путь файла".into()))?;
            open_file_stream_value(runtime, path, &mode, &access, buffer_size)
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_file_stream_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let lower = ops::lower_name(name);
    match lower.as_str() {
        "текущаяпозиция" | "currentposition" => {
            expect_exact_arg_count(name, &args, 0)?;
            if let HeapObject::FileStream(state) = runtime.heap.get_mut(id)? {
                if state.closed {
                    return Err(closed_stream_error());
                }
                let pos = state
                    .file
                    .as_mut()
                    .ok_or_else(closed_stream_error)?
                    .stream_position()
                    .map_err(|error| {
                        RuntimeError::Bsl(format!("Ошибка позиционирования потока: {error}"))
                    })?;
                return Ok(Value::int(pos as i64));
            }
            return Err(RuntimeError::InvalidOperand(
                "Ожидался файловый поток".into(),
            ));
        }
        "закрыть" | "close" => {
            expect_exact_arg_count(name, &args, 0)?;
            if let HeapObject::FileStream(state) = runtime.heap.get_mut(id)? {
                state.closed = true;
                state.file.take();
            }
            Ok(Value::undefined())
        }
        "размер" | "size" => {
            expect_exact_arg_count(name, &args, 0)?;
            let len = match runtime.heap.get(id)? {
                HeapObject::FileStream(state) => {
                    if state.closed {
                        return Err(closed_stream_error());
                    }
                    state
                        .file
                        .as_ref()
                        .and_then(|file| file.metadata().ok())
                        .map(|meta| meta.len() as i64)
                        .unwrap_or(0)
                }
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался файловый поток".into(),
                    ))
                }
            };
            Ok(Value::int(len))
        }
        "перейти" | "seek" => {
            expect_exact_arg_count(name, &args, 2)?;
            let offset = ops::index_to_i64(&runtime.heap, args[0])?;
            let kind = stream_position_from_value(runtime, args[1])?;
            let state = match runtime.heap.get_mut(id)? {
                HeapObject::FileStream(state) => state,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался файловый поток".into(),
                    ))
                }
            };
            if state.closed {
                return Err(closed_stream_error());
            }
            let file = state.file.as_mut().ok_or_else(closed_stream_error)?;
            let from = match kind {
                StreamPosition::Beginning => SeekFrom::Start(offset.max(0) as u64),
                StreamPosition::End => SeekFrom::End(offset),
                StreamPosition::Current => SeekFrom::Current(offset),
            };
            file.seek(from).map_err(|error| {
                RuntimeError::Bsl(format!("Ошибка позиционирования потока: {error}"))
            })?;
            Ok(Value::undefined())
        }
        "записать" | "write" => {
            expect_exact_arg_count(name, &args, 3)?;
            let bytes = crate::binary_buffer::read_buffer_slice(
                runtime,
                args[0],
                ops::index_to_i64(&runtime.heap, args[1])? as usize,
                ops::index_to_i64(&runtime.heap, args[2])? as usize,
            )?;
            let state = match runtime.heap.get_mut(id)? {
                HeapObject::FileStream(state) => state,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался файловый поток".into(),
                    ))
                }
            };
            if state.closed {
                return Err(closed_stream_error());
            }
            if !state.writable {
                return Err(read_only_stream_error());
            }
            state
                .file
                .as_mut()
                .ok_or_else(closed_stream_error)?
                .write_all(&bytes)
                .map_err(|error| {
                    RuntimeError::Bsl(format!("Ошибка записи в файловый поток: {error}"))
                })?;
            Ok(Value::undefined())
        }
        "прочитать" | "read" => {
            expect_exact_arg_count(name, &args, 3)?;
            let offset = ops::index_to_i64(&runtime.heap, args[1])?;
            let length = ops::index_to_i64(&runtime.heap, args[2])?;
            if offset < 0 || length < 0 {
                return Err(RuntimeError::Bsl("Недопустимый диапазон чтения".into()));
            }
            let mut bytes = vec![0u8; length as usize];
            let count = {
                let state = match runtime.heap.get_mut(id)? {
                    HeapObject::FileStream(state) => state,
                    _ => {
                        return Err(RuntimeError::InvalidOperand(
                            "Ожидался файловый поток".into(),
                        ))
                    }
                };
                if state.closed {
                    return Err(closed_stream_error());
                }
                if !state.readable {
                    return Err(RuntimeError::Bsl("Поток не поддерживает чтение".into()));
                }
                state
                    .file
                    .as_mut()
                    .ok_or_else(closed_stream_error)?
                    .read(&mut bytes)
                    .map_err(|error| {
                        RuntimeError::Bsl(format!("Ошибка чтения файлового потока: {error}"))
                    })?
            };
            bytes.truncate(count);
            crate::binary_buffer::write_buffer_slice(runtime, args[0], offset as usize, &bytes)?;
            Ok(Value::int(count as i64))
        }
        "закрытьиполучитьдвоичныеданные" => {
            expect_exact_arg_count(name, &args, 0)?;
            let bytes = {
                let state = match runtime.heap.get_mut(id)? {
                    HeapObject::FileStream(state) => state,
                    _ => {
                        return Err(RuntimeError::InvalidOperand(
                            "Ожидался файловый поток".into(),
                        ))
                    }
                };
                if state.closed {
                    return Err(closed_stream_error());
                }
                let mut data = Vec::new();
                let file = state.file.as_mut().ok_or_else(closed_stream_error)?;
                let previous = file.stream_position().unwrap_or(0);
                file.seek(SeekFrom::Start(0))
                    .map_err(|error| RuntimeError::Bsl(format!("Ошибка чтения файла: {error}")))?;
                file.read_to_end(&mut data)
                    .map_err(|error| RuntimeError::Bsl(format!("Ошибка чтения файла: {error}")))?;
                let _ = file.seek(SeekFrom::Start(previous));
                state.closed = true;
                state.file.take();
                data
            };
            Ok(Value::obj(runtime.heap.alloc(HeapObject::BinaryData(
                BinaryDataState { data: bytes },
            ))))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn new_data_reader(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    expect_arg_range("ЧтениеДанных", args, 1, 1)?;
    let value = args[0];
    let data = if let Some(id) = value.as_obj() {
        match runtime.heap.get(id)? {
            HeapObject::BinaryData(state) => state.data.clone(),
            HeapObject::MemoryStream(_)
            | HeapObject::FileStream(_)
            | HeapObject::BinaryBuffer(_) => stream_value_bytes(runtime, value, None)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "ДвоичныеДанные или Поток",
                    actual: ops::type_name(&runtime.heap, value),
                })
            }
        }
    } else {
        return Err(RuntimeError::TypeMismatch {
            expected: "ДвоичныеДанные или Поток",
            actual: ops::type_name(&runtime.heap, value),
        });
    };
    let id = runtime.heap.alloc(HeapObject::DataReader(DataReaderState {
        data,
        pos: 0,
        closed: false,
    }));
    Ok(Value::obj(id))
}

pub(crate) fn call_data_reader_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let lower = ops::lower_name(name);
    match lower.as_str() {
        "закрыть" | "close" => {
            expect_exact_arg_count(name, &args, 0)?;
            if let HeapObject::DataReader(state) = runtime.heap.get_mut(id)? {
                state.closed = true;
            }
            Ok(Value::undefined())
        }
        "пропустить" | "skip" => {
            expect_exact_arg_count(name, &args, 1)?;
            let count = ops::index_to_i64(&runtime.heap, args[0])?;
            if count < 0 {
                return Err(RuntimeError::Bsl("Недопустимое количество байт".into()));
            }
            let state = match runtime.heap.get_mut(id)? {
                HeapObject::DataReader(state) => state,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался объект ЧтениеДанных".into(),
                    ))
                }
            };
            if state.closed {
                return Err(closed_stream_error());
            }
            state.pos = (state.pos + count as usize).min(state.data.len());
            Ok(Value::undefined())
        }
        "прочитатьбайт" | "readbyte" => {
            expect_exact_arg_count(name, &args, 0)?;
            let state = match runtime.heap.get_mut(id)? {
                HeapObject::DataReader(state) => state,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался объект ЧтениеДанных".into(),
                    ))
                }
            };
            if state.closed {
                return Err(closed_stream_error());
            }
            if state.pos >= state.data.len() {
                return Ok(Value::undefined());
            }
            let byte = state.data[state.pos];
            state.pos += 1;
            Ok(Value::int(byte as i64))
        }
        "прочитатьстроку" | "readline" => {
            expect_exact_arg_count(name, &args, 0)?;
            let state = match runtime.heap.get_mut(id)? {
                HeapObject::DataReader(state) => state,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался объект ЧтениеДанных".into(),
                    ))
                }
            };
            if state.closed {
                return Err(closed_stream_error());
            }
            if state.pos >= state.data.len() {
                return Ok(Value::undefined());
            }
            let start = state.pos;
            while state.pos < state.data.len()
                && state.data[state.pos] != b'\n'
                && state.data[state.pos] != b'\r'
            {
                state.pos += 1;
            }
            let end = state.pos;
            if state.pos < state.data.len() {
                if state.data[state.pos] == b'\r' && state.data.get(state.pos + 1) == Some(&b'\n') {
                    state.pos += 2;
                } else {
                    state.pos += 1;
                }
            }
            let text = filesystem::decode_binary_text(&state.data[start..end], None);
            Ok(runtime.alloc_string(&text))
        }
        "прочитатьсимволы" | "readchars" => {
            expect_arg_range(name, &args, 0, 1)?;
            let limit = match args.first().copied() {
                None => 0usize,
                Some(value)
                    if matches!(
                        value.tag(),
                        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
                    ) =>
                {
                    0
                }
                Some(value) => ops::index_to_i64(&runtime.heap, value)?.max(0) as usize,
            };
            let state = match runtime.heap.get_mut(id)? {
                HeapObject::DataReader(state) => state,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался объект ЧтениеДанных".into(),
                    ))
                }
            };
            if state.closed {
                return Err(closed_stream_error());
            }
            let remaining = &state.data[state.pos..];
            let text = filesystem::decode_binary_text(remaining, None);
            if limit == 0 {
                state.pos = state.data.len();
                return Ok(runtime.alloc_string(&text));
            }
            let taken: String = text.chars().take(limit).collect();
            let consumed = taken.len();
            state.pos = (state.pos + consumed).min(state.data.len());
            Ok(runtime.alloc_string(&taken))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

impl Runtime {
    fn parse_optional_string_arg(
        &self,
        value: Option<Value>,
    ) -> Result<Option<String>, RuntimeError> {
        match value {
            None => Ok(None),
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null
                ) =>
            {
                Ok(None)
            }
            Some(value) if value.tag() == ValueTag::Str => {
                Ok(Some(ops::decode_string(&self.heap, value)?))
            }
            Some(value) => Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    pub(crate) fn parse_optional_text_encoding(
        &self,
        value: Option<Value>,
    ) -> Result<Option<TextEncoding>, RuntimeError> {
        let Some(value) = value else {
            return Ok(None);
        };
        match value.tag() {
            ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null => Ok(None),
            ValueTag::Str => {
                let raw = ops::decode_string(&self.heap, value)?;
                let encoding = filesystem::text_encoding_from_name(&raw).ok_or_else(|| {
                    RuntimeError::Bsl(format!("Неизвестная кодировка текста: {raw}"))
                })?;
                Ok(Some(encoding))
            }
            ValueTag::Obj => {
                let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                let parsed = match self.heap.get(id)? {
                    HeapObject::EnumValue {
                        enum_name,
                        value_name,
                    } if enum_name.eq_ignore_ascii_case("КодировкаТекста") => {
                        filesystem::text_encoding_from_name(value_name)
                    }
                    _ => None,
                };
                match parsed {
                    Some(encoding) => Ok(Some(encoding)),
                    None => Err(RuntimeError::TypeMismatch {
                        expected: "КодировкаТекста или Строка",
                        actual: ops::type_name(&self.heap, value),
                    }),
                }
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "КодировкаТекста или Строка",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    fn parse_optional_bool_arg(
        &self,
        value: Option<Value>,
        default: bool,
    ) -> Result<bool, RuntimeError> {
        match value {
            None => Ok(default),
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null
                ) =>
            {
                Ok(default)
            }
            Some(value) => self.to_bool(value),
        }
    }

    fn writer_target_from_arg(&self, value: Value) -> Result<TextWriterTarget, RuntimeError> {
        match value.tag() {
            ValueTag::Str => {
                let raw = ops::decode_string(&self.heap, value)?;
                let path = filesystem::sanitize_path(&raw);
                if path.is_empty() {
                    return Err(RuntimeError::Bsl(
                        "Недостаточно фактических параметров: не указан путь файла".to_string(),
                    ));
                }
                Ok(TextWriterTarget::File(path))
            }
            ValueTag::Obj => {
                let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match self.heap.get(id)? {
                    HeapObject::MemoryStream(state) => Ok(TextWriterTarget::Stream(state.clone())),
                    _ => Err(RuntimeError::TypeMismatch {
                        expected: "Строка или ПотокВПамяти",
                        actual: ops::type_name(&self.heap, value),
                    }),
                }
            }
            ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null => Err(RuntimeError::Bsl(
                "Недостаточно фактических параметров: не указан путь файла".to_string(),
            )),
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Строка или ПотокВПамяти",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    fn parse_text_writer_args(&self, args: &[Value]) -> Result<WriterOpenParams, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::Bsl(
                "Недостаточно фактических параметров: не указан путь файла".to_string(),
            ));
        }
        if args.len() > 5 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 5 аргументов",
                actual: args.len().to_string(),
            });
        }
        let target = self.writer_target_from_arg(args[0])?;
        let parsed_encoding = self.parse_optional_text_encoding(args.get(1).copied())?;
        let line_delimiter = self
            .parse_optional_string_arg(args.get(2).copied())?
            .unwrap_or_else(|| "\n".to_string());
        match target {
            TextWriterTarget::File(path) => {
                let append = self.parse_optional_bool_arg(args.get(3).copied(), false)?;
                let eol_replacement = self
                    .parse_optional_string_arg(args.get(4).copied())?
                    .unwrap_or_else(|| "\r\n".to_string());
                let encoding = parsed_encoding.unwrap_or(TextEncoding::Utf8);
                let write_bom = encoding == TextEncoding::Utf8 && !append;
                Ok(WriterOpenParams {
                    target: TextWriterTarget::File(path),
                    encoding,
                    line_delimiter,
                    eol_replacement,
                    append,
                    write_bom,
                })
            }
            TextWriterTarget::Stream(stream) => {
                let eol_replacement = self
                    .parse_optional_string_arg(args.get(3).copied())?
                    .unwrap_or_else(|| "\r\n".to_string());
                let write_bom = self.parse_optional_bool_arg(args.get(4).copied(), false)?;
                let encoding = parsed_encoding.unwrap_or(TextEncoding::Utf8NoBom);
                let write_bom = write_bom && encoding != TextEncoding::Ansi;
                Ok(WriterOpenParams {
                    target: TextWriterTarget::Stream(stream),
                    encoding,
                    line_delimiter,
                    eol_replacement,
                    append: false,
                    write_bom,
                })
            }
        }
    }

    fn open_text_writer_target(
        &mut self,
        owner: ObjId,
        params: &WriterOpenParams,
    ) -> Result<(), RuntimeError> {
        let file_for_state: Option<crate::heap::SharedFileHandle>;
        let lock_owner = match &params.target {
            TextWriterTarget::File(path) => {
                self.file_locks.acquire(
                    &self.heap,
                    path,
                    owner,
                    filesystem::FileLockKind::Writer,
                )?;
                let initial_bytes: &[u8] = if params.write_bom {
                    &filesystem::UTF8_BOM
                } else {
                    &[]
                };
                let file =
                    match filesystem::open_text_file_for_writer(path, params.append, initial_bytes)
                    {
                        Ok(file) => file,
                        Err(error) => {
                            self.file_locks.release_owner(owner);
                            return Err(error);
                        }
                    };
                file_for_state = Some(crate::heap::SharedFileHandle::new(file));
                Some(owner)
            }
            TextWriterTarget::Stream(_) => {
                file_for_state = None;
                None
            }
        };
        match self.heap.get_mut(owner)? {
            HeapObject::TextWriter(state) => {
                state.target = Some(params.target.clone());
                state.file = file_for_state;
                state.closed = false;
                state.encoding = params.encoding;
                state.line_delimiter = params.line_delimiter.clone();
                state.eol_replacement = params.eol_replacement.clone();
                state.bom_pending =
                    matches!(&params.target, TextWriterTarget::Stream(_)) && params.write_bom;
                state.lock_owner = lock_owner;
                Ok(())
            }
            _ => Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЗаписьТекста".to_string(),
            )),
        }
    }

    fn reader_source_from_arg(&self, value: Value) -> Result<TextReaderSource, RuntimeError> {
        match value.tag() {
            ValueTag::Str => {
                let raw = ops::decode_string(&self.heap, value)?;
                Ok(TextReaderSource::File(filesystem::sanitize_path(&raw)))
            }
            ValueTag::Obj => {
                let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                let stream = match self.heap.get(id)? {
                    HeapObject::MemoryStream(state) => Some(state.clone()),
                    _ => None,
                };
                match stream {
                    Some(state) => Ok(TextReaderSource::Stream(state)),
                    None => Err(RuntimeError::TypeMismatch {
                        expected: "Строка или ПотокВПамяти",
                        actual: ops::type_name(&self.heap, value),
                    }),
                }
            }
            ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null => Err(RuntimeError::Bsl(
                "Недостаточно фактических параметров: не указан путь файла".to_string(),
            )),
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Строка или ПотокВПамяти",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    fn parse_text_reader_args(&self, args: &[Value]) -> Result<ReaderOpenParams, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::Bsl(
                "Недостаточно фактических параметров: не указан путь файла".to_string(),
            ));
        }
        if args.len() > 5 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 5 аргументов",
                actual: args.len().to_string(),
            });
        }
        let source = self.reader_source_from_arg(args[0])?;
        let encoding = self.parse_optional_text_encoding(args.get(1).copied())?;
        let line_text = self.parse_optional_string_arg(args.get(2).copied())?;
        let eol_text = self.parse_optional_string_arg(args.get(3).copied())?;
        let exclusive = match args.get(4).copied() {
            None => true,
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null
                ) =>
            {
                true
            }
            Some(value) => self.to_bool(value)?,
        };
        let line_delimiter_explicit = line_text.is_some();
        let eol_delimiter_explicit = eol_text.is_some();
        let line_delimiter = line_text
            .map(|text| crate::encode_utf16(&text))
            .unwrap_or_else(|| vec![10]);
        let eol_delimiter = eol_text
            .map(|text| crate::encode_utf16(&text))
            .unwrap_or_else(|| vec![13, 10]);
        Ok(ReaderOpenParams {
            source,
            encoding,
            line_delimiter,
            line_delimiter_explicit,
            eol_delimiter,
            eol_delimiter_explicit,
            exclusive,
        })
    }

    fn open_text_reader_source(
        &mut self,
        owner: ObjId,
        source: &TextReaderSource,
        exclusive: bool,
    ) -> Result<(Option<ObjId>, Option<SharedFileHandle>), RuntimeError> {
        match source {
            TextReaderSource::File(path) => {
                if path.is_empty() {
                    return Err(RuntimeError::Bsl("Не указан путь файла".to_string()));
                }
                let file = std::fs::File::open(filesystem::os_path(path)).map_err(|error| {
                    RuntimeError::Bsl(format!("Ошибка чтения файла '{path}': {error}"))
                })?;
                self.file_locks.acquire(
                    &self.heap,
                    path,
                    owner,
                    filesystem::FileLockKind::Reader { exclusive },
                )?;
                Ok((Some(owner), Some(SharedFileHandle::new(file))))
            }
            TextReaderSource::Stream(_) => Ok((None, None)),
        }
    }

    pub(crate) fn new_text_writer_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        let id = self
            .heap
            .alloc(HeapObject::TextWriter(Box::new(TextWriterState {
                target: None,
                file: None,
                closed: true,
                encoding: TextEncoding::Utf8NoBom,
                line_delimiter: "\n".to_string(),
                eol_replacement: "\r\n".to_string(),
                bom_pending: false,
                lock_owner: None,
            })));
        if args.is_empty() {
            return Ok(Value::obj(id));
        }
        let params = self.parse_text_writer_args(args)?;
        self.open_text_writer_target(id, &params)?;
        Ok(Value::obj(id))
    }

    pub(crate) fn new_text_reader_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            let id = self
                .heap
                .alloc(HeapObject::TextReader(Box::new(TextReaderState {
                    source: None,
                    encoding: None,
                    line_delimiter: vec![10],
                    eol_delimiter: vec![13, 10],
                    eol_delimiter_explicit: false,
                    analyze_default_line_feed: true,
                    closed: true,
                    lock_owner: None,
                    file: None,
                    content: None,
                    cursor: 0,
                })));
            return Ok(Value::obj(id));
        }
        let params = self.parse_text_reader_args(args)?;
        let analyze_default_line_feed = !params.line_delimiter_explicit;
        let id = self
            .heap
            .alloc(HeapObject::TextReader(Box::new(TextReaderState {
                source: None,
                encoding: None,
                line_delimiter: vec![10],
                eol_delimiter: vec![13, 10],
                eol_delimiter_explicit: false,
                analyze_default_line_feed,
                closed: true,
                lock_owner: None,
                file: None,
                content: None,
                cursor: 0,
            })));
        let (lock_owner, file) =
            self.open_text_reader_source(id, &params.source, params.exclusive)?;
        match self.heap.get_mut(id)? {
            HeapObject::TextReader(state) => {
                state.source = Some(params.source);
                state.encoding = params.encoding;
                state.line_delimiter = params.line_delimiter;
                state.eol_delimiter = params.eol_delimiter;
                state.eol_delimiter_explicit = params.eol_delimiter_explicit;
                state.closed = false;
                state.lock_owner = lock_owner;
                state.file = file;
                state.content = None;
                state.cursor = 0;
            }
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался объект ЧтениеТекста".to_string(),
                ))
            }
        }
        Ok(Value::obj(id))
    }
}

struct WriterOpenParams {
    target: TextWriterTarget,
    encoding: TextEncoding,
    line_delimiter: String,
    eol_replacement: String,
    append: bool,
    write_bom: bool,
}

struct ReaderOpenParams {
    source: TextReaderSource,
    encoding: Option<TextEncoding>,
    line_delimiter: Vec<u16>,
    line_delimiter_explicit: bool,
    eol_delimiter: Vec<u16>,
    eol_delimiter_explicit: bool,
    exclusive: bool,
}

fn text_writer_lock_owner(runtime: &Runtime, id: ObjId) -> Result<Option<ObjId>, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::TextWriter(state) => Ok(state.lock_owner),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ЗаписьТекста".to_string(),
        )),
    }
}

pub(crate) fn is_text_writer_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "записать"
            | "write"
            | "записатьстроку"
            | "writeline"
            | "открыть"
            | "open"
            | "закрыть"
            | "close"
    )
}

fn translate_line_feeds<'a>(text: &'a str, replacement: &str) -> std::borrow::Cow<'a, str> {
    if replacement == "\n" || !text.contains('\n') {
        return std::borrow::Cow::Borrowed(text);
    }
    std::borrow::Cow::Owned(text.replace('\n', replacement))
}

pub(crate) fn call_text_writer_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "записать" | "write" | "записатьстроку" | "writeline" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "1 аргумент",
                    actual: args.len().to_string(),
                });
            }
            let (bytes, stream_write) = {
                let state = match runtime.heap.get(id)? {
                    HeapObject::TextWriter(state) => state,
                    _ => {
                        return Err(RuntimeError::InvalidOperand(
                            "Ожидался объект ЗаписьТекста".to_string(),
                        ))
                    }
                };
                if state.closed || state.target.is_none() {
                    return Err(RuntimeError::Bsl("Файл не открыт".to_string()));
                }
                let mut text = ops::value_to_string(&runtime.heap, args[0])?;
                if matches!(lower.as_str(), "записатьстроку" | "writeline") {
                    text.push_str(&state.line_delimiter);
                }
                let translated = translate_line_feeds(&text, &state.eol_replacement);
                let bytes = filesystem::encode_text(&translated, state.encoding);
                match &state.target {
                    Some(TextWriterTarget::File(path)) => {
                        let Some(handle) = &state.file else {
                            return Err(RuntimeError::Bsl("Файл не открыт".to_string()));
                        };
                        let result = {
                            use std::io::Write;
                            handle.borrow_mut().write_all(&bytes)
                        };
                        result.map_err(|error| {
                            RuntimeError::Bsl(format!("Ошибка записи в файл '{path}': {error}"))
                        })?;
                        (bytes, None)
                    }
                    Some(TextWriterTarget::Stream(stream)) => {
                        (bytes, Some((stream.clone(), state.bom_pending)))
                    }
                    None => return Err(RuntimeError::Bsl("Файл не открыт".to_string())),
                }
            };
            if let Some((stream, bom_pending)) = stream_write {
                if bom_pending {
                    crate::streams::write_bytes(&stream, &filesystem::UTF8_BOM)?;
                    match runtime.heap.get_mut(id)? {
                        HeapObject::TextWriter(state) => {
                            state.bom_pending = false;
                        }
                        _ => {
                            return Err(RuntimeError::InvalidOperand(
                                "Ожидался объект ЗаписьТекста".to_string(),
                            ))
                        }
                    }
                }
                crate::streams::write_bytes(&stream, &bytes)?;
            }
            Ok(Value::undefined())
        }
        "открыть" | "open" => {
            let params = runtime.parse_text_writer_args(&args)?;
            let old_lock_owner = text_writer_lock_owner(runtime, id)?;
            if let Some(owner) = old_lock_owner {
                runtime.file_locks.release_owner(owner);
            }
            match runtime.heap.get_mut(id)? {
                HeapObject::TextWriter(state) => {
                    state.target = None;
                    state.file = None;
                    state.closed = true;
                    state.bom_pending = false;
                    state.lock_owner = None;
                }
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался объект ЗаписьТекста".to_string(),
                    ))
                }
            }
            runtime.open_text_writer_target(id, &params)?;
            Ok(Value::undefined())
        }
        "закрыть" | "close" => {
            if !args.is_empty() {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 аргументов",
                    actual: args.len().to_string(),
                });
            }
            let old_lock_owner = text_writer_lock_owner(runtime, id)?;
            if let Some(owner) = old_lock_owner {
                runtime.file_locks.release_owner(owner);
            }
            match runtime.heap.get_mut(id)? {
                HeapObject::TextWriter(state) => {
                    state.target = None;
                    state.file = None;
                    state.closed = true;
                    state.bom_pending = false;
                    state.lock_owner = None;
                }
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался объект ЗаписьТекста".to_string(),
                    ))
                }
            }
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn is_text_reader_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "прочитать"
            | "read"
            | "прочитатьстроку"
            | "readline"
            | "открыть"
            | "open"
            | "закрыть"
            | "close"
    )
}

fn replace_units_in_place(units: &mut Vec<u16>, needle: &[u16], replacement: &[u16]) {
    if needle.is_empty() {
        return;
    }
    let mut read = 0usize;
    let mut write = 0usize;
    while read < units.len() {
        if read + needle.len() <= units.len() && &units[read..read + needle.len()] == needle {
            for &unit in replacement {
                if write < units.len() {
                    units[write] = unit;
                } else {
                    units.push(unit);
                }
                write += 1;
            }
            read += needle.len();
        } else {
            let unit = units[read];
            if write < units.len() {
                units[write] = unit;
            } else {
                units.push(unit);
            }
            write += 1;
            read += 1;
        }
    }
    units.truncate(write);
}

fn find_units(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() || from > haystack.len() {
        return None;
    }
    let last = haystack.len() - needle.len();
    (from..=last).find(|&index| &haystack[index..index + needle.len()] == needle)
}

struct ReaderLoadMeta {
    source: TextReaderSource,
    encoding: Option<TextEncoding>,
    analyze_default_line_feed: bool,
    eol_delimiter: Vec<u16>,
    eol_delimiter_explicit: bool,
    file: Option<SharedFileHandle>,
}

fn ensure_reader_content(runtime: &mut Runtime, id: ObjId) -> Result<(), RuntimeError> {
    let meta = {
        let state = match runtime.heap.get(id)? {
            HeapObject::TextReader(state) => state,
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался объект ЧтениеТекста".to_string(),
                ))
            }
        };
        if state.closed {
            return Err(RuntimeError::Bsl("Файл не открыт".to_string()));
        }
        if state.content.is_some() {
            return Ok(());
        }
        let Some(source) = state.source.clone() else {
            return Err(RuntimeError::Bsl("Файл не открыт".to_string()));
        };
        ReaderLoadMeta {
            source,
            encoding: state.encoding,
            analyze_default_line_feed: state.analyze_default_line_feed,
            eol_delimiter: state.eol_delimiter.clone(),
            eol_delimiter_explicit: state.eol_delimiter_explicit,
            file: state.file.clone(),
        }
    };
    let bytes = match meta.source {
        TextReaderSource::File(path) => {
            use std::io::Read;
            let handle = meta
                .file
                .as_ref()
                .ok_or_else(|| RuntimeError::Bsl("Файл не открыт".to_string()))?;
            let mut file = handle.borrow_mut();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).map_err(|error| {
                RuntimeError::Bsl(format!("Ошибка чтения файла '{path}': {error}"))
            })?;
            bytes
        }
        TextReaderSource::Stream(stream) => crate::streams::read_bytes(&stream, None)?,
    };
    let mut units = filesystem::decode_text_units(&bytes, meta.encoding);
    if meta.analyze_default_line_feed {
        // Normalize CRLF/CR to LF in place: drop the CR of a CRLF pair and
        // map standalone CR to LF.
        let mut write = 0usize;
        let len = units.len();
        for read in 0..len {
            let unit = units[read];
            if unit == 13 {
                if read + 1 < len && units[read + 1] == 10 {
                    continue;
                }
                units[write] = 10;
                write += 1;
            } else {
                units[write] = unit;
                write += 1;
            }
        }
        units.truncate(write);
    }
    if meta.eol_delimiter_explicit && !meta.eol_delimiter.is_empty() {
        replace_units_in_place(&mut units, &meta.eol_delimiter, &[10]);
    }
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.content = Some(units);
            state.cursor = 0;
        }
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    }
    Ok(())
}

fn reset_consumed_stream_reader(runtime: &mut Runtime, id: ObjId) -> Result<(), RuntimeError> {
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.content = None;
            state.cursor = 0;
            Ok(())
        }
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ЧтениеТекста".to_string(),
        )),
    }
}

fn reader_read(
    runtime: &mut Runtime,
    id: ObjId,
    limit: Option<i64>,
) -> Result<Value, RuntimeError> {
    if let Some(limit) = limit {
        if limit < 0 {
            return Err(RuntimeError::Bsl(
                "Недопустимое количество символов для чтения".to_string(),
            ));
        }
    }
    ensure_reader_content(runtime, id)?;
    let (chunk, reset_stream) = {
        let state = match runtime.heap.get_mut(id)? {
            HeapObject::TextReader(state) => state,
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался объект ЧтениеТекста".to_string(),
                ))
            }
        };
        let is_stream = matches!(state.source, Some(TextReaderSource::Stream(_)));
        let content_len = state.content.as_ref().map_or(0, Vec::len);
        if state.cursor >= content_len {
            (None, is_stream)
        } else {
            let end = match limit {
                Some(limit) => state
                    .cursor
                    .saturating_add(usize::try_from(limit).unwrap_or(usize::MAX))
                    .min(content_len),
                None => content_len,
            };
            let chunk =
                state.content.as_ref().expect("reader content loaded")[state.cursor..end].to_vec();
            state.cursor = end;
            (Some(chunk), is_stream && end >= content_len)
        }
    };
    if reset_stream {
        reset_consumed_stream_reader(runtime, id)?;
    }
    match chunk {
        Some(chunk) => Ok(runtime.alloc_string_utf16(chunk)),
        None => Ok(Value::undefined()),
    }
}

fn reader_read_line(runtime: &mut Runtime, id: ObjId) -> Result<Value, RuntimeError> {
    ensure_reader_content(runtime, id)?;
    let (chunk, reset_stream) = {
        let state = match runtime.heap.get_mut(id)? {
            HeapObject::TextReader(state) => state,
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался объект ЧтениеТекста".to_string(),
                ))
            }
        };
        let is_stream = matches!(state.source, Some(TextReaderSource::Stream(_)));
        let content_len = state.content.as_ref().map_or(0, Vec::len);
        if state.cursor >= content_len {
            (None, is_stream)
        } else {
            let cursor = state.cursor;
            let (chunk, next_cursor) = {
                let content = state.content.as_ref().expect("reader content loaded");
                if state.line_delimiter.is_empty() {
                    (content[cursor..].to_vec(), content_len)
                } else if let Some(position) = find_units(content, &state.line_delimiter, cursor) {
                    (
                        content[cursor..position].to_vec(),
                        position + state.line_delimiter.len(),
                    )
                } else {
                    (content[cursor..].to_vec(), content_len)
                }
            };
            state.cursor = next_cursor;
            (Some(chunk), is_stream && next_cursor >= content_len)
        }
    };
    if reset_stream {
        reset_consumed_stream_reader(runtime, id)?;
    }
    match chunk {
        Some(chunk) => Ok(runtime.alloc_string_utf16(chunk)),
        None => Ok(Value::undefined()),
    }
}

fn open_text_reader(runtime: &mut Runtime, id: ObjId, args: &[Value]) -> Result<(), RuntimeError> {
    let params = runtime.parse_text_reader_args(args)?;
    let old_owner = match runtime.heap.get(id)? {
        HeapObject::TextReader(state) => state.lock_owner,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    };
    if let Some(owner) = old_owner {
        runtime.file_locks.release_owner(owner);
    }
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.source = None;
            state.closed = true;
            state.lock_owner = None;
            state.file = None;
            state.content = None;
            state.cursor = 0;
        }
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    }
    let (lock_owner, file) =
        runtime.open_text_reader_source(id, &params.source, params.exclusive)?;
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.source = Some(params.source);
            state.encoding = params.encoding;
            state.line_delimiter = params.line_delimiter;
            state.eol_delimiter = params.eol_delimiter;
            state.eol_delimiter_explicit = params.eol_delimiter_explicit;
            state.closed = false;
            state.lock_owner = lock_owner;
            state.file = file;
            state.content = None;
            state.cursor = 0;
        }
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    }
    Ok(())
}

fn close_text_reader(runtime: &mut Runtime, id: ObjId) -> Result<(), RuntimeError> {
    let old_owner = match runtime.heap.get(id)? {
        HeapObject::TextReader(state) => state.lock_owner,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    };
    if let Some(owner) = old_owner {
        runtime.file_locks.release_owner(owner);
    }
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.source = None;
            state.closed = true;
            state.lock_owner = None;
            state.file = None;
            state.content = None;
            state.cursor = 0;
        }
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    }
    Ok(())
}

pub(crate) fn call_text_reader_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "прочитать" | "read" => {
            if args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "от 0 до 1 аргументов",
                    actual: args.len().to_string(),
                });
            }
            let limit = match args.first().copied() {
                None => None,
                Some(value)
                    if matches!(
                        value.tag(),
                        ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null
                    ) =>
                {
                    None
                }
                Some(value) => Some(ops::index_to_i64(&runtime.heap, value)?),
            };
            reader_read(runtime, id, limit)
        }
        "прочитатьстроку" | "readline" => {
            if !args.is_empty() {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 аргументов",
                    actual: args.len().to_string(),
                });
            }
            reader_read_line(runtime, id)
        }
        "открыть" | "open" => {
            open_text_reader(runtime, id, &args)?;
            Ok(Value::undefined())
        }
        "закрыть" | "close" => {
            if !args.is_empty() {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 аргументов",
                    actual: args.len().to_string(),
                });
            }
            close_text_reader(runtime, id)?;
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}
