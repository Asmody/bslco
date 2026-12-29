use std::collections::BTreeMap;

use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::parser::{split_first_word, strip_directive_comment};
use crate::source::{SourceText, Span, SyntaxDialect};
use crate::token::{word_eq_ci, word_in};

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
        if let Some(value) = self.values.get(name) {
            return Some(*value);
        }
        if name.chars().any(char::is_uppercase) {
            return self.values.get(&name.to_lowercase()).copied();
        }
        None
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
    if !text.contains('#') {
        return PreprocessedSource {
            text: text.to_string(),
            diagnostics: Vec::new(),
        };
    }
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let scan_bytes = if source.dialect() == SyntaxDialect::TypedBsl {
        mask_block_comments(bytes)
    } else {
        bytes.to_vec()
    };
    let scan = String::from_utf8(scan_bytes.clone())
        .expect("masking block comments with ASCII placeholders preserves UTF-8");
    let mut diagnostics = DiagnosticBag::default();
    let mut stack: Vec<CondFrame> = Vec::new();
    let mut line_start = 0usize;

    while line_start < text.len() {
        let line_end = match scan[line_start..].find('\n') {
            Some(index) => line_start + index,
            None => scan.len(),
        };
        let content_end = if line_end > line_start && scan_bytes[line_end - 1] == b'\r' {
            line_end - 1
        } else {
            line_end
        };
        let line = &scan[line_start..content_end];
        let indent = line.len()
            - line
                .trim_start_matches(|c: char| c == ' ' || c == '\t')
                .len();
        let current_active = stack.last().map_or(true, |f| f.active);

        if line[indent..].starts_with('#') {
            let directive_span = Span::new(source.id, line_start + indent, content_end);
            let raw = &line[indent..];
            let body = strip_directive_comment(raw);
            let after_hash = body[1..].trim_start();
            let (name_raw, args_raw) = split_first_word(after_hash);
            let directive = if word_in(name_raw, &["если", "if"]) {
                1
            } else if word_in(name_raw, &["иначеесли", "elsif", "elseif"]) {
                2
            } else if word_in(name_raw, &["иначе", "else"]) {
                3
            } else if word_in(name_raw, &["конецесли", "endif"]) {
                4
            } else {
                0
            };
            match directive {
                1 => {
                    let condition = parse_condition_with_then(
                        args_raw,
                        defines,
                        directive_span,
                        &mut diagnostics,
                    );
                    let active = current_active && condition;
                    stack.push(CondFrame {
                        parent_active: current_active,
                        branch_taken: active,
                        active,
                    });
                    blank_line(&mut out, line_start, content_end);
                }
                2 => {
                    if let Some(frame) = stack.last_mut() {
                        let parent = frame.parent_active;
                        let taken = frame.branch_taken;
                        let condition = if parent && !taken {
                            parse_condition_with_then(
                                args_raw,
                                defines,
                                directive_span,
                                &mut diagnostics,
                            )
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
                3 => {
                    if !args_raw.trim().is_empty() {
                        diagnostics.error(
                            directive_span,
                            "preproc.unexpected_arguments",
                            "Лишние аргументы у директивы #Иначе",
                        );
                    }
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
                4 => {
                    if !args_raw.trim().is_empty() {
                        diagnostics.error(
                            directive_span,
                            "preproc.unexpected_arguments",
                            "Лишние аргументы у директивы #КонецЕсли",
                        );
                    }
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

fn mask_block_comments(bytes: &[u8]) -> Vec<u8> {
    let mut masked = bytes.to_vec();
    let mut pos = 0usize;
    while pos + 1 < bytes.len() {
        if bytes[pos] == b'/' && bytes[pos + 1] == b'*' {
            let start = pos;
            pos += 2;
            while pos + 1 < bytes.len() {
                if bytes[pos] == b'*' && bytes[pos + 1] == b'/' {
                    pos += 2;
                    break;
                }
                pos += 1;
            }
            for byte in &mut masked[start..pos] {
                if *byte != b'\n' && *byte != b'\r' {
                    *byte = b'x';
                }
            }
        } else {
            pos += 1;
        }
    }
    masked
}

fn blank_line(out: &mut [u8], start: usize, end: usize) {
    for byte in &mut out[start..end] {
        *byte = b' ';
    }
}

fn parse_condition_with_then(
    args: &str,
    defines: &Defines,
    span: Span,
    diagnostics: &mut DiagnosticBag,
) -> bool {
    let mut tokens = tokenize_condition(args);
    match tokens.last().map(String::as_str) {
        Some(word) if word_eq_ci(word, "тогда") || word_eq_ci(word, "then") => {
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
        diagnostics.error(
            span,
            "preproc.empty_condition",
            "Пустое условие директивы #Если",
        );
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
            format!(
                "Лишний текст в условии директивы: {}",
                parser.tokens[parser.pos]
            ),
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
            if word_in(word, names) {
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
        let Some(word) = self.peek_word() else {
            self.diagnostics.error(
                self.span,
                "preproc.bad_condition",
                "Ожидалось значение в условии директивы",
            );
            return false;
        };
        let value = if word_in(word, &["истина", "true"]) {
            true
        } else if word_in(word, &["ложь", "false"]) {
            false
        } else {
            // Undefined flags evaluate to false without a diagnostic,
            // matching `IsDefined` in the reference.
            self.defines.get(word).unwrap_or(false)
        };
        self.pos += 1;
        value
    }
}
