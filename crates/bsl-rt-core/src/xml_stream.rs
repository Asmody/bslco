//! Heap state for streaming XML objects (`ЧтениеXML` / `ЗаписьXML`).
//!
//! The state types and their inherent impls live here with the heap model;
//! the parser, tokenizer and `Runtime` integration stay in the domain crate.

use crate::args::{bsl, optional_string, string_arg};
use crate::encoding::text_encoding_info;
use crate::error::RuntimeError;
use crate::heap::HeapObject;
use crate::ops;
use crate::value::Value;

pub const KIND_NOTHING: &str = "Ничего";
pub const KIND_START: &str = "НачалоЭлемента";
pub const KIND_END: &str = "КонецЭлемента";
pub const KIND_ATTRIBUTE: &str = "Атрибут";
pub const KIND_TEXT: &str = "Текст";
pub const KIND_CDATA: &str = "СекцияCDATA";
pub const KIND_COMMENT: &str = "Комментарий";
pub const KIND_ENTITY: &str = "СсылкаНаСущность";
pub const KIND_PI: &str = "ИнструкцияОбработки";
pub const KIND_DECL: &str = "ОбъявлениеXML";
pub const KIND_DOCTYPE: &str = "ОпределениеТипаДокумента";
pub const KIND_WHITESPACE: &str = "ПробельныеСимволы";

pub fn canonical_encoding_name(encoding: &str) -> String {
    text_encoding_info(encoding)
        .map(|(name, _)| name.to_string())
        .unwrap_or_else(|| encoding.to_string())
}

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

#[derive(Debug, Clone, PartialEq)]
pub struct XmlWriteElement {
    pub name: String,
    pub start_open: bool,
    pub has_content: bool,
    pub last_was_element: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct XmlWriterState {
    pub text: String,
    pub params: XmlWriteParams,
    pub target_path: Option<String>,
    pub elements: Vec<XmlWriteElement>,
    pub ns_stack: Vec<Vec<(String, String)>>,
    pub after_declaration: bool,
    pub closed: bool,
}

impl XmlWriterState {
    pub fn formatted(&self) -> bool {
        self.params.indent && !self.params.indent_string.is_empty()
    }

    pub fn push_indent(&mut self, depth: usize) {
        if !self.formatted() {
            return;
        }
        let indent = self.params.indent_string.clone();
        for _ in 0..depth {
            self.text.push_str(&indent);
        }
    }

    pub fn ensure_start_tag_open(&mut self) -> Result<(), RuntimeError> {
        let Some(element) = self.elements.last_mut() else {
            return Err(bsl("Ошибочный порядок записи XML: элемент не начат"));
        };
        if element.start_open {
            self.text.push('>');
            element.start_open = false;
        }
        Ok(())
    }

    /// Closes the current start tag, if needed, and marks the element as
    /// having content that is about to be written.
    pub fn begin_node_content(&mut self) -> Result<(), RuntimeError> {
        self.ensure_start_tag_open()?;
        if let Some(element) = self.elements.last_mut() {
            element.has_content = true;
            element.last_was_element = false;
        }
        Ok(())
    }

    pub fn start_element(&mut self, name: &str) -> Result<(), RuntimeError> {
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

    pub fn write_attribute(&mut self, name: &str, value: &str) -> Result<(), RuntimeError> {
        let Some(element) = self.elements.last_mut() else {
            return Err(bsl(
                "Ошибочный порядок записи XML: атрибут до начала элемента",
            ));
        };
        if !element.start_open {
            return Err(bsl(
                "Ошибочный порядок записи XML: атрибут после начала содержимого",
            ));
        }
        self.text.push(' ');
        self.text.push_str(name);
        self.text.push_str("=\"");
        self.text.push_str(&escape_attribute(value));
        self.text.push('"');
        Ok(())
    }

    pub fn write_namespace(&mut self, prefix: &str, uri: &str) -> Result<(), RuntimeError> {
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

    pub fn namespace_lookup(&self, prefix: &str) -> Option<&str> {
        for scope in self.ns_stack.iter().rev() {
            for (candidate, uri) in scope.iter().rev() {
                if candidate.eq_ignore_ascii_case(prefix) {
                    return Some(uri.as_str());
                }
            }
        }
        None
    }

    pub fn find_uri_prefix(&self, uri: &str) -> Option<&str> {
        for scope in self.ns_stack.iter().rev() {
            for (prefix, candidate) in scope.iter().rev() {
                if candidate == uri {
                    return Some(prefix.as_str());
                }
            }
        }
        None
    }

    pub fn write_text(&mut self, text: &str, raw_whitespace: bool) -> Result<(), RuntimeError> {
        self.begin_node_content()?;
        if raw_whitespace {
            self.text.push_str(text);
        } else {
            self.text.push_str(&escape_text(text));
        }
        Ok(())
    }

    pub fn write_comment(&mut self, text: &str) -> Result<(), RuntimeError> {
        self.begin_node_content()?;
        self.text.push_str("<!--");
        self.text.push_str(text);
        self.text.push_str("-->");
        Ok(())
    }

    pub fn write_cdata(&mut self, text: &str) -> Result<(), RuntimeError> {
        self.begin_node_content()?;
        self.text.push_str("<![CDATA[");
        self.text.push_str(text);
        self.text.push_str("]]>");
        Ok(())
    }

    pub fn end_element(&mut self, explicit: bool) -> Result<(), RuntimeError> {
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

    pub fn auto_close(&mut self) {
        while !self.elements.is_empty() {
            let _ = self.end_element(false);
        }
    }

    pub fn write_declaration(&mut self) -> Result<(), RuntimeError> {
        if !self.elements.is_empty() {
            return Err(bsl(
                "Ошибочный порядок записи XML: объявление после начала элемента",
            ));
        }
        let declaration = format!(
            "<?xml version=\"1.0\" encoding=\"{}\"?>",
            self.params.encoding
        );
        self.text.push_str(&declaration);
        self.after_declaration = true;
        Ok(())
    }

    pub fn write_doctype(
        &mut self,
        args: &[Value],
        heap: &mut crate::heap::Heap,
    ) -> Result<(), RuntimeError> {
        if !self.elements.is_empty() {
            return Err(bsl(
                "Ошибочный порядок записи XML: тип документа после начала элемента",
            ));
        }
        if args.is_empty() {
            return Err(bsl("Неверное значение аргумента номер 1"));
        }
        let name = string_arg(heap, args[0])?;
        if name.is_empty()
            || !name.chars().enumerate().all(|(index, ch)| {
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

    pub fn copy_current(
        &mut self,
        heap: &mut crate::heap::Heap,
        reader_value: Value,
    ) -> Result<(), RuntimeError> {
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
                self.begin_node_content()?;
                self.text.push('&');
                self.text.push_str(&current.name);
                self.text.push(';');
            }
            KIND_PI => {
                self.begin_node_content()?;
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

pub fn escape_text(text: &str) -> String {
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

pub fn escape_attribute(text: &str) -> String {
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
    pub fn current_event(&self) -> Option<&XmlNode> {
        if self.index < 0 {
            return None;
        }
        self.events.get(self.index as usize)
    }

    pub fn current_node(&self) -> Option<XmlNode> {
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
