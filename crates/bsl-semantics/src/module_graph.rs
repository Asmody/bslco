use std::path::PathBuf;

use bsl_syntax::{Diagnostic, Module, SourceText, Span};

pub type ModuleId = u32;

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedImport {
    pub path: String,
    pub target: Option<ModuleId>,
    pub extra_targets: Vec<ModuleId>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LoadedModule {
    pub id: ModuleId,
    pub path: PathBuf,
    pub source: SourceText,
    pub ast: Module,
    pub imports: Vec<ResolvedImport>,
}

#[derive(Debug, Clone, Default)]
pub struct ModuleGraph {
    pub modules: Vec<LoadedModule>,
    pub order: Vec<ModuleId>,
    pub diagnostics: Vec<Diagnostic>,
}
