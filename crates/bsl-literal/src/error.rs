use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    DivisionByZero,
    TypeMismatch {
        expected: &'static str,
        actual: String,
    },
    InvalidHandle,
    InvalidOperand(String),
    IndexOutOfBounds(String),
    UnknownType(String),
    UnknownMember(String),
    UnknownMethod(String),
    InsufficientArguments(String),
    Unsupported(String),
    Host(String),
    /// A BSL-visible error whose text is exposed verbatim to
    /// `ОписаниеОшибки`/`ИнформацияОбОшибке`.
    Bsl(String),
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuntimeError::DivisionByZero => write!(f, "Деление на ноль"),
            RuntimeError::TypeMismatch { expected, actual } => {
                write!(f, "Ожидался тип {expected}, получен {actual}")
            }
            RuntimeError::InvalidHandle => write!(f, "Некорректная ссылка на объект кучи"),
            RuntimeError::InvalidOperand(message) => write!(f, "Недопустимый операнд: {message}"),
            RuntimeError::IndexOutOfBounds(message) => {
                write!(f, "Индекс вне диапазона: {message}")
            }
            RuntimeError::UnknownType(message) => write!(f, "Неизвестный тип: {message}"),
            RuntimeError::UnknownMember(message) => write!(f, "Неизвестное свойство: {message}"),
            RuntimeError::UnknownMethod(message) => write!(f, "Неизвестный метод: {message}"),
            RuntimeError::InsufficientArguments(message) => {
                write!(f, "Недостаточно аргументов: {message}")
            }
            RuntimeError::Unsupported(message) => {
                write!(f, "Операция не поддерживается: {message}")
            }
            RuntimeError::Host(message) => write!(f, "Ошибка внешнего объекта: {message}"),
            RuntimeError::Bsl(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for RuntimeError {}
