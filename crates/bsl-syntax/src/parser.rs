use crate::ast::*;
use crate::diagnostics::{Diagnostic, DiagnosticBag, Severity};
use crate::lexer::lex;
use crate::source::{SourceText, Span};
use crate::token::{Token, TokenKind};

const PREC_OR: u8 = 1;
const PREC_AND: u8 = 2;
const PREC_NOT: u8 = 3;
const PREC_CMP: u8 = 4;
const PREC_ADD: u8 = 5;
const PREC_MUL: u8 = 6;
const PREC_UNARY: u8 = 7;

pub struct Parser<'a> {
    source: &'a SourceText,
    tokens: &'a [Token],
    pos: usize,
    last_span: Span,
    diagnostics: DiagnosticBag,
}

impl<'a> Parser<'a> {
    pub fn new(source: &'a SourceText, tokens: &'a [Token]) -> Self {
        let first_span = tokens
            .first()
            .map(|t| t.span)
            .unwrap_or_else(|| Span::new(source.id, 0, 0));
        Self {
            source,
            tokens,
            pos: 0,
            last_span: first_span,
            diagnostics: DiagnosticBag::default(),
        }
    }

    fn eof_span(&self) -> Span {
        let end = self.source.text.len();
        Span::new(self.source.id, end, end)
    }

    fn peek(&self) -> TokenKind {
        self.tokens
            .get(self.pos)
            .map(|t| t.kind)
            .unwrap_or(TokenKind::Eof)
    }

    #[allow(dead_code)] // used by statement/module parsing
    fn peek_at(&self, offset: usize) -> TokenKind {
        self.tokens
            .get(self.pos + offset)
            .map(|t| t.kind)
            .unwrap_or(TokenKind::Eof)
    }

    fn peek_span(&self) -> Span {
        self.tokens
            .get(self.pos)
            .map(|t| t.span)
            .unwrap_or_else(|| self.eof_span())
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.peek() == kind
    }

    fn bump(&mut self) -> Token {
        let token = self
            .tokens
            .get(self.pos)
            .copied()
            .unwrap_or(Token {
                kind: TokenKind::Eof,
                span: self.eof_span(),
            });
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        self.last_span = token.span;
        token
    }

    fn match_kind(&mut self, kind: TokenKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn error(&mut self, span: Span, code: &'static str, message: impl Into<String>) {
        self.diagnostics.error(span, code, message);
    }

    fn source_slice(&self, span: Span) -> &str {
        self.source.slice(span)
    }

    fn ident_from(&self, token: Token) -> Ident {
        Ident {
            name: self.source_slice(token.span).to_string(),
            span: token.span,
        }
    }

    fn peek_word(&self) -> Option<Ident> {
        let token = self.tokens.get(self.pos)?;
        if token.kind == TokenKind::Ident || token.kind.is_keyword() {
            Some(self.ident_from(*token))
        } else {
            None
        }
    }

    fn bump_word(&mut self) -> Option<Ident> {
        let word = self.peek_word()?;
        self.bump();
        Some(word)
    }

    #[allow(dead_code)] // used by statement/module parsing
    fn expect_ident(&mut self, code: &'static str, message: &str) -> Ident {
        if self.at(TokenKind::Ident) {
            let token = self.bump();
            self.ident_from(token)
        } else {
            let span = self.peek_span();
            self.error(span, code, message);
            Ident {
                name: String::new(),
                span,
            }
        }
    }

    #[allow(dead_code)] // used by statement/module parsing
    fn starts_expression(&self) -> bool {
        matches!(
            self.peek(),
            TokenKind::Number
                | TokenKind::String
                | TokenKind::Date
                | TokenKind::Ident
                | TokenKind::KwTrue
                | TokenKind::KwFalse
                | TokenKind::KwUndefined
                | TokenKind::KwNull
                | TokenKind::KwNew
                | TokenKind::KwNot
                | TokenKind::LParen
                | TokenKind::Plus
                | TokenKind::Minus
                | TokenKind::Question
        )
    }

    fn parse_expr(&mut self) -> Expr {
        self.parse_bp(1)
    }

    fn parse_bp(&mut self, min_bp: u8) -> Expr {
        let lhs = self.parse_prefix();
        self.continue_infix(lhs, min_bp)
    }

    fn continue_infix(&mut self, mut lhs: Expr, min_bp: u8) -> Expr {
        loop {
            let Some((op, prec)) = infix_op(self.peek()) else {
                break;
            };
            if prec < min_bp {
                break;
            }
            self.bump();
            let rhs = self.parse_bp(prec + 1);
            let span = lhs.span().merge(rhs.span());
            lhs = Expr::Binary {
                op,
                left: Box::new(lhs),
                right: Box::new(rhs),
                span,
            };
        }
        lhs
    }

    fn parse_prefix(&mut self) -> Expr {
        match self.peek() {
            TokenKind::KwNot => {
                let token = self.bump();
                let operand = self.parse_bp(PREC_NOT);
                let span = token.span.merge(operand.span());
                Expr::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                    span,
                }
            }
            TokenKind::Plus => {
                let token = self.bump();
                let operand = self.parse_bp(PREC_UNARY);
                let span = token.span.merge(operand.span());
                Expr::Unary {
                    op: UnaryOp::Plus,
                    operand: Box::new(operand),
                    span,
                }
            }
            TokenKind::Minus => {
                let token = self.bump();
                let operand = self.parse_bp(PREC_UNARY);
                let span = token.span.merge(operand.span());
                Expr::Unary {
                    op: UnaryOp::Minus,
                    operand: Box::new(operand),
                    span,
                }
            }
            _ => {
                let primary = self.parse_primary();
                self.parse_postfix(primary)
            }
        }
    }

    fn parse_primary(&mut self) -> Expr {
        match self.peek() {
            TokenKind::Number => {
                let token = self.bump();
                Expr::Number {
                    raw: self.source_slice(token.span).to_string(),
                    span: token.span,
                }
            }
            TokenKind::String => {
                let token = self.bump();
                Expr::String {
                    raw: self.source_slice(token.span).to_string(),
                    span: token.span,
                }
            }
            TokenKind::Date => {
                let token = self.bump();
                Expr::Date {
                    raw: self.source_slice(token.span).to_string(),
                    span: token.span,
                }
            }
            TokenKind::KwTrue => {
                let token = self.bump();
                Expr::Bool { value: true, span: token.span }
            }
            TokenKind::KwFalse => {
                let token = self.bump();
                Expr::Bool { value: false, span: token.span }
            }
            TokenKind::KwUndefined => {
                let token = self.bump();
                Expr::Undefined { span: token.span }
            }
            TokenKind::KwNull => {
                let token = self.bump();
                Expr::Null { span: token.span }
            }
            TokenKind::Ident => {
                let token = self.bump();
                Expr::Ident(self.ident_from(token))
            }
            TokenKind::LParen => {
                self.bump();
                let inner = self.parse_expr();
                if !self.match_kind(TokenKind::RParen) {
                    self.error(self.peek_span(), "parse.expected_rparen", "Ожидалась ')'");
                }
                inner
            }
            TokenKind::KwNew => self.parse_new(),
            TokenKind::Question => self.parse_ternary(),
            _ => {
                let span = self.peek_span();
                let text = self.source_slice(span).to_string();
                self.error(
                    span,
                    "parse.expected_expression",
                    format!("Ожидалось выражение, получено '{text}'"),
                );
                if !self.at(TokenKind::Eof) {
                    self.bump();
                }
                Expr::Undefined { span }
            }
        }
    }

    fn parse_postfix(&mut self, mut expr: Expr) -> Expr {
        loop {
            match self.peek() {
                TokenKind::Dot => {
                    self.bump();
                    if let Some(name) = self.bump_word() {
                        let span = expr.span().merge(name.span);
                        expr = Expr::Member {
                            object: Box::new(expr),
                            name,
                            span,
                        };
                    } else {
                        self.error(
                            self.peek_span(),
                            "parse.expected_member",
                            "Ожидалось имя свойства после '.'",
                        );
                        break;
                    }
                }
                TokenKind::LParen => {
                    let args = self.parse_call_args();
                    let span = expr.span().merge(self.last_span);
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                        span,
                    };
                }
                TokenKind::LBracket => {
                    self.bump();
                    let index = self.parse_expr();
                    if !self.match_kind(TokenKind::RBracket) {
                        self.error(self.peek_span(), "parse.expected_rbracket", "Ожидалась ']'");
                    }
                    let span = expr.span().merge(self.last_span);
                    expr = Expr::Index {
                        object: Box::new(expr),
                        index: Box::new(index),
                        span,
                    };
                }
                _ => break,
            }
        }
        expr
    }

    fn parse_call_args(&mut self) -> Vec<Expr> {
        self.bump(); // '('
        let mut args = Vec::new();
        if !self.at(TokenKind::RParen) {
            loop {
                let before = self.pos;
                args.push(self.parse_expr());
                if self.match_kind(TokenKind::Comma) {
                    if self.at(TokenKind::RParen) {
                        break;
                    }
                    continue;
                }
                if self.pos == before {
                    self.bump();
                }
                break;
            }
        }
        if !self.match_kind(TokenKind::RParen) {
            self.error(self.peek_span(), "parse.expected_rparen", "Ожидалась ')'");
        }
        args
    }

    fn parse_new(&mut self) -> Expr {
        let start = self.bump().span; // 'Новый'
        let (type_expr, args) = if self.match_kind(TokenKind::LParen) {
            let inner = self.parse_expr();
            let mut args = Vec::new();
            if self.match_kind(TokenKind::Comma) && !self.at(TokenKind::RParen) {
                loop {
                    args.push(self.parse_expr());
                    if self.match_kind(TokenKind::Comma) {
                        if self.at(TokenKind::RParen) {
                            break;
                        }
                        continue;
                    }
                    break;
                }
            }
            if !self.match_kind(TokenKind::RParen) {
                self.error(self.peek_span(), "parse.expected_rparen", "Ожидалась ')'");
            }
            if self.at(TokenKind::LParen) {
                args.extend(self.parse_call_args());
            }
            (inner, args)
        } else {
            let mut type_expr = if let Some(first) = self.bump_word() {
                Expr::Ident(first)
            } else {
                let span = self.peek_span();
                self.error(span, "parse.expected_type_name", "Ожидалось имя типа после 'Новый'");
                Expr::Undefined { span }
            };
            while self.at(TokenKind::Dot) {
                self.bump();
                if let Some(name) = self.bump_word() {
                    let span = type_expr.span().merge(name.span);
                    type_expr = Expr::Member {
                        object: Box::new(type_expr),
                        name,
                        span,
                    };
                } else {
                    self.error(self.peek_span(), "parse.expected_member", "Ожидалось имя после '.'");
                    break;
                }
            }
            let args = if self.at(TokenKind::LParen) {
                self.parse_call_args()
            } else {
                Vec::new()
            };
            (type_expr, args)
        };
        let span = start.merge(self.last_span);
        Expr::New {
            type_expr: Box::new(type_expr),
            args,
            span,
        }
    }

    fn parse_ternary(&mut self) -> Expr {
        let start = self.bump().span; // '?'
        self.match_kind(TokenKind::LParen);
        let condition = self.parse_expr();
        if !self.match_kind(TokenKind::Comma) {
            self.error(self.peek_span(), "parse.expected_comma", "Ожидалась ','");
        }
        let when_true = self.parse_expr();
        if !self.match_kind(TokenKind::Comma) {
            self.error(self.peek_span(), "parse.expected_comma", "Ожидалась ','");
        }
        let when_false = self.parse_expr();
        if !self.match_kind(TokenKind::RParen) {
            self.error(self.peek_span(), "parse.expected_rparen", "Ожидалась ')'");
        }
        let span = start.merge(self.last_span);
        Expr::Ternary {
            condition: Box::new(condition),
            when_true: Box::new(when_true),
            when_false: Box::new(when_false),
            span,
        }
    }
}

fn infix_op(kind: TokenKind) -> Option<(BinaryOp, u8)> {
    use TokenKind::*;
    Some(match kind {
        KwOr => (BinaryOp::Or, PREC_OR),
        KwAnd => (BinaryOp::And, PREC_AND),
        Eq => (BinaryOp::Eq, PREC_CMP),
        NotEq => (BinaryOp::NotEq, PREC_CMP),
        Lt => (BinaryOp::Lt, PREC_CMP),
        Le => (BinaryOp::Le, PREC_CMP),
        Gt => (BinaryOp::Gt, PREC_CMP),
        Ge => (BinaryOp::Ge, PREC_CMP),
        Plus => (BinaryOp::Add, PREC_ADD),
        Minus => (BinaryOp::Sub, PREC_ADD),
        Star => (BinaryOp::Mul, PREC_MUL),
        Slash => (BinaryOp::Div, PREC_MUL),
        Percent => (BinaryOp::Mod, PREC_MUL),
        _ => return None,
    })
}

pub fn parse_expression(source: &SourceText) -> (Option<Expr>, Vec<Diagnostic>) {
    let lexed = lex(source);
    let mut parser = Parser::new(source, &lexed.tokens);
    let expr = parser.parse_expr();
    let mut diagnostics = DiagnosticBag::default();
    diagnostics.extend(lexed.diagnostics);
    if !parser.at(TokenKind::Eof) {
        let span = parser.peek_span();
        let text = parser.source_slice(span).to_string();
        parser.error(
            span,
            "parse.unexpected_token",
            format!("Лишний токен: '{text}'"),
        );
    }
    diagnostics.extend(std::mem::take(&mut parser.diagnostics).into_vec());
    let has_errors = diagnostics
        .clone()
        .into_vec()
        .iter()
        .any(|d| d.severity == Severity::Error);
    let value = if has_errors { None } else { Some(expr) };
    (value, diagnostics.into_vec())
}
