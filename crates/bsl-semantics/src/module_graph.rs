use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsl_syntax::{parse_module, Diagnostic, Module, SourceId, SourceText, Span};

pub type ModuleId = u32;

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedImport {
    pub path: String,
    pub target: Option<ModuleId>,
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

#[derive(Debug, Clone, Default)]
pub struct ModuleLoader {
    search_paths: Vec<PathBuf>,
}

impl ModuleLoader {
    pub fn new(search_paths: Vec<PathBuf>) -> Self {
        Self { search_paths }
    }

    pub fn load(&self, entry: &Path) -> io::Result<ModuleGraph> {
        let canonical = canonical_or_normalized(entry);
        let text = fs::read_to_string(&canonical)?;
        let mut state = LoadState {
            loader: self,
            modules: Vec::new(),
            by_path: HashMap::new(),
            visiting: HashSet::new(),
            order: Vec::new(),
            diagnostics: Vec::new(),
            next_source_id: 0,
        };
        state.load_text(canonical, text);
        Ok(ModuleGraph {
            modules: state.modules,
            order: state.order,
            diagnostics: state.diagnostics,
        })
    }
}

struct LoadState<'a> {
    loader: &'a ModuleLoader,
    modules: Vec<LoadedModule>,
    by_path: HashMap<PathBuf, ModuleId>,
    visiting: HashSet<PathBuf>,
    order: Vec<ModuleId>,
    diagnostics: Vec<Diagnostic>,
    next_source_id: u32,
}

impl<'a> LoadState<'a> {
    fn load_text(&mut self, path: PathBuf, text: String) -> ModuleId {
        if let Some(&id) = self.by_path.get(&path) {
            return id;
        }
        self.visiting.insert(path.clone());
        let source_id = SourceId(self.next_source_id);
        self.next_source_id += 1;
        let source = SourceText::new(source_id, path.display().to_string(), text);
        let parsed = parse_module(&source);
        self.diagnostics.extend(parsed.diagnostics.iter().cloned());
        let ast = parsed.module;
        let imports_ast = ast.imports.clone();
        let mut imports = Vec::new();

        for import in imports_ast {
            let resolved_path = self.resolve_import_path(&path, &import.path);
            let target = match resolved_path {
                Some(candidate) => {
                    if self.visiting.contains(&candidate) {
                        self.diagnostics.push(Diagnostic::error(
                            import.span,
                            "mod.import_cycle",
                            format!("Циклическая зависимость модуля: '{}'", import.path),
                        ));
                        None
                    } else if let Some(&id) = self.by_path.get(&candidate) {
                        Some(id)
                    } else {
                        match fs::read_to_string(&candidate) {
                            Ok(text) => Some(self.load_text(candidate, text)),
                            Err(error) => {
                                self.diagnostics.push(Diagnostic::error(
                                    import.span,
                                    "mod.import_read_error",
                                    format!("Не удалось прочитать модуль '{}': {error}", import.path),
                                ));
                                None
                            }
                        }
                    }
                }
                None => {
                    self.diagnostics.push(Diagnostic::error(
                        import.span,
                        "mod.import_not_found",
                        format!("Не найден модуль '{}'", import.path),
                    ));
                    None
                }
            };
            imports.push(ResolvedImport {
                path: import.path,
                target,
                span: import.span,
            });
        }

        self.visiting.remove(&path);
        let id = self.modules.len() as ModuleId;
        self.modules.push(LoadedModule {
            id,
            path: path.clone(),
            source,
            ast,
            imports,
        });
        self.by_path.insert(path, id);
        self.order.push(id);
        id
    }

    fn resolve_import_path(&self, importer: &Path, import: &str) -> Option<PathBuf> {
        let mut bases = Vec::new();
        if let Some(dir) = importer.parent() {
            bases.push(dir.to_path_buf());
        }
        bases.extend(self.loader.search_paths.iter().cloned());

        let import_path = Path::new(import);
        let has_os_ext = import_path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("os"))
            .unwrap_or(false);

        for base in bases {
            let mut candidates = Vec::new();
            if has_os_ext {
                candidates.push(base.join(import_path));
            } else {
                candidates.push(base.join(format!("{import}.os")));
                candidates.push(base.join(import_path));
                candidates.push(base.join(import_path).join("package-loader.os"));
            }
            for candidate in candidates {
                if candidate.is_file() {
                    return Some(canonical_or_normalized(&candidate));
                }
            }
        }
        None
    }
}

fn canonical_or_normalized(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
