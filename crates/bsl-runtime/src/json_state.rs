//! Streaming JSON writer/reader state, parameters and date serialization.

use crate::datetime;
use crate::error::RuntimeError;
use crate::filesystem;
use crate::heap::{
    HeapObject, JsonReaderFrameState, JsonReaderState, JsonWriteFrameState,
    JsonWriteParamsState, JsonWriteTargetState, JsonWriterState,
};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

const TYPE_NULL: u8 = 0;
const TYPE_PROPERTY: u8 = 2;
const TYPE_ARRAY_END: u8 = 3;
const TYPE_OBJECT_END: u8 = 4;
const TYPE_ARRAY_START: u8 = 5;
const TYPE_OBJECT_START: u8 = 6;
const TYPE_NOTHING: u8 = 7;
const TYPE_STRING: u8 = 8;
const TYPE_NUMBER: u8 = 9;
const TYPE_BOOL: u8 = 10;

fn bsl_error(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(message.into())
}

pub(crate) fn json_error_for_reader(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(format!("Недопустимый формат JSON: {}", message.into()))
}

fn enum_name(rt: &Runtime, value: Value, expected: &str) -> Option<String> {
    if let Some(id) = value.as_obj() {
        if let Ok(HeapObject::EnumValue {
            enum_name,
            value_name,
        }) = rt.heap.get(id)
        {
            if enum_name.eq_ignore_ascii_case(expected) {
                return Some(value_name.clone());
            }
        }
    }
    None
}

fn enum_lower(rt: &Runtime, value: Value, expected: &str) -> Option<String> {
    enum_name(rt, value, expected).map(|name| ops::lower_name(&name).into_owned())
}

fn string_arg(rt: &Runtime, value: Value) -> Result<String, RuntimeError> {
    if value.tag() == ValueTag::Str {
        ops::decode_string(&rt.heap, value)
    } else {
        Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&rt.heap, value),
        })
    }
}

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

pub(crate) fn new_write_params(
    rt: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() > 9 {
        return Err(bsl_error("Слишком много аргументов для конструктора ПараметрыЗаписиJSON"));
    }
    let mut params = JsonWriteParamsState::default();
    if let Some(value) = args.first().copied() {
        if !matches!(value.tag(), ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted) {
            let name = enum_lower(rt, value, "ПереносСтрокJSON").ok_or_else(|| {
                RuntimeError::TypeMismatch {
                    expected: "ПереносСтрокJSON",
                    actual: ops::type_name(&rt.heap, value),
                }
            })?;
            params.newline = match name.as_str() {
                "windows" => 1,
                "unix" => 2,
                "нет" | "none" => 3,
                _ => 0,
            };
        }
    }
    if let Some(value) = args.get(1).copied() {
        if !matches!(value.tag(), ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted) {
            params.indent = string_arg(rt, value)?;
        }
    }
    if let Some(value) = args.get(2).copied() {
        if !matches!(value.tag(), ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted) {
            if value.tag() != ValueTag::Bool {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Булево",
                    actual: ops::type_name(&rt.heap, value),
                });
            }
            params.double_quotes = value.as_bool().unwrap_or(true);
        }
    }
    if let Some(value) = args.get(3).copied() {
        if !matches!(value.tag(), ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted) {
            let name = enum_lower(rt, value, "ЭкранированиеСимволовJSON").ok_or_else(|| {
                RuntimeError::TypeMismatch {
                    expected: "ЭкранированиеСимволовJSON",
                    actual: ops::type_name(&rt.heap, value),
                }
            })?;
            params.escape_mode = match name.as_str() {
                "символывнеascii" | "nonascii" => 1,
                "символывнеbmp" | "nonbmp" => 2,
                _ => 0,
            };
        }
    }
    let bool_flag = |rt: &Runtime, index: usize, default: bool| -> Result<bool, RuntimeError> {
        match args.get(index).copied() {
            None => Ok(default),
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
                ) =>
            {
                Ok(default)
            }
            Some(value) if value.tag() == ValueTag::Bool => {
                Ok(value.as_bool().unwrap_or(default))
            }
            Some(value) => Err(RuntimeError::TypeMismatch {
                expected: "Булево",
                actual: ops::type_name(&rt.heap, value),
            }),
        }
    };
    params.escape_angle = bool_flag(rt, 4, false)?;
    params.escape_line_sep = bool_flag(rt, 5, true)?;
    params.escape_ampersand = bool_flag(rt, 6, false)?;
    params.escape_single_quote = bool_flag(rt, 7, false)?;
    params.escape_slash = bool_flag(rt, 8, false)?;
    let id = rt
        .heap
        .alloc(HeapObject::JsonWriteParams(Box::new(params)));
    Ok(Value::obj(id))
}

pub(crate) fn write_params_get_property_mut(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let params = match rt.heap.get(id)? {
        HeapObject::JsonWriteParams(state) => (**state).clone(),
        _ => return Ok(None),
    };
    let lower = ops::lower_name(name);
    let value = match lower.as_str() {
        "переносстрок" | "linebreaks" => {
            let name = match params.newline {
                1 => "Windows",
                2 => "Unix",
                3 => "Нет",
                _ => "Авто",
            };
            rt.alloc_enum_value("ПереносСтрокJSON", name)
        }
        "символыотступа" | "indentsymbols" => rt.alloc_string(&params.indent),
        "использоватьдвойныекавычки" => Value::bool(params.double_quotes),
        "экранированиесимволов" => {
            let name = match params.escape_mode {
                1 => "СимволыВнеASCII",
                2 => "СимволыВнеBMP",
                _ => "Нет",
            };
            rt.alloc_enum_value("ЭкранированиеСимволовJSON", name)
        }
        "экранироватьугловыескобки" => Value::bool(params.escape_angle),
        "экранироватьразделителистрок" => Value::bool(params.escape_line_sep),
        "экранироватьамперсанд" => Value::bool(params.escape_ampersand),
        "экранироватьодинарныекавычки" => Value::bool(params.escape_single_quote),
        "экранироватьслеш" => Value::bool(params.escape_slash),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

fn writer_state(rt: &Runtime, id: ObjId) -> Result<JsonWriterState, RuntimeError> {
    match rt.heap.get(id)? {
        HeapObject::JsonWriter(state) => Ok((**state).clone()),
        _ => Err(bsl_error("Ожидался объект ЗаписьJSON")),
    }
}

fn store_writer_state(rt: &mut Runtime, id: ObjId, state: JsonWriterState) -> Result<(), RuntimeError> {
    match rt.heap.get_mut(id)? {
        HeapObject::JsonWriter(slot) => {
            **slot = state;
            Ok(())
        }
        _ => Err(bsl_error("Ожидался объект ЗаписьJSON")),
    }
}

fn newline_str(params: &JsonWriteParamsState) -> &'static str {
    match params.newline {
        1 => "\r\n",
        2 => "\n",
        3 => "",
        _ => {
            if cfg!(windows) {
                "\r\n"
            } else {
                "\n"
            }
        }
    }
}

fn push_str(text: &mut Vec<u16>, value: &str) {
    text.extend(value.encode_utf16());
}

fn push_newline_indent(state: &mut JsonWriterState, depth: usize) {
    let newline = newline_str(&state.params);
    push_str(&mut state.text, newline);
    if !state.params.indent.is_empty() {
        for _ in 0..depth {
            let indent = state.params.indent.clone();
            push_str(&mut state.text, &indent);
        }
    }
}

fn escape_unit(out: &mut String, unit: u16) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push_str("\\u");
    for shift in [12u32, 8, 4, 0] {
        out.push(HEX[((u32::from(unit) >> shift) & 0x0F) as usize] as char);
    }
}

fn encode_json_string(units: &[u16], params: &JsonWriteParamsState) -> String {
    let delimiter = if params.double_quotes { '"' } else { '\'' };
    let mut out = String::with_capacity(units.len() + 2);
    out.push(delimiter);
    let mut index = 0usize;
    while index < units.len() {
        let unit = units[index];
        let codepoint_char = char::from_u32(u32::from(unit));
        let mut consumed = 1usize;
        let mut character = codepoint_char;
        let mut is_non_bmp = false;
        if (0xD800..=0xDBFF).contains(&unit)
            && index + 1 < units.len()
            && (0xDC00..=0xDFFF).contains(&units[index + 1])
        {
            let code = 0x10000
                + ((u32::from(unit) - 0xD800) << 10)
                + (u32::from(units[index + 1]) - 0xDC00);
            character = char::from_u32(code);
            consumed = 2;
            is_non_bmp = true;
        }
        if params.escape_mode == 1 && unit > 0x7F {
            for offset in 0..consumed {
                escape_unit(&mut out, units[index + offset]);
            }
            index += consumed;
            continue;
        }
        if params.escape_mode == 2 && is_non_bmp {
            for offset in 0..consumed {
                escape_unit(&mut out, units[index + offset]);
            }
            index += consumed;
            continue;
        }
        match character {
            Some(ch) => {
                match ch {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\u{08}' => out.push_str("\\b"),
                    '\u{0C}' => out.push_str("\\f"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    '\u{2028}' | '\u{2029}' if params.escape_line_sep => {
                        escape_unit(&mut out, unit);
                    }
                    '<' if params.escape_angle => escape_unit(&mut out, unit),
                    '>' if params.escape_angle => escape_unit(&mut out, unit),
                    '&' if params.escape_ampersand => escape_unit(&mut out, unit),
                    '\'' if params.escape_single_quote => escape_unit(&mut out, unit),
                    '/' if params.escape_slash => out.push_str("\\/"),
                    '\'' if delimiter == '\'' => escape_unit(&mut out, unit),
                    ch if (ch as u32) < 0x20 => escape_unit(&mut out, unit),
                    ch if ch == delimiter => {
                        out.push('\\');
                        out.push(ch);
                    }
                    ch => out.push(ch),
                }
            }
            None => escape_unit(&mut out, unit),
        }
        index += consumed;
    }
    out.push(delimiter);
    out
}

fn encode_json_string_value(rt: &Runtime, value: Value, params: &JsonWriteParamsState) -> Result<String, RuntimeError> {
    let units = ops::string_units(&rt.heap, value)?;
    Ok(encode_json_string(units, params))
}

fn before_value(state: &mut JsonWriterState) -> Result<(), RuntimeError> {
    let Some(parent) = state.stack.last().copied() else {
        return Ok(());
    };
    if parent.is_object {
        if !state.awaiting_value {
            return Err(bsl_error("Перед значением свойства должно быть задано имя свойства"));
        }
        state.awaiting_value = false;
    } else {
        if parent.count > 0 {
            push_str(&mut state.text, ",");
        }
        let depth = state.stack.len();
        push_newline_indent(state, depth);
        if let Some(parent) = state.stack.last_mut() {
            parent.count += 1;
        }
    }
    Ok(())
}

fn write_property_name(state: &mut JsonWriterState, key: &str) {
    let encoded = {
        let units: Vec<u16> = key.encode_utf16().collect();
        encode_json_string(&units, &state.params)
    };
    if let Some(parent) = state.stack.last_mut() {
        if parent.count > 0 {
            push_str(&mut state.text, ",");
        }
        parent.count += 1;
    }
    let depth = state.stack.len();
    push_newline_indent(state, depth);
    push_str(&mut state.text, &encoded);
    push_str(&mut state.text, ": ");
    state.awaiting_value = true;
}

fn start_container(state: &mut JsonWriterState, is_object: bool) -> Result<(), RuntimeError> {
    before_value(state)?;
    push_str(&mut state.text, if is_object { "{" } else { "[" });
    state.stack.push(JsonWriteFrameState {
        is_object,
        count: 0,
    });
    state.awaiting_value = false;
    Ok(())
}

fn end_container(state: &mut JsonWriterState, is_object: bool) -> Result<(), RuntimeError> {
    let frame = state
        .stack
        .pop()
        .ok_or_else(|| bsl_error("Не открыт объект или массив JSON"))?;
    if frame.is_object != is_object {
        return Err(bsl_error("Несоответствие закрывающего элемента JSON"));
    }
    if frame.count == 0 {
        push_str(&mut state.text, if is_object { "}" } else { "]" });
    } else {
        let depth = state.stack.len();
        push_newline_indent(state, depth);
        push_str(&mut state.text, if is_object { "}" } else { "]" });
    }
    Ok(())
}

fn format_number(value: Value, rt: &Runtime, exponent: bool) -> Result<String, RuntimeError> {
    match value.tag() {
        ValueTag::Int => {
            let number = value.as_int().unwrap_or(0);
            if exponent {
                Ok(format_scientific(number as f64))
            } else {
                Ok(number.to_string())
            }
        }
        ValueTag::Decimal => {
            let decimal = ops::decimal_from_value(&rt.heap, value)?;
            if exponent {
                let number: f64 = decimal
                    .to_string()
                    .parse()
                    .map_err(|_| bsl_error("Ошибка преобразования числа JSON"))?;
                Ok(format_scientific(number))
            } else {
                Ok(decimal.to_string())
            }
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected: "Число",
            actual: ops::type_name(&rt.heap, value),
        }),
    }
}

fn format_scientific(number: f64) -> String {
    let text = format!("{:.6E}", number);
    // Rust emits `1.000000E3`; JSON accepts it, but match .NET style with
    // explicit exponent sign and at least three digits for stability.
    if let Some((mantissa, exponent)) = text.split_once('E') {
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let sign = if exponent >= 0 { '+' } else { '-' };
        format!("{mantissa}E{sign}{:03}", exponent.abs())
    } else {
        text
    }
}

fn emit_scalar(
    rt: &mut Runtime,
    state: &mut JsonWriterState,
    value: Value,
    exponent: bool,
) -> Result<(), RuntimeError> {
    before_value(state)?;
    match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
            push_str(&mut state.text, "null");
        }
        ValueTag::Bool => {
            push_str(
                &mut state.text,
                if value.as_bool().unwrap_or(false) {
                    "true"
                } else {
                    "false"
                },
            );
        }
        ValueTag::Int | ValueTag::Decimal => {
            let text = format_number(value, rt, exponent)?;
            push_str(&mut state.text, &text);
        }
        ValueTag::Str => {
            let text = encode_json_string_value(rt, value, &state.params)?;
            push_str(&mut state.text, &text);
        }
        ValueTag::Date | ValueTag::EmptyDate => {
            let ticks = value
                .as_date_ticks()
                .unwrap_or_else(datetime::year_one_ticks);
            let text = datetime::format_iso_naive(ticks);
            let encoded = encode_json_string(
                &text.encode_utf16().collect::<Vec<_>>(),
                &state.params,
            );
            push_str(&mut state.text, &encoded);
        }
        ValueTag::Obj => {
            return Err(bsl_error(format!(
                "Недопустимый тип значения для записи JSON: {}",
                ops::type_name(&rt.heap, value)
            )));
        }
        _ => {
            return Err(bsl_error(format!(
                "Недопустимый тип значения для записи JSON: {}",
                ops::type_name(&rt.heap, value)
            )));
        }
    }
    Ok(())
}

fn emit_value(
    rt: &mut Runtime,
    state: &mut JsonWriterState,
    value: Value,
) -> Result<(), RuntimeError> {
    match value.tag() {
        ValueTag::Obj => {
            let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match rt.heap.get(id)? {
                HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
                    let fields = fields.clone();
                    start_container(state, true)?;
                    for (key, item) in fields {
                        write_property_name(state, &key);
                        emit_value(rt, state, item)?;
                    }
                    end_container(state, true)
                }
                HeapObject::Array(items) | HeapObject::FixedArray(items) => {
                    let items = items.clone();
                    start_container(state, false)?;
                    for item in items {
                        emit_value(rt, state, item)?;
                    }
                    end_container(state, false)
                }
                HeapObject::Map(map) => {
                    let entries: Vec<(Value, Value)> =
                        map.live_entries().map(|(key, value)| (*key, *value)).collect();
                    start_container(state, true)?;
                    for (key, item) in entries {
                        if key.tag() == ValueTag::Str {
                            let key_text = ops::decode_string(&rt.heap, key)?;
                            write_property_name(state, &key_text);
                        } else {
                            let key_text = ops::value_to_string(&rt.heap, key)?;
                            write_property_name(state, &key_text);
                        }
                        emit_value(rt, state, item)?;
                    }
                    end_container(state, true)
                }
                HeapObject::FixedMap(entries) => {
                    let entries = entries.clone();
                    start_container(state, true)?;
                    for (key, item) in entries {
                        if key.tag() == ValueTag::Str {
                            let key_text = ops::decode_string(&rt.heap, key)?;
                            write_property_name(state, &key_text);
                        } else {
                            let key_text = ops::value_to_string(&rt.heap, key)?;
                            write_property_name(state, &key_text);
                        }
                        emit_value(rt, state, item)?;
                    }
                    end_container(state, true)
                }
                _ => emit_scalar(rt, state, value, false),
            }
        }
        _ => emit_scalar(rt, state, value, false),
    }
}

pub(crate) fn new_writer(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(RuntimeError::TypeMismatch {
            expected: "0 аргументов",
            actual: args.len().to_string(),
        });
    }
    let state = JsonWriterState {
        text: Vec::new(),
        params: JsonWriteParamsState::default(),
        target: JsonWriteTargetState::None,
        closed: false,
        stack: Vec::new(),
        awaiting_value: false,
    };
    let id = rt.heap.alloc(HeapObject::JsonWriter(Box::new(state)));
    Ok(Value::obj(id))
}

pub(crate) fn is_writer_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "установитьстроку"
            | "закрыть"
            | "открытьпоток"
            | "открытьфайл"
            | "записатьначалообъекта"
            | "записатьконецобъекта"
            | "записатьначаломассива"
            | "записатьконецмассива"
            | "записатьимясвойства"
            | "записатьзначение"
            | "записатьбезобработки"
    )
}

pub(crate) fn writer_get_property(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    if !matches!(ops::lower_name(name).as_str(), "параметры" | "parameters") {
        return Ok(None);
    }
    let params = match rt.heap.get(id)? {
        HeapObject::JsonWriter(state) => state.params.clone(),
        _ => return Ok(None),
    };
    let params_id = rt
        .heap
        .alloc(HeapObject::JsonWriteParams(Box::new(params)));
    Ok(Some(Value::obj(params_id)))
}

fn flush_writer(_rt: &mut Runtime, state: &mut JsonWriterState) -> Result<(), RuntimeError> {
    if state.text.is_empty() {
        return Ok(());
    }
    let bytes = crate::decode_utf16(&state.text).into_bytes();
    match state.target.clone() {
        JsonWriteTargetState::None => Ok(()),
        JsonWriteTargetState::Stream(stream) => {
            crate::streams::write_bytes(&stream, &bytes)?;
            state.text.clear();
            Ok(())
        }
        JsonWriteTargetState::File(path) => {
            std::fs::write(filesystem::os_path(&path), &bytes).map_err(|error| {
                RuntimeError::Bsl(format!("Ошибка записи файла JSON '{path}': {error}"))
            })?;
            state.text.clear();
            Ok(())
        }
    }
}

fn params_from_arg(
    rt: &Runtime,
    value: Option<Value>,
) -> Result<JsonWriteParamsState, RuntimeError> {
    let Some(value) = value else {
        return Ok(JsonWriteParamsState::default());
    };
    if matches!(
        value.tag(),
        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
    ) {
        return Ok(JsonWriteParamsState::default());
    }
    if let Some(id) = value.as_obj() {
        if let HeapObject::JsonWriteParams(state) = rt.heap.get(id)? {
            return Ok((**state).clone());
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "ПараметрыЗаписиJSON",
        actual: ops::type_name(&rt.heap, value),
    })
}

pub(crate) fn call_writer_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    let mut state = writer_state(rt, id)?;
    let lower = ops::lower_name(name);
    match lower.as_str() {
        "установитьстроку" => {
            if args.len() > 1 {
                return Err(bsl_error("метод УстановитьСтроку ожидает 0 или 1 аргумент"));
            }
            let params = params_from_arg(rt, args.first().copied())?;
            if matches!(
                state.target,
                JsonWriteTargetState::Stream(_) | JsonWriteTargetState::File(_)
            ) {
                flush_writer(rt, &mut state)?;
            }
            state.target = JsonWriteTargetState::None;
            state.text.clear();
            state.params = params;
            state.closed = false;
            state.stack.clear();
            state.awaiting_value = false;
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "открытьфайл" => {
            if args.is_empty() || args.len() > 3 {
                return Err(bsl_error("метод ОткрытьФайл ожидает от 1 до 3 аргументов"));
            }
            if args[0].tag() != ValueTag::Str {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&rt.heap, args[0]),
                });
            }
            let path = ops::decode_string(&rt.heap, args[0])?;
            // Validate the destination before touching the existing buffer.
            std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(filesystem::os_path(&path))
                .map_err(|error| {
                    RuntimeError::Bsl(format!("Ошибка открытия файла JSON '{path}': {error}"))
                })?;
            state.target = JsonWriteTargetState::File(path);
            state.text.clear();
            state.closed = false;
            state.stack.clear();
            state.awaiting_value = false;
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "открытьпоток" => {
            if args.len() != 1 {
                return Err(bsl_error("метод ОткрытьПоток ожидает 1 аргумент"));
            }
            let target = args[0];
            let stream = match target.as_obj().map(|target_id| rt.heap.get(target_id)) {
                Some(Ok(HeapObject::MemoryStream(stream))) => {
                    if !stream.writable {
                        return Err(RuntimeError::Bsl(
                            "Попытка записи в поток не поддерживающий запись".into(),
                        ));
                    }
                    stream.clone()
                }
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Поток",
                        actual: ops::type_name(&rt.heap, target),
                    })
                }
            };
            state.target = JsonWriteTargetState::Stream(stream);
            state.text.clear();
            state.closed = false;
            state.stack.clear();
            state.awaiting_value = false;
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "закрыть" => {
            if !args.is_empty() {
                return Err(bsl_error("метод Закрыть не принимает аргументов"));
            }
            if state.closed {
                return Err(bsl_error("ЗаписьJSON закрыт"));
            }
            flush_writer(rt, &mut state)?;
            let result = if matches!(state.target, JsonWriteTargetState::None) {
                let text = crate::decode_utf16(&state.text);
                state.text.clear();
                text
            } else {
                String::new()
            };
            state.closed = true;
            store_writer_state(rt, id, state)?;
            Ok(rt.alloc_string(&result))
        }
        "записатьначалообъекта" => {
            if !args.is_empty() {
                return Err(bsl_error("метод не принимает аргументов"));
            }
            if state.closed {
                return Err(bsl_error("ЗаписьJSON закрыт"));
            }
            start_container(&mut state, true)?;
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьконецобъекта" => {
            if !args.is_empty() {
                return Err(bsl_error("метод не принимает аргументов"));
            }
            if state.closed {
                return Err(bsl_error("ЗаписьJSON закрыт"));
            }
            end_container(&mut state, true)?;
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьначаломассива" => {
            if !args.is_empty() {
                return Err(bsl_error("метод не принимает аргументов"));
            }
            if state.closed {
                return Err(bsl_error("ЗаписьJSON закрыт"));
            }
            start_container(&mut state, false)?;
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьконецмассива" => {
            if !args.is_empty() {
                return Err(bsl_error("метод не принимает аргументов"));
            }
            if state.closed {
                return Err(bsl_error("ЗаписьJSON закрыт"));
            }
            end_container(&mut state, false)?;
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьимясвойства" => {
            if args.len() != 1 {
                return Err(bsl_error("метод ЗаписатьИмяСвойства ожидает 1 аргумент"));
            }
            if state.closed {
                return Err(bsl_error("ЗаписьJSON закрыт"));
            }
            let key = string_arg(rt, args[0])?;
            if !state.stack.last().map(|frame| frame.is_object).unwrap_or(false) {
                return Err(bsl_error("ЗаписатьИмяСвойства допустим только внутри объекта"));
            }
            write_property_name(&mut state, &key);
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьзначение" => {
            if args.is_empty() || args.len() > 2 {
                return Err(bsl_error("метод ЗаписатьЗначение ожидает от 1 до 2 аргументов"));
            }
            if state.closed {
                return Err(bsl_error("ЗаписьJSON закрыт"));
            }
            let exponent = match args.get(1).copied() {
                Some(value) if matches!(value.tag(), ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted) => false,
                Some(value) if value.tag() == ValueTag::Bool => value.as_bool().unwrap_or(false),
                Some(value) => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Булево",
                        actual: ops::type_name(&rt.heap, value),
                    })
                }
                None => false,
            };
            emit_scalar(rt, &mut state, args[0], exponent)?;
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьбезобработки" => {
            if args.len() != 1 {
                return Err(bsl_error("метод ЗаписатьБезОбработки ожидает 1 аргумент"));
            }
            if state.closed {
                return Err(bsl_error("ЗаписьJSON закрыт"));
            }
            let text = string_arg(rt, args[0])?;
            push_str(&mut state.text, &text);
            store_writer_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn write_json_value(
    rt: &mut Runtime,
    writer: Value,
    value: Value,
) -> Result<(), RuntimeError> {
    let id = match writer.as_obj() {
        Some(id) => id,
        None => {
            return Err(bsl_error(format!(
                "Ожидался объект ЗаписьJSON, получен {}",
                ops::type_name(&rt.heap, writer)
            )))
        }
    };
    if !matches!(rt.heap.get(id)?, HeapObject::JsonWriter(_)) {
        return Err(bsl_error(format!(
            "Ожидался объект ЗаписьJSON, получен {}",
            ops::type_name(&rt.heap, writer)
        )));
    }
    let mut state = writer_state(rt, id)?;
    if state.closed {
        return Err(bsl_error("ЗаписьJSON закрыт"));
    }
    emit_value(rt, &mut state, value)?;
    store_writer_state(rt, id, state)
}

// ---------------------------------------------------------------------------
// Date serialization
// ---------------------------------------------------------------------------

fn date_type_name(rt: &Runtime, value: Value) -> &'static str {
    ops::type_name_static(&rt.heap, value).unwrap_or("Объект")
}

pub(crate) fn write_date_json(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::InsufficientArguments("ЗаписатьДатуJSON".into()));
    }
    if args.len() > 3 {
        return Err(RuntimeError::TypeMismatch {
            expected: "от 1 до 3 аргументов",
            actual: args.len().to_string(),
        });
    }
    let args = rt.deref_args(args)?;
    let date = args[0];
    let local_ticks = match date.tag() {
        ValueTag::Date => date.as_date_ticks().ok_or(RuntimeError::InvalidHandle)?,
        ValueTag::EmptyDate => datetime::year_one_ticks(),
        _ => {
            return Err(bsl_error(format!(
                "Неверный тип аргумента номер 1: {}",
                date_type_name(rt, date)
            )))
        }
    };
    let format = match args.get(1).copied() {
        None => "iso".to_string(),
        Some(value) if matches!(value.tag(), ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted) => "iso".to_string(),
        Some(value) => enum_lower(rt, value, "ФорматДатыJSON").ok_or_else(|| {
            bsl_error(format!(
                "Неверный тип аргумента номер 2: {}",
                date_type_name(rt, value)
            ))
        })?,
    };
    let variant = match args.get(2).copied() {
        None => "локальнаядата".to_string(),
        Some(value) if matches!(value.tag(), ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted) => {
            "локальнаядата".to_string()
        }
        Some(value) => enum_lower(rt, value, "ВариантЗаписиДатыJSON").ok_or_else(|| {
            bsl_error(format!(
                "Неверный тип аргумента номер 3: {}",
                date_type_name(rt, value)
            ))
        })?,
    };
    let result = match format.as_str() {
        "iso" => match variant.as_str() {
            "локалнаядата" | "локальнаядата" | "localdate" => {
                datetime::format_iso_naive(local_ticks)
            }
            "локальнаядатасосмещением" | "localdatewithoffset" | "localdatetimewithoffset" => {
                let utc_ticks = datetime::utc_from_local_ticks(local_ticks);
                let offset_seconds = (local_ticks - utc_ticks) / datetime::TICKS_PER_SECOND;
                let sign = if offset_seconds < 0 { '-' } else { '+' };
                let total = offset_seconds.abs();
                let hours = total / 3600;
                let minutes = (total % 3600) / 60;
                format!(
                    "{}{}{:02}:{:02}",
                    datetime::format_iso_naive(local_ticks),
                    sign,
                    hours,
                    minutes
                )
            }
            "универсальнаядата" | "universaldate" | "utcdate" => {
                let utc_ticks = if datetime::is_year_one_date_ticks(local_ticks) {
                    local_ticks
                } else {
                    datetime::utc_from_local_ticks(local_ticks)
                };
                format!("{}Z", datetime::format_iso_naive(utc_ticks))
            }
            _ => {
                return Err(bsl_error("Неизвестный вариант записи даты JSON"));
            }
        },
        "javascript" | "microsoft" => {
            if variant != "универсальнаядата" && variant != "universaldate" && variant != "utcdate" {
                let name = if format == "javascript" {
                    "JavaScript"
                } else {
                    "Microsoft"
                };
                return Err(bsl_error(format!(
                    "Невозможно сохранить локальную дату в формате {name}"
                )));
            }
            let utc_ticks = if datetime::is_year_one_date_ticks(local_ticks) {
                local_ticks
            } else {
                datetime::utc_from_local_ticks(local_ticks)
            };
            let epoch = datetime::parse_iso_date("1970-01-01T00:00:00")
                .map(|parsed| parsed.ticks)
                .unwrap_or(0);
            let millis = (utc_ticks - epoch) / 10;
            if format == "javascript" {
                format!("new Date({millis})")
            } else {
                format!("/Date({millis})/")
            }
        }
        _ => return Err(bsl_error("Неподдерживаемый формат даты JSON")),
    };
    Ok(rt.alloc_string(&result))
}

// The property helper above needs mutable runtime access for allocations.
pub(crate) fn write_params_property(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    write_params_get_property_mut(rt, id, name)
}

// ---------------------------------------------------------------------------
// Reader
// ---------------------------------------------------------------------------

pub(crate) fn new_reader(rt: &mut Runtime) -> Value {
    let state = JsonReaderState {
        source: Vec::new(),
        pos: 0,
        closed: false,
        current_type: TYPE_NOTHING,
        current_value: Value::undefined(),
        frames: Vec::new(),
        token_valid: false,
        started: false,
    };
    let id = rt.heap.alloc(HeapObject::JsonReader(Box::new(state)));
    Value::obj(id)
}

pub(crate) fn is_reader_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "установитьстроку" | "открытьпоток" | "открытьфайл" | "закрыть" | "прочитать" | "пропустить"
    )
}

fn reader_state(rt: &Runtime, id: ObjId) -> Result<JsonReaderState, RuntimeError> {
    match rt.heap.get(id)? {
        HeapObject::JsonReader(state) => Ok((**state).clone()),
        _ => Err(bsl_error("Ожидался объект ЧтениеJSON")),
    }
}

fn store_reader_state(rt: &mut Runtime, id: ObjId, state: JsonReaderState) -> Result<(), RuntimeError> {
    match rt.heap.get_mut(id)? {
        HeapObject::JsonReader(slot) => {
            **slot = state;
            Ok(())
        }
        _ => Err(bsl_error("Ожидался объект ЧтениеJSON")),
    }
}

pub(crate) fn reader_get_property(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = reader_state(rt, id)?;
    match ops::lower_name(name).as_str() {
        "типтекущегозначения" | "currentvaluetype" => {
            let type_name = if state.token_valid {
                match state.current_type {
                    TYPE_NULL => "Null",
                    TYPE_PROPERTY => "ИмяСвойства",
                    TYPE_ARRAY_END => "КонецМассива",
                    TYPE_OBJECT_END => "КонецОбъекта",
                    TYPE_ARRAY_START => "НачалоМассива",
                    TYPE_OBJECT_START => "НачалоОбъекта",
                    TYPE_STRING => "Строка",
                    TYPE_NUMBER => "Число",
                    TYPE_BOOL => "Булево",
                    _ => "Ничего",
                }
            } else {
                "Ничего"
            };
            Ok(Some(rt.alloc_enum_value("ТипЗначенияJSON", type_name)))
        }
        "текущеезначение" | "currentvalue" => {
            if state.token_valid {
                Ok(Some(state.current_value))
            } else {
                Ok(Some(Value::undefined()))
            }
        }
        _ => Ok(None),
    }
}

fn skip_ws_comments(source: &[u16], mut pos: usize) -> usize {
    loop {
        while pos < source.len() && matches!(source[pos], 0x20 | 0x09 | 0x0A | 0x0D) {
            pos += 1;
        }
        if pos + 1 < source.len() && source[pos] == 0x2F && source[pos + 1] == 0x2F {
            pos += 2;
            while pos < source.len() && source[pos] != 0x0A && source[pos] != 0x0D {
                pos += 1;
            }
            continue;
        }
        if pos + 1 < source.len() && source[pos] == 0x2F && source[pos + 1] == 0x2A {
            pos += 2;
            while pos + 1 < source.len() && !(source[pos] == 0x2A && source[pos + 1] == 0x2F) {
                pos += 1;
            }
            if pos + 1 < source.len() {
                pos += 2;
            }
            continue;
        }
        return pos;
    }
}

fn parse_json_string_units(source: &[u16], pos: &mut usize) -> Result<Vec<u16>, RuntimeError> {
    // Current unit is the opening quote.
    let delimiter = source.get(*pos).copied().unwrap_or(0x22);
    *pos += 1;
    let mut units = Vec::new();
    loop {
        let unit = *source
            .get(*pos)
            .ok_or_else(|| json_error_for_reader("незавершённая строка"))?;
        *pos += 1;
        match unit {
            unit if unit == delimiter => return Ok(units),
            0x5C => {
                let escape = *source
                    .get(*pos)
                    .ok_or_else(|| json_error_for_reader("незавершённая escape-последовательность"))?;
                *pos += 1;
                match escape {
                    0x22 => units.push(0x22),
                    0x27 => units.push(0x27),
                    0x5C => units.push(0x5C),
                    0x2F => units.push(0x2F),
                    0x62 => units.push(0x08),
                    0x66 => units.push(0x0C),
                    0x6E => units.push(0x0A),
                    0x72 => units.push(0x0D),
                    0x74 => units.push(0x09),
                    0x75 => {
                        let mut value = 0u16;
                        for _ in 0..4 {
                            let digit = *source
                                .get(*pos)
                                .ok_or_else(|| json_error_for_reader("недостаточно цифр в \\u"))?;
                            *pos += 1;
                            let digit = match digit {
                                0x30..=0x39 => digit - 0x30,
                                0x41..=0x46 => digit - 0x41 + 10,
                                0x61..=0x66 => digit - 0x61 + 10,
                                _ => {
                                    return Err(json_error_for_reader(
                                        "недопустимая шестнадцатеричная цифра",
                                    ))
                                }
                            };
                            value = value.wrapping_mul(16).wrapping_add(digit);
                        }
                        units.push(value);
                    }
                    _ => {
                        return Err(json_error_for_reader(
                            "недопустимая escape-последовательность",
                        ))
                    }
                }
            }
            unit if unit < 0x20 => {
                return Err(json_error_for_reader(
                    "недопустимый управляющий символ в строке",
                ))
            }
            other => units.push(other),
        }
    }
}

fn parse_keyword_token(source: &[u16], pos: &mut usize, word: &str) -> Result<(), RuntimeError> {
    let expected: Vec<u16> = word.encode_utf16().collect();
    if source.get(*pos..*pos + expected.len()) != Some(expected.as_slice()) {
        return Err(json_error_for_reader(format!(
            "недопустимый литерал, ожидалось {word}"
        )));
    }
    *pos += expected.len();
    Ok(())
}

fn parse_number_token(
    rt: &mut Runtime,
    source: &[u16],
    pos: &mut usize,
) -> Result<Value, RuntimeError> {
    let start = *pos;
    if source.get(*pos) == Some(&0x2D) {
        *pos += 1;
    }
    match source.get(*pos) {
        Some(0x30) => {
            *pos += 1;
            if matches!(source.get(*pos), Some(0x30..=0x39)) {
                return Err(json_error_for_reader("недопустимый ведущий ноль в числе"));
            }
        }
        Some(0x31..=0x39) => {
            *pos += 1;
            while matches!(source.get(*pos), Some(0x30..=0x39)) {
                *pos += 1;
            }
        }
        _ => return Err(json_error_for_reader("недопустимое число")),
    }
    if source.get(*pos) == Some(&0x2E) {
        *pos += 1;
        if !matches!(source.get(*pos), Some(0x30..=0x39)) {
            return Err(json_error_for_reader("пустая дробная часть числа"));
        }
        while matches!(source.get(*pos), Some(0x30..=0x39)) {
            *pos += 1;
        }
    }
    if matches!(source.get(*pos), Some(0x65) | Some(0x45)) {
        *pos += 1;
        if matches!(source.get(*pos), Some(0x2B) | Some(0x2D)) {
            *pos += 1;
        }
        if !matches!(source.get(*pos), Some(0x30..=0x39)) {
            return Err(json_error_for_reader("пустая экспонента числа"));
        }
        while matches!(source.get(*pos), Some(0x30..=0x39)) {
            *pos += 1;
        }
    }
    let text = crate::decode_utf16(&source[start..*pos]);
    let parsed = ops::parse_number_text(&text)?;
    Ok(rt.alloc_parsed_number(parsed))
}

fn reader_next_token(rt: &mut Runtime, state: &mut JsonReaderState) -> Result<bool, RuntimeError> {
    if state.closed {
        return Err(bsl_error("ЧтениеJSON закрыто"));
    }
    loop {
        state.pos = skip_ws_comments(&state.source, state.pos);
        let unit = match state.source.get(state.pos).copied() {
            Some(unit) => unit,
            None => {
                state.current_type = TYPE_NOTHING;
                state.current_value = Value::undefined();
                state.token_valid = false;
                return Ok(false);
            }
        };
        match unit {
            0x7B => {
                state.pos += 1;
                state.frames.push(JsonReaderFrameState {
                    is_object: true,
                    expect_key: true,
                });
                state.current_type = TYPE_OBJECT_START;
                state.current_value = Value::undefined();
                state.token_valid = true;
                return Ok(true);
            }
            0x7D => {
                state.pos += 1;
                state.frames.pop();
                if let Some(parent) = state.frames.last_mut() {
                    if parent.is_object {
                        parent.expect_key = true;
                    }
                }
                state.current_type = TYPE_OBJECT_END;
                state.current_value = Value::undefined();
                state.token_valid = true;
                return Ok(true);
            }
            0x5B => {
                state.pos += 1;
                state.frames.push(JsonReaderFrameState {
                    is_object: false,
                    expect_key: false,
                });
                state.current_type = TYPE_ARRAY_START;
                state.current_value = Value::undefined();
                state.token_valid = true;
                return Ok(true);
            }
            0x5D => {
                state.pos += 1;
                state.frames.pop();
                if let Some(parent) = state.frames.last_mut() {
                    if parent.is_object {
                        parent.expect_key = true;
                    }
                }
                state.current_type = TYPE_ARRAY_END;
                state.current_value = Value::undefined();
                state.token_valid = true;
                return Ok(true);
            }
            0x2C => {
                state.pos += 1;
                if let Some(top) = state.frames.last_mut() {
                    if top.is_object {
                        top.expect_key = true;
                    }
                }
                continue;
            }
            0x3A => {
                state.pos += 1;
                continue;
            }
            0x22 | 0x27 => {
                let units = parse_json_string_units(&state.source, &mut state.pos)?;
                let text = crate::decode_utf16(&units);
                let value = rt.alloc_string(&text);
                let is_property = state
                    .frames
                    .last()
                    .map(|frame| frame.is_object && frame.expect_key)
                    .unwrap_or(false);
                if is_property {
                    if let Some(frame) = state.frames.last_mut() {
                        frame.expect_key = false;
                    }
                    state.current_type = TYPE_PROPERTY;
                } else {
                    if let Some(frame) = state.frames.last_mut() {
                        if frame.is_object {
                            frame.expect_key = true;
                        }
                    }
                    state.current_type = TYPE_STRING;
                }
                state.current_value = value;
                state.token_valid = true;
                return Ok(true);
            }
            0x74 => {
                parse_keyword_token(&state.source, &mut state.pos, "true")?;
                state.current_type = TYPE_BOOL;
                state.current_value = Value::bool(true);
                if let Some(frame) = state.frames.last_mut() {
                    if frame.is_object {
                        frame.expect_key = true;
                    }
                }
                state.token_valid = true;
                return Ok(true);
            }
            0x66 => {
                parse_keyword_token(&state.source, &mut state.pos, "false")?;
                state.current_type = TYPE_BOOL;
                state.current_value = Value::bool(false);
                if let Some(frame) = state.frames.last_mut() {
                    if frame.is_object {
                        frame.expect_key = true;
                    }
                }
                state.token_valid = true;
                return Ok(true);
            }
            0x6E => {
                parse_keyword_token(&state.source, &mut state.pos, "null")?;
                state.current_type = TYPE_NULL;
                state.current_value = Value::null();
                if let Some(frame) = state.frames.last_mut() {
                    if frame.is_object {
                        frame.expect_key = true;
                    }
                }
                state.token_valid = true;
                return Ok(true);
            }
            0x2D | 0x30..=0x39 => {
                let value = parse_number_token(rt, &state.source, &mut state.pos)?;
                state.current_type = TYPE_NUMBER;
                state.current_value = value;
                if let Some(frame) = state.frames.last_mut() {
                    if frame.is_object {
                        frame.expect_key = true;
                    }
                }
                state.token_valid = true;
                return Ok(true);
            }
            other => {
                return Err(json_error_for_reader(format!(
                    "неожиданный символ U+{other:04X}"
                )))
            }
        }
    }
}

fn skip_current_value(state: &mut JsonReaderState) -> bool {
    // Scan a balanced container from the current position, ignoring strings.
    let mut depth = 1i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut pos = state.pos;
    while pos < state.source.len() {
        let unit = state.source[pos];
        pos += 1;
        if in_string {
            if escaped {
                escaped = false;
            } else if unit == 0x5C {
                escaped = true;
            } else if unit == 0x22 {
                in_string = false;
            }
            continue;
        }
        match unit {
            0x22 => in_string = true,
            0x7B | 0x5B => depth += 1,
            0x7D | 0x5D => {
                depth -= 1;
                if depth == 0 {
                    state.pos = pos;
                    state.frames.pop();
                    if let Some(parent) = state.frames.last_mut() {
                        if parent.is_object {
                            parent.expect_key = true;
                        }
                    }
                    return true;
                }
            }
            _ => {}
        }
    }
    state.pos = state.source.len();
    state.frames.pop();
    state.current_type = TYPE_NOTHING;
    state.current_value = Value::undefined();
    state.token_valid = false;
    false
}

pub(crate) fn call_reader_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    let mut state = reader_state(rt, id)?;
    match ops::lower_name(name).as_str() {
        "установитьстроку" => {
            if args.len() != 1 {
                return Err(bsl_error("метод УстановитьСтроку ожидает один аргумент"));
            }
            let units = match args[0].tag() {
                ValueTag::Str => ops::string_units(&rt.heap, args[0])?.to_vec(),
                ValueTag::Undefined | ValueTag::Omitted => Vec::new(),
                _ => {
                    return Err(bsl_error("Метод УстановитьСтроку ожидает строку"));
                }
            };
            state.source = units;
            state.pos = 0;
            state.closed = false;
            state.current_type = TYPE_NOTHING;
            state.current_value = Value::undefined();
            state.frames.clear();
            state.token_valid = false;
            state.started = false;
            store_reader_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "открытьфайл" => {
            if args.len() < 1 || args.len() > 2 {
                return Err(bsl_error("метод ОткрытьФайл ожидает 1 или 2 аргумента"));
            }
            let path = string_arg(rt, args[0])?;
            let bytes = filesystem::read_binary_file(&path)?;
            let text = filesystem::decode_binary_text(&bytes, None);
            state.source = text.encode_utf16().collect();
            state.pos = 0;
            state.closed = false;
            state.current_type = TYPE_NOTHING;
            state.current_value = Value::undefined();
            state.frames.clear();
            state.token_valid = false;
            state.started = false;
            store_reader_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "открытьпоток" => {
            if args.len() != 1 {
                return Err(bsl_error("метод ОткрытьПоток ожидает 1 аргумент"));
            }
            let bytes = match args[0].as_obj().map(|target| rt.heap.get(target)) {
                Some(Ok(HeapObject::MemoryStream(stream))) => {
                    let inner = stream.inner.borrow();
                    if inner.closed {
                        return Err(bsl_error(crate::streams::CLOSED_STREAM_MESSAGE));
                    }
                    inner.data.clone()
                }
                Some(Ok(HeapObject::FileStream(_))) => {
                    crate::streams::stream_value_bytes(rt, args[0], None)?
                }
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Поток",
                        actual: ops::type_name(&rt.heap, args[0]),
                    })
                }
            };
            let text = filesystem::decode_binary_text(&bytes, None);
            state.source = text.encode_utf16().collect();
            state.pos = 0;
            state.closed = false;
            state.current_type = TYPE_NOTHING;
            state.current_value = Value::undefined();
            state.frames.clear();
            state.token_valid = false;
            state.started = false;
            store_reader_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "закрыть" => {
            if !args.is_empty() {
                return Err(bsl_error("метод Закрыть не принимает аргументов"));
            }
            state.source.clear();
            state.pos = 0;
            state.closed = true;
            state.current_type = TYPE_NOTHING;
            state.current_value = Value::undefined();
            state.frames.clear();
            state.token_valid = false;
            state.started = false;
            store_reader_state(rt, id, state)?;
            Ok(Value::undefined())
        }
        "прочитать" => {
            if !args.is_empty() {
                return Err(bsl_error("метод Прочитать не принимает аргументов"));
            }
            let found = reader_next_token(rt, &mut state)?;
            store_reader_state(rt, id, state)?;
            Ok(Value::bool(found))
        }
        "пропустить" => {
            if !args.is_empty() {
                return Err(bsl_error("метод Пропустить не принимает аргументов"));
            }
            let found = if state.token_valid
                && matches!(state.current_type, TYPE_OBJECT_START | TYPE_ARRAY_START)
            {
                if skip_current_value(&mut state) {
                    reader_next_token(rt, &mut state)?
                } else {
                    false
                }
            } else {
                reader_next_token(rt, &mut state)?
            };
            store_reader_state(rt, id, state)?;
            Ok(Value::bool(found))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}
