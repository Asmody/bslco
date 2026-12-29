mod compile;
mod dynamic;
pub mod error;
mod eval;
pub mod program;
mod reflector;
mod source;
pub mod vm;

pub use compile::compile_file_program;
pub use error::{TraceFrame, VmBuildError, VmError};
pub use program::{VmExport, VmExportKind, VmModule, VmProgram};
pub use source::{
    compile_source_module, validate_source_module, CompiledSource, SourceCompileError,
};
pub use vm::Vm;
