use std::collections::HashMap;
use std::rc::Rc;

use bsl_semantics::ModuleId;

pub(super) struct StringPool {
    module_id: ModuleId,
    names: HashMap<String, Rc<str>>,
    definitions: Vec<(Rc<str>, Vec<u8>)>,
}

impl StringPool {
    pub(super) fn new(module_id: ModuleId) -> Self {
        Self {
            module_id,
            names: HashMap::new(),
            definitions: Vec::new(),
        }
    }

    pub(super) fn intern(&mut self, text: &str) -> Rc<str> {
        if let Some(name) = self.names.get(text) {
            return name.clone();
        }
        let raw = format!("bsl.str.m{}.{}", self.module_id, self.definitions.len());
        let name: Rc<str> = Rc::from(raw.as_str());
        self.names.insert(text.to_string(), name.clone());
        self.definitions
            .push((name.clone(), text.as_bytes().to_vec()));
        name
    }

    pub(super) fn symbol(&self, text: &str) -> Rc<str> {
        self.names
            .get(text)
            .cloned()
            .unwrap_or_else(|| panic!("string literal was not interned: {text:?}"))
    }

    pub(super) fn render_into(&self, out: &mut String) {
        for (name, bytes) in &self.definitions {
            out.push('@');
            out.push_str(name);
            out.push_str(" = private unnamed_addr constant [");
            out.push_str(&(bytes.len() + 1).to_string());
            out.push_str(" x i8] c\"");
            escape_ir_bytes_into(bytes, out);
            out.push_str("\\00\", align 1\n");
        }
    }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

fn push_hex(out: &mut String, byte: u8) {
    out.push('\\');
    out.push(HEX[(byte >> 4) as usize] as char);
    out.push(HEX[(byte & 0x0f) as usize] as char);
}

fn escape_ir_bytes_into(bytes: &[u8], out: &mut String) {
    for &byte in bytes {
        match byte {
            b'"' | b'\\' => push_hex(out, byte),
            0x20..=0x7e => out.push(byte as char),
            _ => push_hex(out, byte),
        }
    }
}

pub(super) fn escape_ir_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    escape_ir_bytes_into(bytes, &mut out);
    out
}
