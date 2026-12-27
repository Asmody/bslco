//! LLVM AOT backend for the clean-room BSL compiler.
//!
//! The emitter produces deterministic opaque-pointer textual LLVM IR for the
//! M4a AIR subset (values, slots, references, control flow, static/imported/
//! dynamic calls, globals, advanced member/index/new/iterator operations,
//! frames, safepoints and status-based exceptions) plus a generated `main.ll`
//! lifecycle entry point. The build pipeline discovers the local
//! clang/linker/MSVC/Windows SDK toolchain, compiles every `.ll` module to an
//! object file and links it together with the `bsl-runtime` static library.

pub mod build;
pub mod emit;
pub mod toolchain;

pub use build::{
    build_executable, build_program, build_test_executable, BuildOptions, BuildOutput,
    LlvmBuildError,
};
pub use emit::{
    emit_program_core, emit_program_core_with_script_path,
    emit_program_core_with_script_path_and_sources, emit_test_program_core,
    emit_test_program_core_with_sources, AotTarget, LlvmError, LlvmModule, LlvmProgram,
    LlvmSymbol,
};
pub use toolchain::{
    discover_toolchain, find_clang, find_runtime_staticlib, LinkerKind, Toolchain,
};
