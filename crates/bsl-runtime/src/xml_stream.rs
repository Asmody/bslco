//! Streaming XML reader/writer contexts compatible with OneScript's
//! `ЧтениеXML` / `ЗаписьXML` and their parameter objects.

use crate::error::RuntimeError;
use crate::filesystem;
use crate::heap::HeapObject;
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

const KIND_NOTHING: &str = "Ничего";
const KIND_START: &str = "НачалоЭлемента";
const KIND_END: &str = "КонецЭлемента";
const KIND_ATTRIBUTE: &str = "Атрибут";
const KIND_TEXT: &str = "Текст";
const KIND_CDATA: &str = "СекцияCDATA";
const KIND_COMMENT: &str = "Комментарий";
const KIND_ENTITY: &str = "СсылкаНаСущность";
const KIND_PI: &str = "ИнструкцияОбработки";
const KIND_DECL: &str = "ОбъявлениеXML";
const KIND_DOCTYPE: &str = "ОпределениеТипаДокумента";
const KIND_WHITESPACE: &str = "ПробельныеСимволы";

fn bsl(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(message.into())
}

fn string_arg(heap: &crate::heap::Heap, value: Value) -> Result<String, RuntimeError> {
    if value.tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(heap, value),
        });
    }
    ops::decode_string(heap, value)
}

fn optional_string(heap: &crate::heap::Heap, value: Option<Value>) -> Result<Option<String>, RuntimeError> {
    match value {
        None => Ok(None),
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
            ) =>
        {
            Ok(None)
        }
        Some(value) => Ok(Some(string_arg(heap, value)?)),
    }
}

fn bool_arg(heap: &crate::heap::Heap, value: Option<Value>, default: bool) -> Result<bool, RuntimeError> {
    match value {
        None => Ok(default),
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
            ) =>
        {
            Ok(default)
        }
        Some(value) if value.tag() == ValueTag::Bool => Ok(value.as_bool().unwrap_or(default)),
        Some(value) => Err(RuntimeError::TypeMismatch {
            expected: "Булево",
            actual: ops::type_name(heap, value),
        }),
    }
}

fn enum_value_name(heap: &crate::heap::Heap, value: Value, expected: &str) -> Option<String> {
    let id = value.as_obj()?;
    match heap.get(id).ok()? {
        HeapObject::EnumValue {
            enum_name,
            value_name,
        } if enum_name.eq_ignore_ascii_case(expected) => Some(value_name.clone()),
        _ => None,
    }
}

fn structure_get(heap: &crate::heap::Heap, id: ObjId, name: &str) -> Option<Value> {
    match heap.get(id).ok()? {
        HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => fields
            .iter()
            .find(|(key, _)| ops::names_equal_ci(key, name))
            .map(|(_, value)| *value),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct XmlReadParams {
    pub version: String,
    pub language: String,
    pub whitespace_mode: String,
    pub validation_type: String,
    pub ignore_declaration: bool,
    pub ignore_doctype: bool,
    pub ignore_pi: bool,
    pub ignore_comments: bool,
    pub ignore_whitespace: bool,
    pub cdata_as_text: bool,
    pub use_ignored_whitespace: bool,
}

impl XmlReadParams {
    pub fn constructor_default() -> Self {
        Self {
            version: "1.0".to_string(),
            language: String::new(),
            whitespace_mode: "ПоУмолчанию".to_string(),
            validation_type: "НетПроверки".to_string(),
            ignore_declaration: true,
            ignore_doctype: true,
            ignore_pi: false,
            ignore_comments: false,
            ignore_whitespace: true,
            cdata_as_text: false,
            use_ignored_whitespace: false,
        }
    }

    pub fn reader_default() -> Self {
        Self {
            version: "1.0".to_string(),
            language: String::new(),
            whitespace_mode: "ПоУмолчанию".to_string(),
            validation_type: "НетПроверки".to_string(),
            ignore_declaration: true,
            ignore_doctype: true,
            ignore_pi: false,
            ignore_comments: true,
            ignore_whitespace: true,
            cdata_as_text: true,
            use_ignored_whitespace: false,
        }
    }
}

pub fn new_read_params(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    let mut params = XmlReadParams::constructor_default();
    if let Some(value) = optional_string(&rt.heap, args.first().copied())? {
        params.version = value;
    }
    if let Some(value) = optional_string(&rt.heap, args.get(1).copied())? {
        params.language = value;
    }
    if let Some(value) = args.get(2).copied() {
        if let Some(name) = enum_value_name(&rt.heap, value, "ПробельныеСимволыXML") {
            params.whitespace_mode = name;
        }
    }
    if let Some(value) = args.get(3).copied() {
        if let Some(name) = enum_value_name(&rt.heap, value, "ТипПроверкиXML") {
            params.validation_type = name;
        }
    }
    params.ignore_declaration = bool_arg(&rt.heap, args.get(4).copied(), params.ignore_declaration)?;
    params.ignore_doctype = bool_arg(&rt.heap, args.get(5).copied(), params.ignore_doctype)?;
    params.ignore_pi = bool_arg(&rt.heap, args.get(6).copied(), params.ignore_pi)?;
    params.ignore_comments = bool_arg(&rt.heap, args.get(7).copied(), params.ignore_comments)?;
    params.ignore_whitespace = bool_arg(&rt.heap, args.get(8).copied(), params.ignore_whitespace)?;
    params.cdata_as_text = bool_arg(&rt.heap, args.get(9).copied(), params.cdata_as_text)?;
    params.use_ignored_whitespace =
        bool_arg(&rt.heap, args.get(10).copied(), params.use_ignored_whitespace)?;
    read_params_to_value(rt, &params)
}

fn read_params_to_value(rt: &mut Runtime, params: &XmlReadParams) -> Result<Value, RuntimeError> {
    let version = rt.alloc_string(&params.version);
    let language = rt.alloc_string(&params.language);
    let whitespace = rt.alloc_enum_value("ПробельныеСимволыXML", &params.whitespace_mode);
    let validation = rt.alloc_enum_value("ТипПроверкиXML", &params.validation_type);
    let id = rt.heap.alloc(HeapObject::Structure(vec![
        ("Версия".to_string(), version),
        ("Язык".to_string(), language),
        ("ПробельныеСимволы".to_string(), whitespace),
        ("ТипПроверкиПравильности".to_string(), validation),
        ("ИгнорироватьОбъявлениеXML".to_string(), Value::bool(params.ignore_declaration)),
        ("ИгнорироватьТипДокумента".to_string(), Value::bool(params.ignore_doctype)),
        ("ИгнорироватьИнструкцииОбработки".to_string(), Value::bool(params.ignore_pi)),
        ("ИгнорироватьКомментарии".to_string(), Value::bool(params.ignore_comments)),
        ("ИгнорироватьПробельныеСимволы".to_string(), Value::bool(params.ignore_whitespace)),
        ("СекцииCDATAКакТекст".to_string(), Value::bool(params.cdata_as_text)),
        (
            "ИспользоватьИгнорируемыеПробельныеСимволы".to_string(),
            Value::bool(params.use_ignored_whitespace),
        ),
    ]));
    Ok(Value::obj(id))
}

fn read_params_from_value(
    heap: &crate::heap::Heap,
    value: Value,
) -> Result<XmlReadParams, RuntimeError> {
    let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    if !matches!(
        heap.get(id)?,
        HeapObject::Structure(_) | HeapObject::FixedStructure(_)
    ) {
        return Err(RuntimeError::TypeMismatch {
            expected: "ПараметрыЧтенияXML",
            actual: ops::type_name(heap, value),
        });
    }
    let mut params = XmlReadParams::reader_default();
    if let Some(value) = structure_get(heap, id, "Версия") {
        if let Ok(text) = string_arg(heap, value) {
            params.version = text;
        }
    }
    if let Some(value) = structure_get(heap, id, "Язык") {
        if let Ok(text) = string_arg(heap, value) {
            params.language = text;
        }
    }
    if let Some(value) = structure_get(heap, id, "ПробельныеСимволы") {
        if let Some(name) = enum_value_name(heap, value, "ПробельныеСимволыXML") {
            params.whitespace_mode = name;
        }
    }
    if let Some(value) = structure_get(heap, id, "ТипПроверкиПравильности") {
        if let Some(name) = enum_value_name(heap, value, "ТипПроверкиXML") {
            params.validation_type = name;
        }
    }
    let flag = |name: &str, current: bool| -> bool {
        structure_get(heap, id, name)
            .and_then(|value| {
                if value.tag() == ValueTag::Bool {
                    value.as_bool()
                } else {
                    None
                }
            })
            .unwrap_or(current)
    };
    params.ignore_declaration = flag("ИгнорироватьОбъявлениеXML", params.ignore_declaration);
    params.ignore_doctype = flag("ИгнорироватьТипДокумента", params.ignore_doctype);
    params.ignore_pi = flag("ИгнорироватьИнструкцииОбработки", params.ignore_pi);
    params.ignore_comments = flag("ИгнорироватьКомментарии", params.ignore_comments);
    params.ignore_whitespace = flag("ИгнорироватьПробельныеСимволы", params.ignore_whitespace);
    params.cdata_as_text = flag("СекцииCDATAКакТекст", params.cdata_as_text);
    params.use_ignored_whitespace = flag(
        "ИспользоватьИгнорируемыеПробельныеСимволы",
        params.use_ignored_whitespace,
    );
    Ok(params)
}

#[derive(Debug, Clone, PartialEq)]
pub struct XmlWriteParams {
    pub encoding: String,
    pub bom: bool,
    pub indent: bool,
    pub indent_string: String,
}

impl Default for XmlWriteParams {
    fn default() -> Self {
        Self {
            encoding: "UTF-8".to_string(),
            bom: false,
            indent: true,
            indent_string: "    ".to_string(),
        }
    }
}

pub fn new_write_params(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    let mut params = XmlWriteParams::default();
    if let Some(encoding) = optional_string(&rt.heap, args.first().copied())? {
        params.encoding = filesystem::text_encoding_info(&encoding)
            .map(|(name, _)| name.to_string())
            .unwrap_or(encoding);
    }
    params.bom = bool_arg(&rt.heap, args.get(1).copied(), params.bom)?;
    params.indent = bool_arg(&rt.heap, args.get(2).copied(), params.indent)?;
    if let Some(indent) = optional_string(&rt.heap, args.get(4).copied())? {
        params.indent_string = indent;
    }
    let encoding = rt.alloc_string(&params.encoding);
    let bom = Value::bool(params.bom);
    let indent = Value::bool(params.indent);
    let indent_string = rt.alloc_string(&params.indent_string);
    let id = rt.heap.alloc(HeapObject::Structure(vec![
        ("КодировкаXML".to_string(), encoding),
        ("ИспользоватьBOM".to_string(), bom),
        ("Отступ".to_string(), indent),
        ("СимволыОтступа".to_string(), indent_string),
    ]));
    Ok(Value::obj(id))
}

fn write_params_from_value(
    heap: &crate::heap::Heap,
    value: Value,
) -> Result<XmlWriteParams, RuntimeError> {
    let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
    if !matches!(
        heap.get(id)?,
        HeapObject::Structure(_) | HeapObject::FixedStructure(_)
    ) {
        return Err(RuntimeError::TypeMismatch {
            expected: "ПараметрыЗаписиXML",
            actual: ops::type_name(heap, value),
        });
    }
    let mut params = XmlWriteParams::default();
    if let Some(value) = structure_get(heap, id, "КодировкаXML") {
        let text = string_arg(heap, value)?;
        params.encoding = filesystem::text_encoding_info(&text)
            .map(|(name, _)| name.to_string())
            .unwrap_or(text);
    }
    let flag = |name: &str, current: bool| -> bool {
        structure_get(heap, id, name)
            .and_then(|value| {
                if value.tag() == ValueTag::Bool {
                    value.as_bool()
                } else {
                    None
                }
            })
            .unwrap_or(current)
    };
    params.bom = flag("ИспользоватьBOM", params.bom);
    params.indent = flag("Отступ", params.indent);
    if let Some(value) = structure_get(heap, id, "СимволыОтступа") {
        params.indent_string = string_arg(heap, value)?;
    }
    Ok(params)
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct XmlWriteElement {
    pub name: String,
    pub start_open: bool,
    pub has_content: bool,
    pub last_was_element: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct XmlWriterState {
    pub text: String,
    pub params: XmlWriteParams,
    pub target_path: Option<String>,
    pub elements: Vec<XmlWriteElement>,
    pub ns_stack: Vec<Vec<(String, String)>>,
    pub after_declaration: bool,
    pub closed: bool,
}

impl Default for XmlWriterState {
    fn default() -> Self {
        Self {
            text: String::new(),
            params: XmlWriteParams::default(),
            target_path: None,
            elements: Vec::new(),
            ns_stack: Vec::new(),
            after_declaration: false,
            closed: false,
        }
    }
}

impl XmlWriterState {
    fn formatted(&self) -> bool {
        self.params.indent && !self.params.indent_string.is_empty()
    }

    fn push_indent(&mut self, depth: usize) {
        if !self.formatted() {
            return;
        }
        let indent = self.params.indent_string.clone();
        for _ in 0..depth {
            self.text.push_str(&indent);
        }
    }

    fn ensure_start_tag_open(&mut self) -> Result<(), RuntimeError> {
        let Some(element) = self.elements.last_mut() else {
            return Err(bsl("Ошибочный порядок записи XML: элемент не начат"));
        };
        if element.start_open {
            self.text.push('>');
            element.start_open = false;
        }
        Ok(())
    }

    fn start_element(&mut self, name: &str) -> Result<(), RuntimeError> {
        if self.closed {
            return Err(bsl("ЗаписьXML закрыта"));
        }
        let depth = self.elements.len();
        if let Some(parent) = self.elements.last_mut() {
            if parent.start_open {
                self.text.push('>');
                parent.start_open = false;
            }
            parent.has_content = true;
            if self.formatted() {
                self.text.push('\n');
                self.push_indent(depth);
            }
        } else if self.after_declaration && self.formatted() {
            self.text.push('\n');
        }
        self.after_declaration = false;
        self.text.push('<');
        self.text.push_str(name);
        self.elements.push(XmlWriteElement {
            name: name.to_string(),
            start_open: true,
            has_content: false,
            last_was_element: false,
        });
        self.ns_stack.push(Vec::new());
        Ok(())
    }

    fn write_attribute(&mut self, name: &str, value: &str) -> Result<(), RuntimeError> {
        let Some(element) = self.elements.last_mut() else {
            return Err(bsl("Ошибочный порядок записи XML: атрибут до начала элемента"));
        };
        if !element.start_open {
            return Err(bsl("Ошибочный порядок записи XML: атрибут после начала содержимого"));
        }
        self.text.push(' ');
        self.text.push_str(name);
        self.text.push_str("=\"");
        self.text.push_str(&escape_attribute(value));
        self.text.push('"');
        Ok(())
    }

    fn write_namespace(&mut self, prefix: &str, uri: &str) -> Result<(), RuntimeError> {
        let attr_name = if prefix.is_empty() {
            "xmlns".to_string()
        } else {
            format!("xmlns:{prefix}")
        };
        self.write_attribute(&attr_name, uri)?;
        if let Some(scope) = self.ns_stack.last_mut() {
            scope.push((prefix.to_string(), uri.to_string()));
        }
        Ok(())
    }

    fn namespace_lookup(&self, prefix: &str) -> Option<&str> {
        for scope in self.ns_stack.iter().rev() {
            for (candidate, uri) in scope.iter().rev() {
                if candidate.eq_ignore_ascii_case(prefix) {
                    return Some(uri.as_str());
                }
            }
        }
        None
    }

    fn find_uri_prefix(&self, uri: &str) -> Option<&str> {
        for scope in self.ns_stack.iter().rev() {
            for (prefix, candidate) in scope.iter().rev() {
                if candidate == uri {
                    return Some(prefix.as_str());
                }
            }
        }
        None
    }

    fn write_text(&mut self, text: &str, raw_whitespace: bool) -> Result<(), RuntimeError> {
        self.ensure_start_tag_open()?;
        if let Some(element) = self.elements.last_mut() {
            element.has_content = true;
            element.last_was_element = false;
        }
        if raw_whitespace {
            self.text.push_str(text);
        } else {
            self.text.push_str(&escape_text(text));
        }
        Ok(())
    }

    fn write_comment(&mut self, text: &str) -> Result<(), RuntimeError> {
        self.ensure_start_tag_open()?;
        if let Some(element) = self.elements.last_mut() {
            element.has_content = true;
            element.last_was_element = false;
        }
        self.text.push_str("<!--");
        self.text.push_str(text);
        self.text.push_str("-->");
        Ok(())
    }

    fn write_cdata(&mut self, text: &str) -> Result<(), RuntimeError> {
        self.ensure_start_tag_open()?;
        if let Some(element) = self.elements.last_mut() {
            element.has_content = true;
            element.last_was_element = false;
        }
        self.text.push_str("<![CDATA[");
        self.text.push_str(text);
        self.text.push_str("]]>");
        Ok(())
    }

    fn end_element(&mut self, explicit: bool) -> Result<(), RuntimeError> {
        let Some(element) = self.elements.pop() else {
            return Err(bsl("Ошибочный порядок записи XML: нет открытого элемента"));
        };
        self.ns_stack.pop();
        if element.start_open {
            if explicit {
                self.text.push_str("/>");
            } else {
                self.text.push_str(" />");
            }
        } else {
            if self.formatted() && element.last_was_element {
                self.text.push('\n');
                self.push_indent(self.elements.len());
            }
            self.text.push_str("</");
            self.text.push_str(&element.name);
            self.text.push('>');
        }
        if let Some(parent) = self.elements.last_mut() {
            parent.last_was_element = true;
        }
        Ok(())
    }

    fn auto_close(&mut self) {
        while !self.elements.is_empty() {
            let _ = self.end_element(false);
        }
    }

    fn write_declaration(&mut self) -> Result<(), RuntimeError> {
        if !self.elements.is_empty() {
            return Err(bsl("Ошибочный порядок записи XML: объявление после начала элемента"));
        }
        let declaration = format!(
            "<?xml version=\"1.0\" encoding=\"{}\"?>",
            self.params.encoding
        );
        self.text.push_str(&declaration);
        self.after_declaration = true;
        Ok(())
    }

    fn write_doctype(&mut self, args: &[Value], heap: &mut crate::heap::Heap) -> Result<(), RuntimeError> {
        if !self.elements.is_empty() {
            return Err(bsl("Ошибочный порядок записи XML: тип документа после начала элемента"));
        }
        if args.is_empty() {
            return Err(bsl("Неверное значение аргумента номер 1"));
        }
        let name = string_arg(heap, args[0])?;
        if name.is_empty()
            || !name
                .chars()
                .enumerate()
                .all(|(index, ch)| {
                    if index == 0 {
                        ch.is_alphabetic() || ch == '_'
                    } else {
                        ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.')
                    }
                })
        {
            return Err(bsl("Неверное значение аргумента номер 1"));
        }
        let public_id;
        let system_id;
        let subset;
        if args.len() >= 4 {
            public_id = optional_string(heap, args.get(1).copied())?.unwrap_or_default();
            system_id = optional_string(heap, args.get(2).copied())?.unwrap_or_default();
            subset = optional_string(heap, args.get(3).copied())?.unwrap_or_default();
            if !public_id.is_empty() && system_id.is_empty() {
                return Err(bsl("Отсутствует системный идентификатор"));
            }
        } else {
            public_id = String::new();
            system_id = optional_string(heap, args.get(1).copied())?.unwrap_or_default();
            subset = optional_string(heap, args.get(2).copied())?.unwrap_or_default();
        }
        self.text.push_str("<!DOCTYPE ");
        self.text.push_str(&name);
        if !public_id.is_empty() {
            self.text.push_str(" PUBLIC \"");
            self.text.push_str(&public_id);
            self.text.push_str("\" \"");
            self.text.push_str(&system_id);
            self.text.push('"');
        } else if !system_id.is_empty() {
            self.text.push_str(" SYSTEM \"");
            self.text.push_str(&system_id);
            self.text.push('"');
        }
        if !subset.is_empty() {
            self.text.push('[');
            self.text.push_str(&subset);
            self.text.push(']');
        }
        self.text.push('>');
        Ok(())
    }

    fn copy_current(&mut self, heap: &mut crate::heap::Heap, reader_value: Value) -> Result<(), RuntimeError> {
        let Some(reader_id) = reader_value.as_obj() else {
            return Err(RuntimeError::TypeMismatch {
                expected: "ЧтениеXML",
                actual: ops::type_name(heap, reader_value),
            });
        };
        let reader = match heap.get(reader_id)? {
            HeapObject::XmlReader(state) => (**state).clone(),
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "ЧтениеXML",
                    actual: ops::type_name(heap, reader_value),
                })
            }
        };
        let Some(current) = reader.current_node() else {
            return Ok(());
        };
        match current.kind.as_str() {
            KIND_DECL => self.write_declaration()?,
            KIND_DOCTYPE => {
                self.text.push_str("<!DOCTYPE ");
                self.text.push_str(&current.name);
                self.text.push_str("[]>");
            }
            KIND_START => {
                self.start_element(&current.name)?;
                for attr in &current.attrs {
                    if attr.name.eq_ignore_ascii_case("xmlns")
                        || attr.name.to_lowercase().starts_with("xmlns:")
                    {
                        let prefix = attr
                            .name
                            .split_once(':')
                            .map(|(_, suffix)| suffix)
                            .unwrap_or("");
                        self.write_namespace(prefix, &attr.value)?;
                    } else {
                        if !attr.prefix.is_empty() {
                            let known = self
                                .namespace_lookup(&attr.prefix)
                                .map(|uri| uri == attr.uri)
                                .unwrap_or(false);
                            if !known {
                                self.write_namespace(&attr.prefix, &attr.uri)?;
                            }
                        }
                        self.write_attribute(&attr.name, &attr.value)?;
                    }
                }
            }
            KIND_ATTRIBUTE => {
                if !current.prefix.is_empty() {
                    let known = self
                        .namespace_lookup(&current.prefix)
                        .map(|uri| uri == current.uri)
                        .unwrap_or(false);
                    if !known {
                        self.write_namespace(&current.prefix, &current.uri)?;
                    }
                }
                self.write_attribute(&current.name, &current.value)?;
            }
            KIND_TEXT => self.write_text(&current.value, false)?,
            KIND_WHITESPACE => self.write_text(&current.value, true)?,
            KIND_CDATA => self.write_cdata(&current.value)?,
            KIND_COMMENT => self.write_comment(&current.value)?,
            KIND_ENTITY => {
                self.ensure_start_tag_open()?;
                if let Some(element) = self.elements.last_mut() {
                    element.has_content = true;
                    element.last_was_element = false;
                }
                self.text.push('&');
                self.text.push_str(&current.name);
                self.text.push(';');
            }
            KIND_PI => {
                self.ensure_start_tag_open()?;
                if let Some(element) = self.elements.last_mut() {
                    element.has_content = true;
                    element.last_was_element = false;
                }
                self.text.push_str("<?");
                self.text.push_str(&current.name);
                self.text.push(' ');
                self.text.push_str(&current.value);
                self.text.push_str("?>");
            }
            KIND_END => {
                self.end_element(true)?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_attribute(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn new_xml_writer(rt: &mut Runtime, _args: &[Value]) -> Result<Value, RuntimeError> {
    let id = rt
        .heap
        .alloc(HeapObject::XmlWriter(Box::new(XmlWriterState::default())));
    Ok(Value::obj(id))
}

pub(crate) fn is_writer_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "установитьстроку"
            | "открытьфайл"
            | "записатьобъявлениеxml"
            | "записатьначалоэлемента"
            | "записатьконецэлемента"
            | "записатьатрибут"
            | "записатьтекст"
            | "записатькомментарий"
            | "записатьсекциюcdata"
            | "записатьсоответствиепространствимен"
            | "записатьсоответствиепространстваимен"
            | "найтипрефикс"
            | "записатьтекущий"
            | "записатипдокумента" // legacy spelling alias
            | "записатьтипдокумента"
            | "закрыть"
            | "закрытьиполучитьстроку"
    )
}

pub(crate) fn writer_get_property(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    match ops::lower_name(name).as_str() {
        "контекстпространствимен" | "namespacecontext" => {
            let context = rt.heap.alloc(HeapObject::XmlContext {
                owner: id,
                reader: false,
            });
            Ok(Some(Value::obj(context)))
        }
        "кодировкаxml" | "encoding" => {
            let state = writer_state(rt, id)?;
            Ok(Some(rt.alloc_string(&state.params.encoding)))
        }
        _ => Ok(None),
    }
}

fn writer_state(rt: &Runtime, id: ObjId) -> Result<XmlWriterState, RuntimeError> {
    match rt.heap.get(id)? {
        HeapObject::XmlWriter(state) => Ok((**state).clone()),
        _ => Err(bsl("Ожидался объект ЗаписьXML")),
    }
}

fn store_writer(rt: &mut Runtime, id: ObjId, state: XmlWriterState) -> Result<(), RuntimeError> {
    match rt.heap.get_mut(id)? {
        HeapObject::XmlWriter(slot) => {
            **slot = state;
            Ok(())
        }
        _ => Err(bsl("Ожидался объект ЗаписьXML")),
    }
}

pub(crate) fn call_writer_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    let mut state = writer_state(rt, id)?;
    match ops::lower_name(name).as_str() {
        "установитьстроку" => {
            if args.len() > 1 {
                return Err(bsl("Метод УстановитьСтроку принимает не более 1 аргумента"));
            }
            state = XmlWriterState::default();
            if let Some(arg) = args.first().copied() {
                match arg.tag() {
                    ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted => {}
                    ValueTag::Str => {
                        let encoding = string_arg(&rt.heap, arg)?;
                        let canonical = filesystem::text_encoding_info(&encoding)
                            .map(|(name, _)| name.to_string())
                            .unwrap_or(encoding);
                        state.params.encoding = canonical;
                    }
                    ValueTag::Obj => {
                        state.params = write_params_from_value(&rt.heap, arg)?;
                    }
                    _ => {
                        return Err(RuntimeError::TypeMismatch {
                            expected: "Строка или ПараметрыЗаписиXML",
                            actual: ops::type_name(&rt.heap, arg),
                        })
                    }
                }
            }
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "открытьфайл" => {
            if args.is_empty() || args.len() > 3 {
                return Err(bsl("Метод ОткрытьФайл ожидает от 1 до 3 аргументов"));
            }
            let path = string_arg(&rt.heap, args[0])?;
            state = XmlWriterState::default();
            if let Some(encoding) = optional_string(&rt.heap, args.get(1).copied())? {
                state.params.encoding = filesystem::text_encoding_info(&encoding)
                    .map(|(name, _)| name.to_string())
                    .unwrap_or(encoding);
            }
            state.params.bom = bool_arg(&rt.heap, args.get(2).copied(), false)?;
            // Validate/create the output file immediately.
            std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(filesystem::os_path(&path))
                .map_err(|error| RuntimeError::Bsl(format!("Ошибка открытия файла XML '{path}': {error}")))?;
            state.target_path = Some(path);
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьобъявлениеxml" => {
            state.write_declaration()?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьначалоэлемента" => {
            if args.len() != 1 {
                return Err(bsl("Метод ЗаписатьНачалоЭлемента ожидает 1 аргумент"));
            }
            let name = string_arg(&rt.heap, args[0])?;
            state.start_element(&name)?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьконецэлемента" => {
            state.end_element(true)?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьатрибут" => {
            if args.len() != 2 {
                return Err(bsl("Метод ЗаписатьАтрибут ожидает 2 аргумента"));
            }
            let name = string_arg(&rt.heap, args[0])?;
            let value = string_arg(&rt.heap, args[1])?;
            state.write_attribute(&name, &value)?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьтекст" => {
            if args.len() != 1 {
                return Err(bsl("Метод ЗаписатьТекст ожидает 1 аргумент"));
            }
            let text = string_arg(&rt.heap, args[0])?;
            state.write_text(&text, false)?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатькомментарий" => {
            if args.len() != 1 {
                return Err(bsl("Метод ЗаписатьКомментарий ожидает 1 аргумент"));
            }
            let text = string_arg(&rt.heap, args[0])?;
            state.write_comment(&text)?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьсекциюcdata" => {
            if args.len() != 1 {
                return Err(bsl("Метод ЗаписатьСекциюCDATA ожидает 1 аргумент"));
            }
            let text = string_arg(&rt.heap, args[0])?;
            state.write_cdata(&text)?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьсоответствиепространствимен" | "записатьсоответствиепространстваимен" => {
            if args.len() != 2 {
                return Err(bsl("Метод ЗаписатьСоответствиеПространстваИмен ожидает 2 аргумента"));
            }
            let prefix = string_arg(&rt.heap, args[0])?;
            let uri = string_arg(&rt.heap, args[1])?;
            state.write_namespace(&prefix, &uri)?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "найтипрефикс" | "findprefix" => {
            if args.len() != 1 {
                return Err(bsl("Метод НайтиПрефикс ожидает 1 аргумент"));
            }
            let uri = string_arg(&rt.heap, args[0])?;
            Ok(match state.find_uri_prefix(&uri) {
                Some(prefix) => rt.alloc_string(prefix),
                None => Value::undefined(),
            })
        }
        "записатьтекущий" | "writenode" => {
            if args.len() != 1 {
                return Err(bsl("Метод ЗаписатьТекущий ожидает 1 аргумент"));
            }
            let reader_value = args[0];
            state.copy_current(&mut rt.heap, reader_value)?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "записатьтипдокумента" => {
            state.write_doctype(&args, &mut rt.heap)?;
            store_writer(rt, id, state)?;
            Ok(Value::undefined())
        }
        "закрыть" | "close" | "закрытьиполучитьстроку" => {
            if state.closed {
                return Err(bsl("ЗаписьXML закрыта"));
            }
            state.auto_close();
            let result = if let Some(path) = state.target_path.clone() {
                let encoding = filesystem::text_encoding_from_name(&state.params.encoding)
                    .unwrap_or(crate::heap::TextEncoding::Utf8);
                let bytes = filesystem::encode_binary_text(
                    &state.text,
                    encoding,
                    state.params.bom,
                );
                std::fs::write(filesystem::os_path(&path), &bytes).map_err(|error| {
                    RuntimeError::Bsl(format!("Ошибка записи файла XML '{path}': {error}"))
                })?;
                String::new()
            } else {
                state.text.clone()
            };
            state.closed = true;
            store_writer(rt, id, state)?;
            Ok(rt.alloc_string(&result))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

// ---------------------------------------------------------------------------
// Reader
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct XmlAttr {
    pub name: String,
    pub prefix: String,
    pub local: String,
    pub uri: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct XmlNode {
    pub kind: String,
    pub name: String,
    pub prefix: String,
    pub local: String,
    pub uri: String,
    pub value: String,
    pub attrs: Vec<XmlAttr>,
    pub ns_scope: Vec<(String, String)>,
    pub depth: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct XmlReaderState {
    pub params: XmlReadParams,
    pub initialized: bool,
    pub events: Vec<XmlNode>,
    pub index: isize,
    pub attr_cursor: Option<usize>,
    pub ignore_whitespace: bool,
    pub closed: bool,
    pub version: String,
    pub encoding: String,
    pub language: String,
}

impl Default for XmlReaderState {
    fn default() -> Self {
        let params = XmlReadParams::constructor_default();
        Self {
            ignore_whitespace: params.ignore_whitespace,
            params,
            initialized: false,
            events: Vec::new(),
            index: -1,
            attr_cursor: None,
            closed: false,
            version: "1.0".to_string(),
            encoding: "UTF-8".to_string(),
            language: String::new(),
        }
    }
}

impl XmlReaderState {
    fn current_event(&self) -> Option<&XmlNode> {
        if self.index < 0 {
            return None;
        }
        self.events.get(self.index as usize)
    }

    pub(crate) fn current_node(&self) -> Option<XmlNode> {
        let event = self.current_event()?;
        if let Some(attr_index) = self.attr_cursor {
            if matches!(event.kind.as_str(), KIND_START | KIND_ATTRIBUTE) {
                if let Some(attr) = event.attrs.get(attr_index) {
                    return Some(XmlNode {
                        kind: KIND_ATTRIBUTE.to_string(),
                        name: attr.name.clone(),
                        prefix: attr.prefix.clone(),
                        local: attr.local.clone(),
                        uri: attr.uri.clone(),
                        value: attr.value.clone(),
                        attrs: event.attrs.clone(),
                        ns_scope: event.ns_scope.clone(),
                        depth: event.depth,
                    });
                }
            }
        }
        Some(event.clone())
    }
}

fn split_qname(qname: &str) -> (String, String) {
    match qname.split_once(':') {
        Some((prefix, local)) => (prefix.to_string(), local.to_string()),
        None => (String::new(), qname.to_string()),
    }
}

fn decode_xml_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        let tail = &rest[index + 1..];
        if let Some(end) = tail.find(';') {
            let entity = &tail[..end];
            let decoded = match entity {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &tail[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = tail;
    }
    out.push_str(rest);
    out
}

struct XmlParseFrame {
    ns_scope: Vec<(String, String)>,
}

struct XmlParserState<'a> {
    text: &'a str,
    pos: usize,
    events: Vec<XmlNode>,
    frames: Vec<XmlParseFrame>,
    params: XmlReadParams,
    version: String,
    encoding: String,
    language: String,
}

impl<'a> XmlParserState<'a> {
    fn new(text: &'a str, params: XmlReadParams) -> Self {
        Self {
            text,
            pos: 0,
            events: Vec::new(),
            frames: Vec::new(),
            params,
            version: "1.0".to_string(),
            encoding: "UTF-8".to_string(),
            language: String::new(),
        }
    }

    fn remaining(&self) -> &'a str {
        &self.text[self.pos..]
    }

    fn scope(&self) -> Vec<(String, String)> {
        self.frames
            .last()
            .map(|frame| frame.ns_scope.clone())
            .unwrap_or_default()
    }

    fn push_event(&mut self, node: XmlNode) {
        self.events.push(node);
    }

    fn parse(mut self) -> Result<XmlReaderState, RuntimeError> {
        while self.pos < self.text.len() {
            if self.remaining().starts_with("<?") {
                self.parse_processing_instruction()?;
            } else if self.remaining().starts_with("<!--") {
                self.parse_comment();
            } else if self.remaining().starts_with("<![CDATA[") {
                self.parse_cdata();
            } else if self.remaining().starts_with("<!DOCTYPE") {
                self.parse_doctype();
            } else if self.remaining().starts_with("</") {
                self.parse_end_tag()?;
            } else if self.remaining().starts_with('<') {
                self.parse_start_tag()?;
            } else {
                self.parse_text()?;
            }
        }
        let mut state = XmlReaderState::default();
        state.params = self.params.clone();
        state.ignore_whitespace = self.params.ignore_whitespace;
        state.initialized = true;
        state.events = self.events;
        state.version = self.version;
        state.encoding = self.encoding;
        state.language = self.language;
        Ok(state)
    }

    fn parse_processing_instruction(&mut self) -> Result<(), RuntimeError> {
        let start = self.pos;
        let rest = &self.text[start + 2..];
        let Some(end) = rest.find("?>") else {
            return Err(bsl("Незавершённая инструкция обработки XML"));
        };
        let content = &rest[..end];
        self.pos = start + 2 + end + 2;
        if content.eq_ignore_ascii_case("xml")
            || content.to_ascii_lowercase().starts_with("xml ")
        {
            let attributes = parse_attributes(content[3..].trim());
            for (name, value) in attributes {
                match name.to_lowercase().as_str() {
                    "version" => self.version = value.clone(),
                    "encoding" => self.encoding = value.clone(),
                    "lang" | "xml:lang" => self.language = value.clone(),
                    _ => {}
                }
            }
            if !self.params.ignore_declaration {
                self.push_event(XmlNode {
                    kind: KIND_DECL.to_string(),
                    name: "xml".to_string(),
                    prefix: String::new(),
                    local: "xml".to_string(),
                    uri: String::new(),
                    value: content.to_string(),
                    attrs: Vec::new(),
                    ns_scope: self.scope(),
                    depth: self.frames.len(),
                });
            }
            return Ok(());
        }
        let trimmed = content.trim_start();
        let (name, value) = match trimmed.find(char::is_whitespace) {
            Some(index) => (trimmed[..index].to_string(), trimmed[index..].trim().to_string()),
            None => (trimmed.to_string(), String::new()),
        };
        if !self.params.ignore_pi {
            self.push_event(XmlNode {
                kind: KIND_PI.to_string(),
                name: name.clone(),
                prefix: String::new(),
                local: name,
                uri: String::new(),
                value,
                attrs: Vec::new(),
                ns_scope: self.scope(),
                depth: self.frames.len(),
            });
        }
        Ok(())
    }

    fn parse_comment(&mut self) {
        let start = self.pos;
        let rest = &self.text[start + 4..];
        let end = rest.find("-->").unwrap_or(rest.len());
        let value = rest[..end].to_string();
        self.pos = start + 4 + end + if end + 4 <= rest.len() + 4 { 3 } else { 0 };
        if self.pos > self.text.len() {
            self.pos = self.text.len();
        }
        if !self.params.ignore_comments {
            self.push_event(XmlNode {
                kind: KIND_COMMENT.to_string(),
                name: String::new(),
                prefix: String::new(),
                local: String::new(),
                uri: String::new(),
                value,
                attrs: Vec::new(),
                ns_scope: self.scope(),
                depth: self.frames.len(),
            });
        }
    }

    fn parse_cdata(&mut self) {
        let start = self.pos;
        let rest = &self.text[start + 9..];
        let end = rest.find("]]>").unwrap_or(rest.len());
        let value = rest[..end].to_string();
        self.pos = start + 9 + end + if end + 3 <= rest.len() + 3 { 3 } else { 0 };
        if self.pos > self.text.len() {
            self.pos = self.text.len();
        }
        let kind = if self.params.cdata_as_text {
            KIND_TEXT
        } else {
            KIND_CDATA
        };
        self.push_event(XmlNode {
            kind: kind.to_string(),
            name: String::new(),
            prefix: String::new(),
            local: String::new(),
            uri: String::new(),
            value,
            attrs: Vec::new(),
            ns_scope: self.scope(),
            depth: self.frames.len(),
        });
    }

    fn parse_doctype(&mut self) {
        let start = self.pos;
        let rest = &self.text[start + 9..];
        let mut depth = 0i32;
        let mut end = rest.len();
        for (index, ch) in rest.chars().enumerate() {
            match ch {
                '[' => depth += 1,
                ']' => depth -= 1,
                '>' if depth <= 0 => {
                    end = index;
                    break;
                }
                _ => {}
            }
        }
        let body = rest[..end].trim();
        self.pos = start + 9 + end + 1;
        let name = body.split_whitespace().next().unwrap_or("").to_string();
        if !self.params.ignore_doctype {
            self.push_event(XmlNode {
                kind: KIND_DOCTYPE.to_string(),
                name: name.clone(),
                prefix: String::new(),
                local: name,
                uri: String::new(),
                value: body.to_string(),
                attrs: Vec::new(),
                ns_scope: self.scope(),
                depth: self.frames.len(),
            });
        }
    }

    fn parse_end_tag(&mut self) -> Result<(), RuntimeError> {
        let start = self.pos;
        let rest = &self.text[start + 2..];
        let Some(end) = rest.find('>') else {
            return Err(bsl("Незавершённый закрывающий тег XML"));
        };
        let qname = rest[..end].trim().to_string();
        self.pos = start + 2 + end + 1;
        self.frames.pop();
        let (prefix, local) = split_qname(&qname);
        let uri = self
            .scope()
            .iter()
            .rev()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(&prefix))
            .map(|(_, uri)| uri.clone())
            .unwrap_or_default();
        self.push_event(XmlNode {
            kind: KIND_END.to_string(),
            name: qname,
            prefix,
            local,
            uri,
            value: String::new(),
            attrs: Vec::new(),
            ns_scope: self.scope(),
            depth: self.frames.len(),
        });
        Ok(())
    }

    fn parse_start_tag(&mut self) -> Result<(), RuntimeError> {
        let start = self.pos;
        let rest = &self.text[start + 1..];
        let mut quote: Option<char> = None;
        let mut end = None;
        for (index, ch) in rest.char_indices() {
            if let Some(current) = quote {
                if ch == current {
                    quote = None;
                }
                continue;
            }
            if ch == '"' || ch == '\'' {
                quote = Some(ch);
            } else if ch == '>' {
                end = Some(index);
                break;
            }
        }
        let Some(end) = end else {
            return Err(bsl("Незавершённый тег XML"));
        };
        let mut body = rest[..end].trim().to_string();
        self.pos = start + 1 + end + 1;
        let self_closing = body.ends_with('/');
        if self_closing {
            body.pop();
            body = body.trim_end().to_string();
        }
        let (name, raw_attrs) = match body.find(char::is_whitespace) {
            Some(index) => (body[..index].to_string(), &body[index..]),
            None => (body.clone(), ""),
        };
        let raw_attributes = parse_attributes_with_prefixes(raw_attrs);
        let mut ns_scope = self.scope();
        for (attr_name, attr_value) in &raw_attributes {
            if attr_name.eq_ignore_ascii_case("xmlns") {
                ns_scope.retain(|(prefix, _)| !prefix.is_empty());
                ns_scope.push((String::new(), attr_value.clone()));
            } else if let Some(prefix) = attr_name.strip_prefix("xmlns:").or_else(|| {
                attr_name
                    .get(..6)
                    .filter(|prefix| prefix.eq_ignore_ascii_case("xmlns:"))
                    .map(|_| &attr_name[6..])
            }) {
                ns_scope.retain(|(existing, _)| !existing.eq_ignore_ascii_case(prefix));
                ns_scope.push((prefix.to_string(), attr_value.clone()));
            }
        }
        let (prefix, local) = split_qname(&name);
        let uri = ns_scope
            .iter()
            .rev()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(&prefix))
            .map(|(_, uri)| uri.clone())
            .unwrap_or_default();
        let attrs: Vec<XmlAttr> = raw_attributes
            .into_iter()
            .map(|(attr_name, attr_value)| {
                let (attr_prefix, attr_local) = split_qname(&attr_name);
                let attr_uri = if attr_prefix.is_empty() {
                    String::new()
                } else {
                    ns_scope
                        .iter()
                        .rev()
                        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(&attr_prefix))
                        .map(|(_, uri)| uri.clone())
                        .unwrap_or_default()
                };
                XmlAttr {
                    name: attr_name,
                    prefix: attr_prefix,
                    local: attr_local,
                    uri: attr_uri,
                    value: attr_value,
                }
            })
            .collect();
        let depth = self.frames.len() + 1;
        self.frames.push(XmlParseFrame {
            ns_scope: ns_scope.clone(),
        });
        self.push_event(XmlNode {
            kind: KIND_START.to_string(),
            name: name.clone(),
            prefix: prefix.clone(),
            local: local.clone(),
            uri: uri.clone(),
            value: String::new(),
            attrs: attrs.clone(),
            ns_scope: ns_scope.clone(),
            depth,
        });
        if self_closing {
            self.frames.pop();
            let (end_name, end_prefix, end_local, end_uri, end_value, end_attrs) =
                if let Some(last_attr) = attrs.last() {
                    (
                        last_attr.name.clone(),
                        last_attr.prefix.clone(),
                        last_attr.local.clone(),
                        last_attr.uri.clone(),
                        last_attr.value.clone(),
                        attrs.clone(),
                    )
                } else {
                    (name, prefix, local, uri, String::new(), Vec::new())
                };
            self.push_event(XmlNode {
                kind: KIND_END.to_string(),
                name: end_name,
                prefix: end_prefix,
                local: end_local,
                uri: end_uri,
                value: end_value,
                attrs: end_attrs,
                ns_scope: self.scope(),
                depth: self.frames.len(),
            });
        }
        Ok(())
    }

    fn parse_text(&mut self) -> Result<(), RuntimeError> {
        let start = self.pos;
        let rest = &self.text[start..];
        let end = rest.find('<').unwrap_or(rest.len());
        let raw = &rest[..end];
        self.pos = start + end;
        if raw.is_empty() {
            if self.pos < self.text.len() {
                self.pos += 1;
            }
            return Ok(());
        }
        let whitespace_only = raw.chars().all(|ch| ch.is_whitespace());
        if whitespace_only && self.frames.is_empty() {
            return Ok(());
        }
        if whitespace_only {
            self.push_event(XmlNode {
                kind: KIND_WHITESPACE.to_string(),
                name: String::new(),
                prefix: String::new(),
                local: String::new(),
                uri: String::new(),
                value: raw.to_string(),
                attrs: Vec::new(),
                ns_scope: self.scope(),
                depth: self.frames.len(),
            });
            return Ok(());
        }
        let mut buf = String::new();
        let mut offset = 0usize;
        while offset < raw.len() {
            let segment = &raw[offset..];
            let Some(amp_pos) = segment.find('&') else {
                buf.push_str(&decode_xml_entities(segment));
                break;
            };
            if amp_pos > 0 {
                buf.push_str(&decode_xml_entities(&segment[..amp_pos]));
            }
            let tail = &segment[amp_pos + 1..];
            let Some(semicolon) = tail.find(';') else {
                buf.push_str(&decode_xml_entities(segment));
                break;
            };
            let entity = &tail[..semicolon];
            let is_predefined = matches!(
                entity,
                "lt" | "gt" | "amp" | "quot" | "apos"
            ) || entity.starts_with('#');
            if is_predefined {
                buf.push_str(&decode_xml_entities(
                    &segment[amp_pos..amp_pos + semicolon + 2],
                ));
            } else {
                if !buf.is_empty() {
                    let text = std::mem::take(&mut buf);
                    self.push_event(text_node(&text, &self.scope(), self.frames.len()));
                }
                self.push_event(XmlNode {
                    kind: KIND_ENTITY.to_string(),
                    name: entity.to_string(),
                    prefix: String::new(),
                    local: entity.to_string(),
                    uri: String::new(),
                    value: String::new(),
                    attrs: Vec::new(),
                    ns_scope: self.scope(),
                    depth: self.frames.len(),
                });
            }
            offset += amp_pos + semicolon + 2;
        }
        if !buf.is_empty() {
            self.push_event(text_node(&buf, &self.scope(), self.frames.len()));
        }
        Ok(())
    }
}

fn text_node(value: &str, scope: &[(String, String)], depth: usize) -> XmlNode {
    XmlNode {
        kind: KIND_TEXT.to_string(),
        name: String::new(),
        prefix: String::new(),
        local: String::new(),
        uri: String::new(),
        value: value.to_string(),
        attrs: Vec::new(),
        ns_scope: scope.to_vec(),
        depth,
    }
}

fn parse_attributes(text: &str) -> Vec<(String, String)> {
    parse_attributes_with_prefixes(text)
}

fn parse_attributes_with_prefixes(text: &str) -> Vec<(String, String)> {
    let mut result = Vec::new();
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let name_start = pos;
        while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() && bytes[pos] != b'=' {
            pos += 1;
        }
        let name = text[name_start..pos].to_string();
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'=' {
            break;
        }
        pos += 1;
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let quote = bytes[pos];
        if quote != b'"' && quote != b'\'' {
            break;
        }
        pos += 1;
        let value_start = pos;
        while pos < bytes.len() && bytes[pos] != quote {
            pos += 1;
        }
        let raw_value = &text[value_start..pos];
        if pos < bytes.len() {
            pos += 1;
        }
        result.push((name, decode_xml_entities(raw_value)));
    }
    result
}

pub(crate) fn new_xml_reader(rt: &mut Runtime, _args: &[Value]) -> Result<Value, RuntimeError> {
    let id = rt
        .heap
        .alloc(HeapObject::XmlReader(Box::new(XmlReaderState::default())));
    Ok(Value::obj(id))
}

pub(crate) fn is_reader_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "установитьстроку"
            | "открытьфайл"
            | "прочитать"
            | "прочитатьатрибут"
            | "первыйатрибут"
            | "следующийатрибут"
            | "перейтиксодержимому"
            | "пропустить"
            | "закрыть"
                        | "количествоатрибутов"
            | "имяатрибута"
            | "значениеатрибута"
            | "получитьатрибут"
    )
}

fn reader_state(rt: &Runtime, id: ObjId) -> Result<XmlReaderState, RuntimeError> {
    match rt.heap.get(id)? {
        HeapObject::XmlReader(state) => Ok((**state).clone()),
        _ => Err(bsl("Ожидался объект ЧтениеXML")),
    }
}

fn store_reader(rt: &mut Runtime, id: ObjId, state: XmlReaderState) -> Result<(), RuntimeError> {
    match rt.heap.get_mut(id)? {
        HeapObject::XmlReader(slot) => {
            **slot = state;
            Ok(())
        }
        _ => Err(bsl("Ожидался объект ЧтениеXML")),
    }
}

pub(crate) fn reader_get_property(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = reader_state(rt, id)?;
    let lower = ops::lower_name(name);
    let current = state.current_node();
    match lower.as_str() {
        "типузла" | "nodetype" => {
            let kind = current
                .as_ref()
                .map(|node| node.kind.as_str())
                .unwrap_or(KIND_NOTHING);
            Ok(Some(rt.alloc_enum_value("ТипУзлаXML", kind)))
        }
        "имя" | "name" => Ok(Some(rt.alloc_string(
            current.as_ref().map(|node| node.name.as_str()).unwrap_or(""),
        ))),
        "локальноеимя" | "localname" => Ok(Some(rt.alloc_string(
            current.as_ref().map(|node| node.local.as_str()).unwrap_or(""),
        ))),
        "uriпространстваимен" | "uriпространствимен" | "namespaceuri" => Ok(Some(rt.alloc_string(
            current.as_ref().map(|node| node.uri.as_str()).unwrap_or(""),
        ))),
        "базовыйuri" | "baseuri" => Ok(Some(rt.alloc_string(""))),
        "имеетимя" | "имеетиимя" | "hasname" => Ok(Some(Value::bool(
            current
                .as_ref()
                .map(|node| !node.name.is_empty())
                .unwrap_or(false),
        ))),
        "имеетзначение" | "hasvalue" => Ok(Some(Value::bool(
            current
                .as_ref()
                .map(|node| matches!(
                    node.kind.as_str(),
                    KIND_TEXT | KIND_WHITESPACE | KIND_ATTRIBUTE | KIND_COMMENT | KIND_CDATA | KIND_PI | KIND_ENTITY
                ))
                .unwrap_or(false),
        ))),
        "значение" | "value" => Ok(Some(rt.alloc_string(
            current.as_ref().map(|node| node.value.as_str()).unwrap_or(""),
        ))),
        "кодировкаxml" | "encoding" => Ok(Some(rt.alloc_string(&state.encoding))),
        "версияxml" | "version" => Ok(Some(rt.alloc_string(&state.version))),
        "язык" | "language" => Ok(Some(rt.alloc_string(&state.language))),
        "игнорироватьпробелы" | "ignorewhitespace" => Ok(Some(Value::bool(state.ignore_whitespace))),
        "параметры" | "settings" => {
            let mut params = state.params.clone();
            params.ignore_whitespace = state.ignore_whitespace;
            let value = read_params_to_value(rt, &params)?;
            Ok(Some(value))
        }
        "контекстпространствимен" | "namespacecontext" => {
            if !state.initialized {
                Ok(Some(Value::undefined()))
            } else {
                let context = rt.heap.alloc(HeapObject::XmlContext {
                    owner: id,
                    reader: true,
                });
                Ok(Some(Value::obj(context)))
            }
        }
        "этoатрибутпоумолчанию" | "этоатрибутпоумолчанию" | "isdefaultattribute" => {
            if !state.initialized {
                Ok(Some(Value::undefined()))
            } else if let Some(node) = current {
                if node.kind == KIND_ATTRIBUTE {
                    Ok(Some(Value::bool(false)))
                } else {
                    Ok(Some(Value::undefined()))
                }
            } else {
                Ok(Some(Value::undefined()))
            }
        }
        "этосимвольныеданные" | "ischardata" => Ok(Some(Value::bool(
            current
                .as_ref()
                .map(|node| matches!(node.kind.as_str(), KIND_TEXT | KIND_WHITESPACE | KIND_CDATA))
                .unwrap_or(false),
        ))),
        _ => Ok(None),
    }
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
            if args.is_empty() || args.len() > 2 {
                return Err(bsl("Метод УстановитьСтроку ожидает 1 или 2 аргумента"));
            }
            let text = string_arg(&rt.heap, args[0])?;
            let params = match args.get(1).copied() {
                Some(value)
                    if !matches!(
                        value.tag(),
                        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
                    ) =>
                {
                    read_params_from_value(&rt.heap, value)?
                }
                _ => XmlReadParams::reader_default(),
            };
            let parsed = XmlParserState::new(&text, params).parse()?;
            state = parsed;
            store_reader(rt, id, state)?;
            Ok(Value::undefined())
        }
        "открытьфайл" => {
            if args.is_empty() || args.len() > 2 {
                return Err(bsl("Метод ОткрытьФайл ожидает 1 или 2 аргумента"));
            }
            let path = string_arg(&rt.heap, args[0])?;
            let bytes = filesystem::read_binary_file(&path)?;
            let text = filesystem::decode_binary_text(&bytes, None);
            let params = match args.get(1).copied() {
                Some(value)
                    if !matches!(
                        value.tag(),
                        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
                    ) =>
                {
                    read_params_from_value(&rt.heap, value)?
                }
                _ => XmlReadParams::reader_default(),
            };
            let mut parsed = XmlParserState::new(&text, params).parse()?;
            parsed.encoding = filesystem::text_encoding_info("UTF-8")
                .map(|(name, _)| name.to_string())
                .unwrap_or_else(|| "UTF-8".to_string());
            state = parsed;
            store_reader(rt, id, state)?;
            Ok(Value::undefined())
        }
        "прочитать" | "read" => {
            if state.closed {
                return Err(bsl("ЧтениеXML закрыто"));
            }
            state.attr_cursor = None;
            let mut next = state.index + 1;
            loop {
                if next < 0 || next as usize >= state.events.len() {
                    state.index = state.events.len() as isize;
                    store_reader(rt, id, state)?;
                    return Ok(Value::bool(false));
                }
                let kind = state.events[next as usize].kind.clone();
                match kind.as_str() {
                    KIND_COMMENT if state.params.ignore_comments => {
                        next += 1;
                        continue;
                    }
                    KIND_WHITESPACE => {
                        if state.params.use_ignored_whitespace {
                            // Emitted as whitespace nodes regardless of IgnoreWhitespace.
                        } else if state.ignore_whitespace {
                            next += 1;
                            continue;
                        } else {
                            state.events[next as usize].kind = KIND_TEXT.to_string();
                        }
                    }
                    _ => {}
                }
                state.index = next;
                store_reader(rt, id, state)?;
                return Ok(Value::bool(true));
            }
        }
        "прочитатьатрибут" | "readattribute" => {
            let Some(event) = state.current_event().cloned() else {
                return Ok(Value::bool(false));
            };
            if !matches!(event.kind.as_str(), KIND_START | KIND_END) {
                return Ok(Value::bool(false));
            }
            let next = match state.attr_cursor {
                Some(cursor) => cursor + 1,
                None => 0,
            };
            if next < event.attrs.len() {
                state.attr_cursor = Some(next);
                store_reader(rt, id, state)?;
                Ok(Value::bool(true))
            } else {
                state.attr_cursor = None;
                store_reader(rt, id, state)?;
                Ok(Value::bool(false))
            }
        }
        "первыйатрибут" | "movetofirstattribute" => {
            let Some(event) = state.current_event() else {
                return Ok(Value::bool(false));
            };
            if matches!(event.kind.as_str(), KIND_START | KIND_END) && !event.attrs.is_empty() {
                state.attr_cursor = Some(0);
                store_reader(rt, id, state)?;
                Ok(Value::bool(true))
            } else {
                state.attr_cursor = None;
                store_reader(rt, id, state)?;
                Ok(Value::bool(false))
            }
        }
        "следующийатрибут" | "movetonextattribute" => {
            let Some(event) = state.current_event().cloned() else {
                return Ok(Value::bool(false));
            };
            let cursor = state.attr_cursor.unwrap_or(usize::MAX);
            if cursor != usize::MAX && cursor + 1 < event.attrs.len() {
                state.attr_cursor = Some(cursor + 1);
                store_reader(rt, id, state)?;
                Ok(Value::bool(true))
            } else {
                Ok(Value::bool(false))
            }
        }
        "перейтиксодержимому" | "movetocontent" => {
            state.attr_cursor = None;
            if let Some(position) = state
                .events
                .iter()
                .position(|event| event.kind == KIND_START)
            {
                state.index = position as isize;
                store_reader(rt, id, state)?;
                Ok(Value::bool(true))
            } else {
                state.index = -1;
                store_reader(rt, id, state)?;
                Ok(Value::bool(false))
            }
        }
        "пропустить" | "skip" => {
            let Some(current) = state.current_event().cloned() else {
                return Ok(Value::bool(false));
            };
            let mut next = state.index as usize + 1;
            if current.kind == KIND_START {
                let mut depth = 1i32;
                while next < state.events.len() {
                    match state.events[next].kind.as_str() {
                        KIND_START => depth += 1,
                        KIND_END => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    next += 1;
                }
            } else {
                while next < state.events.len() && state.events[next].kind != KIND_END {
                    next += 1;
                }
            }
            if next < state.events.len() {
                state.index = next as isize;
                state.attr_cursor = None;
                store_reader(rt, id, state)?;
                Ok(Value::bool(true))
            } else {
                state.index = state.events.len() as isize;
                store_reader(rt, id, state)?;
                Ok(Value::bool(false))
            }
        }
        "закрыть" | "close" => {
            state = XmlReaderState::default();
            state.initialized = true;
            state.closed = true;
            store_reader(rt, id, state)?;
            Ok(Value::undefined())
        }
        "количествоатрибутов" | "attributecount" => {
            let count = state
                .current_node()
                .map(|node| {
                    if node.kind == KIND_ATTRIBUTE || node.kind == KIND_START {
                        node.attrs.len()
                    } else {
                        0
                    }
                })
                .unwrap_or(0);
            Ok(Value::int(count as i64))
        }
        "имяатрибута" | "getattributename" => {
            let index = match args.first().copied() {
                Some(value) => ops::index_to_i64(&rt.heap, value)?.max(0) as usize,
                None => 0,
            };
            let name = state
                .current_node()
                .and_then(|node| node.attrs.get(index).map(|attr| attr.name.clone()))
                .unwrap_or_default();
            Ok(rt.alloc_string(&name))
        }
        "значениеатрибута" | "getattributevalue" => {
            let index = match args.first().copied() {
                Some(value) => ops::index_to_i64(&rt.heap, value)?.max(0) as usize,
                None => 0,
            };
            if !state.initialized {
                return Ok(rt.alloc_string(""));
            }
            let node = state.current_node();
            let Some(attr) = node.as_ref().and_then(|node| node.attrs.get(index)) else {
                return Ok(Value::undefined());
            };
            Ok(rt.alloc_string(&attr.value))
        }
        "получитьатрибут" | "getattribute" => {
            let Some(name) = args.first().copied().map(|value| string_arg(&rt.heap, value)).transpose()? else {
                return Ok(Value::undefined());
            };
            let Some(node) = state.current_node() else {
                return Ok(Value::undefined());
            };
            let found = node
                .attrs
                .iter()
                .find(|attr| attr.name.eq_ignore_ascii_case(&name))
                .map(|attr| attr.value.clone());
            Ok(match found {
                Some(value) => rt.alloc_string(&value),
                None => Value::undefined(),
            })
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn context_get_property(
    rt: &mut Runtime,
    owner: ObjId,
    reader: bool,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    match ops::lower_name(name).as_str() {
        "глубина" | "depth" => {
            let depth = if reader {
                reader_state(rt, owner)?
                    .current_node()
                    .map(|node| node.depth)
                    .unwrap_or(0)
            } else {
                writer_state(rt, owner)?.elements.len()
            };
            Ok(Some(Value::int(depth as i64)))
        }
        "пространствоименпоумолчанию" | "defaultnamespace" => {
            if reader {
                let scope = reader_state(rt, owner)?
                    .current_node()
                    .map(|node| node.ns_scope)
                    .unwrap_or_default();
                let uri = scope
                    .iter()
                    .rev()
                    .find(|(prefix, _)| prefix.is_empty())
                    .map(|(_, uri)| uri.as_str())
                    .unwrap_or("");
                Ok(Some(rt.alloc_string(uri)))
            } else {
                let state = writer_state(rt, owner)?;
                let uri = state.namespace_lookup("").unwrap_or("").to_string();
                Ok(Some(rt.alloc_string(&uri)))
            }
        }
        _ => Ok(None),
    }
}

pub(crate) fn call_context_method(
    rt: &mut Runtime,
    owner: ObjId,
    reader: bool,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match ops::lower_name(name).as_str() {
        "соответствияпространствимен" | "namespacemappings" => {
            let map = rt.alloc_map();
            let map_id = map.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            if reader {
                let scope = reader_state(rt, owner)?
                    .current_node()
                    .map(|node| node.ns_scope)
                    .unwrap_or_default();
                for (prefix, uri) in scope {
                    let key = rt.alloc_string(&prefix);
                    let value = rt.alloc_string(&uri);
                    crate::collections::map_set(&mut rt.heap, map_id, key, value)?;
                }
            } else {
                let state = writer_state(rt, owner)?;
                let mut seen: Vec<(String, String)> = Vec::new();
                for scope in &state.ns_stack {
                    for (prefix, uri) in scope {
                        if !seen.iter().any(|(candidate, _)| candidate.eq_ignore_ascii_case(prefix)) {
                            seen.push((prefix.clone(), uri.clone()));
                        }
                    }
                }
                for (prefix, uri) in seen {
                    let key = rt.alloc_string(&prefix);
                    let value = rt.alloc_string(&uri);
                    crate::collections::map_set(&mut rt.heap, map_id, key, value)?;
                }
            }
            Ok(map)
        }
        "uriпространствимен" | "namespaceuris" => {
            let mut uris: Vec<String> = Vec::new();
            if reader {
                let scope = reader_state(rt, owner)?
                    .current_node()
                    .map(|node| node.ns_scope)
                    .unwrap_or_default();
                for (_, uri) in scope {
                    if !uris.contains(&uri) {
                        uris.push(uri);
                    }
                }
            } else {
                let state = writer_state(rt, owner)?;
                for scope in &state.ns_stack {
                    for (_, uri) in scope {
                        if !uris.contains(uri) {
                            uris.push(uri.clone());
                        }
                    }
                }
            }
            let mut values = Vec::new();
            for uri in uris {
                values.push(rt.alloc_string(&uri));
            }
            Ok(rt.alloc_array(values))
        }
        "найтиuriпространстваимен" | "lookupnamespace" => {
            if args.len() != 1 {
                return Err(bsl("Метод НайтиURIПространстваИмен ожидает 1 аргумент"));
            }
            let prefix = string_arg(&rt.heap, args[0])?;
            let uri = if reader {
                let scope = reader_state(rt, owner)?
                    .current_node()
                    .map(|node| node.ns_scope)
                    .unwrap_or_default();
                scope
                    .iter()
                    .rev()
                    .find(|(candidate, _)| candidate.eq_ignore_ascii_case(&prefix))
                    .map(|(_, uri)| uri.clone())
            } else {
                writer_state(rt, owner)?
                    .namespace_lookup(&prefix)
                    .map(|uri| uri.to_string())
            };
            Ok(match uri {
                Some(uri) => rt.alloc_string(&uri),
                None => Value::undefined(),
            })
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn set_reader_property(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    match ops::lower_name(name).as_str() {
        "игнорироватьпробелы" | "ignorewhitespace" => {
            let flag = ops::to_bool(&rt.heap, value)?;
            if let HeapObject::XmlReader(slot) = rt.heap.get_mut(id)? {
                slot.ignore_whitespace = flag;
                Ok(())
            } else {
                Err(bsl("Ожидался объект ЧтениеXML"))
            }
        }
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}
