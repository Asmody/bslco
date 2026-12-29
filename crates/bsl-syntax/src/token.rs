use crate::source::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    Eof,
    Ident,
    Number,
    String,
    Date,
    Directive,

    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Dot,
    Ellipsis,
    Comma,
    Semicolon,
    Colon,
    Question,
    Tilde,
    Amp,

    KwIf,
    KwThen,
    KwElseIf,
    KwElse,
    KwEndIf,
    KwWhile,
    KwDo,
    KwEndDo,
    KwFor,
    KwEach,
    KwIn,
    KwTo,
    KwProcedure,
    KwEndProcedure,
    KwFunction,
    KwEndFunction,
    KwVar,
    KwExport,
    KwVal,
    KwReturn,
    KwContinue,
    KwBreak,
    KwTry,
    KwExcept,
    KwEndTry,
    KwRaise,
    KwNew,
    KwUndefined,
    KwNull,
    KwTrue,
    KwFalse,
    KwAnd,
    KwOr,
    KwNot,
    KwGoto,
    KwExecute,
    KwAddHandler,
    KwRemoveHandler,
}

impl TokenKind {
    pub fn is_keyword(self) -> bool {
        matches!(
            self,
            TokenKind::KwIf
                | TokenKind::KwThen
                | TokenKind::KwElseIf
                | TokenKind::KwElse
                | TokenKind::KwEndIf
                | TokenKind::KwWhile
                | TokenKind::KwDo
                | TokenKind::KwEndDo
                | TokenKind::KwFor
                | TokenKind::KwEach
                | TokenKind::KwIn
                | TokenKind::KwTo
                | TokenKind::KwProcedure
                | TokenKind::KwEndProcedure
                | TokenKind::KwFunction
                | TokenKind::KwEndFunction
                | TokenKind::KwVar
                | TokenKind::KwExport
                | TokenKind::KwVal
                | TokenKind::KwReturn
                | TokenKind::KwContinue
                | TokenKind::KwBreak
                | TokenKind::KwTry
                | TokenKind::KwExcept
                | TokenKind::KwEndTry
                | TokenKind::KwRaise
                | TokenKind::KwNew
                | TokenKind::KwUndefined
                | TokenKind::KwNull
                | TokenKind::KwTrue
                | TokenKind::KwFalse
                | TokenKind::KwAnd
                | TokenKind::KwOr
                | TokenKind::KwNot
                | TokenKind::KwGoto
                | TokenKind::KwExecute
                | TokenKind::KwAddHandler
                | TokenKind::KwRemoveHandler
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Maps a lower-cased identifier to a keyword token, if it is one.
/// Unicode-aware case-insensitive comparison without allocating for ASCII
/// or already-equal spellings.
pub(crate) fn word_eq_ci(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    if left.is_ascii() && right.is_ascii() {
        return left.eq_ignore_ascii_case(right);
    }
    left.chars()
        .flat_map(char::to_lowercase)
        .eq(right.chars().flat_map(char::to_lowercase))
}

pub(crate) fn word_in(word: &str, names: &[&str]) -> bool {
    names.iter().any(|name| word_eq_ci(word, name))
}

/// Longest keyword in characters (`добавитьобработчик` / `addhandler` family).
const MAX_KEYWORD_CHARS: usize = 18;

/// Classifies a source identifier as a keyword without allocating a
/// lowercase copy for ASCII identifiers or identifiers longer than any
/// keyword.
pub(crate) fn keyword_kind_ident(raw: &str) -> Option<TokenKind> {
    if raw.chars().nth(MAX_KEYWORD_CHARS).is_some() {
        return None;
    }
    if raw.is_ascii() {
        let bytes = raw.as_bytes();
        let mut lower = [0u8; MAX_KEYWORD_CHARS];
        for (index, byte) in bytes.iter().enumerate() {
            lower[index] = byte.to_ascii_lowercase();
        }
        let text = std::str::from_utf8(&lower[..bytes.len()]).ok()?;
        return keyword_kind(text);
    }
    keyword_kind(&raw.to_lowercase())
}

pub fn keyword_kind(lower: &str) -> Option<TokenKind> {
    use TokenKind::*;
    match lower {
        "если" | "if" => Some(KwIf),
        "тогда" | "then" => Some(KwThen),
        "иначеесли" | "elsif" | "elseif" => Some(KwElseIf),
        "иначе" | "else" => Some(KwElse),
        "конецесли" | "endif" => Some(KwEndIf),
        "пока" | "while" => Some(KwWhile),
        "цикл" | "do" => Some(KwDo),
        "конеццикла" | "enddo" => Some(KwEndDo),
        "для" | "for" => Some(KwFor),
        "каждого" | "each" => Some(KwEach),
        "из" | "in" => Some(KwIn),
        "по" | "to" => Some(KwTo),
        "процедура" | "procedure" => Some(KwProcedure),
        "конецпроцедуры" | "endprocedure" => Some(KwEndProcedure),
        "функция" | "function" => Some(KwFunction),
        "конецфункции" | "endfunction" => Some(KwEndFunction),
        "перем" | "var" => Some(KwVar),
        "экспорт" | "export" => Some(KwExport),
        "знач" | "val" => Some(KwVal),
        "возврат" | "return" => Some(KwReturn),
        "продолжить" | "continue" => Some(KwContinue),
        "прервать" | "break" => Some(KwBreak),
        "попытка" | "try" => Some(KwTry),
        "исключение" | "except" => Some(KwExcept),
        "конецпопытки" | "endtry" => Some(KwEndTry),
        "вызватьисключение" | "raise" => Some(KwRaise),
        "новый" | "new" => Some(KwNew),
        "неопределено" | "undefined" => Some(KwUndefined),
        "null" => Some(KwNull),
        "истина" | "true" => Some(KwTrue),
        "ложь" | "false" => Some(KwFalse),
        "и" | "and" => Some(KwAnd),
        "или" | "or" => Some(KwOr),
        "не" | "not" => Some(KwNot),
        "перейти" | "goto" => Some(KwGoto),
        "выполнить" | "execute" => Some(KwExecute),
        "добавитьобработчик" | "addhandler" => Some(KwAddHandler),
        "удалитьобработчик" | "removehandler" => Some(KwRemoveHandler),
        _ => None,
    }
}
