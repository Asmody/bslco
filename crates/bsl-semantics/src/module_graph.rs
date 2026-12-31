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

/// Kind of a symbol exported by a OneScript library package (a module from
/// `lib.config` / `Модули` or a class from `lib.config` / `Классы`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleSymbolKind {
    /// Visible as a global module object (`Имя.Член`).
    Module,
    /// Visible as a type for `Новый Имя` (and dynamic `Новый("Имя")`).
    Class,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleSymbol {
    pub name: String,
    pub kind: ModuleSymbolKind,
}

#[derive(Debug, Clone)]
pub struct LoadedModule {
    pub id: ModuleId,
    pub path: PathBuf,
    pub source: SourceText,
    pub ast: Module,
    pub imports: Vec<ResolvedImport>,
    /// Symbols this file provides as part of a OneScript library package.
    /// Empty for ordinary script modules (which are addressed by file stem).
    pub symbols: Vec<ModuleSymbol>,
    /// Identifier of the OneScript library package this module belongs to.
    pub library: Option<u32>,
}

impl LoadedModule {
    /// Name used for exports and `module_by_name`: an explicit library symbol
    /// wins over the file stem.
    pub fn export_name(&self) -> String {
        if let Some(symbol) = self
            .symbols
            .iter()
            .find(|symbol| symbol.kind == ModuleSymbolKind::Module)
            .or_else(|| self.symbols.first())
        {
            return symbol.name.clone();
        }
        self.path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("module_{}", self.id))
    }
}

#[derive(Debug, Clone, Default)]
pub struct ModuleGraph {
    pub modules: Vec<LoadedModule>,
    pub order: Vec<ModuleId>,
    pub diagnostics: Vec<Diagnostic>,
}
