use crate::diagnostics::DiagnosticBag;
use crate::source::{SourceId, SourceText, Span, SyntaxDialect};
use crate::token::{Token, TokenKind};

#[derive(Debug, Clone)]
pub struct LexOutput {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<crate::diagnostics::Diagnostic>,
}

pub fn lex(source: &SourceText) -> LexOutput {
    lex_text_with_dialect(source.id, &source.text, source.dialect())
}

pub fn lex_text(source_id: SourceId, text: &str) -> LexOutput {
    lex_text_with_dialect(source_id, text, SyntaxDialect::Bsl)
}

pub(crate) fn lex_text_with_dialect(
    source_id: SourceId,
    text: &str,
    dialect: SyntaxDialect,
) -> LexOutput {
    let mut lexer = Lexer {
        source_id,
        text,
        dialect,
        pos: 0,
        at_line_start: true,
        tokens: Vec::new(),
        diagnostics: DiagnosticBag::default(),
    };
    lexer.run();
    LexOutput {
        tokens: lexer.tokens,
        diagnostics: lexer.diagnostics.into_vec(),
    }
}

struct Lexer<'a> {
    source_id: SourceId,
    text: &'a str,
    dialect: SyntaxDialect,
    pos: usize,
    at_line_start: bool,
    tokens: Vec<Token>,
    diagnostics: DiagnosticBag,
}

impl<'a> Lexer<'a> {
    fn run(&mut self) {
        while self.pos < self.text.len() {
            let byte = self.text.as_bytes()[self.pos];
            match byte {
                b' ' | b'\t' | b'\r' => self.pos += 1,
                b'\n' => {
                    self.pos += 1;
                    self.at_line_start = true;
                }
                b'#' if self.at_line_start => {
                    self.at_line_start = false;
                    if self.text.as_bytes().get(self.pos + 1) == Some(&b'!') {
                        self.skip_line_comment();
                    } else {
                        let start = self.pos;
                        self.scan_directive(start);
                    }
                }
                b'/' if self.text.as_bytes().get(self.pos + 1) == Some(&b'/') => {
                    self.skip_line_comment()
                }
                b'/' if self.dialect == SyntaxDialect::TypedBsl
                    && self.text.as_bytes().get(self.pos + 1) == Some(&b'*') =>
                {
                    self.scan_block_comment();
                }
                _ => self.scan_token(),
            }
        }
        let end = self.text.len();
        self.tokens.push(Token {
            kind: TokenKind::Eof,
            span: Span::new(self.source_id, end, end),
        });
    }

    fn skip_line_comment(&mut self) {
        while self.pos < self.text.len() && self.text.as_bytes()[self.pos] != b'\n' {
            self.pos += 1;
        }
    }

    fn scan_block_comment(&mut self) {
        let start = self.pos;
        self.pos += 2;
        let bytes = self.text.as_bytes();
        let mut saw_newline = false;
        while self.pos + 1 < bytes.len() {
            if bytes[self.pos] == b'*' && bytes[self.pos + 1] == b'/' {
                self.pos += 2;
                if saw_newline {
                    let line_start = self.text[..start].rfind('\n').map_or(0, |i| i + 1);
                    let before_comment = self.text[line_start..start].trim();
                    self.at_line_start = before_comment.is_empty();
                }
                return;
            }
            if bytes[self.pos] == b'\n' {
                saw_newline = true;
            }
            self.pos += 1;
        }
        self.pos = self.text.len();
        self.diagnostics.error(
            Span::new(self.source_id, start, self.pos),
            "lex.unterminated_comment",
            "Незавершённый блочный комментарий",
        );
    }

    fn scan_directive(&mut self, start: usize) {
        while self.pos < self.text.len() && self.text.as_bytes()[self.pos] != b'\n' {
            self.pos += 1;
        }
        let mut end = self.pos;
        while end > start && matches!(self.text.as_bytes()[end - 1], b' ' | b'\t' | b'\r') {
            end -= 1;
        }
        self.pos = end;
        self.tokens.push(Token {
            kind: TokenKind::Directive,
            span: Span::new(self.source_id, start, end),
        });
        // Leave the newline for the main loop so at_line_start resets.
    }

    fn next_char(&self) -> Option<(char, usize)> {
        self.text[self.pos..]
            .chars()
            .next()
            .map(|c| (c, c.len_utf8()))
    }

    fn push_token(&mut self, kind: TokenKind, start: usize) {
        self.tokens.push(Token {
            kind,
            span: Span::new(self.source_id, start, self.pos),
        });
    }

    fn scan_token(&mut self) {
        self.at_line_start = false;
        let start = self.pos;
        let bytes = self.text.as_bytes();
        let byte = bytes[start];
        match byte {
            b'"' => self.scan_string(start),
            b'\'' => self.scan_date(start),
            b'0'..=b'9' => self.scan_number(start),
            b'+' => self.single(TokenKind::Plus, start),
            b'-' => self.single(TokenKind::Minus, start),
            b'*' => self.single(TokenKind::Star, start),
            b'/' => {
                if self.dialect == SyntaxDialect::Bsl && bytes.get(self.pos + 1) == Some(&b'*') {
                    self.diagnostics.error(
                        Span::new(self.source_id, start, start + 2),
                        "lex.unexpected_char",
                        "Неожиданный символ '/*'",
                    );
                }
                self.single(TokenKind::Slash, start);
            }
            b'%' => self.single(TokenKind::Percent, start),
            b'=' => self.single(TokenKind::Eq, start),
            b'(' => self.single(TokenKind::LParen, start),
            b')' => self.single(TokenKind::RParen, start),
            b'[' => self.single(TokenKind::LBracket, start),
            b']' => self.single(TokenKind::RBracket, start),
            b'{' if self.dialect == SyntaxDialect::TypedBsl => {
                self.single(TokenKind::LBrace, start)
            }
            b'}' if self.dialect == SyntaxDialect::TypedBsl => {
                self.single(TokenKind::RBrace, start)
            }
            b'.' => {
                if self.dialect == SyntaxDialect::TypedBsl
                    && bytes.get(self.pos..self.pos + 3) == Some(b"...".as_slice())
                {
                    self.pos += 3;
                    self.push_token(TokenKind::Ellipsis, start);
                } else {
                    self.single(TokenKind::Dot, start);
                }
            }
            b',' => self.single(TokenKind::Comma, start),
            b';' => self.single(TokenKind::Semicolon, start),
            b':' => self.single(TokenKind::Colon, start),
            b'?' => self.single(TokenKind::Question, start),
            b'~' => self.single(TokenKind::Tilde, start),
            b'&' => self.single(TokenKind::Amp, start),
            b'<' => {
                if bytes.get(self.pos + 1) == Some(&b'=') {
                    self.pos += 2;
                    self.push_token(TokenKind::Le, start);
                } else if bytes.get(self.pos + 1) == Some(&b'>') {
                    self.pos += 2;
                    self.push_token(TokenKind::NotEq, start);
                } else {
                    self.single(TokenKind::Lt, start);
                }
            }
            b'>' => {
                if bytes.get(self.pos + 1) == Some(&b'=') {
                    self.pos += 2;
                    self.push_token(TokenKind::Ge, start);
                } else {
                    self.single(TokenKind::Gt, start);
                }
            }
            _ => {
                let (ch, len) = match self.next_char() {
                    Some(v) => v,
                    None => return,
                };
                if ch == '_' || ch.is_alphabetic() {
                    self.scan_ident(start);
                } else {
                    self.pos += len;
                    self.diagnostics.error(
                        Span::new(self.source_id, start, self.pos),
                        "lex.unexpected_char",
                        format!("Неожиданный символ '{}'", ch),
                    );
                }
            }
        }
    }

    fn single(&mut self, kind: TokenKind, start: usize) {
        self.pos += 1;
        self.push_token(kind, start);
    }

    fn scan_string(&mut self, start: usize) {
        self.pos += 1; // opening quote
        let mut closed = false;
        let mut reported_newline = false;
        while self.pos < self.text.len() {
            match self.text[self.pos..].chars().next().unwrap() {
                '"' => {
                    if self.text.as_bytes().get(self.pos + 1) == Some(&b'"') {
                        self.pos += 2;
                    } else {
                        self.pos += 1;
                        closed = true;
                        break;
                    }
                }
                '\n' | '\r' => {
                    let mark = self.pos;
                    if let Some(next) = self.find_multiline_continuation(self.pos) {
                        self.pos = next;
                    } else {
                        self.diagnostics.error(
                            Span::new(self.source_id, mark, mark + 1),
                            "lex.unterminated_string",
                            "Строковый литерал не завершён",
                        );
                        reported_newline = true;
                        break;
                    }
                }
                ch => self.pos += ch.len_utf8(),
            }
        }
        if !closed && !reported_newline {
            self.diagnostics.error(
                Span::new(self.source_id, start, self.pos),
                "lex.unterminated_string",
                "Строковый литерал не завершён",
            );
        }
        self.push_token(TokenKind::String, start);
    }

    /// Multiline strings continue on the next line starting with `|`;
    /// blank lines and comment-only lines in between are ignored.
    fn find_multiline_continuation(&self, from: usize) -> Option<usize> {
        let bytes = self.text.as_bytes();
        let mut p = from;
        loop {
            if p >= bytes.len() {
                return None;
            }
            if bytes[p] == b'\r' {
                p += 1;
            }
            if bytes.get(p) == Some(&b'\n') {
                p += 1;
            }
            if p >= bytes.len() {
                return None;
            }
            while matches!(bytes.get(p), Some(b' ') | Some(b'\t')) {
                p += 1;
            }
            match bytes.get(p) {
                Some(b'|') => return Some(p + 1),
                Some(b'/') if bytes.get(p + 1) == Some(&b'/') => {
                    while p < bytes.len() && bytes[p] != b'\n' && bytes[p] != b'\r' {
                        p += 1;
                    }
                }
                Some(b'\r') | Some(b'\n') => {}
                _ => return None,
            }
        }
    }

    fn scan_date(&mut self, start: usize) {
        self.pos += 1; // opening quote
        let content_start = self.pos;
        while self.pos < self.text.len() {
            match self.text.as_bytes()[self.pos] {
                b'\'' | b'\n' | b'\r' => break,
                _ => self.pos += 1,
            }
        }
        let content_end = self.pos;
        let closed = self.text.as_bytes().get(self.pos) == Some(&b'\'');
        if closed {
            self.pos += 1;
        }
        let content = &self.text[content_start..content_end];
        if !closed {
            self.diagnostics.error(
                Span::new(self.source_id, start, self.pos),
                "lex.unterminated_date",
                "Незавершённый литерал даты",
            );
        } else if !is_valid_date_literal(content) {
            self.diagnostics.error(
                Span::new(self.source_id, start, self.pos),
                "lex.invalid_date",
                "Некорректный литерал даты",
            );
        }
        self.push_token(TokenKind::Date, start);
    }

    fn scan_ident(&mut self, start: usize) {
        while let Some((ch, len)) = self.next_char() {
            if ch == '_' || ch.is_alphanumeric() {
                self.pos += len;
            } else {
                break;
            }
        }
        let raw = &self.text[start..self.pos];
        let kind = crate::token::keyword_kind_ident(raw).unwrap_or(TokenKind::Ident);
        self.push_token(kind, start);
    }

    fn scan_number(&mut self, start: usize) {
        let bytes = self.text.as_bytes();
        while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        // A decimal point after digits always belongs to the number: BSL
        // accepts a trailing decimal point (`17.`, see parse_number_literal),
        // so the dot is consumed even when no fractional digits follow.
        if bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(bytes.get(self.pos), Some(b'e') | Some(b'E')) {
            let mut p = self.pos + 1;
            if matches!(bytes.get(p), Some(b'+') | Some(b'-')) {
                p += 1;
            }
            if matches!(bytes.get(p), Some(b'0'..=b'9')) {
                self.pos = p;
                while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
        }
        self.push_token(TokenKind::Number, start);
    }
}

fn is_valid_date_literal(content: &str) -> bool {
    // The reference collects only ASCII digits from the literal: separators,
    // spaces, hyphens and Russian date words are ignored. The digit string
    // must be 8 (date), 12 (date+time) or 14 (date+time+seconds) digits long.
    let mut digits = [0u8; 14];
    let mut count = 0usize;
    for byte in content.bytes() {
        if byte.is_ascii_digit() {
            if count == digits.len() {
                return false;
            }
            digits[count] = byte;
            count += 1;
        }
    }
    if !matches!(count, 8 | 12 | 14) {
        return false;
    }
    // All-zero literals are the empty-date forms and are always valid.
    if digits[..count].iter().all(|&byte| byte == b'0') {
        return true;
    }
    let number = |start: usize, end: usize| -> u32 {
        digits[start..end]
            .iter()
            .fold(0u32, |value, &byte| value * 10 + u32::from(byte - b'0'))
    };
    let year = number(0, 4);
    let month = number(4, 6);
    let day = number(6, 8);
    if year == 0 || month == 0 || month > 12 || day == 0 || day > days_in_month(year, month) {
        return false;
    }
    if count >= 12 {
        let hour = number(8, 10);
        let minute = number(10, 12);
        if hour > 23 || minute > 59 {
            return false;
        }
    }
    if count == 14 && number(12, 14) > 59 {
        return false;
    }
    true
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}
