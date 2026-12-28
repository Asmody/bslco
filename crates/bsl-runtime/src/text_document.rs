//! BSL `ТекстовыйДокумент` object: an editable list of UTF-16 lines with
//! reference-compatible line manipulation and text file read/write.

use crate::error::RuntimeError;
use crate::filesystem;
use crate::heap::{HeapObject, TextDocumentState, TextEncoding};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

const DOCUMENT_TYPE_ERROR: &str = "Ожидался объект ТекстовыйДокумент";

pub(crate) fn is_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "добавитьстроку"
            | "вставитьстроку"
            | "удалитьстроку"
            | "заменитьстроку"
            | "получитьстроку"
            | "получитьтекст"
            | "количествострок"
            | "записать"
            | "прочитать"
            | "установитьтекст"
    )
}

pub(crate) fn new_text_document(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    expect_args("ТекстовыйДокумент", args, 0, 0)?;
    let id = runtime
        .heap
        .alloc(HeapObject::TextDocument(TextDocumentState {
            lines: Vec::new(),
            used_file_name: Vec::new(),
        }));
    Ok(Value::obj(id))
}

fn text_document_state(runtime: &Runtime, id: ObjId) -> Result<&TextDocumentState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::TextDocument(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            DOCUMENT_TYPE_ERROR.to_string(),
        )),
    }
}

fn text_document_state_mut(
    runtime: &mut Runtime,
    id: ObjId,
) -> Result<&mut TextDocumentState, RuntimeError> {
    match runtime.heap.get_mut(id)? {
        HeapObject::TextDocument(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            DOCUMENT_TYPE_ERROR.to_string(),
        )),
    }
}

pub(crate) fn get_property(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    if matches!(
        crate::ops::lower_name(name).as_str(),
        "используемоеимяфайла" | "usedfilename"
    ) {
        let units = text_document_state(runtime, id)?.used_file_name.clone();
        return Ok(Some(runtime.alloc_string_utf16(units)));
    }
    Ok(None)
}

pub(crate) fn set_property(
    _runtime: &mut Runtime,
    _id: ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    if matches!(
        crate::ops::lower_name(name).as_str(),
        "используемоеимяфайла" | "usedfilename"
    ) {
        return Err(RuntimeError::Bsl(
            "Свойство ИспользуемоеИмяФайла недоступно для записи".to_string(),
        ));
    }
    Err(RuntimeError::UnknownMember(name.to_string()))
}

fn expect_args(
    name: &str,
    args: &[Value],
    required: usize,
    max: usize,
) -> Result<(), RuntimeError> {
    if args.len() < required {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > max {
        let expected = match (required, max) {
            (0, 0) => "0 аргументов",
            (1, 1) => "1 аргумент",
            (2, 2) => "2 аргумента",
            (1, 3) => "от 1 до 3 аргументов",
            _ => "аргументы",
        };
        return Err(RuntimeError::TypeMismatch {
            expected,
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

fn text_units(runtime: &Runtime, value: Value) -> Result<Vec<u16>, RuntimeError> {
    if value.tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&runtime.heap, value),
        });
    }
    Ok(ops::string_units(&runtime.heap, value)?.to_vec())
}

fn path_from_value(
    runtime: &Runtime,
    value: Value,
    expected: &'static str,
) -> Result<String, RuntimeError> {
    match value.tag() {
        ValueTag::Str => ops::decode_string(&runtime.heap, value),
        ValueTag::Obj => {
            if let Some(id) = value.as_obj() {
                if let Ok(HeapObject::File(state)) = runtime.heap.get(id) {
                    return Ok(state.source.clone());
                }
            }
            Err(RuntimeError::TypeMismatch {
                expected,
                actual: ops::type_name(&runtime.heap, value),
            })
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected,
            actual: ops::type_name(&runtime.heap, value),
        }),
    }
}

fn require_path(raw: &str) -> Result<String, RuntimeError> {
    let path = filesystem::sanitize_path(raw);
    if path.is_empty() {
        return Err(RuntimeError::Bsl(
            "Недостаточно фактических параметров: не указан путь файла".to_string(),
        ));
    }
    Ok(path)
}

fn optional_separator(
    runtime: &Runtime,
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
            Ok(Some(ops::decode_string(&runtime.heap, value)?))
        }
        Some(value) => Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&runtime.heap, value),
        }),
    }
}

fn split_newlines(units: &[u16]) -> Vec<Vec<u16>> {
    if units.is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    while index < units.len() {
        match units[index] {
            13 => {
                lines.push(units[start..index].to_vec());
                index += 1;
                if units.get(index) == Some(&10) {
                    index += 1;
                }
                start = index;
            }
            10 => {
                lines.push(units[start..index].to_vec());
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }
    if start < units.len() {
        lines.push(units[start..].to_vec());
    }
    lines
}

fn split_on_separator(units: &[u16], separator: &[u16]) -> Vec<Vec<u16>> {
    if units.is_empty() {
        return Vec::new();
    }
    if separator.is_empty() {
        return split_newlines(units);
    }
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    while index + separator.len() <= units.len() {
        if &units[index..index + separator.len()] == separator {
            lines.push(units[start..index].to_vec());
            index += separator.len();
            start = index;
        } else {
            index += 1;
        }
    }
    if start < units.len() {
        lines.push(units[start..].to_vec());
    }
    lines
}

/// Parses text passed to line-manipulation methods; unlike file or document
/// text parsing, an empty argument produces one empty line.
fn parse_line_argument(units: &[u16]) -> Vec<Vec<u16>> {
    if units.is_empty() {
        vec![Vec::new()]
    } else {
        split_newlines(units)
    }
}

fn insertion_position(index: i64, len: usize) -> usize {
    let position = index.saturating_sub(1).max(0);
    let max = i64::try_from(len).unwrap_or(i64::MAX);
    usize::try_from(position.min(max)).unwrap_or(len)
}

pub(crate) fn call_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "добавитьстроку" => {
            expect_args(name, &args, 1, 1)?;
            let units = text_units(runtime, args[0])?;
            let new_lines = parse_line_argument(&units);
            text_document_state_mut(runtime, id)?
                .lines
                .extend(new_lines);
            Ok(Value::undefined())
        }
        "вставитьстроку" => {
            expect_args(name, &args, 2, 2)?;
            let index = ops::index_to_i64(&runtime.heap, args[0])?;
            let units = text_units(runtime, args[1])?;
            let new_lines = parse_line_argument(&units);
            let position = {
                let len = text_document_state(runtime, id)?.lines.len();
                insertion_position(index, len)
            };
            text_document_state_mut(runtime, id)?
                .lines
                .splice(position..position, new_lines);
            Ok(Value::undefined())
        }
        "удалитьстроку" => {
            expect_args(name, &args, 1, 1)?;
            let index = ops::index_to_i64(&runtime.heap, args[0])?;
            let position = {
                let len = text_document_state(runtime, id)?.lines.len();
                ops::one_based_position(index, len)?
            };
            text_document_state_mut(runtime, id)?.lines.remove(position);
            Ok(Value::undefined())
        }
        "заменитьстроку" => {
            expect_args(name, &args, 2, 2)?;
            let index = ops::index_to_i64(&runtime.heap, args[0])?;
            let units = text_units(runtime, args[1])?;
            let new_lines = parse_line_argument(&units);
            let position = {
                let len = text_document_state(runtime, id)?.lines.len();
                ops::one_based_position(index, len)?
            };
            text_document_state_mut(runtime, id)?
                .lines
                .splice(position..position + 1, new_lines);
            Ok(Value::undefined())
        }
        "получитьстроку" => {
            expect_args(name, &args, 1, 1)?;
            if !matches!(args[0].tag(), ValueTag::Int | ValueTag::Decimal) {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Число",
                    actual: ops::type_name(&runtime.heap, args[0]),
                });
            }
            let index = match ops::index_to_i64(&runtime.heap, args[0]) {
                Ok(index) => index,
                Err(_) => return Ok(runtime.alloc_string("")),
            };
            let units = {
                let state = text_document_state(runtime, id)?;
                match ops::one_based_position(index, state.lines.len()) {
                    Ok(position) => state.lines[position].clone(),
                    Err(_) => Vec::new(),
                }
            };
            Ok(runtime.alloc_string_utf16(units))
        }
        "получитьтекст" => {
            expect_args(name, &args, 0, 0)?;
            let units = {
                let state = text_document_state(runtime, id)?;
                let capacity: usize = state.lines.iter().map(|line| line.len() + 1).sum();
                let mut units = Vec::with_capacity(capacity);
                for line in &state.lines {
                    units.extend_from_slice(line);
                    units.push(10);
                }
                units
            };
            Ok(runtime.alloc_string_utf16(units))
        }
        "количествострок" => {
            expect_args(name, &args, 0, 0)?;
            let len = text_document_state(runtime, id)?.lines.len();
            Ok(Value::int(i64::try_from(len).unwrap_or(i64::MAX)))
        }
        "записать" => {
            expect_args(name, &args, 1, 3)?;
            let raw_path = path_from_value(runtime, args[0], "Строка или Файл")?;
            let path = require_path(&raw_path)?;
            let encoding = runtime
                .parse_optional_text_encoding(args.get(1).copied())?
                .unwrap_or(TextEncoding::Utf8);
            let separator = optional_separator(runtime, args.get(2).copied())?
                .unwrap_or_else(|| "\r\n".to_string());
            let bytes = {
                let state = text_document_state(runtime, id)?;
                if state.lines.is_empty() {
                    Vec::new()
                } else {
                    let separator_units = crate::encode_utf16(&separator);
                    let estimated: usize = state
                        .lines
                        .iter()
                        .map(|line| line.len() + separator_units.len())
                        .sum();
                    let mut bytes = Vec::with_capacity(
                        estimated + usize::from(encoding == TextEncoding::Utf8) * 3,
                    );
                    if encoding == TextEncoding::Utf8 {
                        bytes.extend_from_slice(&filesystem::UTF8_BOM);
                    }
                    for line in &state.lines {
                        filesystem::encode_utf16_into(line, encoding, &mut bytes);
                        filesystem::encode_utf16_into(&separator_units, encoding, &mut bytes);
                    }
                    bytes
                }
            };
            filesystem::write_binary_file(&path, &bytes)?;
            let used_file_name = crate::encode_utf16(&path);
            text_document_state_mut(runtime, id)?.used_file_name = used_file_name;
            Ok(Value::undefined())
        }
        "прочитать" => {
            expect_args(name, &args, 1, 3)?;
            let raw_path = path_from_value(runtime, args[0], "Строка или Файл")?;
            let path = require_path(&raw_path)?;
            let encoding = runtime.parse_optional_text_encoding(args.get(1).copied())?;
            let separator = optional_separator(runtime, args.get(2).copied())?;
            let bytes = filesystem::read_binary_file(&path)?;
            let units = filesystem::decode_text_units(&bytes, encoding);
            let lines = match separator {
                Some(separator) if !separator.is_empty() => {
                    let separator_units = crate::encode_utf16(&separator);
                    split_on_separator(&units, &separator_units)
                }
                _ => split_newlines(&units),
            };
            let used_file_name = crate::encode_utf16(&path);
            let state = text_document_state_mut(runtime, id)?;
            state.lines = lines;
            state.used_file_name = used_file_name;
            Ok(Value::undefined())
        }
        "установитьтекст" => {
            expect_args(name, &args, 1, 1)?;
            let units = text_units(runtime, args[0])?;
            let lines = parse_line_argument(&units);
            text_document_state_mut(runtime, id)?.lines = lines;
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}
