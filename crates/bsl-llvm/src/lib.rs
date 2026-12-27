//! LLVM AOT backend scaffolding for the clean-room BSL compiler.
//!
//! Task 3 provides deterministic opaque-pointer textual LLVM emission for the
//! core AIR subset (values, slots, references, control flow, static/imported
//! calls, globals, frames, safepoints and status-based exceptions). Advanced
//! AIR operations and the generated `main` IR are added by later tasks.

pub mod emit;
pub mod toolchain;

pub use emit::{emit_program_core, AotTarget, LlvmError, LlvmModule, LlvmProgram, LlvmSymbol};
pub use toolchain::find_clang;
