use bsl_syntax::Span;

pub type SymbolId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    Param,
    LocalVar,
    ModuleVar,
    ModuleMethod,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamInfo {
    pub name: String,
    pub by_value: bool,
    pub optional: bool,
    pub variadic: bool,
}

impl ParamInfo {
    pub fn required(name: &str) -> Self {
        Self {
            name: name.to_string(),
            by_value: false,
            optional: false,
            variadic: false,
        }
    }

    pub fn optional(name: &str) -> Self {
        Self {
            name: name.to_string(),
            by_value: false,
            optional: true,
            variadic: false,
        }
    }

    pub fn by_value(mut self) -> Self {
        self.by_value = true;
        self
    }

    /// Marks a trailing parameter as accepting any number of extra arguments.
    pub fn variadic(mut self) -> Self {
        self.variadic = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub id: SymbolId,
    pub name: String,
    pub kind: SymbolKind,
    pub export: bool,
    pub span: Span,
    pub params: Option<Vec<ParamInfo>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SymbolTable {
    symbols: Vec<Symbol>,
}

impl SymbolTable {
    pub fn add(
        &mut self,
        name: &str,
        kind: SymbolKind,
        export: bool,
        span: Span,
        params: Option<Vec<ParamInfo>>,
    ) -> SymbolId {
        let id = self.symbols.len() as SymbolId;
        self.symbols.push(Symbol {
            id,
            name: name.to_string(),
            kind,
            export,
            span,
            params,
        });
        id
    }

    pub fn get(&self, id: SymbolId) -> &Symbol {
        &self.symbols[id as usize]
    }

    pub fn try_get(&self, id: SymbolId) -> Option<&Symbol> {
        self.symbols.get(id as usize)
    }

    pub fn len(&self) -> usize {
        self.symbols.len()
    }

    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Symbol> {
        self.symbols.iter()
    }
}
