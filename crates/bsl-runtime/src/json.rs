use crate::collections;
use crate::datetime;
use crate::decimal::Decimal;
use crate::error::RuntimeError;
use crate::heap::{Heap, HeapObject};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

const QUOTE: u16 = 0x22;
const BACKSLASH: u16 = 0x5C;
const SLASH: u16 = 0x2F;
const COMMA: u16 = 0x2C;
const COLON: u16 = 0x3A;
const LBRACE: u16 = 0x7B;
const RBRACE: u16 = 0x7D;
const LBRACKET: u16 = 0x5B;
const RBRACKET: u16 = 0x5D;
const STAR: u16 = 0x2A;
const LF: u16 = 0x0A;
const MAX_NESTING_DEPTH: usize = 256;

fn json_error(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(format!("Недопустимый формат JSON: {}", message.into()))
}

pub(crate) fn new_writer(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(RuntimeError::TypeMismatch {
            expected: "0 аргументов",
            actual: args.len().to_string(),
        });
    }
    let id = rt.heap.alloc(HeapObject::JsonWriter {
        text: Vec::new(),
        closed: false,
    });
    Ok(Value::obj(id))
}

pub(crate) fn is_writer_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "установитьстроку" | "закрыть"
    )
}

pub(crate) fn new_reader(rt: &mut Runtime) -> Value {
    let id = rt.heap.alloc(HeapObject::JsonReader {
        source: Vec::new(),
        pos: 0,
        closed: false,
    });
    Value::obj(id)
}

pub(crate) fn is_reader_method(name: &str) -> bool {
    matches!(crate::ops::lower_name(name).as_str(), "установитьстроку" | "закрыть")
}

pub(crate) fn call_builtin(
    rt: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Option<Result<Value, RuntimeError>> {
    match name {
        "прочитатьjson" => Some(read_json(rt, args)),
        "записатьjson" => Some(write_json(rt, args)),
        "прочитатьдатуjson" => Some(read_date_json(rt, args)),
        _ => None,
    }
}

fn writer_id(rt: &Runtime, value: Value) -> Result<ObjId, RuntimeError> {
    let expected = || {
        RuntimeError::Bsl(format!(
            "Ожидался объект ЗаписьJSON, получен {}",
            ops::type_name(&rt.heap, value)
        ))
    };
    if value.tag() != ValueTag::Obj {
        return Err(expected());
    }
    let id = value.as_obj().ok_or_else(expected)?;
    match rt.heap.get(id)? {
        HeapObject::JsonWriter { .. } => Ok(id),
        _ => Err(expected()),
    }
}

pub(crate) fn call_writer_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match crate::ops::lower_name(name).as_str() {
        "установитьстроку" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "метод УстановитьСтроку не принимает аргументов".to_string(),
                ));
            }
            match rt.heap.get_mut(id)? {
                HeapObject::JsonWriter { text, closed } => {
                    text.clear();
                    *closed = false;
                }
                _ => {
                    return Err(RuntimeError::Bsl(
                        "Ожидался объект ЗаписьJSON".to_string(),
                    ))
                }
            }
            Ok(Value::undefined())
        }
        "закрыть" => {
            if !args.is_empty() {
                return Err(RuntimeError::Bsl(
                    "метод Закрыть не принимает аргументов".to_string(),
                ));
            }
            let text = match rt.heap.get_mut(id)? {
                HeapObject::JsonWriter { text, closed } => {
                    *closed = true;
                    std::mem::take(text)
                }
                _ => {
                    return Err(RuntimeError::Bsl(
                        "Ожидался объект ЗаписьJSON".to_string(),
                    ))
                }
            };
            Ok(rt.alloc_string_utf16(text))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn write_json(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.len() != 2 {
        return Err(RuntimeError::TypeMismatch {
            expected: "2 аргумента",
            actual: args.len().to_string(),
        });
    }
    let id = writer_id(rt, args[0])?;
    let closed = match rt.heap.get(id)? {
        HeapObject::JsonWriter { closed, .. } => *closed,
        _ => {
            return Err(RuntimeError::Bsl(
                "Ожидался объект ЗаписьJSON".to_string(),
            ))
        }
    };
    if closed {
        return Err(RuntimeError::Bsl("ЗаписьJSON закрыт".to_string()));
    }
    let mut rendered = String::new();
    serialize_json_value(&rt.heap, args[1], &mut rendered, 0)?;
    match rt.heap.get_mut(id)? {
        HeapObject::JsonWriter { text, .. } => {
            text.reserve(rendered.len());
            text.extend(rendered.encode_utf16());
        }
        _ => {
            return Err(RuntimeError::Bsl(
                "Ожидался объект ЗаписьJSON".to_string(),
            ))
        }
    }
    Ok(Value::undefined())
}

const MAX_WRITER_DEPTH: usize = 256;

fn write_json_quoted_text(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                out.push_str("\\u");
                let code = ch as u32;
                for shift in [12u32, 8, 4, 0] {
                    out.push(HEX[((code >> shift) & 0x0f) as usize] as char);
                }
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

fn write_json_units(units: &[u16], out: &mut String) {
    out.push('"');
    let mut index = 0usize;
    while index < units.len() {
        let unit = units[index];
        if unit < 0x80 {
            index += 1;
            match unit as u8 {
                b'"' => out.push_str("\\\""),
                b'\\' => out.push_str("\\\\"),
                0x08 => out.push_str("\\b"),
                0x0C => out.push_str("\\f"),
                b'\n' => out.push_str("\\n"),
                b'\r' => out.push_str("\\r"),
                b'\t' => out.push_str("\\t"),
                byte if byte < 0x20 => {
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    out.push_str("\\u00");
                    out.push(HEX[(byte >> 4) as usize] as char);
                    out.push(HEX[(byte & 0x0f) as usize] as char);
                }
                byte => out.push(byte as char),
            }
        } else if (0xD800..=0xDBFF).contains(&unit)
            && index + 1 < units.len()
            && (0xDC00..=0xDFFF).contains(&units[index + 1])
        {
            let code_point = 0x10000
                + (((unit as u32) - 0xD800) << 10)
                + ((units[index + 1] as u32) - 0xDC00);
            out.push(char::from_u32(code_point).unwrap_or('\u{FFFD}'));
            index += 2;
        } else {
            out.push(char::from_u32(unit as u32).unwrap_or('\u{FFFD}'));
            index += 1;
        }
    }
    out.push('"');
}

fn write_json_string(heap: &Heap, value: Value, out: &mut String) -> Result<(), RuntimeError> {
    let units = ops::string_units(heap, value)?;
    write_json_units(units, out);
    Ok(())
}

fn serialize_json_map<'a>(
    heap: &Heap,
    entries: impl Iterator<Item = &'a (Value, Value)>,
    out: &mut String,
    depth: usize,
) -> Result<(), RuntimeError> {
    out.push('{');
    for (index, (key, item)) in entries.enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        if key.tag() == ValueTag::Str {
            write_json_string(heap, *key, out)?;
        } else {
            let key_text = ops::value_to_string(heap, *key)?;
            write_json_quoted_text(&key_text, out);
        }
        out.push_str(": ");
        serialize_json_value(heap, *item, out, depth + 1)?;
    }
    out.push('}');
    Ok(())
}

fn serialize_json_value(
    heap: &Heap,
    value: Value,
    out: &mut String,
    depth: usize,
) -> Result<(), RuntimeError> {
    if depth > MAX_WRITER_DEPTH {
        return Err(RuntimeError::Bsl(
            "Превышена допустимая глубина вложенности JSON".to_string(),
        ));
    }
    match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => out.push_str("null"),
        ValueTag::Bool => out.push_str(if value.as_bool().unwrap_or(false) {
            "true"
        } else {
            "false"
        }),
        ValueTag::Int => out.push_str(&value.as_int().unwrap_or(0).to_string()),
        ValueTag::Decimal => {
            let decimal = ops::decimal_from_value(heap, value)?;
            out.push_str(&decimal.to_string());
        }
        ValueTag::Str => write_json_string(heap, value, out)?,
        ValueTag::Date => {
            let ticks = value.as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
            write_json_quoted_text(&datetime::format_iso_naive(ticks), out);
        }
        ValueTag::EmptyDate => {
            write_json_quoted_text(&datetime::format_iso_naive(datetime::year_one_ticks()), out);
        }
        ValueTag::Obj => {
            let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match heap.get(id)? {
                HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
                    out.push('{');
                    for (index, (key, item)) in fields.iter().enumerate() {
                        if index > 0 {
                            out.push_str(", ");
                        }
                        write_json_quoted_text(key, out);
                        out.push_str(": ");
                        serialize_json_value(heap, *item, out, depth + 1)?;
                    }
                    out.push('}');
                }
                HeapObject::Map(state) => {
                    serialize_json_map(heap, state.live_entries(), out, depth)?;
                }
                HeapObject::FixedMap(entries) => {
                    serialize_json_map(heap, entries.iter(), out, depth)?;
                }
                HeapObject::Array(items) | HeapObject::FixedArray(items) => {
                    out.push('[');
                    for (index, item) in items.iter().enumerate() {
                        if index > 0 {
                            out.push_str(", ");
                        }
                        serialize_json_value(heap, *item, out, depth + 1)?;
                    }
                    out.push(']');
                }
                _ => {
                    return Err(RuntimeError::Bsl(format!(
                        "Недопустимый тип значения для записи JSON: {}",
                        ops::type_name(heap, value)
                    )))
                }
            }
        }
        _ => {
            return Err(RuntimeError::Bsl(format!(
                "Недопустимый тип значения для записи JSON: {}",
                ops::type_name(heap, value)
            )))
        }
    }
    Ok(())
}

fn validate_date_format(rt: &Runtime, value: Value) -> Result<(), RuntimeError> {
    match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => Ok(()),
        ValueTag::Str => {
            let text = ops::decode_string(&rt.heap, value)?;
            if text.trim().eq_ignore_ascii_case("ISO") {
                Ok(())
            } else {
                Err(RuntimeError::Bsl(format!(
                    "Неподдерживаемый формат даты JSON: {text}"
                )))
            }
        }
        ValueTag::Obj => {
            let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match rt.heap.get(id)? {
                HeapObject::EnumValue {
                    enum_name,
                    value_name,
                } if enum_name.eq_ignore_ascii_case("ФорматДатыJSON")
                    && value_name.eq_ignore_ascii_case("ISO") =>
                {
                    Ok(())
                }
                _ => Err(RuntimeError::Bsl(
                    "Неподдерживаемый формат даты JSON".to_string(),
                )),
            }
        }
        _ => Err(RuntimeError::Bsl(
            "Неподдерживаемый формат даты JSON".to_string(),
        )),
    }
}

fn parse_date_names(rt: &Runtime, value: Value) -> Result<Vec<String>, RuntimeError> {
    let id = if value.tag() == ValueTag::Obj {
        value.as_obj().ok_or(RuntimeError::InvalidHandle)?
    } else {
        return Err(RuntimeError::TypeMismatch {
            expected: "Массив",
            actual: ops::type_name(&rt.heap, value),
        });
    };
    let items = match rt.heap.get(id)? {
        HeapObject::Array(items) | HeapObject::FixedArray(items) => items.clone(),
        _ => {
            return Err(RuntimeError::TypeMismatch {
                expected: "Массив",
                actual: ops::type_name(&rt.heap, value),
            })
        }
    };
    let mut names = Vec::with_capacity(items.len());
    for item in items {
        if item.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&rt.heap, item),
            });
        }
        let name = ops::decode_string(&rt.heap, item)?;
        names.push(ops::lower_name(&name).into_owned());
    }
    Ok(names)
}

fn read_date_json(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::InsufficientArguments(
            "ПрочитатьДатуJSON".to_string(),
        ));
    }
    if args.len() > 2 {
        return Err(RuntimeError::TypeMismatch {
            expected: "от 1 до 2 аргументов",
            actual: args.len().to_string(),
        });
    }
    if args[0].tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&rt.heap, args[0]),
        });
    }
    if let Some(format) = args.get(1).copied() {
        validate_date_format(rt, format)?;
    }
    let text = ops::decode_string(&rt.heap, args[0])?;
    let parsed = datetime::parse_iso_date(&text)?;
    Ok(Value::date_ticks(parsed.ticks))
}

fn reader_id(rt: &Runtime, value: Value) -> Result<ObjId, RuntimeError> {
    let expected = || {
        RuntimeError::Bsl(format!(
            "Ожидался объект ЧтениеJSON, получен {}",
            ops::type_name(&rt.heap, value)
        ))
    };
    if value.tag() != ValueTag::Obj {
        return Err(expected());
    }
    let id = value.as_obj().ok_or_else(expected)?;
    match rt.heap.get(id)? {
        HeapObject::JsonReader { .. } => Ok(id),
        _ => Err(expected()),
    }
}

fn read_json(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(json_error("функция ПрочитатьJSON ожидает объект ЧтениеJSON"));
    }
    if args.len() > 4 {
        return Err(json_error(
            "функция ПрочитатьJSON принимает от одного до четырёх аргументов",
        ));
    }
    let id = reader_id(rt, args[0])?;
    let as_map = match args.get(1) {
        Some(argument) => ops::to_bool(&rt.heap, *argument)?,
        None => false,
    };
    if let Some(format) = args.get(3).copied() {
        validate_date_format(rt, format)?;
    }
    let date_names = match args.get(2).copied() {
        None => None,
        Some(argument)
            if matches!(
                argument.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            None
        }
        Some(argument) => Some(parse_date_names(rt, argument)?),
    };
    let options = JsonReadOptions {
        as_map,
        date_names,
    };
    // Move the document buffer out of the heap slot for the duration of the
    // parse instead of cloning the whole UTF-16 source on every call, then
    // restore it even if parsing raises a BSL error.
    let (source, start_pos, closed) = match rt.heap.get_mut(id)? {
        HeapObject::JsonReader {
            source,
            pos,
            closed,
        } => (std::mem::take(source), *pos, *closed),
        _ => return Err(RuntimeError::Bsl("Ожидался объект ЧтениеJSON".to_string())),
    };
    let outcome = if closed {
        Err(RuntimeError::Bsl("ЧтениеJSON закрыто".to_string()))
    } else {
        let mut parser = JsonParser {
            source: &source,
            pos: start_pos,
            depth: 0,
        };
        (|| {
            if start_pos > 0 {
                parser.skip_trivia()?;
                if parser.peek() == Some(COMMA) {
                    parser.pos += 1;
                }
            }
            let value = parser.parse_value(rt, &options)?;
            Ok((value, parser.pos))
        })()
    };
    if let Ok(HeapObject::JsonReader {
        source: slot,
        pos,
        ..
    }) = rt.heap.get_mut(id)
    {
        *slot = source;
        if let Ok((_, final_pos)) = &outcome {
            *pos = *final_pos;
        }
    }
    outcome.map(|(value, _)| value)
}

pub(crate) fn call_reader_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match crate::ops::lower_name(name).as_str() {
        "установитьстроку" => {
            if args.len() != 1 {
                return Err(json_error(
                    "метод УстановитьСтроку ожидает один аргумент",
                ));
            }
            let argument = rt.deref_value(args[0])?;
            let units = match argument.tag() {
                ValueTag::Str => ops::string_units(&rt.heap, argument)?.to_vec(),
                ValueTag::Undefined | ValueTag::Omitted => Vec::new(),
                _ => {
                    return Err(RuntimeError::Bsl(format!(
                        "Недопустимый тип параметра метода УстановитьСтроку: {}",
                        ops::type_name(&rt.heap, argument)
                    )))
                }
            };
            match rt.heap.get_mut(id)? {
                HeapObject::JsonReader {
                    source,
                    pos,
                    closed,
                } => {
                    *source = units;
                    *pos = 0;
                    *closed = false;
                }
                _ => return Err(RuntimeError::Bsl("Ожидался объект ЧтениеJSON".to_string())),
            }
            Ok(Value::undefined())
        }
        "закрыть" => {
            if !args.is_empty() {
                return Err(json_error("метод Закрыть не принимает аргументов"));
            }
            match rt.heap.get_mut(id)? {
                HeapObject::JsonReader {
                    source,
                    pos,
                    closed,
                } => {
                    source.clear();
                    *pos = 0;
                    *closed = true;
                }
                _ => return Err(RuntimeError::Bsl("Ожидался объект ЧтениеJSON".to_string())),
            }
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

struct JsonReadOptions {
    as_map: bool,
    date_names: Option<Vec<String>>,
}

impl JsonReadOptions {
    fn matches_date_property(&self, key: &str) -> bool {
        let Some(names) = &self.date_names else {
            return false;
        };
        let key = ops::lower_name(key);
        names.iter().any(|name| name.as_str() == key.as_str())
    }
}

struct JsonParser<'a> {
    source: &'a [u16],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn peek(&self) -> Option<u16> {
        self.source.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u16> {
        self.source.get(self.pos + offset).copied()
    }

    fn skip_trivia(&mut self) -> Result<(), RuntimeError> {
        loop {
            match self.peek() {
                Some(0x20) | Some(0x09) | Some(0x0A) | Some(0x0D) => {
                    self.pos += 1;
                }
                Some(SLASH) if self.peek_at(1) == Some(SLASH) => {
                    self.pos += 2;
                    while let Some(unit) = self.peek() {
                        if unit == LF || unit == 0x0D {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                Some(SLASH) if self.peek_at(1) == Some(STAR) => {
                    self.pos += 2;
                    let mut closed = false;
                    while self.pos < self.source.len() {
                        if self.source[self.pos] == STAR && self.peek_at(1) == Some(SLASH) {
                            self.pos += 2;
                            closed = true;
                            break;
                        }
                        self.pos += 1;
                    }
                    if !closed {
                        return Err(json_error("незавершённый комментарий"));
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn parse_value(
        &mut self,
        rt: &mut Runtime,
        options: &JsonReadOptions,
    ) -> Result<Value, RuntimeError> {
        self.skip_trivia()?;
        let unit = self
            .peek()
            .ok_or_else(|| json_error("неожиданный конец данных"))?;
        match unit {
            LBRACE | LBRACKET => {
                if self.depth >= MAX_NESTING_DEPTH {
                    return Err(json_error("превышена допустимая глубина вложенности"));
                }
                self.depth += 1;
                let result = if unit == LBRACE {
                    self.parse_object(rt, options)
                } else {
                    self.parse_array(rt, options)
                };
                self.depth -= 1;
                result
            }
            QUOTE => self.parse_string_value(rt),
            0x74 => self.parse_keyword("true", Value::bool(true)),
            0x66 => self.parse_keyword("false", Value::bool(false)),
            0x6E => self.parse_keyword("null", Value::undefined()),
            0x2D | 0x30..=0x39 => self.parse_number(rt),
            _ => Err(json_error(format!("неожиданный символ U+{unit:04X}"))),
        }
    }

    fn parse_array(
        &mut self,
        rt: &mut Runtime,
        options: &JsonReadOptions,
    ) -> Result<Value, RuntimeError> {
        // Current unit is '['.
        self.pos += 1;
        self.skip_trivia()?;
        if self.peek() == Some(RBRACKET) {
            self.pos += 1;
            return Ok(rt.alloc_array(Vec::new()));
        }
        let mut items = Vec::new();
        loop {
            self.skip_trivia()?;
            match self.peek() {
                None => return Err(json_error("незавершённый массив")),
                Some(COMMA) => return Err(json_error("пустой элемент массива")),
                Some(RBRACKET) => return Err(json_error("пустой элемент массива")),
                _ => {}
            }
            let value = self.parse_value(rt, options)?;
            items.push(value);
            self.skip_trivia()?;
            match self.peek() {
                Some(COMMA) => {
                    self.pos += 1;
                    self.skip_trivia()?;
                    if self.peek() == Some(RBRACKET) {
                        self.pos += 1;
                        return Ok(rt.alloc_array(items));
                    }
                }
                Some(RBRACKET) => {
                    self.pos += 1;
                    return Ok(rt.alloc_array(items));
                }
                None => return Err(json_error("незавершённый массив")),
                _ => return Err(json_error("ожидалось ',' или ']' в массиве")),
            }
        }
    }

    fn parse_object(
        &mut self,
        rt: &mut Runtime,
        options: &JsonReadOptions,
    ) -> Result<Value, RuntimeError> {
        // Current unit is '{'.
        self.pos += 1;
        self.skip_trivia()?;
        let target = if options.as_map {
            rt.alloc_map()
        } else {
            rt.alloc_structure()
        };
        let target_id = target.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        if self.peek() == Some(RBRACE) {
            self.pos += 1;
            return Ok(target);
        }
        loop {
            self.skip_trivia()?;
            match self.peek() {
                None => return Err(json_error("незавершённый объект")),
                Some(QUOTE) => {}
                _ => return Err(json_error("ожидалось имя свойства в кавычках")),
            }
            let key_units = self.parse_string_units()?;
            let key_text = if !options.as_map || options.date_names.is_some() {
                Some(crate::decode_utf16(&key_units))
            } else {
                None
            };
            if !options.as_map {
                collections::validate_structure_key(
                    key_text.as_deref().unwrap_or_default(),
                )?;
            }
            self.skip_trivia()?;
            match self.peek() {
                Some(COLON) => self.pos += 1,
                None => return Err(json_error("незавершённый объект")),
                _ => return Err(json_error("ожидалось ':' после имени свойства")),
            }
            self.skip_trivia()?;
            let mut value = self.parse_value(rt, options)?;
            if let Some(key_text) = key_text.as_deref() {
                if options.matches_date_property(key_text) && value.tag() == ValueTag::Str {
                    let date_text = ops::decode_string(&rt.heap, value)?;
                    let parsed = datetime::parse_iso_date(&date_text)?;
                    value = Value::date_ticks(parsed.local_ticks());
                }
            }
            if options.as_map {
                let key_value = rt.alloc_string_utf16(key_units);
                collections::map_set(&mut rt.heap, target_id, key_value, value)?;
            } else {
                collections::structure_set_field(
                    &mut rt.heap,
                    target_id,
                    key_text.as_deref().unwrap_or_default(),
                    value,
                )?;
            }
            self.skip_trivia()?;
            match self.peek() {
                Some(COMMA) => {
                    self.pos += 1;
                    self.skip_trivia()?;
                    if self.peek() == Some(RBRACE) {
                        self.pos += 1;
                        return Ok(target);
                    }
                }
                Some(RBRACE) => {
                    self.pos += 1;
                    return Ok(target);
                }
                None => return Err(json_error("незавершённый объект")),
                _ => return Err(json_error("ожидалось ',' или '}' в объекте")),
            }
        }
    }

    fn parse_string_value(&mut self, rt: &mut Runtime) -> Result<Value, RuntimeError> {
        let units = self.parse_string_units()?;
        Ok(rt.alloc_string_utf16(units))
    }

    fn parse_string_units(&mut self) -> Result<Vec<u16>, RuntimeError> {
        // Current unit is the opening quote.
        self.pos += 1;
        let mut units = Vec::with_capacity(16);
        loop {
            let unit = self
                .peek()
                .ok_or_else(|| json_error("незавершённая строка"))?;
            self.pos += 1;
            match unit {
                QUOTE => return Ok(units),
                BACKSLASH => {
                    let escape = self
                        .peek()
                        .ok_or_else(|| json_error("незавершённая escape-последовательность"))?;
                    self.pos += 1;
                    match escape {
                        QUOTE => units.push(QUOTE),
                        BACKSLASH => units.push(BACKSLASH),
                        SLASH => units.push(SLASH),
                        0x62 => units.push(0x08),
                        0x66 => units.push(0x0C),
                        0x6E => units.push(0x0A),
                        0x72 => units.push(0x0D),
                        0x74 => units.push(0x09),
                        0x75 => {
                            let high = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&high)
                                && self.peek() == Some(BACKSLASH)
                                && self.peek_at(1) == Some(0x75)
                            {
                                let saved = self.pos;
                                self.pos += 2;
                                match self.parse_hex4() {
                                    Ok(low) if (0xDC00..=0xDFFF).contains(&low) => {
                                        let code_point = 0x10000
                                            + (((high as u32) - 0xD800) << 10)
                                            + ((low as u32) - 0xDC00);
                                        match char::from_u32(code_point) {
                                            Some(character) => {
                                                let mut buffer = [0u16; 2];
                                                units.extend_from_slice(
                                                    character.encode_utf16(&mut buffer),
                                                );
                                            }
                                            None => {
                                                units.push(high);
                                                units.push(low);
                                            }
                                        }
                                    }
                                    _ => {
                                        self.pos = saved;
                                        units.push(high);
                                    }
                                }
                            } else {
                                units.push(high);
                            }
                        }
                        _ => return Err(json_error("недопустимая escape-последовательность")),
                    }
                }
                unit if unit < 0x20 => {
                    return Err(json_error("недопустимый управляющий символ в строке"))
                }
                _ => units.push(unit),
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, RuntimeError> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let unit = self
                .peek()
                .ok_or_else(|| json_error("недостаточно цифр в escape-последовательности \\u"))?;
            let digit = match unit {
                0x30..=0x39 => unit - 0x30,
                0x41..=0x46 => unit - 0x41 + 10,
                0x61..=0x66 => unit - 0x61 + 10,
                _ => return Err(json_error("недопустимая шестнадцатеричная цифра")),
            };
            self.pos += 1;
            value = value.wrapping_mul(16).wrapping_add(digit);
        }
        Ok(value)
    }

    fn parse_keyword(&mut self, word: &str, value: Value) -> Result<Value, RuntimeError> {
        let word_bytes = word.as_bytes();
        let end = self.pos + word_bytes.len();
        let matched = self
            .source
            .get(self.pos..end)
            .map(|slice| {
                slice.len() == word_bytes.len()
                    && slice
                        .iter()
                        .zip(word_bytes)
                        .all(|(unit, byte)| *unit == u16::from(*byte))
            })
            .unwrap_or(false);
        if !matched {
            return Err(json_error(format!("недопустимый литерал, ожидалось {word}")));
        }
        self.pos = end;
        if let Some(next) = self.peek() {
            if is_word_unit(next) {
                return Err(json_error("недопустимый символ после литерала"));
            }
        }
        Ok(value)
    }

    fn parse_number(&mut self, rt: &mut Runtime) -> Result<Value, RuntimeError> {
        let start = self.pos;
        if self.peek() == Some(0x2D) {
            self.pos += 1;
        }
        match self.peek() {
            Some(0x30) => {
                self.pos += 1;
                if matches!(self.peek(), Some(0x30..=0x39)) {
                    return Err(json_error("недопустимый ведущий ноль в числе"));
                }
            }
            Some(0x31..=0x39) => {
                self.pos += 1;
                while matches!(self.peek(), Some(0x30..=0x39)) {
                    self.pos += 1;
                }
            }
            _ => return Err(json_error("недопустимое число")),
        }
        let mut has_fraction = false;
        if self.peek() == Some(0x2E) {
            has_fraction = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(json_error("пустая дробная часть числа"));
            }
            while matches!(self.peek(), Some(0x30..=0x39)) {
                self.pos += 1;
            }
        }
        let mut has_exponent = false;
        if matches!(self.peek(), Some(0x65) | Some(0x45)) {
            has_exponent = true;
            self.pos += 1;
            if matches!(self.peek(), Some(0x2B) | Some(0x2D)) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(json_error("пустая экспонента числа"));
            }
            while matches!(self.peek(), Some(0x30..=0x39)) {
                self.pos += 1;
            }
        }
        if let Some(next) = self.peek() {
            if is_word_unit(next) || matches!(next, 0x2E | 0x2B | 0x2D) {
                return Err(json_error("недопустимый символ после числа"));
            }
        }
        if !has_fraction && !has_exponent {
            let negative = self.source[start] == 0x2D;
            let digits_start = start + usize::from(negative);
            let mut value: i64 = 0;
            let mut overflow = false;
            for &unit in &self.source[digits_start..self.pos] {
                let digit = i64::from(unit - 0x30);
                match value
                    .checked_mul(10)
                    .and_then(|current| current.checked_add(digit))
                {
                    Some(next) => value = next,
                    None => {
                        overflow = true;
                        break;
                    }
                }
            }
            if !overflow {
                let signed = if negative {
                    value.checked_neg()
                } else {
                    Some(value)
                };
                if let Some(integer) = signed {
                    return Ok(Value::int(integer));
                }
            }
        }
        let decimal = Decimal::parse_ascii_units(&self.source[start..self.pos])
            .map_err(|_| json_error("недопустимое число"))?;
        if !has_fraction && !has_exponent && decimal.scale() == 0 {
            if let Ok(integer) = i64::try_from(decimal.mantissa()) {
                return Ok(Value::int(integer));
            }
        }
        Ok(rt.alloc_decimal(decimal))
    }
}

fn is_word_unit(unit: u16) -> bool {
    matches!(unit, 0x30..=0x39 | 0x41..=0x5A | 0x61..=0x7A | 0x5F)
}
