use std::fmt;

use bsl_syntax::Diagnostic;

#[derive(Debug)]
pub enum CompileError {
    Io(std::io::Error),
    Diagnostics {
        stage: &'static str,
        diagnostics: Vec<Diagnostic>,
    },
    Bytecode(String),
    Build(String),
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompileError::Io(error) => write!(f, "{error}"),
            CompileError::Diagnostics { stage, diagnostics } => {
                write!(f, "Ошибки на этапе '{stage}':")?;
                for diagnostic in diagnostics {
                    write!(f, "\n  {}: {}", diagnostic.code, diagnostic.message)?;
                }
                Ok(())
            }
            CompileError::Bytecode(message) => write!(f, "Ошибка байткода: {message}"),
            CompileError::Build(message) => write!(f, "Ошибка сборки программы: {message}"),
        }
    }
}

impl std::error::Error for CompileError {}
