use crate::error::RuntimeError;
use crate::filesystem;
use crate::heap::{
    BinaryDataState, DataWriterState, HeapObject, MemoryStreamInner, MemoryStreamState,
    TextEncoding,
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
        crate::ops::lower_name(name).as_str(),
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
        "размер" | "size" | "записать" | "write"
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
        _ => None,
    }
}

fn base64_string_builtin(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    expect_exact_arg_count("Base64Строка", args, 1)?;
    let encoded = crate::encoding::base64_encode(binary_data_slice(runtime, args[0])?);
    Ok(runtime.alloc_string(&encoded))
}

fn base64_value_builtin(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    expect_exact_arg_count("Base64Значение", args, 1)?;
    let text = string_value(runtime, args[0])?;
    let data = crate::encoding::base64_decode(&text)?;
    let id = runtime.heap.alloc(HeapObject::BinaryData(BinaryDataState { data }));
    Ok(Value::obj(id))
}

pub(crate) fn new_memory_stream(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    expect_arg_range("ПотокВПамяти", args, 0, 0)?;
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
    expect_arg_range("ДвоичныеДанные", args, 1, 1)?;
    let raw = string_value(runtime, args[0])?;
    let data = filesystem::read_binary_file(&raw)?;
    let id = runtime.heap.alloc(HeapObject::BinaryData(BinaryDataState { data }));
    Ok(Value::obj(id))
}

fn string_value(runtime: &Runtime, value: Value) -> Result<String, RuntimeError> {
    if value.tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&runtime.heap, value),
        });
    }
    ops::decode_string(&runtime.heap, value)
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

fn write_path_from_value(runtime: &Runtime, value: Value) -> Result<String, RuntimeError> {
    match value.tag() {
        ValueTag::Str => string_value(runtime, value),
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

fn binary_data_slice_by_id<'a>(
    runtime: &'a Runtime,
    id: ObjId,
) -> Result<&'a [u8], RuntimeError> {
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
            let path = write_path_from_value(runtime, args[0])?;
            let data = binary_data_slice_by_id(runtime, id)?;
            filesystem::write_binary_file(&path, data)?;
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn normalize_encoding_name(raw: &str) -> Option<&'static str> {
    match crate::ops::lower_name(raw.trim()).as_str() {
        "utf-8" | "utf8" => Some("UTF-8"),
        "utf8nobom" | "utf-8nobom" | "utf_8nobom" => Some("UTF8NoBOM"),
        "ansi" => Some("ANSI"),
        "windows-1251" | "windows1251" | "cp1251" => Some("windows-1251"),
        _ => None,
    }
}

fn encoding_from_value(runtime: &Runtime, value: Value) -> Result<String, RuntimeError> {
    match value.tag() {
        ValueTag::Str => {
            let raw = string_value(runtime, value)?;
            normalize_encoding_name(&raw)
                .map(str::to_string)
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
                        return normalize_encoding_name(value_name)
                            .map(str::to_string)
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
    match name.as_str() {
        "UTF-8" => Ok(Some(TextEncoding::Utf8)),
        "UTF8NoBOM" => Ok(Some(TextEncoding::Utf8NoBom)),
        "ANSI" | "windows-1251" => Ok(Some(TextEncoding::Ansi)),
        other => Err(RuntimeError::Bsl(format!(
            "Недопустимая кодировка текста: {other}"
        ))),
    }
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
                            "неиспользовать" | "donotuse" | "do not use" | "none" => Ok(false),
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
    match encoding {
        None => text.as_bytes().to_vec(),
        Some(TextEncoding::Utf8) => {
            let mut bytes = Vec::new();
            if add_bom {
                bytes.extend_from_slice(&filesystem::UTF8_BOM);
            }
            bytes.extend_from_slice(text.as_bytes());
            bytes
        }
        Some(TextEncoding::Utf8NoBom) => text.as_bytes().to_vec(),
        Some(TextEncoding::Ansi) => filesystem::encode_text(text, TextEncoding::Ansi),
    }
}

pub(crate) fn binary_bytes_to_string(bytes: &[u8], encoding: Option<TextEncoding>) -> String {
    filesystem::decode_text(bytes, encoding)
}

fn binary_data_from_string_builtin(
    runtime: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    expect_arg_range(name, args, 1, 3)?;
    let text = string_value(runtime, args[0])?;
    let encoding = optional_text_encoding(runtime, args.get(1).copied())?;
    let add_bom = parse_bom_flag(runtime, args.get(2).copied())?;
    let data = string_to_binary_bytes(&text, encoding, add_bom);
    let id = runtime.heap.alloc(HeapObject::BinaryData(BinaryDataState { data }));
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

pub(crate) fn new_data_writer(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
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
            expect_exact_arg_count(name, &args, 2)?;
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
            expect_exact_arg_count(name, &args, 0)?;
            Ok(Value::int(size(&state)? as i64))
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
            return parsed.ok_or_else(|| {
                RuntimeError::Bsl("Недопустимая кодировка текста".to_string())
            });
        }
    }
    match default_encoding {
        None | Some("UTF-8") | Some("UTF8NoBOM") => Ok(TextEncoding::Utf8NoBom),
        Some("ANSI") | Some("windows-1251") => Ok(TextEncoding::Ansi),
        Some(other) => Err(RuntimeError::Bsl(format!(
            "Недопустимая кодировка текста: {other}"
        ))),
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
            let text = string_value(runtime, args[0])?;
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
            let text = string_value(runtime, args[0])?;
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
                Some(value) => string_value(runtime, value)?,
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
