//! LLVM AOT backend for the clean-room BSL compiler.
//!
//! The emitter produces deterministic opaque-pointer textual LLVM IR for the
//! M4a AIR subset (values, slots, references, control flow, static/imported/
//! dynamic calls, globals, advanced member/index/new/iterator operations,
//! frames, safepoints and status-based exceptions) plus a generated `main.ll`
//! lifecycle entry point. Build/link pipeline and CLI integration are added by
//! later tasks.

pub mod emit;
pub mod toolchain;

pub use emit::{emit_program_core, AotTarget, LlvmError, LlvmModule, LlvmProgram, LlvmSymbol};
pub use toolchain::find_clang;
