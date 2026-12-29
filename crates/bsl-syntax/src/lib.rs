pub mod ast;
pub mod diagnostics;
pub mod lexer;
pub mod parser;
pub mod preprocessor;
pub mod source;
pub mod token;

pub use ast::*;
pub use diagnostics::{Diagnostic, DiagnosticBag, Severity};
pub use lexer::{lex, lex_text, LexOutput};
pub use parser::{parse_code_batch, parse_expression, parse_module_tokens, ParseOutput, StatementsOutput};
pub use preprocessor::{
    preprocess, preprocess_with_defines, Defines, PreprocessedSource,
};
pub use source::{SourceId, SourceText, Span, SyntaxDialect};
pub use token::{keyword_kind, Token, TokenKind};

pub fn parse_module(source: &SourceText) -> ParseOutput {
    let pre = preprocess(source);
    let lexed = lexer::lex_text_with_dialect(source.id, &pre.text, source.dialect());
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
