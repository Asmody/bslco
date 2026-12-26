pub mod air;
pub mod bytecode;
pub mod lower;
pub mod opt;
pub mod validate;

pub use air::*;
pub use bytecode::{
    encode_module, BytecodeFunction, BytecodeInstr, BytecodeModule, BytecodeOp,
    BytecodeValidationError, ExceptionHandler, LineSpan, Pc, Reg,
};
pub use lower::{lower_module, lower_program, LowerResult, ProgramLowerResult};
pub use opt::{optimize_function, optimize_module};
pub use validate::AirValidationError;
