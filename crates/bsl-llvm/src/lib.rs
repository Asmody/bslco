//! LLVM AOT backend for the clean-room BSL compiler.

// Clippy-level judgment calls, documented instead of restructured:
// - `result_large_err`: `LlvmError` carries structured diagnostics
//   (module/function context, searched paths); boxing it would allocate
//   on every error path of a build tool where errors are rare but large
//   diagnostic payloads are the point.
// - `too_many_arguments` on the IR emitter helpers mirrors the AIR op
//   shapes they emit; a parameter struct would just move the list.
#![allow(clippy::result_large_err, clippy::too_many_arguments)]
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
    emit_test_program_core_with_sources, AotTarget, LlvmError, LlvmModule, LlvmProgram, LlvmSymbol,
};
pub use toolchain::{
    discover_toolchain, find_clang, find_runtime_staticlib, LinkerKind, Toolchain,
};
