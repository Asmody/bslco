use crate::error::RuntimeError;
use crate::ops::{BinOp, ParsedNumber, UnOp};
use crate::runtime::Runtime;
use crate::value::Value;

impl Runtime {
    pub(crate) fn alloc_parsed_number(&mut self, parsed: ParsedNumber) -> Value {
        crate::ops::alloc_parsed_number(&mut self.heap, parsed)
    }

    pub fn binary(&mut self, op: BinOp, left: Value, right: Value) -> Result<Value, RuntimeError> {
        crate::ops::binary(&mut self.heap, op, left, right)
    }

    pub fn unary(&mut self, op: UnOp, value: Value) -> Result<Value, RuntimeError> {
        crate::ops::unary(&mut self.heap, op, value)
    }
}
