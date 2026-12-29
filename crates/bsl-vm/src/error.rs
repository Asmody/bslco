use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmBuildError {
    pub message: String,
}

impl fmt::Display for VmBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for VmBuildError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceFrame {
    pub module: String,
    pub function: String,
    pub pc: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmError {
    BslException {
        message: String,
        trace: Vec<TraceFrame>,
    },
    Internal(String),
    UnknownModule {
        module: String,
    },
    UnknownExport {
        module: String,
        export: String,
    },
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VmError::BslException { message, .. } => write!(f, "{message}"),
            VmError::Internal(message) => {
                write!(f, "Внутренняя ошибка виртуальной машины: {message}")
            }
            VmError::UnknownModule { module } => write!(f, "Неизвестный модуль: {module}"),
            VmError::UnknownExport { module, export } => {
                write!(f, "Неизвестный экспорт '{export}' в модуле '{module}'")
            }
        }
    }
}

impl std::error::Error for VmError {}
