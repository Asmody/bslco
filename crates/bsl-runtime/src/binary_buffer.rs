use std::cell::RefCell;
use std::rc::Rc;

use crate::args::string_arg;
use crate::encoding::{base64_decode, base64_encode};
use crate::error::RuntimeError;
use crate::filesystem;
use crate::heap::{BinaryBufferState, BinaryDataState, HeapObject, TextEncoding};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

fn flow_error() -> RuntimeError {
    RuntimeError::Bsl("Переполнение при работе с буфером".to_string())
}

fn index_range_error() -> RuntimeError {
    RuntimeError::Bsl("Значение индекса выходит за пределы диапазона".to_string())
}

fn check_range(offset: i64, length: i64, size: usize) -> Result<(usize, usize), RuntimeError> {
    if offset < 0 {
        return Err(index_range_error());
    }
    if length < 0 {
        return Err(flow_error());
    }
    let offset = offset as usize;
    let length = length as usize;
    if offset > size || length > size - offset {
        return Err(flow_error());
    }
    Ok((offset, length))
}

fn state_copy(runtime: &Runtime, value: Value) -> Result<BinaryBufferState, RuntimeError> {
    if value.tag() == ValueTag::Obj {
        if let Some(id) = value.as_obj() {
            if let Ok(HeapObject::BinaryBuffer(state)) = runtime.heap.get(id) {
                return Ok(state.clone());
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "БуферДвоичныхДанных",
        actual: ops::type_name(&runtime.heap, value),
    })
}

fn buffer_id(runtime: &Runtime, value: Value) -> Result<ObjId, RuntimeError> {
    if value.tag() == ValueTag::Obj {
        if let Some(id) = value.as_obj() {
            if matches!(runtime.heap.get(id), Ok(HeapObject::BinaryBuffer(_))) {
                return Ok(id);
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "БуферДвоичныхДанных",
        actual: ops::type_name(&runtime.heap, value),
    })
}

/// Returns a copy of the bytes referenced by a buffer, binary data or string.
pub(crate) fn value_bytes(runtime: &Runtime, value: Value) -> Result<Vec<u8>, RuntimeError> {
    if value.tag() == ValueTag::Obj {
        if let Some(id) = value.as_obj() {
            match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => {
                    let storage = state.storage.borrow();
                    let end = state.start + state.len;
                    if end > storage.len() {
                        return Err(flow_error());
                    }
                    return Ok(storage[state.start..end].to_vec());
                }
                HeapObject::BinaryData(state) => return Ok(state.data.clone()),
                _ => {}
            }
        }
    }
    if value.tag() == ValueTag::Str {
        let text = ops::decode_string(&runtime.heap, value)?;
        return Ok(filesystem::encode_binary_text(
            &text,
            TextEncoding::Utf8NoBom,
            false,
        ));
    }
    Err(RuntimeError::TypeMismatch {
        expected: "БуферДвоичныхДанных",
        actual: ops::type_name(&runtime.heap, value),
    })
}

pub(crate) fn new_buffer(runtime: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.len() > 1 {
        return Err(RuntimeError::Bsl(
            "Слишком много фактических параметров для конструктора БуферДвоичныхДанных".into(),
        ));
    }
    let size = match args.first().copied() {
        None => 0i64,
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
            ) =>
        {
            0
        }
        Some(value) => ops::index_to_i64(&runtime.heap, value)?,
    };
    if size < 0 {
        return Err(index_range_error());
    }
    let size = usize::try_from(size).map_err(|_| flow_error())?;
    if size > 256 * 1024 * 1024 {
        return Err(flow_error());
    }
    let state = BinaryBufferState {
        storage: Rc::new(RefCell::new(vec![0u8; size])),
        start: 0,
        len: size,
        read_only: false,
    };
    let id = runtime.heap.alloc(HeapObject::BinaryBuffer(state));
    Ok(Value::obj(id))
}

pub(crate) fn is_buffer_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "получить"
            | "get"
            | "установить"
            | "set"
            | "прочитать"
            | "read"
            | "записать"
            | "write"
            | "прочитатьцелое16"
            | "прочитатьцелое32"
            | "прочитатьцелое64"
            | "записатьцелое16"
            | "записатьцелое32"
            | "записатьцелое64"
            | "записатьпобитовоеи"
            | "записатьпобитовоеили"
            | "записатьпобитовоеине"
            | "записатьпобитовоеисключительноеили"
            | "установитьтолькодлячтения"
            | "установитьтолькочтение"
            | "разделить"
    )
}

pub(crate) fn get_property(
    runtime: &Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::BinaryBuffer(state) => match ops::lower_name(name).as_str() {
            "размер" | "size" => Ok(Some(Value::int(state.len as i64))),
            _ => Ok(None),
        },
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался буфер двоичных данных".into(),
        )),
    }
}

fn read_byte(runtime: &Runtime, id: ObjId, index: i64) -> Result<u8, RuntimeError> {
    let state = match runtime.heap.get(id)? {
        HeapObject::BinaryBuffer(state) => state,
        _ => return Err(RuntimeError::InvalidOperand("Ожидался буфер".into())),
    };
    if index < 0 {
        return Err(index_range_error());
    }
    let index = index as usize;
    if index >= state.len {
        return Err(index_range_error());
    }
    let storage = state.storage.borrow();
    let position = state.start + index;
    storage.get(position).copied().ok_or_else(flow_error)
}

fn write_byte(
    runtime: &mut Runtime,
    id: ObjId,
    index: i64,
    value: i64,
) -> Result<(), RuntimeError> {
    let (start, len, read_only) = match runtime.heap.get(id)? {
        HeapObject::BinaryBuffer(state) => (state.start, state.len, state.read_only),
        _ => return Err(RuntimeError::InvalidOperand("Ожидался буфер".into())),
    };
    if read_only {
        return Err(RuntimeError::Bsl(
            "Буфер доступен только для чтения".to_string(),
        ));
    }
    if index < 0 || index as usize >= len {
        return Err(index_range_error());
    }
    if !(0..=255).contains(&value) {
        return Err(RuntimeError::Bsl(
            "Значение байта должно быть в диапазоне 0..255".to_string(),
        ));
    }
    let position = start + index as usize;
    let storage = match runtime.heap.get(id)? {
        HeapObject::BinaryBuffer(state) => state.storage.clone(),
        _ => unreachable!(),
    };
    let mut storage = storage.borrow_mut();
    if position >= storage.len() {
        return Err(flow_error());
    }
    storage[position] = value as u8;
    Ok(())
}

fn order_big_endian(runtime: &Runtime, value: Option<Value>) -> bool {
    let Some(value) = value else {
        return false;
    };
    if let Some(id) = value.as_obj() {
        if let Ok(HeapObject::EnumValue { value_name, .. }) = runtime.heap.get(id) {
            return matches!(
                ops::lower_name(value_name).as_str(),
                "bigendian" | "большой"
            );
        }
    }
    false
}

fn value_to_u64(runtime: &Runtime, value: Value) -> Result<u64, RuntimeError> {
    let decimal = ops::decimal_from_value(&runtime.heap, value)?;
    let (mantissa, scale) = (decimal.mantissa(), decimal.scale());
    if scale != 0 {
        return Err(RuntimeError::Bsl("Ожидалось целое число".to_string()));
    }
    u64::try_from(mantissa).map_err(|_| flow_error())
}

fn value_to_i64(runtime: &Runtime, value: Value) -> Result<i64, RuntimeError> {
    ops::index_to_i64(&runtime.heap, value)
}

fn u64_value(runtime: &mut Runtime, value: u64) -> Value {
    match i64::try_from(value) {
        Ok(v) => Value::int(v),
        Err(_) => {
            let decimal = crate::decimal::Decimal::from_parts(value as i128, 0)
                .unwrap_or_else(|_| crate::decimal::Decimal::from_i64(0));
            runtime.alloc_decimal(decimal)
        }
    }
}

pub(crate) fn new_from_bytes(runtime: &mut Runtime, bytes: Vec<u8>) -> Value {
    let len = bytes.len();
    let state = BinaryBufferState {
        storage: Rc::new(RefCell::new(bytes)),
        start: 0,
        len,
        read_only: false,
    };
    let id = runtime.heap.alloc(HeapObject::BinaryBuffer(state));
    Value::obj(id)
}

fn new_binary_data(runtime: &mut Runtime, bytes: Vec<u8>) -> Value {
    let id = runtime
        .heap
        .alloc(HeapObject::BinaryData(BinaryDataState { data: bytes }));
    Value::obj(id)
}

pub(crate) fn call_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let lower = ops::lower_name(name);
    match lower.as_str() {
        "получить" | "get" => {
            if args.len() != 1 {
                return Err(RuntimeError::Bsl(
                    "Метод Получить ожидает 1 аргумент".into(),
                ));
            }
            let index = value_to_i64(runtime, args[0])?;
            Ok(Value::int(read_byte(runtime, id, index)? as i64))
        }
        "установить" | "set" => {
            if args.len() != 2 {
                return Err(RuntimeError::Bsl(
                    "Метод Установить ожидает 2 аргумента".into(),
                ));
            }
            let index = value_to_i64(runtime, args[0])?;
            let value = value_to_i64(runtime, args[1])?;
            write_byte(runtime, id, index, value)?;
            Ok(Value::undefined())
        }
        "прочитать" | "read" => {
            if args.len() != 2 {
                return Err(RuntimeError::Bsl(
                    "Метод Прочитать ожидает 2 аргумента".into(),
                ));
            }
            let offset = value_to_i64(runtime, args[0])?;
            let length = value_to_i64(runtime, args[1])?;
            let (start, len, read_only) = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => (state.start, state.len, state.read_only),
                _ => return Err(RuntimeError::InvalidOperand("Ожидался буфер".into())),
            };
            let _ = read_only;
            let (offset, length) = check_range(offset, length, len)?;
            let storage = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => state.storage.clone(),
                _ => unreachable!(),
            };
            let bytes = {
                let storage = storage.borrow();
                storage[start + offset..start + offset + length].to_vec()
            };
            Ok(new_from_bytes(runtime, bytes))
        }
        "записать" | "write" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(RuntimeError::Bsl(
                    "Метод Записать ожидает 2 или 3 аргумента".into(),
                ));
            }
            let offset = value_to_i64(runtime, args[0])?;
            let source = value_bytes(runtime, args[1])?;
            let length = match args.get(2).copied() {
                Some(value) => value_to_i64(runtime, value)?,
                None => source.len() as i64,
            };
            let (start, len, read_only) = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => (state.start, state.len, state.read_only),
                _ => return Err(RuntimeError::InvalidOperand("Ожидался буфер".into())),
            };
            if read_only {
                return Err(RuntimeError::Bsl("Буфер доступен только для чтения".into()));
            }
            let (offset, length) = check_range(offset, length, len)?;
            if length > source.len() {
                return Err(flow_error());
            }
            let storage = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => state.storage.clone(),
                _ => unreachable!(),
            };
            let mut storage = storage.borrow_mut();
            if start + offset + length > storage.len() {
                return Err(flow_error());
            }
            storage[start + offset..start + offset + length].copy_from_slice(&source[..length]);
            Ok(Value::undefined())
        }
        "прочитатьцелое16" | "прочитатьцелое32" | "прочитатьцелое64" =>
        {
            if args.is_empty() || args.len() > 2 {
                return Err(RuntimeError::Bsl("Неверное число аргументов".into()));
            }
            let offset = value_to_i64(runtime, args[0])?;
            let big = order_big_endian(runtime, args.get(1).copied());
            let width = if lower.ends_with("16") {
                2i64
            } else if lower.ends_with("32") {
                4
            } else {
                8
            };
            let (start, len) = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => (state.start, state.len),
                _ => return Err(RuntimeError::InvalidOperand("Ожидался буфер".into())),
            };
            let (offset, _) = check_range(offset, width, len)?;
            let width = width as usize;
            let storage = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => state.storage.clone(),
                _ => unreachable!(),
            };
            let storage = storage.borrow();
            let slice = &storage[start + offset..start + offset + width];
            let value = match width {
                2 => {
                    let bytes = [slice[0], slice[1]];
                    if big {
                        u16::from_be_bytes(bytes) as u64
                    } else {
                        u16::from_le_bytes(bytes) as u64
                    }
                }
                4 => {
                    let bytes = [slice[0], slice[1], slice[2], slice[3]];
                    if big {
                        u32::from_be_bytes(bytes) as u64
                    } else {
                        u32::from_le_bytes(bytes) as u64
                    }
                }
                _ => {
                    let mut bytes = [0u8; 8];
                    bytes.copy_from_slice(slice);
                    if big {
                        u64::from_be_bytes(bytes)
                    } else {
                        u64::from_le_bytes(bytes)
                    }
                }
            };
            Ok(u64_value(runtime, value))
        }
        "записатьцелое16" | "записатьцелое32" | "записатьцелое64" =>
        {
            if args.len() < 2 || args.len() > 3 {
                return Err(RuntimeError::Bsl("Неверное число аргументов".into()));
            }
            let offset = value_to_i64(runtime, args[0])?;
            let value = value_to_u64(runtime, args[1])?;
            let big = order_big_endian(runtime, args.get(2).copied());
            let width = if lower.ends_with("16") {
                2i64
            } else if lower.ends_with("32") {
                4
            } else {
                8
            };
            let (start, len, read_only) = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => (state.start, state.len, state.read_only),
                _ => return Err(RuntimeError::InvalidOperand("Ожидался буфер".into())),
            };
            if read_only {
                return Err(RuntimeError::Bsl("Буфер доступен только для чтения".into()));
            }
            let (offset, _) = check_range(offset, width, len)?;
            let width = width as usize;
            let storage = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => state.storage.clone(),
                _ => unreachable!(),
            };
            let mut storage = storage.borrow_mut();
            let destination = &mut storage[start + offset..start + offset + width];
            match width {
                2 => {
                    let bytes = if big {
                        (value as u16).to_be_bytes()
                    } else {
                        (value as u16).to_le_bytes()
                    };
                    destination.copy_from_slice(&bytes);
                }
                4 => {
                    let bytes = if big {
                        (value as u32).to_be_bytes()
                    } else {
                        (value as u32).to_le_bytes()
                    };
                    destination.copy_from_slice(&bytes);
                }
                _ => {
                    let bytes = if big {
                        value.to_be_bytes()
                    } else {
                        value.to_le_bytes()
                    };
                    destination.copy_from_slice(&bytes);
                }
            }
            Ok(Value::undefined())
        }
        op if op.starts_with("записатьпобитовое") => {
            if args.len() < 2 || args.len() > 3 {
                return Err(RuntimeError::Bsl("Неверное число аргументов".into()));
            }
            let offset = value_to_i64(runtime, args[0])?;
            let source = value_bytes(runtime, args[1])?;
            let length = match args.get(2).copied() {
                Some(value) => value_to_i64(runtime, value)?,
                None => source.len() as i64,
            };
            let (start, len, read_only) = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => (state.start, state.len, state.read_only),
                _ => return Err(RuntimeError::InvalidOperand("Ожидался буфер".into())),
            };
            if read_only {
                return Err(RuntimeError::Bsl("Буфер доступен только для чтения".into()));
            }
            let (offset, length) = check_range(offset, length, len)?;
            if length > source.len() {
                return Err(flow_error());
            }
            let storage = match runtime.heap.get(id)? {
                HeapObject::BinaryBuffer(state) => state.storage.clone(),
                _ => unreachable!(),
            };
            let mut storage = storage.borrow_mut();
            for index in 0..length {
                let dst = &mut storage[start + offset + index];
                let src = source[index];
                *dst = match op {
                    "записатьпобитовоеи" => *dst & src,
                    "записатьпобитовоеили" => *dst | src,
                    "записатьпобитовоеине" => *dst & !src,
                    _ => *dst ^ src,
                };
            }
            Ok(Value::undefined())
        }
        "установитьтолькодлячтения" | "установитьтолькочтение" =>
        {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl("Метод не принимает аргументов".into()));
            }
            if let HeapObject::BinaryBuffer(state) = runtime.heap.get_mut(id)? {
                state.read_only = true;
            }
            Ok(Value::undefined())
        }
        "разделить" => {
            if args.len() != 1 {
                return Err(RuntimeError::Bsl(
                    "Метод Разделить ожидает 1 аргумент".into(),
                ));
            }
            let mut delimiters: Vec<Vec<u8>> = Vec::new();
            if args[0].tag() == ValueTag::Obj {
                if let Some(obj) = args[0].as_obj() {
                    if let Ok(HeapObject::Array(items) | HeapObject::FixedArray(items)) =
                        runtime.heap.get(obj)
                    {
                        let items = items.clone();
                        for item in items {
                            delimiters.push(value_bytes(runtime, item)?);
                        }
                    } else {
                        delimiters.push(value_bytes(runtime, args[0])?);
                    }
                }
            } else {
                delimiters.push(value_bytes(runtime, args[0])?);
            }
            delimiters.retain(|delimiter| !delimiter.is_empty());
            let bytes = value_bytes(runtime, Value::obj(id))?;
            let mut parts: Vec<Value> = Vec::new();
            let mut segment_start = 0usize;
            let mut pos = 0usize;
            while pos < bytes.len() {
                let matched = delimiters
                    .iter()
                    .filter(|delimiter| bytes[pos..].starts_with(delimiter.as_slice()))
                    .map(|delimiter| delimiter.len())
                    .max();
                if let Some(length) = matched {
                    parts.push(new_from_bytes(runtime, bytes[segment_start..pos].to_vec()));
                    pos += length;
                    segment_start = pos;
                } else {
                    pos += 1;
                }
            }
            parts.push(new_from_bytes(runtime, bytes[segment_start..].to_vec()));
            Ok(runtime.alloc_array(parts))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn hex_digits(text: &str) -> Vec<u8> {
    let mut digits = Vec::new();
    for character in text.chars() {
        if let Some(value) = character.to_digit(16) {
            digits.push(value as u8);
        }
    }
    digits
}

fn decode_hex_lenient(text: &str) -> Vec<u8> {
    let digits = hex_digits(text);
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (pair[0] << 4) | pair[1])
        .collect()
}

fn decode_hex_strict(text: &str) -> Result<Vec<u8>, RuntimeError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut digits = Vec::new();
    for character in trimmed.chars() {
        if character.is_whitespace() {
            continue;
        }
        let Some(value) = character.to_digit(16) else {
            return Err(RuntimeError::Bsl(
                "Неверный формат шестнадцатеричной строки".to_string(),
            ));
        };
        digits.push(value as u8);
    }
    if digits.len() % 2 != 0 {
        return Err(RuntimeError::Bsl(
            "Неверный формат шестнадцатеричной строки".to_string(),
        ));
    }
    Ok(digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (pair[0] << 4) | pair[1])
        .collect())
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0F) as usize] as char);
    }
    out
}

fn base64_decode_lenient(text: &str) -> Vec<u8> {
    // Reject malformed padding/length instead of accepting partial data:
    // OneScript returns empty bytes for invalid Base64 strings.
    let compact: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if compact.is_empty() {
        return Vec::new();
    }
    if compact.len() % 4 != 0 {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&compact);
    base64_decode(&text).unwrap_or_default()
}

fn expect_args(name: &str, args: &[Value], min: usize, max: usize) -> Result<(), RuntimeError> {
    if args.len() < min {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > max {
        return Err(RuntimeError::TypeMismatch {
            expected: "неверное число аргументов",
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

pub(crate) fn call_builtin(
    runtime: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Option<Result<Value, RuntimeError>> {
    let result = match name {
        "получитьбуфердвоичныхданныхизстроки" => (|| {
            expect_args(name, args, 1, 3)?;
            let text = string_arg(&runtime.heap, args[0])?;
            let encoding = crate::streams::optional_text_encoding(runtime, args.get(1).copied())?;
            let bom = crate::streams::parse_bom_flag(runtime, args.get(2).copied())?;
            let bytes = filesystem::encode_binary_text(
                &text,
                encoding.unwrap_or(TextEncoding::Utf8NoBom),
                bom,
            );
            Ok(new_from_bytes(runtime, bytes))
        })(),
        "получитьстрокуизбуферадвоичныхданных" => (|| {
            expect_args(name, args, 1, 2)?;
            let bytes = value_bytes(runtime, args[0])?;
            let encoding = crate::streams::optional_text_encoding(runtime, args.get(1).copied())?;
            Ok(runtime.alloc_string(&filesystem::decode_binary_text(&bytes, encoding)))
        })(),
        "получитьбуфердвоичныхданныхиздвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                Ok(new_from_bytes(runtime, value_bytes(runtime, args[0])?))
            })()
        }
        "получитьдвоичныеданныеизбуферадвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                Ok(new_binary_data(runtime, value_bytes(runtime, args[0])?))
            })()
        }
        "получитьhexстрокуиздвоичныхданных" | "получитьhexстрокуизбуферадвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                Ok(runtime.alloc_string(&hex_encode(&value_bytes(runtime, args[0])?)))
            })()
        }
        "получитьдвоичныеданныеизhexстроки" => (|| {
            expect_args(name, args, 1, 1)?;
            let text = string_arg(&runtime.heap, args[0])?;
            Ok(new_binary_data(runtime, decode_hex_lenient(&text)))
        })(),
        "получитьбуфердвоичныхданныхизhexстроки" => (|| {
            expect_args(name, args, 1, 1)?;
            let text = string_arg(&runtime.heap, args[0])?;
            Ok(new_from_bytes(runtime, decode_hex_strict(&text)?))
        })(),
        "получитьбуфердвоичныхданныхизhexбуферадвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                let bytes = value_bytes(runtime, args[0])?;
                let text = filesystem::decode_binary_text(&bytes, None);
                Ok(new_from_bytes(runtime, decode_hex_lenient(&text)))
            })()
        }
        "получитьдвоичныеданныеизhexдвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                let bytes = value_bytes(runtime, args[0])?;
                let text = filesystem::decode_binary_text(&bytes, None);
                Ok(new_binary_data(runtime, decode_hex_lenient(&text)))
            })()
        }
        "получитьhexбуфердвоичныхданныхизбуферадвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                let bytes = value_bytes(runtime, args[0])?;
                let encoded = hex_encode(&bytes);
                Ok(new_from_bytes(runtime, encoded.into_bytes()))
            })()
        }
        "получитьhexдвоичныеданныеиздвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                let bytes = value_bytes(runtime, args[0])?;
                Ok(new_binary_data(runtime, hex_encode(&bytes).into_bytes()))
            })()
        }
        "получитьbase64строкуиздвоичныхданных" | "получитьbase64строкуизбуферадвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                let bytes = value_bytes(runtime, args[0])?;
                Ok(runtime.alloc_string(&base64_encode(&bytes)))
            })()
        }
        "получитьдвоичныеданныеизbase64строки" => (|| {
            expect_args(name, args, 1, 1)?;
            let text = string_arg(&runtime.heap, args[0])?;
            Ok(new_binary_data(runtime, base64_decode_lenient(&text)))
        })(),
        "получитьдвоичныеданныеизbase64двоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                let bytes = value_bytes(runtime, args[0])?;
                let text = filesystem::decode_binary_text(&bytes, None);
                Ok(new_binary_data(runtime, base64_decode_lenient(&text)))
            })()
        }
        "получитьбуфердвоичныхданныхизbase64строки" => (|| {
            expect_args(name, args, 1, 1)?;
            let text = string_arg(&runtime.heap, args[0])?;
            Ok(new_from_bytes(runtime, base64_decode_lenient(&text)))
        })(
        ),
        "получитьbase64буфердвоичныхданныхизбуферадвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                let bytes = value_bytes(runtime, args[0])?;
                Ok(new_from_bytes(runtime, base64_encode(&bytes).into_bytes()))
            })()
        }
        "получитьбуфердвоичныхданныхизbase64буферадвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                let bytes = value_bytes(runtime, args[0])?;
                let text = filesystem::decode_binary_text(&bytes, None);
                Ok(new_from_bytes(runtime, base64_decode_lenient(&text)))
            })()
        }
        "получитьbase64двоичныеданныеиздвоичныхданных" => {
            (|| {
                expect_args(name, args, 1, 1)?;
                let bytes = value_bytes(runtime, args[0])?;
                Ok(new_binary_data(runtime, base64_encode(&bytes).into_bytes()))
            })()
        }
        "соединитьдвоичныеданные" => (|| {
            expect_args(name, args, 1, 1)?;
            let id = args[0].as_obj().ok_or_else(|| RuntimeError::TypeMismatch {
                expected: "Массив",
                actual: ops::type_name(&runtime.heap, args[0]),
            })?;
            let items = match runtime.heap.get(id)? {
                HeapObject::Array(items) | HeapObject::FixedArray(items) => items.clone(),
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Массив",
                        actual: ops::type_name(&runtime.heap, args[0]),
                    })
                }
            };
            let mut joined = Vec::new();
            for item in items {
                joined.extend_from_slice(&value_bytes(runtime, item)?);
            }
            Ok(new_binary_data(runtime, joined))
        })(),
        "разделитьдвоичныеданные" => (|| {
            expect_args(name, args, 2, 2)?;
            let bytes = value_bytes(runtime, args[0])?;
            let chunk_size = value_to_i64(runtime, args[1])?;
            if chunk_size <= 0 {
                return Err(RuntimeError::Bsl(
                    "Размер блока должен быть положительным".into(),
                ));
            }
            let chunk_size = chunk_size as usize;
            let mut parts = Vec::new();
            for chunk in bytes.chunks(chunk_size) {
                parts.push(new_binary_data(runtime, chunk.to_vec()));
            }
            Ok(runtime.alloc_array(parts))
        })(),
        _ => return None,
    };
    Some(result)
}

#[allow(dead_code)]
fn _check_buffer_id(runtime: &Runtime, value: Value) -> Result<ObjId, RuntimeError> {
    buffer_id(runtime, value)
}

#[allow(dead_code)]
fn _state_copy(runtime: &Runtime, value: Value) -> Result<BinaryBufferState, RuntimeError> {
    state_copy(runtime, value)
}

pub(crate) fn write_buffer_slice(
    runtime: &mut Runtime,
    target: Value,
    offset: usize,
    bytes: &[u8],
) -> Result<(), RuntimeError> {
    let id = buffer_id(runtime, target)?;
    let (start, len, read_only, storage) = match runtime.heap.get(id)? {
        HeapObject::BinaryBuffer(state) => (
            state.start,
            state.len,
            state.read_only,
            state.storage.clone(),
        ),
        _ => unreachable!(),
    };
    if read_only {
        return Err(RuntimeError::Bsl("Буфер доступен только для чтения".into()));
    }
    if offset > len || bytes.len() > len - offset {
        return Err(flow_error());
    }
    let mut storage = storage.borrow_mut();
    let position = start + offset;
    if position + bytes.len() > storage.len() {
        return Err(flow_error());
    }
    storage[position..position + bytes.len()].copy_from_slice(bytes);
    Ok(())
}

pub(crate) fn read_buffer_slice(
    runtime: &Runtime,
    source: Value,
    offset: usize,
    length: usize,
) -> Result<Vec<u8>, RuntimeError> {
    let bytes = value_bytes(runtime, source)?;
    if offset > bytes.len() || length > bytes.len() - offset {
        return Err(flow_error());
    }
    Ok(bytes[offset..offset + length].to_vec())
}
