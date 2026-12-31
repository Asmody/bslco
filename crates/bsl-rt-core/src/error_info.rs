//! Error-info heap state (`ИнформацияОбОшибке`) shared with the runtime core.

use crate::value::Value;

/// Source location attached to an explicitly raised error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorLocation {
    pub module: String,
    pub line: u32,
    pub source_line: String,
}

/// Heap state of an `ИнформацияОбОшибке` object.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ErrorInfoState {
    pub description: Vec<u16>,
    pub cause: Option<Value>,
    pub location: Option<ErrorLocation>,
    /// Arbitrary value passed as the second constructor argument
    /// (`Новый ИнформацияОбОшибке(Описание, Параметры)`).
    pub parameters: Option<Value>,
}
