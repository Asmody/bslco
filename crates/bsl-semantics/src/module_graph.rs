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
            active_directories: HashSet::new(),
            pending_directory_imports: Vec::new(),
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
    active_directories: HashSet<PathBuf>,
    pending_directory_imports: Vec<PendingDirectoryImport>,
    order: Vec<ModuleId>,
    diagnostics: Vec<Diagnostic>,
    next_source_id: u32,
}

struct PendingDirectoryImport {
    directory: PathBuf,
    importer: PathBuf,
    import_index: usize,
    excluded: HashSet<PathBuf>,
}

enum ImportPath {
    File(PathBuf),
    Directory(PathBuf),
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

        for (import_index, import) in imports_ast.into_iter().enumerate() {
            let (target, extra_targets) = match self.resolve_import_path(&path, &import.path) {
                Some(ImportPath::File(candidate)) => (
                    self.load_file_target(&candidate, import.span, &import.path),
                    Vec::new(),
                ),
                Some(ImportPath::Directory(directory)) => {
                    self.load_directory_target(&directory, &path, import.span, import_index)
                }
                None => {
                    self.diagnostics.push(Diagnostic::error(
                        import.span,
                        "mod.import_not_found",
                        format!("Не найден модуль '{}'", import.path),
                    ));
                    (None, Vec::new())
                }
            };
            imports.push(ResolvedImport {
                path: import.path,
                target,
                extra_targets,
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

    fn load_file_target(&mut self, candidate: &Path, span: Span, import: &str) -> Option<ModuleId> {
        if self.visiting.contains(candidate) {
            self.diagnostics.push(Diagnostic::error(
                span,
                "mod.import_cycle",
                format!("Циклическая зависимость модуля: '{import}'"),
            ));
            return None;
        }
        if let Some(&id) = self.by_path.get(candidate) {
            return Some(id);
        }
        match fs::read_to_string(candidate) {
            Ok(text) => Some(self.load_text(candidate.to_path_buf(), text)),
            Err(error) => {
                self.diagnostics.push(Diagnostic::error(
                    span,
                    "mod.import_read_error",
                    format!("Не удалось прочитать модуль '{import}': {error}"),
                ));
                None
            }
        }
    }

    fn load_directory_target(
        &mut self,
        directory: &Path,
        importer: &Path,
        span: Span,
        import_index: usize,
    ) -> (Option<ModuleId>, Vec<ModuleId>) {
        if self.active_directories.contains(directory) {
            self.pending_directory_imports.push(PendingDirectoryImport {
                directory: directory.to_path_buf(),
                importer: importer.to_path_buf(),
                import_index,
                excluded: self.visiting.clone(),
            });
            return (None, Vec::new());
        }
        let files = collect_os_files(directory);
        self.active_directories.insert(directory.to_path_buf());
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for file in files {
            if file == importer || self.visiting.contains(&file) {
                continue;
            }
            let id = if let Some(&id) = self.by_path.get(&file) {
                id
            } else {
                match fs::read_to_string(&file) {
                    Ok(text) => self.load_text(file.clone(), text),
                    Err(error) => {
                        self.diagnostics.push(Diagnostic::error(
                            span,
                            "mod.import_read_error",
                            format!("Не удалось прочитать модуль '{}': {error}", file.display()),
                        ));
                        continue;
                    }
                }
            };
            if seen.insert(id) {
                ids.push(id);
            }
        }
        self.active_directories.remove(directory);
        self.apply_pending_directory_imports(directory, &ids);
        split_targets(ids)
    }

    fn apply_pending_directory_imports(&mut self, directory: &Path, ids: &[ModuleId]) {
        let mut pending = Vec::new();
        let mut remaining = Vec::new();
        for request in self.pending_directory_imports.drain(..) {
            if request.directory == directory {
                pending.push(request);
            } else {
                remaining.push(request);
            }
        }
        self.pending_directory_imports = remaining;
        for request in pending {
            let filtered: Vec<ModuleId> = ids
                .iter()
                .copied()
                .filter(|id| {
                    self.modules
                        .get(*id as usize)
                        .map(|module| !request.excluded.contains(&module.path))
                        .unwrap_or(true)
                })
                .collect();
            let (target, extra_targets) = split_targets(filtered);
            let Some(&importer_id) = self.by_path.get(&request.importer) else {
                continue;
            };
            let Some(module) = self.modules.get_mut(importer_id as usize) else {
                continue;
            };
            let Some(import) = module.imports.get_mut(request.import_index) else {
                continue;
            };
            import.target = target;
            import.extra_targets = extra_targets;
        }
    }

    fn resolve_import_path(&self, importer: &Path, import: &str) -> Option<ImportPath> {
        let mut bases = Vec::new();
        if let Some(dir) = importer.parent() {
            bases.push(dir.to_path_buf());
        }
        bases.extend(self.loader.search_paths.iter().cloned());

        let import_path = Path::new(import);
        let has_bsl_ext = import_path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("os") || ext.eq_ignore_ascii_case("tbsl"))
            .unwrap_or(false);
        let importer_is_tbsl = importer
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("tbsl"))
            .unwrap_or(false);
        let extensions: [&str; 2] = if importer_is_tbsl {
            ["tbsl", "os"]
        } else {
            ["os", "tbsl"]
        };

        // File and package-loader resolution keep their original precedence.
        for base in &bases {
            let mut candidates = Vec::new();
            if has_bsl_ext {
                candidates.push(base.join(import_path));
            } else {
                for extension in extensions {
                    candidates.push(base.join(format!("{import}.{extension}")));
                }
                candidates.push(base.join(import_path));
                candidates.push(base.join(import_path).join("package-loader.os"));
            }
            for candidate in candidates {
                if candidate.is_file() {
                    return Some(ImportPath::File(canonical_or_normalized(&candidate)));
                }
            }
        }
        if !has_bsl_ext {
            for base in &bases {
                let candidate = base.join(import_path);
                if candidate.is_dir() {
                    return Some(ImportPath::Directory(canonical_or_normalized(&candidate)));
                }
            }
        }
        None
    }
}

fn split_targets(ids: Vec<ModuleId>) -> (Option<ModuleId>, Vec<ModuleId>) {
    let mut iter = ids.into_iter();
    match iter.next() {
        Some(first) => (Some(first), iter.collect()),
        None => (None, Vec::new()),
    }
}

fn collect_os_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_os_files_into(directory, &mut files);
    files.sort();
    files
}

fn collect_os_files_into(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_os_files_into(&path, files);
        } else if file_type.is_file() && is_os_file(&path) && !is_package_loader(&path) {
            files.push(canonical_or_normalized(&path));
        }
    }
}

fn is_os_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("os") || ext.eq_ignore_ascii_case("tbsl"))
        .unwrap_or(false)
}

fn is_package_loader(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.eq_ignore_ascii_case("package-loader.os"))
        .unwrap_or(false)
}

fn canonical_or_normalized(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
