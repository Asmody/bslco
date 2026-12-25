use crate::diagnostics::DiagnosticBag;
use crate::source::{SourceId, SourceText, Span};
use crate::token::{keyword_kind, Token, TokenKind};

#[derive(Debug, Clone)]
pub struct LexOutput {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<crate::diagnostics::Diagnostic>,
}

pub fn lex(source: &SourceText) -> LexOutput {
    lex_text(source.id, &source.text)
}

pub fn lex_text(source_id: SourceId, text: &str) -> LexOutput {
    let mut lexer = Lexer {
        source_id,
        text,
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
                    let start = self.pos;
                    self.at_line_start = false;
                    self.scan_directive(start);
                }
                b'/' if self.text.as_bytes().get(self.pos + 1) == Some(&b'/') => {
                    self.skip_line_comment()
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
            b'/' => self.single(TokenKind::Slash, start),
            b'%' => self.single(TokenKind::Percent, start),
            b'=' => self.single(TokenKind::Eq, start),
            b'(' => self.single(TokenKind::LParen, start),
            b')' => self.single(TokenKind::RParen, start),
            b'[' => self.single(TokenKind::LBracket, start),
            b']' => self.single(TokenKind::RBracket, start),
            b'.' => self.single(TokenKind::Dot, start),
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
                    let mut p = self.pos;
                    if self.text.as_bytes().get(p) == Some(&b'\r') {
                        p += 1;
                    }
                    if self.text.as_bytes().get(p) == Some(&b'\n') {
                        p += 1;
                    }
                    while matches!(self.text.as_bytes().get(p), Some(b' ') | Some(b'\t')) {
                        p += 1;
                    }
                    if self.text.as_bytes().get(p) == Some(&b'|') {
                        self.pos = p + 1;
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

    fn scan_date(&mut self, start: usize) {
        self.pos += 1; // opening quote
        let digits_start = self.pos;
        while matches!(self.text.as_bytes().get(self.pos), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        let digits = self.pos - digits_start;
        let valid =
            self.text.as_bytes().get(self.pos) == Some(&b'\'') && matches!(digits, 8 | 12 | 14);
        if valid {
            self.pos += 1;
        } else {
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
        let kind = keyword_kind(&raw.to_lowercase()).unwrap_or(TokenKind::Ident);
        self.push_token(kind, start);
    }

    fn scan_number(&mut self, start: usize) {
        let bytes = self.text.as_bytes();
        while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if bytes.get(self.pos) == Some(&b'.')
            && matches!(bytes.get(self.pos + 1), Some(b'0'..=b'9'))
        {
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
