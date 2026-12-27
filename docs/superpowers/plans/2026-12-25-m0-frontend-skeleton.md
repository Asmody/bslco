# bslco M0 — Frontend Skeleton Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the M0 frontend skeleton of the clean-room `bslco` BSL runtime/compiler: a Rust workspace with `bsl-syntax` (source model, diagnostics, lexer, preprocessor, AST, parser) and the `bslco` CLI whose `check` command parses the whole reference test corpus without errors.

**Architecture:** A Cargo workspace in `C:\w\rust\bslco` with `crates/bsl-syntax` (pure library, no runtime dependency) and `crates/bsl-cli` (binary `bslco`). The pipeline is `SourceText -> preprocess -> lex -> parse`, producing an AST plus `Diagnostic`s with byte spans; `bslco check` recursively parses `.os` files and reports `file:line:col: error[code]: message`. This plan implements only milestone M0 from the spec; later milestones get their own plans.

**Tech Stack:** Rust 1.101 (edition 2021), `cargo test`; no external crates in M0.

**Spec:** `docs/superpowers/specs/2026-12-25-bsl-native-design.md` (sections 1, 3, 7, 8 — milestone M0).

## Global Constraints

- Project repo: `C:\w\rust\bslco` (git branch `main`).
- Clean-room: do not copy code from the OneScript C# repository; the reference implementation and `tests/*.os` are behavioral reference/conformance oracle only.
- Rust edition 2021; no parser-generator crates (`logos`, `pest`, `lalrpop`, `chumsky`, `nom`) in the core syntax crate (spec §3.2).
- Sources in scope for M0 are UTF-8 (with or without BOM); `SourceText::new` strips a leading BOM (`\u{feff}`), line/column diagnostics are 1-based, columns counted in Unicode scalar values.
- Hand-written lexer and recursive-descent + Pratt parser (spec §3.2, §3.4).
- All diagnostics carry a byte `Span` into the original source; `#Если`-filtered lines are blanked with spaces preserving byte offsets and line breaks.
- CLI binary name: `bslco`; commands in M0: `check`, `--version`, `--help`.
- No runtime, semantics, AIR, VM, or LLVM code in M0.
- Commit `Cargo.lock` whenever dependencies/members change; CI must run `cargo test --workspace` on Windows and Linux.

## Review Focus

Input classes / failure modes most likely to bite and where each is pinned by a test:

1. **Multiline strings** with `""` escaping and continuation lines starting with optional whitespace + `|` (e.g. annotations in test scripts) — Task 3 lexer tests.
2. **Preprocessor conditionals**: nested `#Если`/`#ИначеЕсли`/`#Иначе`/`#КонецЕсли`, case-insensitive directive names (`#RegioN`), trailing `//` comments, unknown flags, single-line requirement — Task 7 tests.
3. **Annotations**: named, positional, bare-identifier parameters, nested annotations as parameter values, negative numbers, multiple annotations on a method/parameter — Task 6 tests.
4. **Odd-but-valid BSL syntax**: keyword-named members after `.` (`Действие.Выполнить()`), `Новый` without parentheses, `Новый ("Имя")`, `~label:`/`Перейти ~label`, `ДобавитьОбработчик`/`УдалитьОбработчик`, `Выполнить expr;` — Tasks 4, 5, 6 tests.
5. **No hangs/panics and useful recovery**: malformed input produces diagnostics with positions and parser makes progress — Task 5 recovery tests and Task 9 deterministic fuzz test.

---

### Task 1: Workspace, source model and diagnostics

**Files:**
- Create: `Cargo.toml`
- Create: `crates/bsl-syntax/Cargo.toml`
- Create: `crates/bsl-syntax/src/lib.rs`
- Create: `crates/bsl-syntax/src/source.rs`
- Create: `crates/bsl-syntax/src/diagnostics.rs`
- Test: `crates/bsl-syntax/tests/foundation.rs`

**Interfaces:**
- Consumes: nothing.
- Produces: `SourceId(pub u32)`, `Span { source, start, end }` with `Span::new`/`merge`, `SourceText::new(id, name, text)`, `SourceText::line_col(offset) -> (usize, usize)`, `SourceText::slice(span)`, `Severity`, `Diagnostic::{error, warning}`, `DiagnosticBag::{error, warning, extend, has_errors, into_vec}`.

- [ ] **Step 1: Write the failing foundation test**

Create `crates/bsl-syntax/tests/foundation.rs`:

```rust
use bsl_syntax::{Diagnostic, DiagnosticBag, Severity, SourceId, SourceText, Span};

#[test]
fn line_col_counts_lines_and_unicode_columns() {
    let text = "Первая\nВторая строка\n";
    let src = SourceText::new(SourceId(0), "test.os", text);

    assert_eq!(src.line_col(0), (1, 1));
    // byte offset of the start of line 2: 6 Cyrillic chars * 2 bytes + '\n'
    assert_eq!(src.line_col(13), (2, 1));
    // 6 chars into line 2 ("Вторая")
    assert_eq!(src.line_col(13 + "Вторая".len()), (2, 7));
    // clamp past the end
    assert_eq!(src.line_col(9999), (3, 1));
}

#[test]
fn source_slice_and_span_merge() {
    let src = SourceText::new(SourceId(7), "a.os", "абв");
    let span = Span::new(SourceId(7), 0, 2);
    assert_eq!(src.slice(span), "а");
    let merged = span.merge(Span::new(SourceId(7), 4, 6));
    assert_eq!(merged.start, 0);
    assert_eq!(merged.end, 6);
}

#[test]
fn leading_bom_is_stripped() {
    let src = SourceText::new(SourceId(0), "bom.os", "\u{feff}А = 1;");
    assert_eq!(src.text, "А = 1;");
    assert_eq!(src.line_col(0), (1, 1));
}

#[test]
fn diagnostic_bag_collects_errors_and_warnings() {
    let mut bag = DiagnosticBag::default();
    let span = Span::new(SourceId(0), 1, 2);
    bag.error(span, "test.error", "boom");
    assert!(bag.has_errors());
    bag.extend(vec![Diagnostic::warning(span, "test.warn", "careful")]);
    let items = bag.into_vec();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].severity, Severity::Error);
    assert_eq!(items[1].severity, Severity::Warning);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-syntax --test foundation`
Expected: FAIL — workspace crate `bsl-syntax` does not exist yet (cargo error).

- [ ] **Step 3: Create workspace and implementation**

`Cargo.toml`:

```toml
[workspace]
resolver = "2"
members = ["crates/bsl-syntax"]

[workspace.package]
version = "0.1.0"
edition = "2021"
```

`crates/bsl-syntax/Cargo.toml`:

```toml
[package]
name = "bsl-syntax"
version.workspace = true
edition.workspace = true

[dependencies]
```

`crates/bsl-syntax/src/lib.rs`:

```rust
pub mod diagnostics;
pub mod source;

pub use diagnostics::{Diagnostic, DiagnosticBag, Severity};
pub use source::{SourceId, SourceText, Span};
```

`crates/bsl-syntax/src/source.rs`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SourceId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub source: SourceId,
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(source: SourceId, start: usize, end: usize) -> Self {
        Self { source, start, end }
    }

    pub fn merge(self, other: Span) -> Span {
        Span {
            source: self.source,
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SourceText {
    pub id: SourceId,
    pub name: String,
    pub text: String,
    line_starts: Vec<usize>,
}

impl SourceText {
    pub fn new(id: SourceId, name: impl Into<String>, text: impl Into<String>) -> Self {
        let raw = text.into();
        let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw).to_string();
        let mut line_starts = vec![0];
        for (index, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(index + 1);
            }
        }
        Self {
            id,
            name: name.into(),
            text,
            line_starts,
        }
    }

    /// Returns 1-based (line, column); column is counted in Unicode scalar values.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let offset = offset.min(self.text.len());
        let line_index = self
            .line_starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1);
        let line_start = self.line_starts[line_index];
        let column = self.text[line_start..offset].chars().count() + 1;
        (line_index + 1, column)
    }

    pub fn slice(&self, span: Span) -> &str {
        &self.text[span.start..span.end]
    }
}
```

`crates/bsl-syntax/src/diagnostics.rs`:

```rust
use crate::source::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub span: Span,
}

impl Diagnostic {
    pub fn error(span: Span, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
            span,
        }
    }

    pub fn warning(span: Span, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            code,
            message: message.into(),
            span,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DiagnosticBag {
    items: Vec<Diagnostic>,
}

impl DiagnosticBag {
    pub fn error(&mut self, span: Span, code: &'static str, message: impl Into<String>) {
        self.items.push(Diagnostic::error(span, code, message));
    }

    pub fn warning(&mut self, span: Span, code: &'static str, message: impl Into<String>) {
        self.items.push(Diagnostic::warning(span, code, message));
    }

    pub fn extend(&mut self, diagnostics: impl IntoIterator<Item = Diagnostic>) {
        self.items.extend(diagnostics);
    }

    pub fn has_errors(&self) -> bool {
        self.items.iter().any(|d| d.severity == Severity::Error)
    }

    pub fn into_vec(self) -> Vec<Diagnostic> {
        self.items
    }
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p bsl-syntax --test foundation`
Expected: PASS (4 tests).

- [ ] **Step 5: Commit**

```bash
cd /c/w/rust/bslco
git add Cargo.toml Cargo.lock crates/bsl-syntax
git commit -m "feat(syntax): add workspace, source model and diagnostics"
```

---

### Task 2: Token model and lexer core

**Files:**
- Create: `crates/bsl-syntax/src/token.rs`
- Create: `crates/bsl-syntax/src/lexer.rs`
- Modify: `crates/bsl-syntax/src/lib.rs`
- Test: `crates/bsl-syntax/tests/lexer_core.rs`

**Interfaces:**
- Consumes: `SourceId`, `SourceText`, `Span`, `DiagnosticBag`, `Diagnostic`, `Severity`.
- Produces: `TokenKind`, `Token { kind, span }`, `TokenKind::is_keyword()`, `keyword_kind(&str) -> Option<TokenKind>`, `LexOutput { tokens, diagnostics }`, `lex(&SourceText) -> LexOutput`, `lex_text(SourceId, &str) -> LexOutput`.

- [ ] **Step 1: Write the failing lexer-core tests**

Create `crates/bsl-syntax/tests/lexer_core.rs`:

```rust
use bsl_syntax::{lex, Severity, SourceId, SourceText, TokenKind};

fn kinds(src: &str) -> Vec<TokenKind> {
    let text = SourceText::new(SourceId(0), "t.os", src);
    lex(&text).tokens.into_iter().map(|t| t.kind).collect()
}

#[test]
fn keywords_are_case_insensitive_cyrillic_and_english() {
    assert_eq!(
        kinds("Если IF перем Var Или OR Не NOT"),
        vec![
            TokenKind::KwIf,
            TokenKind::KwIf,
            TokenKind::KwVar,
            TokenKind::KwVar,
            TokenKind::KwOr,
            TokenKind::KwOr,
            TokenKind::KwNot,
            TokenKind::KwNot,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn identifiers_numbers_operators_and_comments() {
    assert_eq!(
        kinds("Сумма1 = 12 + 3.5 * 2; // comment\nА <> Б <= 10"),
        vec![
            TokenKind::Ident,
            TokenKind::Eq,
            TokenKind::Number,
            TokenKind::Plus,
            TokenKind::Number,
            TokenKind::Star,
            TokenKind::Number,
            TokenKind::Semicolon,
            TokenKind::Ident,
            TokenKind::NotEq,
            TokenKind::Ident,
            TokenKind::Le,
            TokenKind::Number,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn token_spans_slice_the_original_source() {
    let text = SourceText::new(SourceId(0), "t.os", "А = 42;");
    let out = lex(&text);
    let first = out.tokens[0];
    assert_eq!(text.slice(first.span), "А");
    let number = out.tokens[2];
    assert_eq!(text.slice(number.span), "42");
    assert_eq!((number.span.start, number.span.end), (4, 6));
}

#[test]
fn unknown_character_reports_diagnostic() {
    let text = SourceText::new(SourceId(0), "t.os", "А = #;");
    let out = lex(&text);
    assert!(out.diagnostics.iter().any(|d| d.severity == Severity::Error && d.code == "lex.unexpected_char"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-syntax --test lexer_core`
Expected: FAIL — `lex`, `TokenKind` not exported.

- [ ] **Step 3: Implement token model and lexer core**

`crates/bsl-syntax/src/token.rs`:

```rust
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
    Dot,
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
```

`crates/bsl-syntax/src/lexer.rs` (core version; literals/directives are completed in Task 3):

```rust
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

    fn advance_char(&mut self) -> Option<char> {
        let (ch, len) = self.next_char()?;
        self.pos += len;
        Some(ch)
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
```

Update `crates/bsl-syntax/src/lib.rs`:

```rust
pub mod diagnostics;
pub mod lexer;
pub mod source;
pub mod token;

pub use diagnostics::{Diagnostic, DiagnosticBag, Severity};
pub use lexer::{lex, lex_text, LexOutput};
pub use source::{SourceId, SourceText, Span};
pub use token::{keyword_kind, Token, TokenKind};
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-syntax`
Expected: all tests pass (foundation + 4 lexer_core tests). In this task a `#` mid-line is reported as an unexpected character via the `_` arm; Task 3 adds line-start directive recognition in `run()`.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-syntax
git commit -m "feat(syntax): add token model and lexer core"
```

---

### Task 3: Lexer literals, directives and special tokens

**Files:**
- Modify: `crates/bsl-syntax/src/lexer.rs`
- Test: `crates/bsl-syntax/tests/lexer_literals.rs`

**Interfaces:**
- Consumes: Task 2 lexer/token types.
- Produces: complete tokenization of strings (including multiline `|`), dates, line-start directives, `#` mid-line diagnostics; `lex`/`lex_text` behavior as in the tests below.

- [ ] **Step 1: Write the failing literal tests**

Create `crates/bsl-syntax/tests/lexer_literals.rs`:

```rust
use bsl_syntax::{lex, Severity, SourceId, SourceText, TokenKind};

fn tokens(src: &str) -> Vec<(TokenKind, String)> {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let out = lex(&text);
    out.tokens
        .into_iter()
        .map(|t| (t.kind, text.text[t.span.start..t.span.end].to_string()))
        .collect()
}

#[test]
fn string_with_escaped_quote_is_one_token() {
    let items = tokens("\"а\"\"б\"");
    assert_eq!(items[0].0, TokenKind::String);
    assert_eq!(items[0].1, "\"а\"\"б\"");
    assert_eq!(items[1].0, TokenKind::Eof);
}

#[test]
fn multiline_string_with_pipe_continuation() {
    let src = "Текст = \"Первая\n\t|Вторая\";";
    let items = tokens(src);
    let string = items.iter().find(|(k, _)| *k == TokenKind::String).unwrap();
    assert!(string.1.contains("Первая"));
    assert!(string.1.contains("|Вторая"));
    assert!(string.1.ends_with('"'));
}

#[test]
fn date_literal_is_one_token() {
    let items = tokens("Д = '20140101121727'");
    assert_eq!(items[2].0, TokenKind::Date);
    assert_eq!(items[2].1, "'20140101121727'");
}

#[test]
fn directive_is_recognized_only_at_line_start() {
    let items = tokens("  #Если Windows Тогда\nА = 1;");
    assert_eq!(items[0].0, TokenKind::Directive);
    assert_eq!(items[0].1, "#Если Windows Тогда");
    assert_eq!(items[1].0, TokenKind::Ident); // А

    let text = SourceText::new(SourceId(0), "t.os", "А = #;");
    let out = lex(&text);
    assert!(out.diagnostics.iter().any(|d| d.code == "lex.unexpected_char"));
}

#[test]
fn unterminated_string_and_invalid_date_report_diagnostics() {
    let text = SourceText::new(SourceId(0), "t.os", "\"abc");
    let out = lex(&text);
    assert!(out.diagnostics.iter().any(|d| d.code == "lex.unterminated_string"));

    let text = SourceText::new(SourceId(0), "t.os", "Д = '12'");
    let out = lex(&text);
    assert!(out.diagnostics.iter().any(|d| d.code == "lex.invalid_date"));
}

#[test]
fn label_and_annotation_punctuation_tokens() {
    let kinds: Vec<TokenKind> = tokens("~Метка: &Аннотация").into_iter().map(|(k, _)| k).collect();
    assert_eq!(
        kinds,
        vec![
            TokenKind::Tilde,
            TokenKind::Ident,
            TokenKind::Colon,
            TokenKind::Amp,
            TokenKind::Ident,
            TokenKind::Eof,
        ]
    );
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-syntax --test lexer_literals`
Expected: FAIL on string/date/directive expectations (current lexer emits placeholder tokens and no diagnostics).

- [ ] **Step 3: Implement literals and directive lexing**

Modify `crates/bsl-syntax/src/lexer.rs`:

1. In `run()`, detect directives at line start before `scan_token`:

```rust
                b'#' if self.at_line_start => {
                    let start = self.pos;
                    self.at_line_start = false;
                    self.scan_directive(start);
                }
```

2. Replace `scan_unimplemented_literal` calls in `scan_token` with `self.scan_string(start)` for `b'"'` and `self.scan_date(start)` for `b'\''`; remove `scan_unimplemented_literal`.

3. Add the `scan_directive` method to `impl Lexer`:

```rust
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
```

Note: `self.pos` is set to `end` (trimmed) so the loop will process trailing spaces and newline; `at_line_start` is already false, and the newline branch sets it true for the next line.

4. Add string and date scanners to `impl Lexer`:

```rust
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
        let valid = self.text.as_bytes().get(self.pos) == Some(&b'\'')
            && matches!(digits, 8 | 12 | 14);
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
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-syntax`
Expected: all tests pass.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-syntax
git commit -m "feat(syntax): lex strings, dates and line directives"
```

---

### Task 4: AST model and expression parser

**Files:**
- Create: `crates/bsl-syntax/src/ast.rs`
- Create: `crates/bsl-syntax/src/parser.rs`
- Modify: `crates/bsl-syntax/src/lib.rs`
- Test: `crates/bsl-syntax/tests/parser_expr.rs`

**Interfaces:**
- Consumes: `SourceText`, `Span`, `Diagnostic`, `DiagnosticBag`, `Severity`, `lex`, `Token`, `TokenKind`.
- Produces: AST types (`Module`, `MethodDecl`, `Param`, `VarDecl`, `Annotation`, `AnnotationParam`, `AnnotationValue`, `Stmt`, `Expr`, `Ident`, `BinaryOp`, `UnaryOp`, `MethodKind`, `Import`, `ModuleDirective`, `Region`) and `parse_expression(&SourceText) -> (Option<Expr>, Vec<Diagnostic>)`.

- [ ] **Step 1: Write the failing expression tests**

Create `crates/bsl-syntax/tests/parser_expr.rs`:

```rust
use bsl_syntax::{parse_expression, BinaryOp, Expr, SourceId, SourceText, UnaryOp};

fn parse(src: &str) -> Expr {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let (expr, diagnostics) = parse_expression(&text);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics for {src:?}: {diagnostics:?}"
    );
    expr.expect("expression expected")
}

#[test]
fn arithmetic_precedence_and_associativity() {
    let expr = parse("1 + 2 * 3");
    match expr {
        Expr::Binary { op: BinaryOp::Add, left, right, .. } => {
            assert!(matches!(*left, Expr::Number { ref raw, .. } if raw == "1"));
            assert!(matches!(
                *right,
                Expr::Binary { op: BinaryOp::Mul, .. }
            ));
        }
        other => panic!("unexpected AST: {other:?}"),
    }
    let expr = parse("1 - 2 - 3");
    match expr {
        Expr::Binary { op: BinaryOp::Sub, left, .. } => {
            assert!(matches!(*left, Expr::Binary { op: BinaryOp::Sub, .. }));
        }
        other => panic!("unexpected AST: {other:?}"),
    }
}

#[test]
fn not_binds_looser_than_comparison_but_tighter_than_and() {
    // Не (А = Б) И В
    let expr = parse("Не А = Б И В");
    match expr {
        Expr::Binary { op: BinaryOp::And, left, .. } => match *left {
            Expr::Unary { op: UnaryOp::Not, operand, .. } => {
                assert!(matches!(*operand, Expr::Binary { op: BinaryOp::Eq, .. }));
            }
            other => panic!("unexpected left: {other:?}"),
        },
        other => panic!("unexpected AST: {other:?}"),
    }
    // (-А) * Б
    let expr = parse("-А * Б");
    assert!(matches!(
        expr,
        Expr::Binary { op: BinaryOp::Mul, ref left, .. }
            if matches!(**left, Expr::Unary { op: UnaryOp::Minus, .. })
    ));
}

#[test]
fn postfix_chain_member_index_call() {
    let expr = parse("Объект.Свойство[0].Метод(1, \"x\")");
    match expr {
        Expr::Call { callee, args, .. } => {
            assert_eq!(args.len(), 2);
            assert!(matches!(*callee, Expr::Member { .. }));
        }
        other => panic!("unexpected AST: {other:?}"),
    }
}

#[test]
fn keyword_is_allowed_as_member_name_after_dot() {
    // Действие.Выполнить(1) — "Выполнить" is a keyword token but valid member name.
    let expr = parse("Действие.Выполнить(1)");
    match expr {
        Expr::Call { callee, .. } => match *callee {
            Expr::Member { name, .. } => assert_eq!(name.name, "Выполнить"),
            other => panic!("unexpected callee: {other:?}"),
        },
        other => panic!("unexpected AST: {other:?}"),
    }
}

#[test]
fn new_forms_and_ternary() {
    let expr = parse("Новый Массив(2, 4)");
    assert!(matches!(expr, Expr::New { ref args, .. } if args.len() == 2));

    let expr = parse("Новый Рефлектор");
    match expr {
        Expr::New { type_expr, args, .. } => {
            assert!(args.is_empty());
            assert!(matches!(*type_expr, Expr::Ident(ref id) if id.name == "Рефлектор"));
        }
        other => panic!("unexpected AST: {other:?}"),
    }

    let expr = parse("Новый (\"Области\")");
    assert!(matches!(expr, Expr::New { ref args, .. } if args.is_empty()));

    let expr = parse("Новый(\"Рефлектор\", Новый Массив)");
    match expr {
        Expr::New { type_expr, args, .. } => {
            assert!(matches!(*type_expr, Expr::String { .. }));
            assert_eq!(args.len(), 1);
            assert!(matches!(args[0], Expr::New { .. }));
        }
        other => panic!("unexpected AST: {other:?}"),
    }

    let expr = parse("Новый(ИмяКласса)");
    assert!(matches!(expr, Expr::New { ref args, .. } if args.is_empty()));

    let expr = parse("?(А = 1, \"да\", \"нет\")");
    assert!(matches!(expr, Expr::Ternary { .. }));
}

#[test]
fn missing_operand_reports_diagnostic() {
    let text = SourceText::new(SourceId(0), "t.os", "1 +");
    let (expr, diagnostics) = parse_expression(&text);
    assert!(expr.is_none());
    assert!(diagnostics.iter().any(|d| d.code == "parse.expected_expression"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-syntax --test parser_expr`
Expected: FAIL — `ast`/`parser` modules and `parse_expression` missing.

- [ ] **Step 3: Implement AST**

Create `crates/bsl-syntax/src/ast.rs`:

```rust
use crate::source::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub module_directives: Vec<ModuleDirective>,
    pub imports: Vec<Import>,
    pub vars: Vec<VarDecl>,
    pub methods: Vec<MethodDecl>,
    pub body: Vec<Stmt>,
    pub regions: Vec<Region>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModuleDirective {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub path: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub name: String,
    pub start: Span,
    pub end: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub name: Ident,
    pub params: Vec<AnnotationParam>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnnotationParam {
    pub name: Option<Ident>,
    pub value: Option<AnnotationValue>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnnotationValue {
    Expr(Expr),
    Annotation(Box<Annotation>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    pub annotations: Vec<Annotation>,
    pub names: Vec<Ident>,
    pub export: bool,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodKind {
    Procedure,
    Function,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub annotations: Vec<Annotation>,
    pub by_value: bool,
    pub name: Ident,
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MethodDecl {
    pub annotations: Vec<Annotation>,
    pub kind: MethodKind,
    pub name: Ident,
    pub params: Vec<Param>,
    pub export: bool,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Var(VarDecl),
    Assign { target: Expr, value: Expr, span: Span },
    Expr { expr: Expr, span: Span },
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        else_branch: Option<Vec<Stmt>>,
        span: Span,
    },
    While { condition: Expr, body: Vec<Stmt>, span: Span },
    For { counter: Expr, from: Expr, to: Expr, body: Vec<Stmt>, span: Span },
    ForEach { var: Ident, collection: Expr, body: Vec<Stmt>, span: Span },
    Try { body: Vec<Stmt>, except_body: Vec<Stmt>, span: Span },
    Raise { value: Expr, span: Span },
    Return { value: Option<Expr>, span: Span },
    Break { span: Span },
    Continue { span: Span },
    Goto { label: Ident, span: Span },
    Label { name: Ident, span: Span },
    Execute { code: Expr, span: Span },
    AddHandler { event: Expr, handler: Expr, span: Span },
    RemoveHandler { event: Expr, handler: Expr, span: Span },
}

impl Stmt {
    pub fn span(&self) -> Span {
        match self {
            Stmt::Var(v) => v.span,
            Stmt::Assign { span, .. }
            | Stmt::Expr { span, .. }
            | Stmt::If { span, .. }
            | Stmt::While { span, .. }
            | Stmt::For { span, .. }
            | Stmt::ForEach { span, .. }
            | Stmt::Try { span, .. }
            | Stmt::Raise { span, .. }
            | Stmt::Return { span, .. }
            | Stmt::Break { span }
            | Stmt::Continue { span }
            | Stmt::Goto { span, .. }
            | Stmt::Label { span, .. }
            | Stmt::Execute { span, .. }
            | Stmt::AddHandler { span, .. }
            | Stmt::RemoveHandler { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Plus,
    Minus,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Number { raw: String, span: Span },
    String { raw: String, span: Span },
    Date { raw: String, span: Span },
    Bool { value: bool, span: Span },
    Undefined { span: Span },
    Null { span: Span },
    Ident(Ident),
    Member { object: Box<Expr>, name: Ident, span: Span },
    Index { object: Box<Expr>, index: Box<Expr>, span: Span },
    Call { callee: Box<Expr>, args: Vec<Expr>, span: Span },
    New { type_expr: Box<Expr>, args: Vec<Expr>, span: Span },
    Ternary { condition: Box<Expr>, when_true: Box<Expr>, when_false: Box<Expr>, span: Span },
    Unary { op: UnaryOp, operand: Box<Expr>, span: Span },
    Binary { op: BinaryOp, left: Box<Expr>, right: Box<Expr>, span: Span },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Number { span, .. }
            | Expr::String { span, .. }
            | Expr::Date { span, .. }
            | Expr::Bool { span, .. }
            | Expr::Undefined { span }
            | Expr::Null { span }
            | Expr::Member { span, .. }
            | Expr::Index { span, .. }
            | Expr::Call { span, .. }
            | Expr::New { span, .. }
            | Expr::Ternary { span, .. }
            | Expr::Unary { span, .. }
            | Expr::Binary { span, .. } => *span,
            Expr::Ident(id) => id.span,
        }
    }
}
```

- [ ] **Step 4: Implement expression parser**

Create `crates/bsl-syntax/src/parser.rs`:

```rust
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
```

Update `crates/bsl-syntax/src/lib.rs`:

```rust
pub mod ast;
pub mod diagnostics;
pub mod lexer;
pub mod parser;
pub mod source;
pub mod token;

pub use ast::*;
pub use diagnostics::{Diagnostic, DiagnosticBag, Severity};
pub use lexer::{lex, lex_text, LexOutput};
pub use parser::parse_expression;
pub use source::{SourceId, SourceText, Span};
pub use token::{keyword_kind, Token, TokenKind};
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p bsl-syntax --test parser_expr`
Expected: PASS (6 tests). Then `cargo test -p bsl-syntax` — all previous tests still pass.

- [ ] **Step 6: Commit**

```bash
git add crates/bsl-syntax
git commit -m "feat(syntax): add AST and expression parser"
```

---

### Task 5: Statement parser, blocks and recovery

**Files:**
- Modify: `crates/bsl-syntax/src/parser.rs`
- Modify: `crates/bsl-syntax/src/lib.rs`
- Test: `crates/bsl-syntax/tests/parser_statements.rs`

**Interfaces:**
- Consumes: Task 4 `Parser`, AST types, `lex`.
- Produces: `parse_code_batch(&SourceText) -> StatementsOutput { statements, diagnostics }`, `Parser::parse_statements_until(&[TokenKind]) -> Vec<Stmt>`, `Parser::parse_statement() -> Option<Stmt>`, `Parser::parse_var_decl(Vec<Annotation>, bool) -> VarDecl`, `Parser::expect_semicolon()`.

- [ ] **Step 1: Write the failing statement tests**

Create `crates/bsl-syntax/tests/parser_statements.rs`:

```rust
use bsl_syntax::{parse_code_batch, SourceId, SourceText, Stmt};

fn parse(src: &str) -> (Vec<Stmt>, Vec<bsl_syntax::Diagnostic>) {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let out = parse_code_batch(&text);
    (out.statements, out.diagnostics)
}

fn parse_ok(src: &str) -> Vec<Stmt> {
    let (statements, diagnostics) = parse(src);
    assert!(diagnostics.is_empty(), "unexpected diagnostics for {src:?}: {diagnostics:?}");
    statements
}

#[test]
fn assignment_and_call_statement() {
    let stmts = parse_ok("А = 1 + 2; Метод(1, 2);");
    assert_eq!(stmts.len(), 2);
    assert!(matches!(stmts[0], Stmt::Assign { .. }));
    assert!(matches!(stmts[1], Stmt::Expr { .. }));
}

#[test]
fn control_flow_constructs() {
    let stmts = parse_ok(
        "Если А Тогда Б = 1; ИначеЕсли В Тогда Б = 2; Иначе Б = 3; КонецЕсли; \
         Пока А Цикл А = А - 1; КонецЦикла; \
         Для И = 1 По 10 Цикл Б = И; КонецЦикла; \
         Для Каждого Эл Из Массив Цикл Б = Эл; КонецЦикла;",
    );
    assert_eq!(stmts.len(), 4);
    match &stmts[0] {
        Stmt::If { branches, else_branch, .. } => {
            assert_eq!(branches.len(), 2);
            assert!(else_branch.is_some());
        }
        other => panic!("expected If, got {other:?}"),
    }
    assert!(matches!(stmts[1], Stmt::While { .. }));
    assert!(matches!(stmts[2], Stmt::For { .. }));
    assert!(matches!(stmts[3], Stmt::ForEach { .. }));
}

#[test]
fn try_raise_flow_control_and_goto() {
    let stmts = parse_ok(
        "Попытка А = 1; Исключение Б = 2; КонецПопытки; \
         ВызватьИсключение \"ошибка\"; Возврат 1; Возврат; Продолжить; Прервать; \
         Перейти ~Метка; ~Метка:",
    );
    assert!(matches!(stmts[0], Stmt::Try { .. }));
    assert!(matches!(stmts[1], Stmt::Raise { .. }));
    assert!(matches!(stmts[2], Stmt::Return { value: Some(_), .. }));
    assert!(matches!(stmts[3], Stmt::Return { value: None, .. }));
    assert!(matches!(stmts[4], Stmt::Continue { .. }));
    assert!(matches!(stmts[5], Stmt::Break { .. }));
    assert!(matches!(stmts[6], Stmt::Goto { .. }));
    assert!(matches!(stmts[7], Stmt::Label { .. }));
}

#[test]
fn execute_and_event_handlers() {
    let stmts = parse_ok(
        "Выполнить \"А = 1\"; \
         Выполнить(Код); \
         ДобавитьОбработчик Источник.Событие, ЭтотОбъект.Обработчик; \
         УдалитьОбработчик Источник.Событие, ЭтотОбъект.Обработчик;",
    );
    assert!(matches!(stmts[0], Stmt::Execute { .. }));
    assert!(matches!(stmts[1], Stmt::Execute { .. }));
    assert!(matches!(stmts[2], Stmt::AddHandler { .. }));
    assert!(matches!(stmts[3], Stmt::RemoveHandler { .. }));
}

#[test]
fn local_var_declaration() {
    let stmts = parse_ok("Перем ИмяФайла, СтрокаЗапуска;");
    match &stmts[0] {
        Stmt::Var(v) => assert_eq!(v.names.len(), 2),
        other => panic!("expected Var, got {other:?}"),
    }
}

#[test]
fn missing_semicolon_recovers_and_keeps_parsing_next_statement() {
    let (stmts, diagnostics) = parse("А = 1\nБ = 2;");
    assert_eq!(stmts.len(), 2);
    assert!(diagnostics.iter().any(|d| d.code == "parse.expected_semicolon"));
}

#[test]
fn missing_endif_reports_diagnostic() {
    let (_, diagnostics) = parse("Если А Тогда Б = 1;");
    assert!(diagnostics.iter().any(|d| d.code == "parse.expected_endif"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-syntax --test parser_statements`
Expected: FAIL — `parse_code_batch` missing.

- [ ] **Step 3: Implement statement parsing**

Append to `crates/bsl-syntax/src/parser.rs`:

```rust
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
        let mut statements = Vec::new();
        loop {
            while self.match_kind(TokenKind::Semicolon) {}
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
                let value = self.parse_expr();
                self.expect_semicolon();
                Some(Stmt::Raise {
                    span: keyword.span.merge(value.span()),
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
                    self.error(self.peek_span(), "parse.expected_label", "Ожидалась метка '~Имя'");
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
                    self.error(self.peek_span(), "parse.expected_colon", "Ожидалось ':' после метки");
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
                    Some(Stmt::AddHandler { event, handler, span })
                } else {
                    Some(Stmt::RemoveHandler { event, handler, span })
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
            self.error(self.peek_span(), "parse.expected_endif", "Ожидалось КонецЕсли");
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
            self.error(self.peek_span(), "parse.expected_enddo", "Ожидалось КонецЦикла");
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
                self.error(self.peek_span(), "parse.expected_enddo", "Ожидалось КонецЦикла");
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
            self.error(self.peek_span(), "parse.expected_enddo", "Ожидалось КонецЦикла");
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
            self.error(self.peek_span(), "parse.expected_except", "Ожидалось Исключение");
            Vec::new()
        };
        if !self.match_kind(TokenKind::KwEndTry) {
            self.error(self.peek_span(), "parse.expected_endtry", "Ожидалось КонецПопытки");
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
```

Update `crates/bsl-syntax/src/lib.rs`: replace the `pub use parser::parse_expression;` line with `pub use parser::{parse_code_batch, parse_expression, StatementsOutput};`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-syntax`
Expected: all tests pass (including 7 new statement tests).

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-syntax
git commit -m "feat(syntax): add statement parser and recovery"
```

---

### Task 6: Annotations, methods, module structure and directives

**Files:**
- Modify: `crates/bsl-syntax/src/parser.rs`
- Modify: `crates/bsl-syntax/src/lib.rs`
- Test: `crates/bsl-syntax/tests/parser_module.rs`

**Interfaces:**
- Consumes: Tasks 4–5 parser and AST.
- Produces: `ParseOutput { module: Module, diagnostics: Vec<Diagnostic> }`, `parse_module_tokens(&SourceText, &[Token]) -> ParseOutput`, `Parser::parse_annotations`, `Parser::parse_method`, `Parser::parse_module_root`, directive handling for `#Использовать`/`#Область`/`#КонецОбласти`/`#native`/`#stack`.

- [ ] **Step 1: Write the failing module parser tests**

Create `crates/bsl-syntax/tests/parser_module.rs`:

```rust
use bsl_syntax::{
    lex, parse_module_tokens, AnnotationValue, Expr, MethodKind, ParseOutput, Severity, SourceId,
    SourceText, Stmt,
};

fn parse(src: &str) -> ParseOutput {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let lexed = lex(&text);
    let mut out = parse_module_tokens(&text, &lexed.tokens);
    let mut diagnostics = lexed.diagnostics;
    diagnostics.extend(out.diagnostics);
    out.diagnostics = diagnostics;
    out
}

#[test]
fn module_with_imports_directives_vars_methods_and_body() {
    let out = parse(
        "#Использовать asserts\n\
         #native\n\
         Перем Старт, Стоп Экспорт;\n\
         Функция Тест() Экспорт\n\
             Возврат 1;\n\
         КонецФункции\n\
         Тест();",
    );
    assert!(
        !out.diagnostics.iter().any(|d| d.severity == Severity::Error),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.imports.len(), 1);
    assert_eq!(out.module.imports[0].path, "asserts");
    assert_eq!(out.module.module_directives.len(), 1);
    assert_eq!(out.module.module_directives[0].name, "native");
    assert_eq!(out.module.vars.len(), 1);
    assert_eq!(out.module.vars[0].names.len(), 2);
    assert!(out.module.vars[0].export);
    assert_eq!(out.module.methods.len(), 1);
    assert_eq!(out.module.methods[0].kind, MethodKind::Function);
    assert!(out.module.methods[0].export);
    assert_eq!(out.module.body.len(), 1);
}

#[test]
fn quoted_import_and_import_after_code_is_error() {
    let out = parse("#Использовать \"component\"\nПерем А;\n#Использовать logos\n");
    assert_eq!(out.module.imports[0].path, "component");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.import_not_at_top"));
}

#[test]
fn regions_are_recorded_case_insensitively() {
    let out = parse(
        "#RegioN Область1\nФункция Ф() Экспорт\nКонецФункции\n#EnDRegion\n\
         #Область Вложенная\n#КонецОбласти\n",
    );
    assert!(
        !out.diagnostics.iter().any(|d| d.severity == Severity::Error),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.regions.len(), 2);
    assert_eq!(out.module.regions[0].name, "Область1");
    assert_eq!(out.module.regions[1].name, "Вложенная");
}

#[test]
fn annotations_on_methods_params_and_nested_values() {
    let out = parse(
        "&АннотацияБезПараметра\n\
         &Аннотация(П = &ТожеАннотация(Х, Имя = \"знач\", 4, -5))\n\
         Процедура САннотированнымиПараметрами(\n\
             &АннотацияДляПараметра\n\
             Знач Парам1,\n\
             &АннотацияДляПараметра1\n\
             &АннотацияДляПараметра2(СПараметрами = 3, 4, -5)\n\
             Знач Парам2,\n\
             Парам3,\n\
             Парам4 = Неопределено\n\
         ) Экспорт\n\
         КонецПроцедуры",
    );
    assert!(
        !out.diagnostics.iter().any(|d| d.severity == Severity::Error),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    let method = &out.module.methods[0];
    assert_eq!(method.annotations.len(), 2);
    let outer = &method.annotations[1];
    assert_eq!(outer.name.name, "Аннотация");
    assert_eq!(outer.params.len(), 1);
    assert_eq!(outer.params[0].name.as_ref().unwrap().name, "П");
    match &outer.params[0].value {
        Some(AnnotationValue::Annotation(inner)) => {
            assert_eq!(inner.name.name, "ТожеАннотация");
            assert_eq!(inner.params.len(), 4);
            assert_eq!(inner.params[0].name.as_ref().unwrap().name, "Х");
            assert!(inner.params[0].value.is_none());
            assert_eq!(inner.params[1].name.as_ref().unwrap().name, "Имя");
            assert!(matches!(
                &inner.params[1].value,
                Some(AnnotationValue::Expr(Expr::String { .. }))
            ));
            assert!(inner.params[2].name.is_none());
            assert!(matches!(
                &inner.params[3].value,
                Some(AnnotationValue::Expr(Expr::Unary { .. }))
            ));
        }
        other => panic!("expected nested annotation, got {other:?}"),
    }
    assert_eq!(method.params.len(), 4);
    assert!(method.params[0].by_value);
    assert_eq!(method.params[0].annotations.len(), 1);
    assert_eq!(method.params[1].annotations.len(), 2);
    assert!(matches!(&method.params[3].default, Some(Expr::Undefined { .. })));
}

#[test]
fn method_body_may_use_keyword_member_and_body_statement() {
    let out = parse(
        "Процедура П() Экспорт\n\
             Действие.Выполнить(1);\n\
             Если А Тогда Б = 1; КонецЕсли;\n\
         КонецПроцедуры",
    );
    assert!(
        !out.diagnostics.iter().any(|d| d.severity == Severity::Error),
        "unexpected diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.methods[0].body.len(), 2);
    assert!(matches!(&out.module.methods[0].body[0], Stmt::Expr { .. }));
}

#[test]
fn unknown_directive_reports_error() {
    let out = parse("#Неизвестная директива\n");
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.unknown_directive"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-syntax --test parser_module`
Expected: FAIL — `parse_module_tokens`, `ParseOutput` missing.

- [ ] **Step 3: Implement annotations, declarations and module parsing**

In `crates/bsl-syntax/src/parser.rs`:

1. Add fields to `Parser` and initialize them in `Parser::new`:

```rust
    seen_content: bool,
    module_directives: Vec<ModuleDirective>,
    module_imports: Vec<Import>,
    regions: Vec<Region>,
    region_stack: Vec<usize>,
```

```rust
            seen_content: false,
            module_directives: Vec::new(),
            module_imports: Vec::new(),
            regions: Vec::new(),
            region_stack: Vec::new(),
```

2. Add directive handling to `parse_statements_until`: after the initial semicolon-skipping loop, before the stop check:

```rust
            if self.at(TokenKind::Directive) {
                self.handle_directive(false);
                continue;
            }
```

3. Add the `TokenKind::Amp` arm to `parse_statement` (before the default):

```rust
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
```

4. Add these methods inside a new `impl<'a> Parser<'a>` block (or the existing block):

```rust
impl<'a> Parser<'a> {
    fn parse_annotations(&mut self) -> Vec<Annotation> {
        let mut annotations = Vec::new();
        while self.at(TokenKind::Amp) {
            annotations.push(self.parse_annotation());
        }
        annotations
    }

    fn parse_annotation(&mut self) -> Annotation {
        let start = self.bump().span; // '&'
        let name = match self.bump_word() {
            Some(name) => name,
            None => {
                let span = self.peek_span();
                self.error(span, "parse.expected_annotation_name", "Ожидалось имя аннотации");
                Ident { name: String::new(), span }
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
        let raw = self.source_slice(token.span).trim_start_matches('#');
        let (name_raw, args) = split_first_word(raw);
        let name = name_raw.to_lowercase();
        let args = args.trim();
        match name.as_str() {
            "использовать" | "use" => {
                if !allow_module_directives || self.seen_content {
                    self.error(
                        token.span,
                        "parse.import_not_at_top",
                        "Директива #Использовать допустима только в начале модуля",
                    );
                } else {
                    let path = args.trim().trim_matches('"').to_string();
                    self.module_imports.push(Import {
                        path,
                        span: token.span,
                    });
                }
            }
            "область" | "region" => {
                let index = self.regions.len();
                self.regions.push(Region {
                    name: args.to_string(),
                    start: token.span,
                    end: token.span,
                });
                self.region_stack.push(index);
            }
            "конецобласти" | "endregion" => {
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
            }
            "native" | "stack" => {
                if !allow_module_directives || self.seen_content {
                    self.error(
                        token.span,
                        "parse.directive_not_at_top",
                        "Директива режима выполнения допустима только в начале модуля",
                    );
                } else {
                    self.module_directives.push(ModuleDirective {
                        name: name.clone(),
                        span: token.span,
                    });
                }
            }
            _ => {
                self.error(
                    token.span,
                    "parse.unknown_directive",
                    format!("Неизвестная директива #{}", name_raw),
                );
            }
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

fn split_first_word(s: &str) -> (&str, &str) {
    let trimmed = s.trim_start();
    match trimmed.find(|c: char| c.is_whitespace()) {
        Some(index) => (&trimmed[..index], trimmed[index..].trim_start()),
        None => (trimmed, ""),
    }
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
```

- [ ] **Step 4: Update lib.rs exports**

Replace the `pub use parser::{parse_code_batch, parse_expression, StatementsOutput};` line in `crates/bsl-syntax/src/lib.rs` with:

```rust
pub use parser::{parse_code_batch, parse_expression, parse_module_tokens, ParseOutput, StatementsOutput};
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p bsl-syntax`
Expected: all tests pass (including 6 parser_module tests).

- [ ] **Step 6: Commit**

```bash
git add crates/bsl-syntax
git commit -m "feat(syntax): parse annotations, methods, modules and directives"
```

---

### Task 7: Preprocessor and `parse_module` pipeline

**Files:**
- Create: `crates/bsl-syntax/src/preprocessor.rs`
- Modify: `crates/bsl-syntax/src/lib.rs`
- Test: `crates/bsl-syntax/tests/preprocessor.rs`

**Interfaces:**
- Consumes: `SourceText`, `SourceId`, `Span`, `Diagnostic`, `DiagnosticBag`, `lex_text`, `parse_module_tokens`.
- Produces: `Defines { new, set, get, platform_defaults }`, `PreprocessedSource { text, diagnostics }`, `preprocess(&SourceText)`, `preprocess_with_defines(&SourceText, &Defines)`, `parse_module(&SourceText) -> ParseOutput`.

- [ ] **Step 1: Write the failing preprocessor tests**

Create `crates/bsl-syntax/tests/preprocessor.rs`:

```rust
use bsl_syntax::{
    parse_module, preprocess_with_defines, Defines, Severity, SourceId, SourceText,
};

fn defines(windows: bool, linux: bool, macos: bool) -> Defines {
    let mut d = Defines::new();
    d.set("Windows", windows);
    d.set("Linux", linux);
    d.set("MacOS", macos);
    d
}

#[test]
fn excludes_code_in_false_branches_and_respects_elseif_else() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Если Windows И Linux Тогда\n\
         !!bad1\n\
         #КонецЕсли\n\
         #Если Windows ИЛИ Linux Тогда // ok\n\
         А = 1;\n\
         #ИначеЕсли НЕ MacOS Тогда\n\
         !!bad2\n\
         #Иначе\n\
         !!bad3\n\
         #КонецЕсли\n",
    );
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(pre.diagnostics.is_empty(), "diagnostics: {:?}", pre.diagnostics);
    assert!(!pre.text.contains("!!bad1"));
    assert!(!pre.text.contains("!!bad2"));
    assert!(!pre.text.contains("!!bad3"));
    assert!(pre.text.contains("А = 1;"));

    let stable_source = SourceText::new(
        SourceId(0),
        "stable.os",
        "#Если Истина Тогда\n\
         А = 1;\n\
         #Иначе\n\
         !!\n\
         #КонецЕсли\n",
    );
    let out = parse_module(&stable_source);
    assert!(
        !out.diagnostics.iter().any(|d| d.severity == Severity::Error),
        "parse diagnostics: {:?}",
        out.diagnostics
    );
    assert_eq!(out.module.body.len(), 1);
}

#[test]
fn nested_conditionals_are_evaluated_with_parent_state() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Если Windows Тогда\n\
         #Если Linux Тогда\n\
         !!inner\n\
         #Иначе\n\
         А = 1;\n\
         #КонецЕсли\n\
         #КонецЕсли\n",
    );
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(!pre.text.contains("!!inner"));
    assert!(pre.text.contains("А = 1;"));
    assert!(pre.diagnostics.is_empty());
}

#[test]
fn multiline_directive_is_reported() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Если Windows\n или Linux\n Тогда\n//!!\n#КонецЕсли\n",
    );
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(
        pre.diagnostics.iter().any(|d| d.code == "preproc.multiline_directive"),
        "diagnostics: {:?}",
        pre.diagnostics
    );
}

#[test]
fn unterminated_conditional_is_reported() {
    let source = SourceText::new(SourceId(0), "t.os", "#Если Windows Тогда\nА = 1;\n");
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(pre
        .diagnostics
        .iter()
        .any(|d| d.code == "preproc.unterminated_conditional"));
}

#[test]
fn regions_and_imports_pass_through_and_are_case_insensitive() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Использовать asserts\n#RegioN Область1\n#КонецОбласти\n",
    );
    let pre = preprocess_with_defines(&source, &defines(true, false, false));
    assert!(pre.diagnostics.is_empty());
    assert!(pre.text.contains("#RegioN Область1"));
    let out = parse_module(&source);
    assert_eq!(out.module.imports.len(), 1);
    assert_eq!(out.module.regions.len(), 1);
    assert_eq!(out.module.regions[0].name, "Область1");
}

#[test]
fn parse_module_reports_import_after_code() {
    let source = SourceText::new(
        SourceId(0),
        "t.os",
        "#Использовать asserts\n\nПроцедура ЗдесьНачатКод()\nКонецПроцедуры\n\n#Использовать logos\n",
    );
    let out = parse_module(&source);
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.import_not_at_top"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-syntax --test preprocessor`
Expected: FAIL — `preprocess_with_defines`, `Defines`, `parse_module` missing.

- [ ] **Step 3: Implement preprocessor**

Create `crates/bsl-syntax/src/preprocessor.rs`:

```rust
use std::collections::BTreeMap;

use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::source::{SourceId, SourceText, Span};

#[derive(Debug, Clone, Default)]
pub struct Defines {
    values: BTreeMap<String, bool>,
}

impl Defines {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, name: &str, value: bool) {
        self.values.insert(name.to_lowercase(), value);
    }

    pub fn get(&self, name: &str) -> Option<bool> {
        self.values.get(&name.to_lowercase()).copied()
    }

    pub fn platform_defaults() -> Self {
        let mut defines = Self::new();
        defines.set("windows", cfg!(windows));
        defines.set("linux", cfg!(target_os = "linux"));
        defines.set("macos", cfg!(target_os = "macos"));
        defines
    }
}

#[derive(Debug, Clone)]
pub struct PreprocessedSource {
    pub text: String,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn preprocess(source: &SourceText) -> PreprocessedSource {
    preprocess_with_defines(source, &Defines::platform_defaults())
}

#[derive(Debug, Clone, Copy)]
struct CondFrame {
    parent_active: bool,
    branch_taken: bool,
    active: bool,
}

pub fn preprocess_with_defines(source: &SourceText, defines: &Defines) -> PreprocessedSource {
    let text = source.text.as_str();
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut diagnostics = DiagnosticBag::default();
    let mut stack: Vec<CondFrame> = Vec::new();
    let mut line_start = 0usize;

    while line_start < text.len() {
        let line_end = match text[line_start..].find('\n') {
            Some(index) => line_start + index,
            None => text.len(),
        };
        let content_end = if line_end > line_start && bytes[line_end - 1] == b'\r' {
            line_end - 1
        } else {
            line_end
        };
        let line = &text[line_start..content_end];
        let indent = line.len() - line.trim_start_matches(|c: char| c == ' ' || c == '\t').len();
        let current_active = stack.last().map_or(true, |f| f.active);

        if line[indent..].starts_with('#') {
            let directive_span = Span::new(source.id, line_start + indent, content_end);
            let raw = &line[indent..];
            let without_comment = raw.find("//").map_or(raw, |index| &raw[..index]);
            let body = without_comment.trim_end();
            let after_hash = body[1..].trim_start();
            let (name_raw, args_raw) = split_first_word(after_hash);
            let name = name_raw.to_lowercase();
            match name.as_str() {
                "если" | "if" => {
                    let condition =
                        parse_condition_with_then(args_raw, defines, directive_span, &mut diagnostics);
                    let active = current_active && condition;
                    stack.push(CondFrame {
                        parent_active: current_active,
                        branch_taken: active,
                        active,
                    });
                    blank_line(&mut out, line_start, content_end);
                }
                "иначеесли" | "elsif" | "elseif" => {
                    if let Some(frame) = stack.last_mut() {
                        let parent = frame.parent_active;
                        let taken = frame.branch_taken;
                        let condition = if parent && !taken {
                            parse_condition_with_then(args_raw, defines, directive_span, &mut diagnostics)
                        } else {
                            false
                        };
                        let active = parent && !taken && condition;
                        frame.active = active;
                        if active {
                            frame.branch_taken = true;
                        }
                    } else {
                        diagnostics.error(
                            directive_span,
                            "preproc.unexpected_elseif",
                            "Директива #ИначеЕсли без #Если",
                        );
                    }
                    blank_line(&mut out, line_start, content_end);
                }
                "иначе" | "else" => {
                    if let Some(frame) = stack.last_mut() {
                        let active = frame.parent_active && !frame.branch_taken;
                        frame.active = active;
                        frame.branch_taken = true;
                    } else {
                        diagnostics.error(
                            directive_span,
                            "preproc.unexpected_else",
                            "Директива #Иначе без #Если",
                        );
                    }
                    blank_line(&mut out, line_start, content_end);
                }
                "конецесли" | "endif" => {
                    if stack.pop().is_none() {
                        diagnostics.error(
                            directive_span,
                            "preproc.unexpected_endif",
                            "Директива #КонецЕсли без #Если",
                        );
                    }
                    blank_line(&mut out, line_start, content_end);
                }
                _ => {
                    if !current_active {
                        blank_line(&mut out, line_start, content_end);
                    }
                }
            }
        } else if !current_active {
            blank_line(&mut out, line_start, content_end);
        }

        if line_end == text.len() {
            break;
        }
        line_start = line_end + 1;
    }

    if !stack.is_empty() {
        diagnostics.error(
            Span::new(source.id, text.len(), text.len()),
            "preproc.unterminated_conditional",
            "Не закрыта директива #Если",
        );
    }

    PreprocessedSource {
        text: String::from_utf8(out).expect("replacing bytes with spaces preserves UTF-8"),
        diagnostics: diagnostics.into_vec(),
    }
}

fn blank_line(out: &mut [u8], start: usize, end: usize) {
    for byte in &mut out[start..end] {
        *byte = b' ';
    }
}

fn split_first_word(s: &str) -> (&str, &str) {
    let trimmed = s.trim_start();
    match trimmed.find(|c: char| c.is_whitespace()) {
        Some(index) => (&trimmed[..index], trimmed[index..].trim_start()),
        None => (trimmed, ""),
    }
}

fn parse_condition_with_then(
    args: &str,
    defines: &Defines,
    span: Span,
    diagnostics: &mut DiagnosticBag,
) -> bool {
    let mut tokens = tokenize_condition(args);
    match tokens.last().map(|word| word.to_lowercase()) {
        Some(ref word) if word == "тогда" || word == "then" => {
            tokens.pop();
        }
        _ => {
            diagnostics.error(
                span,
                "preproc.multiline_directive",
                "Условие директивы #Если должно завершаться словом Тогда в той же строке",
            );
            return false;
        }
    }
    if tokens.is_empty() {
        diagnostics.error(span, "preproc.empty_condition", "Пустое условие директивы #Если");
        return false;
    }
    let mut parser = CondParser {
        tokens: &tokens,
        pos: 0,
        defines,
        diagnostics,
        span,
    };
    let value = parser.parse_or();
    if parser.pos < parser.tokens.len() {
        parser.diagnostics.error(
            span,
            "preproc.bad_condition",
            format!("Лишний текст в условии директивы: {}", parser.tokens[parser.pos]),
        );
    }
    value
}

fn tokenize_condition(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else if ch == '(' || ch == ')' {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            tokens.push(ch.to_string());
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

struct CondParser<'a> {
    tokens: &'a [String],
    pos: usize,
    defines: &'a Defines,
    diagnostics: &'a mut DiagnosticBag,
    span: Span,
}

impl<'a> CondParser<'a> {
    fn peek_word(&self) -> Option<&str> {
        self.tokens.get(self.pos).map(String::as_str)
    }

    fn eat_word(&mut self, names: &[&str]) -> bool {
        if let Some(word) = self.peek_word() {
            if names.iter().any(|name| word.eq_ignore_ascii_case(name)) {
                self.pos += 1;
                return true;
            }
        }
        false
    }

    fn parse_or(&mut self) -> bool {
        let mut value = self.parse_and();
        while self.eat_word(&["или", "or"]) {
            let right = self.parse_and();
            value = value || right;
        }
        value
    }

    fn parse_and(&mut self) -> bool {
        let mut value = self.parse_not();
        while self.eat_word(&["и", "and"]) {
            let right = self.parse_not();
            value = value && right;
        }
        value
    }

    fn parse_not(&mut self) -> bool {
        if self.eat_word(&["не", "not"]) {
            !self.parse_not()
        } else {
            self.parse_primary()
        }
    }

    fn parse_primary(&mut self) -> bool {
        if self.peek_word() == Some("(") {
            self.pos += 1;
            let value = self.parse_or();
            if self.peek_word() == Some(")") {
                self.pos += 1;
            } else {
                self.diagnostics.error(
                    self.span,
                    "preproc.bad_condition",
                    "Ожидалась ')' в условии директивы",
                );
            }
            return value;
        }
        let word = match self.peek_word() {
            Some(word) => {
                self.pos += 1;
                word.to_string()
            }
            None => {
                self.diagnostics.error(
                    self.span,
                    "preproc.bad_condition",
                    "Ожидалось значение в условии директивы",
                );
                return false;
            }
        };
        let lower = word.to_lowercase();
        match lower.as_str() {
            "истина" | "true" => true,
            "ложь" | "false" => false,
            _ => match self.defines.get(&lower) {
                Some(value) => value,
                None => {
                    self.diagnostics.error(
                        self.span,
                        "preproc.unknown_flag",
                        format!("Неизвестный флаг препроцессора: {word}"),
                    );
                    false
                }
            },
        }
    }
}
```

- [ ] **Step 4: Add `parse_module` pipeline to lib.rs**

In `crates/bsl-syntax/src/lib.rs` add the module declaration, re-exports and pipeline function:

```rust
pub mod preprocessor;

pub use preprocessor::{
    preprocess, preprocess_with_defines, Defines, PreprocessedSource,
};

pub fn parse_module(source: &SourceText) -> ParseOutput {
    let pre = preprocess(source);
    let lexed = lex_text(source.id, &pre.text);
    let parsed = parse_module_tokens(source, &lexed.tokens);
    let mut diagnostics = DiagnosticBag::default();
    diagnostics.extend(pre.diagnostics);
    diagnostics.extend(lexed.diagnostics);
    diagnostics.extend(parsed.diagnostics);
    let mut items = diagnostics.into_vec();
    items.sort_by_key(|d| (d.span.start, d.span.end));
    ParseOutput {
        module: parsed.module,
        diagnostics: items,
    }
}
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p bsl-syntax`
Expected: all tests pass (including 6 preprocessor tests).

- [ ] **Step 6: Commit**

```bash
git add crates/bsl-syntax
git commit -m "feat(syntax): add preprocessor and parse_module pipeline"
```

---

### Task 8: `bslco check` CLI

**Files:**
- Create: `crates/bsl-cli/Cargo.toml`
- Create: `crates/bsl-cli/src/main.rs`
- Create: `crates/bsl-cli/src/check.rs`
- Modify: `Cargo.toml` (workspace members)
- Create: `crates/bsl-cli/tests/fixtures/valid.os`
- Create: `crates/bsl-cli/tests/fixtures/invalid.os`
- Test: `crates/bsl-cli/tests/check_cli.rs`

**Interfaces:**
- Consumes: `bsl_syntax::{parse_module, SourceId, SourceText, Severity}`.
- Produces: binary `bslco` with `bslco check <file-or-dir>...`, `--version`, `--help`; exit codes 0 (no errors), 1 (parse errors), 2 (usage/io errors).

- [ ] **Step 1: Write the failing CLI tests and fixtures**

`crates/bsl-cli/tests/fixtures/valid.os`:

```bsl
Перем Счетчик;

Функция Удвоить(Знач Значение)
	Возврат Значение * 2;
КонецФункции

Процедура Тест()
	Если Счетчик = 0 Тогда
		Счетчик = Удвоить(21);
	Иначе
		Счетчик = 0;
	КонецЕсли;
КонецПроцедуры
```

`crates/bsl-cli/tests/fixtures/invalid.os`:

```bsl
Процедура Тест()
А = 1;
КонецЕсли;
КонецПроцедуры
```

`crates/bsl-cli/tests/check_cli.rs`:

```rust
use std::process::Command;

fn bslco() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bslco"))
}

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn check_valid_file_exits_zero() {
    let output = bslco().args(["check", &fixture("valid.os")]).output().unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1 files checked, 0 errors"), "stdout: {stdout}");
}

#[test]
fn check_invalid_file_reports_position_and_exits_one() {
    let output = bslco().args(["check", &fixture("invalid.os")]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("invalid.os:3:1: error["), "stdout: {stdout}");
    assert!(stdout.contains("1 files checked,"), "stdout: {stdout}");
}

#[test]
fn check_directory_recursively_finds_os_files() {
    let dir = fixture("")
        .trim_end_matches(|c: char| c == '/' || c == '\\')
        .to_string();
    let output = bslco().args(["check", &dir]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("2 files checked"), "stdout: {stdout}");
    assert!(stdout.contains("valid.os") || stdout.contains("invalid.os"));
}

#[test]
fn version_and_unknown_command() {
    let version = bslco().arg("--version").output().unwrap();
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).contains("bslco 0.1.0"));

    let unknown = bslco().arg("bogus").output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-cli` — fails because the package/binary does not exist. (If cargo complains `package ID specification bsl-cli did not match any packages`, that is the expected failure; proceed.)

- [ ] **Step 3: Implement CLI crate**

`Cargo.toml` (workspace):

```toml
[workspace]
resolver = "2"
members = ["crates/bsl-syntax", "crates/bsl-cli"]

[workspace.package]
version = "0.1.0"
edition = "2021"
```

`crates/bsl-cli/Cargo.toml`:

```toml
[package]
name = "bsl-cli"
version.workspace = true
edition.workspace = true

[[bin]]
name = "bslco"
path = "src/main.rs"

[dependencies]
bsl-syntax = { path = "../bsl-syntax" }
```

`crates/bsl-cli/src/main.rs`:

```rust
mod check;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => {
            let paths = &args[1..];
            if paths.is_empty() {
                eprintln!("usage: bslco check <file-or-dir>...");
                return ExitCode::from(2);
            }
            match check::run_check(paths) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::from(1),
                Err(error) => {
                    eprintln!("error: {error}");
                    ExitCode::from(2)
                }
            }
        }
        Some("--version") | Some("-V") => {
            println!("bslco 0.1.0");
            ExitCode::SUCCESS
        }
        Some("--help") | Some("-h") | None => {
            println!("usage: bslco check <file-or-dir>...");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown command: {other}");
            eprintln!("usage: bslco check <file-or-dir>...");
            ExitCode::from(2)
        }
    }
}
```

`crates/bsl-cli/src/check.rs`:

```rust
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsl_syntax::{parse_module, Severity, SourceId, SourceText};

pub fn run_check(paths: &[String]) -> io::Result<bool> {
    let mut files = Vec::new();
    for path in paths {
        collect_files(Path::new(path), &mut files)?;
    }
    files.sort();

    let mut total_errors = 0usize;
    for file in &files {
        let text = fs::read_to_string(file)?;
        let source = SourceText::new(SourceId(0), file.display().to_string(), text);
        let output = parse_module(&source);
        for diagnostic in &output.diagnostics {
            let (line, column) = source.line_col(diagnostic.span.start);
            let severity = match diagnostic.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            println!(
                "{}:{}:{}: {}[{}]: {}",
                file.display(),
                line,
                column,
                severity,
                diagnostic.code,
                diagnostic.message
            );
            if diagnostic.severity == Severity::Error {
                total_errors += 1;
            }
        }
    }
    println!("{} files checked, {} errors", files.len(), total_errors);
    Ok(total_errors == 0)
}

fn collect_files(path: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let child = entry.path();
            if child.is_dir() {
                collect_files(&child, out)?;
            } else if is_bsl_file(&child) {
                out.push(child);
            }
        }
    } else {
        out.push(path.to_path_buf());
    }
    Ok(())
}

fn is_bsl_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("os"))
        .unwrap_or(false)
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-cli`
Expected: PASS (4 tests). The invalid fixture produces `parse.unexpected_keyword` at line 3 column 1 (`КонецЕсли` inside the procedure body), so stdout contains `invalid.os:3:1: error[`; directory check reports `2 files checked` and exits 1.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/bsl-cli
git commit -m "feat(cli): add bslco check command"
```

---

### Task 9: Parse-all corpus test, fuzz test and M0 acceptance

**Files:**
- Create: `crates/bsl-cli/tests/parse_all.rs`
- Create: `crates/bsl-cli/tests/corpus_edge_cases.rs`
- Create: `crates/bsl-syntax/tests/no_panic.rs`
- Create: `.github/workflows/ci.yml`
- Modify: `README.md`

**Interfaces:**
- Consumes: `bsl_syntax::parse_module`, `bsl_syntax::{SourceId, SourceText, Severity}`.
- Produces: ignored integration test `parse_all_reference_corpus` reading `BSLCO_REFERENCE_TESTS`, always-on edge-case tests, deterministic no-panic fuzz test, README instructions.

- [ ] **Step 1: Add the parse-all and edge-case tests**

`crates/bsl-cli/tests/parse_all.rs`:

```rust
use std::fs;
use std::path::{Path, PathBuf};

use bsl_syntax::{parse_module, Severity, SourceId, SourceText};

fn collect_os(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            let child = entry.unwrap().path();
            if child.is_dir() {
                collect_os(&child, out);
            } else if child
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("os"))
                .unwrap_or(false)
            {
                out.push(child);
            }
        }
    } else {
        out.push(path.to_path_buf());
    }
}

#[test]
#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at the OneScript tests directory"]
fn parse_all_reference_corpus() {
    let root = std::env::var("BSLCO_REFERENCE_TESTS")
        .expect("BSLCO_REFERENCE_TESTS must point to the OneScript tests directory");
    let mut files = Vec::new();
    collect_os(Path::new(&root), &mut files);
    files.sort();
    assert!(!files.is_empty(), "no .os files found under {root}");

    let expected_errors = [
        "preprocessor/use-fail.os",
        "preprocessor/multiline-fail.os",
    ];
    let root_path = Path::new(&root);
    let mut failures = Vec::new();
    let mut unexpected_ok = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()));
        let source = SourceText::new(SourceId(0), file.display().to_string(), text);
        let output = parse_module(&source);
        let errors: Vec<_> = output
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .cloned()
            .collect();
        let relative = file
            .strip_prefix(root_path)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        let should_fail = expected_errors.contains(&relative.as_str());
        if should_fail && errors.is_empty() {
            unexpected_ok.push(relative.clone());
        } else if !should_fail && !errors.is_empty() {
            failures.push((relative.clone(), errors));
        }
    }
    if !unexpected_ok.is_empty() {
        eprintln!("files expected to fail but parsed cleanly: {unexpected_ok:?}");
    }
    if !failures.is_empty() {
        for (file, errors) in &failures {
            eprintln!("{}: {} errors", file, errors.len());
            for error in errors.iter().take(5) {
                eprintln!("  {}: {}", error.code, error.message);
            }
        }
        panic!("{} of {} files failed to parse", failures.len(), files.len());
    }
    assert!(unexpected_ok.is_empty(), "expected-error fixtures parsed cleanly");
    println!("parsed {} files ({} expected-error fixtures)", files.len(), expected_errors.len());
}
```

`crates/bsl-cli/tests/corpus_edge_cases.rs`:

```rust
use bsl_syntax::{parse_module, Severity, SourceId, SourceText};

fn assert_clean(src: &str) {
    let source = SourceText::new(SourceId(0), "edge.os", src);
    let output = parse_module(&source);
    let errors: Vec<_> = output
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "errors for snippet: {errors:?}\n---\n{src}");
}

#[test]
fn edge_cases_from_reference_corpus_syntax() {
    assert_clean(
        "#native\n\
         Перем А, Б Экспорт;\n\
         &Аннотация(П = &Вложенная(Х, Имя = \"знач\", 4, -5))\n\
         Процедура П(\n\
             &АннотацияДляПараметра\n\
             Знач Парам1,\n\
             Парам2 = Неопределено\n\
         ) Экспорт\n\
             Текст = \"Первая\n\
             |Вторая\";\n\
             Действие.Выполнить(1);\n\
             Выполнить \"А = 1\";\n\
             ДобавитьОбработчик Источник.Событие, ЭтотОбъект.Обработчик;\n\
             УдалитьОбработчик Источник.Событие, ЭтотОбъект.Обработчик;\n\
             Если А Тогда\n\
                 Перейти ~Метка;\n\
             ИначеЕсли Б Тогда\n\
                 А = 1;\n\
             Иначе\n\
                 А = 2;\n\
             КонецЕсли;\n\
             ~Метка:\n\
             Массив = Новый Массив;\n\
             Объект = Новый (\"Имя\");\n\
             Х = ?(А = 1, \"да\", \"нет\");\n\
         КонецПроцедуры\n\
         П();",
    );
}

#[test]
fn conditional_fixture_compiles() {
    assert_clean(
        "#Если Истина Тогда // ok\n\
         А = 1;\n\
         #Иначе\n\
         !!\n\
         #КонецЕсли\n",
    );
}
```

`crates/bsl-syntax/tests/no_panic.rs`:

```rust
use bsl_syntax::{parse_module, SourceId, SourceText};

fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

#[test]
fn parser_never_panics_on_garbage() {
    let pieces = [
        "Если", "Тогда", "КонецЕсли", "Процедура", "Функция", "Перем", "Новый",
        "Попытка", "Исключение", "Цикл", "Для", "Каждого", "Из", "Пока", "Возврат",
        "(", ")", "[", "]", "{", "}", "\"", "'", "#", "&", "~", ":", ";", ",", ".",
        "=", "+", "-", "*", "/", "%", "<>", "<=", "А", "Б", "123", "\n", " ",
        "#Если", "#КонецЕсли", "#Использовать", "//", "|", "!",
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for index in 0..2000 {
        let length = (next(&mut state) % 60) as usize;
        let mut source = String::new();
        for _ in 0..length {
            let piece = pieces[(next(&mut state) as usize) % pieces.len()];
            source.push_str(piece);
        }
        let result = std::panic::catch_unwind(|| {
            let text = SourceText::new(SourceId(0), "fuzz.os", source.clone());
            let _ = parse_module(&text);
        });
        assert!(result.is_ok(), "panic on generated input #{index}: {source:?}");
    }
}
```

- [ ] **Step 2: Run unit tests**

Run: `cargo test`
Expected: all non-ignored tests pass. Then run the ignored parse-all test:

Run: `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --nocapture`
Expected: `parsed N files (2 expected-error fixtures)` where N is all `.os` files under `tests/`; the two intentionally-invalid fixtures are `preprocessor/use-fail.os` and `preprocessor/multiline-fail.os` (they must produce errors). If any other file fails, minimize each failure to the smallest snippet, add it to `crates/bsl-cli/tests/corpus_edge_cases.rs`, fix the lexer/preprocessor/parser, and repeat until parse-all passes. Likely areas to check: annotations in `tests/annotations.os`, preprocessor fixtures in `tests/preprocessor/`, labels in `tests/goto.os`, handlers in `tests/events.os`, `Выполнить` in `tests/eval.os`, multiline strings in `tests/eratosthenes.os`/`tests/cgi-output.os`, `#native` in `tests/native-module.os` and `tests/native-lib/*`, BOM/CRLF files.

- [ ] **Step 3: Run CLI smoke check on the reference corpus**

Run: `cargo run -p bsl-cli --bin bslco -- check C:/w/onescript/OneScript/tests`
Expected: exit code 1, and the only `error[` lines are diagnostics for `preprocessor/multiline-fail.os` and `preprocessor/use-fail.os` (the same two expected-error fixtures); every other `.os` file reports no errors. Verify: `cargo run -p bsl-cli --bin bslco -- check C:/w/onescript/OneScript/tests | grep "error\\["` shows only those two paths.

- [ ] **Step 4: Add Windows/Linux CI workflow**

Create `.github/workflows/ci.yml`:

```yaml
name: ci

on:
  push:
  pull_request:

jobs:
  test:
    strategy:
      matrix:
        os: [ubuntu-latest, windows-latest]
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - run: cargo test --workspace
```

- [ ] **Step 5: Update README with M0 status and commands**

Replace `README.md` content:

```markdown
# bslco

Независимая (clean-room) реализация исполнителя скриптов BSL и компилятора в нативный код через LLVM на Rust.

- Статус: **M0 — frontend skeleton** (лексер, препроцессор, парсер, `bslco check`).
- Дизайн: [docs/superpowers/specs/2026-12-25-bsl-native-design.md](docs/superpowers/specs/2026-12-25-bsl-native-design.md).
- План M0: [docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md](docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md).
- Референс поведения — существующая C#-реализация OneScript и её корпус тестов `tests/*.os` (только внешний оракул, код не заимствуется).

## Проверка

```bash
cargo test
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --nocapture
cargo run -p bsl-cli --bin bslco -- check C:/w/onescript/OneScript/tests
```
```

- [ ] **Step 6: Commit**

```bash
git add crates README.md .github/workflows/ci.yml
git commit -m "test(syntax): add reference parse-all, edge cases, fuzz tests and CI"
```

---

## M0 Acceptance Checklist

- [ ] `cargo test` passes in `C:\w\rust\bslco`.
- [ ] `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --nocapture` passes (all files parse cleanly except the two expected-error fixtures, which fail by design).
- [ ] `cargo run -p bsl-cli --bin bslco -- check C:/w/onescript/OneScript/tests` exits 1 and reports errors only for `preprocessor/multiline-fail.os` and `preprocessor/use-fail.os`.
- [ ] All diagnostics use `file:line:col: error[code]: message` in CLI output.
- [ ] `.github/workflows/ci.yml` runs `cargo test --workspace` on `ubuntu-latest` and `windows-latest`.
- [ ] No changes outside `C:\w\rust\bslco`; no code copied from the OneScript C# repository.
