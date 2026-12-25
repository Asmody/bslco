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

    fn next_char(&self) -> Option<(char, usize)> {
        self.text[self.pos..].chars().next().map(|c| (c, c.len_utf8()))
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
            b'"' => self.scan_unimplemented_literal(TokenKind::String, start),
            b'\'' => self.scan_unimplemented_literal(TokenKind::Date, start),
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

    fn scan_unimplemented_literal(&mut self, kind: TokenKind, start: usize) {
        self.pos += 1;
        self.push_token(kind, start);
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
