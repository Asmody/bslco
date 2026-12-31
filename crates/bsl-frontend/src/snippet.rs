use std::fmt;

use bsl_ir::{
    encode_module, lower_snippet_expression, lower_snippet_statements, optimize_module,
    BytecodeModule,
};
use bsl_semantics::{
    bind_snippet_expression, bind_snippet_statements, ContextRegistry, HirExpr, HirStmt,
};
use bsl_syntax::{
    parse_code_batch, parse_expression, Diagnostic, Expr, Severity, SourceId, SourceText, Stmt,
};

use crate::format::{format_air_errors, format_bytecode_errors};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnippetKind {
    Expression,
    Statements,
}

#[derive(Debug, Clone)]
pub struct CompiledSnippet {
    pub kind: SnippetKind,
    pub bytecode: BytecodeModule,
    pub source_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetCompileError {
    pub message: String,
}

impl SnippetCompileError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for SnippetCompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for SnippetCompileError {}

fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
}

fn format_diagnostics(diagnostics: &[Diagnostic], source: &SourceText) -> String {
    let details: Vec<String> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .map(|diagnostic| {
            let (line, column) = source.line_col(diagnostic.span.start);
            format!(
                "{}: {} (строка {}, столбец {})",
                diagnostic.code, diagnostic.message, line, column
            )
        })
        .collect();
    if details.is_empty() {
        "Ошибка разбора кода".to_string()
    } else {
        format!("Ошибка разбора кода: {}", details.join("; "))
    }
}

fn format_semantic_diagnostics(diagnostics: &[Diagnostic], source: &SourceText) -> String {
    if diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code == "sem.typedbsl_literal_in_eval")
    {
        return "Литералы TypedBSL не поддерживаются в Вычислить".to_string();
    }
    format_diagnostics(diagnostics, source)
}

fn compile_snippet_expression(
    expr: &Expr,
    source: &SourceText,
    registry: &ContextRegistry,
) -> Result<HirExpr, SnippetCompileError> {
    let bound = bind_snippet_expression(expr, registry);
    if has_errors(&bound.diagnostics) {
        return Err(SnippetCompileError::new(format_semantic_diagnostics(
            &bound.diagnostics,
            source,
        )));
    }
    Ok(bound
        .expression
        .unwrap_or(HirExpr::Undefined { span: expr.span() }))
}

fn compile_snippet_statements(
    stmts: &[Stmt],
    source: &SourceText,
    registry: &ContextRegistry,
) -> Result<Vec<HirStmt>, SnippetCompileError> {
    let bound = bind_snippet_statements(stmts, registry);
    if has_errors(&bound.diagnostics) {
        return Err(SnippetCompileError::new(format_semantic_diagnostics(
            &bound.diagnostics,
            source,
        )));
    }
    Ok(bound.statements)
}

/// Compiles a dynamic `Вычислить`/`Выполнить` snippet through the shared
/// frontend pipeline into a single-function (`$eval`) bytecode module.
pub fn compile_snippet(
    kind: SnippetKind,
    source_text: &str,
    registry: &ContextRegistry,
) -> Result<CompiledSnippet, SnippetCompileError> {
    // TypedBSL literals parse only under the `.tbsl` dialect; the binder then
    // rejects them with the canonical `Литералы TypedBSL ...` message instead
    // of a generic parse error.
    let source = SourceText::new(SourceId(0), "eval.tbsl", source_text);
    let air = match kind {
        SnippetKind::Expression => {
            let (expr, diagnostics) = parse_expression(&source);
            if has_errors(&diagnostics) {
                return Err(SnippetCompileError::new(format_diagnostics(
                    &diagnostics,
                    &source,
                )));
            }
            let Some(expr) = expr else {
                return Err(SnippetCompileError::new("Ошибка разбора выражения"));
            };
            let hir = compile_snippet_expression(&expr, &source, registry)?;
            let lowered = lower_snippet_expression(&hir, "eval");
            if has_errors(&lowered.diagnostics) {
                return Err(SnippetCompileError::new(format_diagnostics(
                    &lowered.diagnostics,
                    &source,
                )));
            }
            lowered.module
        }
        SnippetKind::Statements => {
            let output = parse_code_batch(&source);
            if has_errors(&output.diagnostics) {
                return Err(SnippetCompileError::new(format_diagnostics(
                    &output.diagnostics,
                    &source,
                )));
            }
            let hir = compile_snippet_statements(&output.statements, &source, registry)?;
            let lowered = lower_snippet_statements(&hir, "eval");
            if has_errors(&lowered.diagnostics) {
                return Err(SnippetCompileError::new(format_diagnostics(
                    &lowered.diagnostics,
                    &source,
                )));
            }
            lowered.module
        }
    };
    let optimized = optimize_module(&air);
    let bytecode = encode_module(&optimized)
        .map_err(|errors| SnippetCompileError::new(format_air_errors(&errors)))?;
    bytecode
        .validate()
        .map_err(|errors| SnippetCompileError::new(format_bytecode_errors(&errors)))?;
    Ok(CompiledSnippet {
        kind,
        bytecode,
        source_text: source_text.to_string(),
    })
}
