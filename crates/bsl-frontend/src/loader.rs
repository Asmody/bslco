use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsl_semantics::{
    LoadedModule, ModuleGraph, ModuleId, ModuleSymbol, ModuleSymbolKind, ResolvedImport,
};
use bsl_syntax::{parse_module, Diagnostic, SourceId, SourceText, Span};

const CLASS_DIRS: [&str; 4] = ["Классы", "Classes", "src/Классы", "src/Classes"];
const MODULE_DIRS: [&str; 4] = ["Модули", "Modules", "src/Модули", "src/Modules"];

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
            libraries: HashMap::new(),
            order: Vec::new(),
            diagnostics: Vec::new(),
            next_source_id: 0,
        };
        state.load_text(canonical, text, Vec::new(), None);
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
    libraries: HashMap<PathBuf, u32>,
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

struct DirectoryEntry {
    file: PathBuf,
    symbols: Vec<ModuleSymbol>,
    library: Option<u32>,
}

impl<'a> LoadState<'a> {
    fn load_text(
        &mut self,
        path: PathBuf,
        text: String,
        symbols: Vec<ModuleSymbol>,
        library: Option<u32>,
    ) -> ModuleId {
        if let Some(&id) = self.by_path.get(&path) {
            self.attach_symbols(id, symbols, library);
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
            let (target, extra_targets) =
                match self.resolve_import_path(&path, &import.path, import.quoted) {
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
            symbols,
            library,
        });
        self.by_path.insert(path, id);
        self.order.push(id);
        id
    }

    fn attach_symbols(&mut self, id: ModuleId, symbols: Vec<ModuleSymbol>, library: Option<u32>) {
        let Some(module) = self.modules.get_mut(id as usize) else {
            return;
        };
        if module.library.is_none() {
            module.library = library;
        }
        for symbol in symbols {
            if !module.symbols.iter().any(|existing| {
                existing.kind == symbol.kind && names_equal(&existing.name, &symbol.name)
            }) {
                module.symbols.push(symbol);
            }
        }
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
            Ok(text) => Some(self.load_text(candidate.to_path_buf(), text, Vec::new(), None)),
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

    fn load_library_entry(
        &mut self,
        entry: &DirectoryEntry,
        span: Span,
        import: &str,
    ) -> Option<ModuleId> {
        if self.visiting.contains(&entry.file) {
            return None;
        }
        if let Some(&id) = self.by_path.get(&entry.file) {
            self.attach_symbols(id, entry.symbols.clone(), entry.library);
            return Some(id);
        }
        match fs::read_to_string(&entry.file) {
            Ok(text) => Some(self.load_text(
                entry.file.clone(),
                text,
                entry.symbols.clone(),
                entry.library,
            )),
            Err(error) => {
                self.diagnostics.push(Diagnostic::error(
                    span,
                    "mod.import_read_error",
                    format!(
                        "Не удалось прочитать модуль '{}' из библиотеки '{import}': {error}",
                        entry.file.display()
                    ),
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
        let entries = self.collect_directory_entries(directory);
        self.active_directories.insert(directory.to_path_buf());
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for entry in &entries {
            if entry.file == importer || self.visiting.contains(&entry.file) {
                continue;
            }
            let Some(id) = self.load_library_entry(entry, span, &import_label(directory)) else {
                continue;
            };
            if seen.insert(id) {
                ids.push(id);
            }
        }
        self.active_directories.remove(directory);
        self.apply_pending_directory_imports(directory, &ids);
        split_targets(ids)
    }

    fn collect_directory_entries(&mut self, directory: &Path) -> Vec<DirectoryEntry> {
        let loader_file = directory.join("package-loader.os");
        if loader_file.is_file() {
            return vec![DirectoryEntry {
                file: canonical_or_normalized(&loader_file),
                symbols: Vec::new(),
                library: None,
            }];
        }

        let manifest = directory.join("lib.config");
        if manifest.is_file() {
            let entries = self.manifest_entries(directory, &manifest);
            if !entries.is_empty() {
                return sort_entries(entries);
            }
        }

        let library = self.library_id(directory);
        let has_convention_dirs = CLASS_DIRS
            .iter()
            .chain(MODULE_DIRS.iter())
            .any(|relative| directory.join(relative).is_dir());
        if !has_convention_dirs {
            return sort_entries(
                collect_os_files(directory)
                    .into_iter()
                    .map(|file| DirectoryEntry {
                        file,
                        symbols: Vec::new(),
                        library: None,
                    })
                    .collect(),
            );
        }

        let mut entries = Vec::new();
        let mut covered = HashSet::new();
        for relative in CLASS_DIRS {
            collect_convention_dir(
                &directory.join(relative),
                ModuleSymbolKind::Class,
                library,
                &mut entries,
                &mut covered,
            );
        }
        for relative in MODULE_DIRS {
            collect_convention_dir(
                &directory.join(relative),
                ModuleSymbolKind::Module,
                library,
                &mut entries,
                &mut covered,
            );
        }
        // Preserve bslco's recursive directory imports for files outside the
        // OneScript convention folders (nested folders, extra modules).
        for file in collect_os_files(directory) {
            if covered.contains(&file) {
                continue;
            }
            entries.push(DirectoryEntry {
                file,
                symbols: Vec::new(),
                library: None,
            });
        }
        sort_entries(entries)
    }

    fn manifest_entries(&mut self, directory: &Path, manifest: &Path) -> Vec<DirectoryEntry> {
        let Ok(bytes) = fs::read(manifest) else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&bytes);
        let library = self.library_id(directory);
        let mut entries = Vec::new();
        for (kind, name, file) in parse_lib_config(&text) {
            let path = directory.join(file.replace('/', std::path::MAIN_SEPARATOR_STR));
            entries.push(DirectoryEntry {
                file: canonical_or_normalized(&path),
                symbols: vec![ModuleSymbol { name, kind }],
                library: Some(library),
            });
        }
        entries
    }

    fn library_id(&mut self, directory: &Path) -> u32 {
        let key = canonical_or_normalized(directory);
        if let Some(&id) = self.libraries.get(&key) {
            return id;
        }
        let id = self.libraries.len() as u32;
        self.libraries.insert(key, id);
        id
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

    fn resolve_import_path(
        &self,
        importer: &Path,
        import: &str,
        quoted: bool,
    ) -> Option<ImportPath> {
        let import_path = Path::new(import);
        let mut bases = Vec::new();
        if quoted {
            // OneScript resolves quoted imports relative to the importing
            // module only (LoadByRelativePath): search paths are not consulted.
            if import_path.is_absolute() {
                bases.push(PathBuf::new());
            } else if let Some(dir) = importer.parent() {
                bases.push(dir.to_path_buf());
            }
        } else {
            if let Some(dir) = importer.parent() {
                bases.push(dir.to_path_buf());
            }
            bases.extend(self.loader.search_paths.iter().cloned());
        }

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
            if !has_bsl_ext {
                let candidate = base.join(import_path);
                if candidate.is_dir() {
                    return Some(ImportPath::Directory(canonical_or_normalized(&candidate)));
                }
            }
        }
        None
    }
}

fn import_label(directory: &Path) -> String {
    directory.display().to_string()
}

fn names_equal(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn sort_entries(mut entries: Vec<DirectoryEntry>) -> Vec<DirectoryEntry> {
    entries.sort_by(|a, b| a.file.cmp(&b.file));
    entries
}

fn collect_convention_dir(
    directory: &Path,
    kind: ModuleSymbolKind,
    library: u32,
    entries: &mut Vec<DirectoryEntry>,
    covered: &mut HashSet<PathBuf>,
) {
    if !directory.is_dir() {
        return;
    }
    let Ok(read_dir) = fs::read_dir(directory) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() || !is_os_file(&path) || is_package_loader(&path) {
            continue;
        }
        let canonical = canonical_or_normalized(&path);
        if !covered.insert(canonical.clone()) {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if !is_valid_identifier(name) {
            continue;
        }
        entries.push(DirectoryEntry {
            file: canonical,
            symbols: vec![ModuleSymbol {
                name: name.to_string(),
                kind,
            }],
            library: Some(library),
        });
    }
}

fn is_valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(ch) if ch == '_' || ch.is_alphabetic() => {}
        _ => return false,
    }
    chars.all(|ch| ch == '_' || ch.is_alphanumeric())
}

/// Extracts `(kind, name, file)` entries from a OneScript `lib.config`
/// manifest (`<package-def><module name="..." file="..."/>...`).
fn parse_lib_config(text: &str) -> Vec<(ModuleSymbolKind, String, String)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let bytes = text.as_bytes();
    let mut entries = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let Some(open) = text[index..].find('<') else {
            break;
        };
        index += open + 1;
        if text[index..].starts_with("!--") {
            if let Some(end) = text[index..].find("-->") {
                index += end + 3;
            } else {
                break;
            }
            continue;
        }
        let Some(close) = find_tag_end(text, index) else {
            break;
        };
        let tag = &text[index..close];
        index = close + 1;
        let mut parts = tag.splitn(2, |ch: char| ch.is_whitespace() || ch == '/');
        let tag_name = parts.next().unwrap_or_default();
        let kind = if tag_name.eq_ignore_ascii_case("class") {
            ModuleSymbolKind::Class
        } else if tag_name.eq_ignore_ascii_case("module") {
            ModuleSymbolKind::Module
        } else {
            continue;
        };
        let attrs = parts.next().unwrap_or_default();
        let name = tag_attribute(attrs, "name");
        let file = tag_attribute(attrs, "file");
        if let (Some(name), Some(file)) = (name, file) {
            if !name.is_empty() && !file.is_empty() {
                entries.push((kind, name, file));
            }
        }
    }
    entries
}

fn find_tag_end(text: &str, start: usize) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (offset, ch) in text[start..].char_indices() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == '>' => return Some(start + offset),
            None => {}
        }
    }
    None
}

fn tag_attribute(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    loop {
        let trimmed = rest.trim_start();
        let eq = trimmed.find('=')?;
        let attr_name = trimmed[..eq].trim();
        let after_eq = trimmed[eq + 1..].trim_start();
        let mut chars = after_eq.chars();
        let quote = chars.next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let value_start = after_eq[quote.len_utf8()..].to_string();
        let end = value_start.find(quote)?;
        let value = &value_start[..end];
        let consumed = trimmed.len() - value_start.len() + end + quote.len_utf8();
        rest = &trimmed[consumed..];
        if attr_name.eq_ignore_ascii_case(name) {
            return Some(value.to_string());
        }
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
