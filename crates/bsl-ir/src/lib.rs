pub mod air;
pub mod bytecode;
pub mod disasm;
pub mod lower;
pub mod opt;
pub mod validate;

pub use air::*;
pub use bytecode::{
    encode_module, BytecodeCallTarget, BytecodeFunction, BytecodeInstr, BytecodeModule,
    BytecodeNewType, BytecodeOp, BytecodeValidationError, ExceptionHandler, LineSpan, Pc, Reg,
};
pub use disasm::disassemble_module;
pub use lower::{
    lower_module, lower_program, lower_snippet_expression, lower_snippet_statements, LowerResult,
    ProgramLowerResult,
};
pub use opt::{optimize_function, optimize_module, optimize_module_in_place};
pub use validate::AirValidationError;
