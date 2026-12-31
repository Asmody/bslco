use crate::ast::*;
use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::lexer::lex;
use crate::source::{SourceText, Span, SyntaxDialect};
use crate::token::{word_in, Token, TokenKind};

const PREC_OR: u8 = 1;
const PREC_AND: u8 = 2;
const PREC_NOT: u8 = 3;
const PREC_CMP: u8 = 4;
const PREC_ADD: u8 = 5;
const PREC_MUL: u8 = 6;
const PREC_UNARY: u8 = 7;
const MAX_EXPRESSION_DEPTH: usize = 256;
const MAX_STATEMENT_DEPTH: usize = 64;
/// Nested annotations (`&A(&A(...))`) have no legitimate deep use; the parser
/// must report a diagnostic instead of overflowing the stack.
const MAX_ANNOTATION_DEPTH: usize = 100;
/// Left-associative chains (`1 + 1 + ...`) are parsed iteratively and don't
/// consume parser stack, but the recursive AST drop overflows a debug-mode
/// 8 MB stack around 5-8k nodes, so the chain must be bounded well below
/// that on every profile. OneScript accepts chains of 1000 terms and
/// overflows on 10 000; past the limit we report a diagnostic instead of
/// dying like the oracle does.
const MAX_INFIX_CHAIN: usize = 1000;

pub struct Parser<'a> {
    source: &'a SourceText,
    tokens: &'a [Token],
    pos: usize,
    last_span: Span,
    diagnostics: DiagnosticBag,
    seen_content: bool,
    module_directives: Vec<ModuleDirective>,
    module_imports: Vec<Import>,
    regions: Vec<Region>,
    region_stack: Vec<usize>,
    expr_depth: usize,
    stmt_depth: usize,
    annotation_depth: usize,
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
            seen_content: false,
            module_directives: Vec::new(),
            module_imports: Vec::new(),
            regions: Vec::new(),
            region_stack: Vec::new(),
            expr_depth: 0,
            stmt_depth: 0,
            annotation_depth: 0,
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
        let token = self.tokens.get(self.pos).copied().unwrap_or(Token {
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
        ) || (self.source.dialect() == SyntaxDialect::TypedBsl
            && matches!(self.peek(), TokenKind::LBracket | TokenKind::LBrace))
    }

    fn parse_expr(&mut self) -> Expr {
        self.parse_bp(1)
    }

    fn abort_nesting(&mut self, span: Span, message: &'static str) {
        self.error(span, "parse.nesting_too_deep", message);
        // Parsing is aborted after reporting excessive nesting: skipping the
        // rest of the token stream avoids cascading diagnostics and, more
        // importantly, unbounded recursion in error recovery.
        self.pos = self.tokens.len();
    }

    fn parse_bp(&mut self, min_bp: u8) -> Expr {
        if self.expr_depth >= MAX_EXPRESSION_DEPTH {
            let span = self.peek_span();
            self.abort_nesting(span, "Превышена допустимая глубина вложенности выражения");
            return Expr::Undefined { span };
        }
        self.expr_depth += 1;
        let lhs = self.parse_prefix();
        let result = self.continue_infix(lhs, min_bp);
        self.expr_depth -= 1;
        result
    }

    fn continue_infix(&mut self, mut lhs: Expr, min_bp: u8) -> Expr {
        // One left-associative spine; nested `parse_bp` calls start their own.
        let mut chain_len = 0usize;
        while let Some((op, prec)) = infix_op(self.peek()) {
            if prec < min_bp {
                break;
            }
            chain_len += 1;
            if chain_len > MAX_INFIX_CHAIN {
                let span = self.peek_span();
                self.abort_nesting(span, "Превышена допустимая длина цепочки операторов");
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
                // In BSL, adjacent string literals form one multiline string
                // literal joined with a newline.
                let token = self.bump();
                let mut span = token.span;
                while self.at(TokenKind::String) {
                    let next = self.bump();
                    span = span.merge(next.span);
                }
                Expr::String {
                    raw: self.source_slice(span).to_string(),
                    span,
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
                Expr::Bool {
                    value: true,
                    span: token.span,
                }
            }
            TokenKind::KwFalse => {
                let token = self.bump();
                Expr::Bool {
                    value: false,
                    span: token.span,
                }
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
            TokenKind::LBracket if self.source.dialect() == SyntaxDialect::TypedBsl => {
                self.parse_array_literal()
            }
            TokenKind::LBrace if self.source.dialect() == SyntaxDialect::TypedBsl => {
                self.parse_struct_literal()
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

    fn parse_array_literal(&mut self) -> Expr {
        let start = self.bump().span; // '['
        let mut items = Vec::new();
        if self.match_kind(TokenKind::RBracket) {
            let span = start.merge(self.last_span);
            return Expr::ArrayLiteral { items, span };
        }
        loop {
            let item_start = self.peek_span();
            let spread = self.match_kind(TokenKind::Ellipsis);
            let value = self.parse_expr();
            let item_span = item_start.merge(value.span());
            items.push(ArrayItem {
                spread,
                value,
                span: item_span,
            });
            if self.match_kind(TokenKind::Comma) {
                continue;
            }
            if !self.match_kind(TokenKind::RBracket) {
                self.error(self.peek_span(), "parse.expected_rbracket", "Ожидалась ']'");
            }
            break;
        }
        let span = start.merge(self.last_span);
        Expr::ArrayLiteral { items, span }
    }

    fn parse_struct_literal(&mut self) -> Expr {
        let start = self.bump().span; // '{'
        let mut fields = Vec::new();
        if self.match_kind(TokenKind::RBrace) {
            let span = start.merge(self.last_span);
            return Expr::StructLiteral { fields, span };
        }
        loop {
            let field_start = self.peek_span();
            if self.match_kind(TokenKind::Ellipsis) {
                let value = self.parse_expr();
                let span = field_start.merge(value.span());
                fields.push(StructField {
                    key: StructKey {
                        name: String::new(),
                        span: field_start,
                    },
                    spread: true,
                    value,
                    span,
                });
            } else {
                let key = match self.peek() {
                    TokenKind::Ident => {
                        let token = self.bump();
                        let name = self.source_slice(token.span).to_string();
                        StructKey {
                            name,
                            span: token.span,
                        }
                    }
                    TokenKind::String => {
                        let token = self.bump();
                        let raw = self.source_slice(token.span);
                        let name = decode_string_key(raw);
                        StructKey {
                            name,
                            span: token.span,
                        }
                    }
                    kind if kind.is_keyword() => {
                        let token = self.bump();
                        let text = self.source_slice(token.span).to_string();
                        self.error(
                            token.span,
                            "parse.struct_key_reserved",
                            format!("Ключ структуры '{text}' должен быть в кавычках"),
                        );
                        StructKey {
                            name: text,
                            span: token.span,
                        }
                    }
                    _ => {
                        let span = self.peek_span();
                        let text = self.source_slice(span).to_string();
                        self.error(
                            span,
                            "parse.struct_key_expected",
                            format!("Ожидался ключ структуры, получено '{text}'"),
                        );
                        if !self.at(TokenKind::Eof) {
                            self.bump();
                        }
                        StructKey {
                            name: String::new(),
                            span,
                        }
                    }
                };
                if !self.match_kind(TokenKind::Colon) {
                    self.error(self.peek_span(), "parse.expected_colon", "Ожидалось ':'");
                }
                let value = self.parse_expr();
                let span = field_start.merge(value.span());
                fields.push(StructField {
                    key,
                    spread: false,
                    value,
                    span,
                });
            }
            if self.match_kind(TokenKind::Comma) {
                continue;
            }
            if !self.match_kind(TokenKind::RBrace) {
                self.error(self.peek_span(), "parse.expected_rbrace", "Ожидалась '}'");
            }
            break;
        }
        if !fields.iter().any(|field| field.spread) {
            let mut seen: Vec<String> = Vec::new();
            for field in &fields {
                let normalized = field.key.name.to_lowercase();
                if seen.contains(&normalized) {
                    self.error(
                        field.key.span,
                        "parse.duplicate_struct_key",
                        format!(
                            "Дублирующийся ключ '{}' в литерале структуры",
                            field.key.name
                        ),
                    );
                } else {
                    seen.push(normalized);
                }
            }
        }
        let span = start.merge(self.last_span);
        Expr::StructLiteral { fields, span }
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
        if self.match_kind(TokenKind::RParen) {
            return args;
        }
        loop {
            match self.peek() {
                TokenKind::RParen => {
                    args.push(Expr::Omitted {
                        span: self.peek_span(),
                    });
                    self.bump();
                    return args;
                }
                TokenKind::Comma => {
                    args.push(Expr::Omitted {
                        span: self.peek_span(),
                    });
                    self.bump();
                }
                _ => {
                    let before = self.pos;
                    args.push(self.parse_expr());
                    if self.match_kind(TokenKind::Comma) {
                        continue;
                    }
                    if self.pos == before {
                        self.bump();
                    }
                    break;
                }
            }
        }
        if !self.match_kind(TokenKind::RParen) {
            self.error(self.peek_span(), "parse.expected_rparen", "Ожидалась ')'");
        }
        args
    }

    fn parse_new(&mut self) -> Expr {
        let start = self.bump().span; // 'Новый'
        let parenthesized_type = self.match_kind(TokenKind::LParen);
        let (type_expr, args) = if parenthesized_type {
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
                self.error(
                    span,
                    "parse.expected_type_name",
                    "Ожидалось имя типа после 'Новый'",
                );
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
                    self.error(
                        self.peek_span(),
                        "parse.expected_member",
                        "Ожидалось имя после '.'",
                    );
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
            parenthesized_type,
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

fn decode_string_key(raw: &str) -> String {
    let inner = raw
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(raw);
    let mut out = String::new();
    let mut chars = inner.chars().peekable();
    let mut line_start = true;
    while let Some(ch) = chars.next() {
        match ch {
            '"' if chars.peek() == Some(&'"') => {
                chars.next();
                out.push('"');
            }
            '\r' => {}
            '\n' => {
                out.push('\n');
                line_start = true;
            }
            ' ' | '\t' if line_start => {}
            '|' if line_start => {
                line_start = false;
            }
            other => {
                line_start = false;
                out.push(other);
            }
        }
    }
    out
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
    let value = if diagnostics.has_errors() {
        None
    } else {
        Some(expr)
    };
    (value, diagnostics.into_vec())
}

#[derive(Debug, Clone)]
pub struct StatementsOutput {
    pub statements: Vec<Stmt>,
    pub diagnostics: Vec<Diagnostic>,
}

fn is_block_boundary(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::KwEndIf
            | TokenKind::KwElseIf
            | TokenKind::KwElse
            | TokenKind::KwEndDo
            | TokenKind::KwExcept
            | TokenKind::KwEndTry
            | TokenKind::KwEndProcedure
            | TokenKind::KwEndFunction
    )
}

impl<'a> Parser<'a> {
    fn expect_semicolon(&mut self) {
        if self.match_kind(TokenKind::Semicolon) {
            return;
        }
        if self.at(TokenKind::Eof) || is_block_boundary(self.peek()) {
            return;
        }
        let span = self.peek_span();
        self.error(span, "parse.expected_semicolon", "Ожидалась ';'");
    }

    fn parse_statements_until(&mut self, stop: &[TokenKind]) -> Vec<Stmt> {
        if self.stmt_depth >= MAX_STATEMENT_DEPTH {
            let span = self.peek_span();
            self.abort_nesting(span, "Превышена допустимая глубина вложенности конструкций");
            return Vec::new();
        }
        self.stmt_depth += 1;
        let mut statements = Vec::new();
        loop {
            while self.match_kind(TokenKind::Semicolon) {}
            if self.at(TokenKind::Directive) {
                self.handle_directive(false);
                continue;
            }
            if self.at(TokenKind::Eof) || stop.contains(&self.peek()) {
                break;
            }
            let before = self.pos;
            if let Some(stmt) = self.parse_statement() {
                statements.push(stmt);
            }
            if self.pos == before {
                let token = self.bump();
                let text = self.source_slice(token.span).to_string();
                self.error(
                    token.span,
                    "parse.unexpected_token",
                    format!("Неожиданный токен '{text}'"),
                );
            }
        }
        self.stmt_depth -= 1;
        statements
    }

    fn parse_statement(&mut self) -> Option<Stmt> {
        match self.peek() {
            TokenKind::KwVar => Some(Stmt::Var(self.parse_var_decl(Vec::new(), false))),
            TokenKind::KwIf => Some(self.parse_if()),
            TokenKind::KwWhile => Some(self.parse_while()),
            TokenKind::KwFor => Some(self.parse_for()),
            TokenKind::KwTry => Some(self.parse_try()),
            TokenKind::KwRaise => {
                let keyword = self.bump();
                let value = if self.starts_expression() {
                    Some(self.parse_expr())
                } else {
                    None
                };
                self.expect_semicolon();
                let value_span = value.as_ref().map(Expr::span).unwrap_or(keyword.span);
                Some(Stmt::Raise {
                    span: keyword.span.merge(value_span),
                    value,
                })
            }
            TokenKind::KwReturn => {
                let keyword = self.bump();
                let value = if self.starts_expression() {
                    Some(self.parse_expr())
                } else {
                    None
                };
                self.expect_semicolon();
                Some(Stmt::Return {
                    value,
                    span: keyword.span.merge(self.last_span),
                })
            }
            TokenKind::KwContinue => {
                let keyword = self.bump();
                self.expect_semicolon();
                Some(Stmt::Continue { span: keyword.span })
            }
            TokenKind::KwBreak => {
                let keyword = self.bump();
                self.expect_semicolon();
                Some(Stmt::Break { span: keyword.span })
            }
            TokenKind::KwGoto => {
                let keyword = self.bump();
                if !self.match_kind(TokenKind::Tilde) {
                    self.error(
                        self.peek_span(),
                        "parse.expected_label",
                        "Ожидалась метка '~Имя'",
                    );
                }
                let label = self.expect_ident("parse.expected_label_name", "Ожидалось имя метки");
                self.expect_semicolon();
                Some(Stmt::Goto {
                    label,
                    span: keyword.span.merge(self.last_span),
                })
            }
            TokenKind::Tilde => {
                let tilde = self.bump();
                let name = self.expect_ident("parse.expected_label_name", "Ожидалось имя метки");
                if !self.match_kind(TokenKind::Colon) {
                    self.error(
                        self.peek_span(),
                        "parse.expected_colon",
                        "Ожидалось ':' после метки",
                    );
                }
                let _ = self.match_kind(TokenKind::Semicolon);
                Some(Stmt::Label {
                    name,
                    span: tilde.span.merge(self.last_span),
                })
            }
            TokenKind::KwExecute => {
                let keyword = self.bump();
                let code = self.parse_expr();
                self.expect_semicolon();
                Some(Stmt::Execute {
                    span: keyword.span.merge(self.last_span),
                    code,
                })
            }
            TokenKind::KwAddHandler | TokenKind::KwRemoveHandler => {
                let keyword = self.bump();
                let event = self.parse_expr();
                if !self.match_kind(TokenKind::Comma) {
                    self.error(self.peek_span(), "parse.expected_comma", "Ожидалась ','");
                }
                let handler = self.parse_expr();
                self.expect_semicolon();
                let span = keyword.span.merge(self.last_span);
                if keyword.kind == TokenKind::KwAddHandler {
                    Some(Stmt::AddHandler {
                        event,
                        handler,
                        span,
                    })
                } else {
                    Some(Stmt::RemoveHandler {
                        event,
                        handler,
                        span,
                    })
                }
            }
            TokenKind::Amp => {
                let annotations = self.parse_annotations();
                if self.at(TokenKind::KwVar) {
                    Some(Stmt::Var(self.parse_var_decl(annotations, false)))
                } else {
                    let span = self.peek_span();
                    self.error(
                        span,
                        "parse.annotation_target",
                        "Аннотация допустима только перед объявлением",
                    );
                    None
                }
            }
            kind if is_block_boundary(kind) => {
                let token = self.bump();
                let text = self.source_slice(token.span).to_string();
                self.error(
                    token.span,
                    "parse.unexpected_keyword",
                    format!("Неожиданное ключевое слово '{text}'"),
                );
                None
            }
            _ => Some(self.parse_assign_or_expr_stmt()),
        }
    }

    fn parse_assign_or_expr_stmt(&mut self) -> Stmt {
        let lhs = self.parse_prefix();
        if self.match_kind(TokenKind::Eq) {
            let value = self.parse_expr();
            let span = lhs.span().merge(value.span());
            self.expect_semicolon();
            Stmt::Assign {
                target: lhs,
                value,
                span,
            }
        } else {
            let expr = self.continue_infix(lhs, 1);
            let span = expr.span();
            self.expect_semicolon();
            Stmt::Expr { expr, span }
        }
    }

    fn parse_if(&mut self) -> Stmt {
        let keyword = self.bump(); // Если
        let condition = self.parse_expr();
        if !self.match_kind(TokenKind::KwThen) {
            self.error(self.peek_span(), "parse.expected_then", "Ожидалось Тогда");
        }
        let body = self.parse_statements_until(&[
            TokenKind::KwElseIf,
            TokenKind::KwElse,
            TokenKind::KwEndIf,
        ]);
        let mut branches = vec![(condition, body)];
        while self.match_kind(TokenKind::KwElseIf) {
            let condition = self.parse_expr();
            if !self.match_kind(TokenKind::KwThen) {
                self.error(self.peek_span(), "parse.expected_then", "Ожидалось Тогда");
            }
            let body = self.parse_statements_until(&[
                TokenKind::KwElseIf,
                TokenKind::KwElse,
                TokenKind::KwEndIf,
            ]);
            branches.push((condition, body));
        }
        let else_branch = if self.match_kind(TokenKind::KwElse) {
            Some(self.parse_statements_until(&[TokenKind::KwEndIf]))
        } else {
            None
        };
        if !self.match_kind(TokenKind::KwEndIf) {
            self.error(
                self.peek_span(),
                "parse.expected_endif",
                "Ожидалось КонецЕсли",
            );
        }
        let _ = self.match_kind(TokenKind::Semicolon);
        Stmt::If {
            branches,
            else_branch,
            span: keyword.span.merge(self.last_span),
        }
    }

    fn parse_while(&mut self) -> Stmt {
        let keyword = self.bump(); // Пока
        let condition = self.parse_expr();
        if !self.match_kind(TokenKind::KwDo) {
            self.error(self.peek_span(), "parse.expected_do", "Ожидалось Цикл");
        }
        let body = self.parse_statements_until(&[TokenKind::KwEndDo]);
        if !self.match_kind(TokenKind::KwEndDo) {
            self.error(
                self.peek_span(),
                "parse.expected_enddo",
                "Ожидалось КонецЦикла",
            );
        }
        let _ = self.match_kind(TokenKind::Semicolon);
        Stmt::While {
            condition,
            body,
            span: keyword.span.merge(self.last_span),
        }
    }

    fn parse_for(&mut self) -> Stmt {
        let keyword = self.bump(); // Для
        if self.match_kind(TokenKind::KwEach) {
            let var = self.expect_ident("parse.expected_loop_var", "Ожидалась переменная цикла");
            if !self.match_kind(TokenKind::KwIn) {
                self.error(self.peek_span(), "parse.expected_in", "Ожидалось Из");
            }
            let collection = self.parse_expr();
            if !self.match_kind(TokenKind::KwDo) {
                self.error(self.peek_span(), "parse.expected_do", "Ожидалось Цикл");
            }
            let body = self.parse_statements_until(&[TokenKind::KwEndDo]);
            if !self.match_kind(TokenKind::KwEndDo) {
                self.error(
                    self.peek_span(),
                    "parse.expected_enddo",
                    "Ожидалось КонецЦикла",
                );
            }
            let _ = self.match_kind(TokenKind::Semicolon);
            return Stmt::ForEach {
                var,
                collection,
                body,
                span: keyword.span.merge(self.last_span),
            };
        }
        let counter = self.parse_prefix();
        if !self.match_kind(TokenKind::Eq) {
            self.error(self.peek_span(), "parse.expected_eq", "Ожидалось '='");
        }
        let from = self.parse_expr();
        if !self.match_kind(TokenKind::KwTo) {
            self.error(self.peek_span(), "parse.expected_to", "Ожидалось По");
        }
        let to = self.parse_expr();
        if !self.match_kind(TokenKind::KwDo) {
            self.error(self.peek_span(), "parse.expected_do", "Ожидалось Цикл");
        }
        let body = self.parse_statements_until(&[TokenKind::KwEndDo]);
        if !self.match_kind(TokenKind::KwEndDo) {
            self.error(
                self.peek_span(),
                "parse.expected_enddo",
                "Ожидалось КонецЦикла",
            );
        }
        let _ = self.match_kind(TokenKind::Semicolon);
        Stmt::For {
            counter,
            from,
            to,
            body,
            span: keyword.span.merge(self.last_span),
        }
    }

    fn parse_try(&mut self) -> Stmt {
        let keyword = self.bump(); // Попытка
        let body = self.parse_statements_until(&[TokenKind::KwExcept, TokenKind::KwEndTry]);
        let except_body = if self.match_kind(TokenKind::KwExcept) {
            self.parse_statements_until(&[TokenKind::KwEndTry])
        } else {
            self.error(
                self.peek_span(),
                "parse.expected_except",
                "Ожидалось Исключение",
            );
            Vec::new()
        };
        if !self.match_kind(TokenKind::KwEndTry) {
            self.error(
                self.peek_span(),
                "parse.expected_endtry",
                "Ожидалось КонецПопытки",
            );
        }
        let _ = self.match_kind(TokenKind::Semicolon);
        Stmt::Try {
            body,
            except_body,
            span: keyword.span.merge(self.last_span),
        }
    }

    fn parse_var_decl(&mut self, annotations: Vec<Annotation>, allow_export: bool) -> VarDecl {
        let keyword = if self.at(TokenKind::KwVar) {
            self.bump()
        } else {
            let span = self.peek_span();
            self.error(span, "parse.expected_var", "Ожидалось 'Перем'");
            Token {
                kind: TokenKind::KwVar,
                span,
            }
        };
        let mut names = Vec::new();
        let mut export = false;
        loop {
            names.push(self.expect_ident("parse.expected_var_name", "Ожидалось имя переменной"));
            if self.match_kind(TokenKind::KwExport) {
                if !allow_export {
                    self.error(
                        self.last_span,
                        "parse.export_local",
                        "Ключевое слово Экспорт допустимо только для переменных модуля",
                    );
                }
                export = true;
            }
            if !self.match_kind(TokenKind::Comma) {
                break;
            }
        }
        self.expect_semicolon();
        VarDecl {
            annotations,
            names,
            export,
            span: keyword.span.merge(self.last_span),
        }
    }
}

impl<'a> Parser<'a> {
    fn parse_annotations(&mut self) -> Vec<Annotation> {
        let mut annotations = Vec::new();
        while self.at(TokenKind::Amp) {
            annotations.push(self.parse_annotation());
        }
        annotations
    }

    fn parse_annotation(&mut self) -> Annotation {
        if self.annotation_depth >= MAX_ANNOTATION_DEPTH {
            let span = self.peek_span();
            self.abort_nesting(span, "Превышена допустимая глубина вложенности аннотаций");
            return Annotation {
                name: Ident {
                    name: String::new(),
                    span,
                },
                params: Vec::new(),
                span,
            };
        }
        self.annotation_depth += 1;
        let annotation = self.parse_annotation_inner();
        self.annotation_depth -= 1;
        annotation
    }

    fn parse_annotation_inner(&mut self) -> Annotation {
        let start = self.bump().span; // '&'
        let name = match self.bump_word() {
            Some(name) => name,
            None => {
                let span = self.peek_span();
                self.error(
                    span,
                    "parse.expected_annotation_name",
                    "Ожидалось имя аннотации",
                );
                Ident {
                    name: String::new(),
                    span,
                }
            }
        };
        let mut params = Vec::new();
        if self.match_kind(TokenKind::LParen) {
            if !self.at(TokenKind::RParen) {
                loop {
                    let before = self.pos;
                    params.push(self.parse_annotation_param());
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
        }
        Annotation {
            name,
            params,
            span: start.merge(self.last_span),
        }
    }

    fn parse_annotation_param(&mut self) -> AnnotationParam {
        let start = self.peek_span();
        if self.at(TokenKind::Ident) && self.peek_at(1) == TokenKind::Eq {
            let name_token = self.bump();
            let name = self.ident_from(name_token);
            self.bump(); // '='
            let value = if self.at(TokenKind::Amp) {
                AnnotationValue::Annotation(Box::new(self.parse_annotation()))
            } else {
                AnnotationValue::Expr(self.parse_expr())
            };
            return AnnotationParam {
                name: Some(name),
                value: Some(value),
                span: start.merge(self.last_span),
            };
        }
        if self.at(TokenKind::Amp) {
            let annotation = self.parse_annotation();
            return AnnotationParam {
                name: None,
                value: Some(AnnotationValue::Annotation(Box::new(annotation))),
                span: start.merge(self.last_span),
            };
        }
        if self.at(TokenKind::Ident)
            && matches!(self.peek_at(1), TokenKind::Comma | TokenKind::RParen)
        {
            let name_token = self.bump();
            let name = self.ident_from(name_token);
            return AnnotationParam {
                name: Some(name),
                value: None,
                span: start.merge(self.last_span),
            };
        }
        let expr = self.parse_expr();
        AnnotationParam {
            name: None,
            value: Some(AnnotationValue::Expr(expr)),
            span: start.merge(self.last_span),
        }
    }

    fn parse_method(&mut self, annotations: Vec<Annotation>) -> MethodDecl {
        let keyword = self.bump(); // Процедура / Функция
        let kind = if keyword.kind == TokenKind::KwProcedure {
            MethodKind::Procedure
        } else {
            MethodKind::Function
        };
        let name = self.expect_ident("parse.expected_method_name", "Ожидалось имя метода");
        let mut params = Vec::new();
        if !self.match_kind(TokenKind::LParen) {
            self.error(self.peek_span(), "parse.expected_lparen", "Ожидалась '('");
        } else if !self.at(TokenKind::RParen) {
            loop {
                let before = self.pos;
                params.push(self.parse_param());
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
        let export = self.match_kind(TokenKind::KwExport);
        let end_kind = match kind {
            MethodKind::Procedure => TokenKind::KwEndProcedure,
            MethodKind::Function => TokenKind::KwEndFunction,
        };
        let body = self.parse_statements_until(&[end_kind]);
        if !self.match_kind(end_kind) {
            let expected = if kind == MethodKind::Procedure {
                "КонецПроцедуры"
            } else {
                "КонецФункции"
            };
            self.error(
                self.peek_span(),
                "parse.expected_end_method",
                format!("Ожидалось {expected}"),
            );
        }
        let _ = self.match_kind(TokenKind::Semicolon);
        MethodDecl {
            annotations,
            kind,
            name,
            params,
            export,
            body,
            span: keyword.span.merge(self.last_span),
        }
    }

    fn parse_param(&mut self) -> Param {
        let start = self.peek_span();
        let annotations = self.parse_annotations();
        let by_value = self.match_kind(TokenKind::KwVal);
        let name = self.expect_ident("parse.expected_param_name", "Ожидалось имя параметра");
        let default = if self.match_kind(TokenKind::Eq) {
            Some(self.parse_expr())
        } else {
            None
        };
        Param {
            annotations,
            by_value,
            name,
            default,
            span: start.merge(self.last_span),
        }
    }

    fn handle_directive(&mut self, allow_module_directives: bool) {
        let token = self.bump();
        let source = self.source;
        let line = strip_directive_comment(source.slice(token.span));
        let raw = line.trim_start_matches('#');
        let (name_raw, args) = split_first_word(raw);
        let args = args.trim();
        if word_in(name_raw, &["использовать", "use"]) {
            if !allow_module_directives || self.seen_content {
                self.error(
                    token.span,
                    "parse.import_not_at_top",
                    "Директива #Использовать допустима только в начале модуля",
                );
            } else {
                match parse_import_path(args) {
                    Ok((path, quoted)) => self.module_imports.push(Import {
                        path,
                        quoted,
                        span: token.span,
                    }),
                    Err((code, message)) => self.error(token.span, code, message),
                }
            }
        } else if word_in(name_raw, &["область", "region"]) {
            let valid = if args.is_empty() {
                self.error(
                    token.span,
                    "parse.region_empty_name",
                    "Ожидалось имя области после #Область",
                );
                false
            } else if args.split_whitespace().count() > 1 {
                self.error(
                    token.span,
                    "parse.region_extra_arguments",
                    "Лишние аргументы у директивы #Область",
                );
                false
            } else if !is_valid_region_name(args) {
                self.error(
                    token.span,
                    "parse.invalid_region_name",
                    format!("Некорректное имя области '{args}'"),
                );
                false
            } else {
                true
            };
            if valid {
                let index = self.regions.len();
                self.regions.push(Region {
                    name: args.to_string(),
                    start: token.span,
                    end: token.span,
                });
                self.region_stack.push(index);
            }
        } else if word_in(name_raw, &["конецобласти", "endregion"]) {
            if let Some(index) = self.region_stack.pop() {
                if let Some(region) = self.regions.get_mut(index) {
                    region.end = token.span;
                }
            } else {
                self.error(
                    token.span,
                    "parse.unmatched_region_end",
                    "Директива #КонецОбласти без #Область",
                );
            }
        } else if word_in(name_raw, &["native", "stack"]) {
            if !allow_module_directives || self.seen_content {
                self.error(
                    token.span,
                    "parse.directive_not_at_top",
                    "Директива режима выполнения допустима только в начале модуля",
                );
            } else if self
                .module_directives
                .iter()
                .any(|directive| matches!(directive.name.as_str(), "native" | "stack"))
            {
                self.error(
                    token.span,
                    "parse.duplicate_directive",
                    format!("Директива #{name_raw} уже указана в модуле"),
                );
            } else if !args.is_empty() {
                self.error(
                    token.span,
                    "parse.directive_extra_arguments",
                    format!("Лишние аргументы у директивы #{name_raw}"),
                );
            } else {
                self.module_directives.push(ModuleDirective {
                    name: name_raw.to_lowercase(),
                    span: token.span,
                });
            }
        } else if word_in(name_raw, &["обходимое", "traversable"]) {
            if !allow_module_directives || self.seen_content {
                self.error(
                    token.span,
                    "parse.directive_not_at_top",
                    "Директива #Обходимое допустима только в начале модуля",
                );
            } else {
                self.module_directives.push(ModuleDirective {
                    name: name_raw.to_lowercase(),
                    span: token.span,
                });
            }
        } else if word_in(name_raw, &["итератор", "iterator"]) {
            if !allow_module_directives || self.seen_content {
                self.error(
                    token.span,
                    "parse.directive_not_at_top",
                    "Директива #Итератор допустима только в начале модуля",
                );
            } else {
                self.module_directives.push(ModuleDirective {
                    name: name_raw.to_lowercase(),
                    span: token.span,
                });
            }
        } else {
            self.error(
                token.span,
                "parse.unknown_directive",
                format!("Неизвестная директива #{}", name_raw),
            );
        }
    }

    fn parse_module_root(&mut self) -> ParseOutput {
        let mut vars = Vec::new();
        let mut methods = Vec::new();
        let mut body = Vec::new();
        loop {
            if self.at(TokenKind::Eof) {
                break;
            }
            if self.at(TokenKind::Directive) {
                self.handle_directive(true);
                continue;
            }
            if self.match_kind(TokenKind::Semicolon) {
                continue;
            }
            let before = self.pos;
            if self.at(TokenKind::Amp) {
                let annotations = self.parse_annotations();
                match self.peek() {
                    TokenKind::KwVar => {
                        if !body.is_empty() {
                            self.error(
                                self.peek_span(),
                                "parse.decl_after_body",
                                "Объявление переменной после тела модуля",
                            );
                        }
                        self.seen_content = true;
                        vars.push(self.parse_var_decl(annotations, true));
                    }
                    TokenKind::KwProcedure | TokenKind::KwFunction => {
                        if !body.is_empty() {
                            self.error(
                                self.peek_span(),
                                "parse.decl_after_body",
                                "Объявление метода после тела модуля",
                            );
                        }
                        self.seen_content = true;
                        methods.push(self.parse_method(annotations));
                    }
                    _ => {
                        self.error(
                            self.peek_span(),
                            "parse.annotation_target",
                            "Аннотация должна предшествовать объявлению",
                        );
                    }
                }
                continue;
            }
            match self.peek() {
                TokenKind::KwVar => {
                    if !body.is_empty() {
                        self.error(
                            self.peek_span(),
                            "parse.decl_after_body",
                            "Объявление переменной после тела модуля",
                        );
                    }
                    self.seen_content = true;
                    vars.push(self.parse_var_decl(Vec::new(), true));
                }
                TokenKind::KwProcedure | TokenKind::KwFunction => {
                    if !body.is_empty() {
                        self.error(
                            self.peek_span(),
                            "parse.decl_after_body",
                            "Объявление метода после тела модуля",
                        );
                    }
                    self.seen_content = true;
                    methods.push(self.parse_method(Vec::new()));
                }
                _ => {
                    self.seen_content = true;
                    if let Some(stmt) = self.parse_statement() {
                        body.push(stmt);
                    }
                }
            }
            if self.pos == before {
                let token = self.bump();
                let text = self.source_slice(token.span).to_string();
                self.error(
                    token.span,
                    "parse.unexpected_token",
                    format!("Неожиданный токен '{text}'"),
                );
            }
        }
        let regions = std::mem::take(&mut self.regions);
        let unterminated: Vec<(String, Span)> = self
            .region_stack
            .drain(..)
            .filter_map(|index| regions.get(index).map(|r| (r.name.clone(), r.start)))
            .collect();
        for (name, span) in unterminated {
            self.error(
                span,
                "parse.unterminated_region",
                format!("Не закрыта область '{name}'"),
            );
        }
        let module = Module {
            module_directives: std::mem::take(&mut self.module_directives),
            imports: std::mem::take(&mut self.module_imports),
            vars,
            methods,
            body,
            regions,
            span: Span::new(self.source.id, 0, self.source.text.len()),
        };
        ParseOutput {
            module,
            diagnostics: std::mem::take(&mut self.diagnostics).into_vec(),
        }
    }
}

pub(crate) fn split_first_word(s: &str) -> (&str, &str) {
    let trimmed = s.trim_start();
    match trimmed.find(|c: char| c.is_whitespace()) {
        Some(index) => (&trimmed[..index], trimmed[index..].trim_start()),
        None => (trimmed, ""),
    }
}

/// Strips a trailing `//` comment from a directive line without cutting inside
/// double-quoted segments (`""` is an escaped quote).
pub(crate) fn strip_directive_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                if in_quotes && bytes.get(index + 1) == Some(&b'"') {
                    index += 2;
                    continue;
                }
                in_quotes = !in_quotes;
                index += 1;
            }
            b'/' if !in_quotes && bytes.get(index + 1) == Some(&b'/') => {
                return line[..index].trim_end();
            }
            _ => index += 1,
        }
    }
    line.trim_end()
}

fn parse_import_path(args: &str) -> Result<(String, bool), (&'static str, &'static str)> {
    let args = args.trim();
    if args.is_empty() {
        return Err((
            "parse.import_empty",
            "Ожидалось имя библиотеки после #Использовать",
        ));
    }
    if let Some(rest) = args.strip_prefix('"') {
        let bytes = rest.as_bytes();
        let mut index = 0;
        let mut path = String::new();
        while index < bytes.len() {
            if bytes[index] == b'"' {
                if bytes.get(index + 1) == Some(&b'"') {
                    path.push('"');
                    index += 2;
                    continue;
                }
                if !rest[index + 1..].trim().is_empty() {
                    return Err((
                        "parse.import_extra_arguments",
                        "Лишние аргументы у директивы #Использовать",
                    ));
                }
                if path.is_empty() {
                    return Err((
                        "parse.import_empty",
                        "Ожидалось имя библиотеки после #Использовать",
                    ));
                }
                return Ok((path, true));
            }
            let ch = rest[index..].chars().next().expect("valid UTF-8");
            path.push(ch);
            index += ch.len_utf8();
        }
        return Err((
            "parse.import_unterminated_string",
            "Незавершённая строка в директиве #Использовать",
        ));
    }
    let mut parts = args.split_whitespace();
    let path = parts.next().unwrap_or_default();
    if parts.next().is_some() {
        return Err((
            "parse.import_extra_arguments",
            "Лишние аргументы у директивы #Использовать",
        ));
    }
    Ok((path.to_string(), false))
}

fn is_valid_region_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(ch) if ch == '_' || ch.is_alphabetic() => {}
        _ => return false,
    }
    chars.all(|ch| ch == '_' || ch.is_alphanumeric())
}

#[derive(Debug, Clone)]
pub struct ParseOutput {
    pub module: Module,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse_module_tokens(source: &SourceText, tokens: &[Token]) -> ParseOutput {
    let mut parser = Parser::new(source, tokens);
    parser.parse_module_root()
}

pub fn parse_code_batch(source: &SourceText) -> StatementsOutput {
    let lexed = lex(source);
    let mut parser = Parser::new(source, &lexed.tokens);
    let statements = parser.parse_statements_until(&[]);
    let mut diagnostics = DiagnosticBag::default();
    diagnostics.extend(lexed.diagnostics);
    diagnostics.extend(std::mem::take(&mut parser.diagnostics).into_vec());
    StatementsOutput {
        statements,
        diagnostics: diagnostics.into_vec(),
    }
}
