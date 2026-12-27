use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use crate::error::RuntimeError;

/// Truncates a path string at the first NUL character, preserving its prefix.
pub(crate) fn sanitize_path(raw: &str) -> String {
    match raw.find('\0') {
        Some(index) => raw[..index].to_string(),
        None => raw.to_string(),
    }
}

fn is_separator(character: char) -> bool {
    character == '/' || (cfg!(windows) && character == '\\')
}

fn ends_with_separator(text: &str) -> bool {
    text.chars().next_back().is_some_and(is_separator)
}

fn is_root_path(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let path = Path::new(text);
    path.has_root() && path.parent().is_none() && path.file_name().is_none()
}

fn strip_trailing_separators(text: &str) -> String {
    if is_root_path(text) {
        return text.to_string();
    }
    let mut result = text;
    while result.len() > 1 && ends_with_separator(result) {
        if is_root_path(result) {
            break;
        }
        result = &result[..result.len() - 1];
    }
    result.to_string()
}

fn last_component(text: &str) -> String {
    if text.is_empty() || is_root_path(text) {
        return String::new();
    }
    let stripped = strip_trailing_separators(text);
    if stripped.is_empty() || is_root_path(&stripped) {
        return String::new();
    }
    match stripped.char_indices().rev().find(|(_, character)| is_separator(*character)) {
        Some((index, character)) => stripped[index + character.len_utf8()..].to_string(),
        None => stripped,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PathParts {
    pub parent_trailing: String,
    pub parent_plain: String,
    pub name: String,
    pub stem: String,
    pub extension: String,
}

pub(crate) fn path_parts(raw: &str) -> PathParts {
    let source = sanitize_path(raw);
    let path = Path::new(&source);
    let parent_trailing = if source.is_empty() {
        String::new()
    } else {
        match path.parent() {
            None => {
                if is_root_path(&source) {
                    source.clone()
                } else {
                    String::new()
                }
            }
            Some(parent) => {
                let parent_text = parent.to_string_lossy().to_string();
                if parent_text.is_empty() {
                    String::new()
                } else if ends_with_separator(&parent_text) {
                    parent_text
                } else {
                    format!("{parent_text}{}", std::path::MAIN_SEPARATOR)
                }
            }
        }
    };
    let parent_plain = if parent_trailing.is_empty() {
        String::new()
    } else {
        strip_trailing_separators(&parent_trailing)
    };
    let name = last_component(&source);
    let name_path = Path::new(&name);
    let extension = match name_path.extension() {
        Some(extension) if !extension.is_empty() => format!(".{}", extension.to_string_lossy()),
        _ => String::new(),
    };
    let stem = match name_path.file_stem() {
        Some(stem) => stem.to_string_lossy().to_string(),
        None => name.clone(),
    };
    PathParts {
        parent_trailing,
        parent_plain,
        name,
        stem,
        extension,
    }
}

pub(crate) fn temp_directory() -> String {
    let mut text = std::env::temp_dir().to_string_lossy().to_string();
    if !ends_with_separator(&text) {
        text.push(std::path::MAIN_SEPARATOR);
    }
    sanitize_path(&text)
}

fn normalize_temp_extension(raw: &str) -> String {
    let sanitized = sanitize_path(raw);
    let trimmed = sanitized.trim();
    if trimmed.is_empty() {
        String::new()
    } else if trimmed.starts_with('.') {
        trimmed.to_string()
    } else {
        format!(".{trimmed}")
    }
}

/// Generates a unique, not-yet-created temporary file path shared by the
/// runtime builtin and the test harness.
pub fn temp_file_name(extension: Option<&str>) -> String {
    static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(1);
    let extension = extension
        .map(normalize_temp_extension)
        .unwrap_or_default();
    let sequence = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
    let file_name = format!("bslc_{}_{}{}", std::process::id(), sequence, extension);
    let path = Path::new(&temp_directory()).join(file_name);
    sanitize_path(&path.to_string_lossy())
}

fn metadata_for(raw: &str) -> Option<fs::Metadata> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return None;
    }
    fs::metadata(Path::new(&source)).ok()
}

pub(crate) fn exists(raw: &str) -> bool {
    metadata_for(raw).is_some()
}

pub(crate) fn file_size(raw: &str) -> i64 {
    match metadata_for(raw) {
        Some(metadata) if metadata.is_file() => i64::try_from(metadata.len()).unwrap_or(i64::MAX),
        _ => 0,
    }
}

pub(crate) fn metadata_kind(raw: &str) -> Result<fs::Metadata, RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl("Файл не найден: пустой путь".to_string()));
    }
    fs::metadata(Path::new(&source)).map_err(|error| {
        RuntimeError::Bsl(format!("Файл не найден '{source}': {error}"))
    })
}

fn system_time_to_seconds(time: std::time::SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_secs()).ok(),
        Err(error) => i64::try_from(error.duration().as_secs())
            .ok()
            .map(|seconds| -seconds),
    }
}

pub(crate) fn modified_time(raw: &str) -> Option<i64> {
    let metadata = metadata_for(raw)?;
    let time = metadata.modified().ok()?;
    system_time_to_seconds(time)
}

pub(crate) fn created_time(raw: &str) -> Option<i64> {
    let metadata = metadata_for(raw)?;
    let time = metadata
        .created()
        .or_else(|_| metadata.modified())
        .ok()?;
    system_time_to_seconds(time)
}

pub(crate) fn create_text_file(raw: &str) -> Result<(), RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl(
            "Недостаточно фактических параметров: не указан путь файла".to_string(),
        ));
    }
    fs::File::create(Path::new(&source))
        .map(|_| ())
        .map_err(|error| {
            RuntimeError::Bsl(format!("Ошибка создания файла '{source}': {error}"))
        })
}

pub(crate) fn open_text_file(raw: &str) -> Result<(), RuntimeError> {
    create_text_file(raw)
}

pub(crate) fn write_text_append(raw: &str, text: &str) -> Result<(), RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl("Не указан путь файла".to_string()));
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(Path::new(&source))
        .map_err(|error| {
            RuntimeError::Bsl(format!("Ошибка открытия файла '{source}': {error}"))
        })?;
    std::io::Write::write_all(&mut file, text.as_bytes()).map_err(|error| {
        RuntimeError::Bsl(format!("Ошибка записи в файл '{source}': {error}"))
    })
}

pub(crate) fn read_binary_file(raw: &str) -> Result<Vec<u8>, RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl("Не указан путь файла".to_string()));
    }
    fs::read(Path::new(&source))
        .map_err(|error| RuntimeError::Bsl(format!("Ошибка чтения файла '{source}': {error}")))
}

pub(crate) fn read_text_file(raw: &str) -> Result<String, RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl("Не указан путь файла".to_string()));
    }
    let bytes = fs::read(Path::new(&source)).map_err(|error| {
        RuntimeError::Bsl(format!("Ошибка чтения файла '{source}': {error}"))
    })?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

pub(crate) fn create_directory(raw: &str) -> Result<(), RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl(
            "Не указан путь создаваемого каталога".to_string(),
        ));
    }
    fs::create_dir_all(Path::new(&source)).map_err(|error| {
        RuntimeError::Bsl(format!("Ошибка создания каталога '{source}': {error}"))
    })
}

pub(crate) fn delete_path(raw: &str) -> Result<(), RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Ok(());
    }
    let removal = match fs::symlink_metadata(Path::new(&source)) {
        Ok(metadata) => {
            if metadata.is_dir() {
                fs::remove_dir_all(Path::new(&source))
            } else {
                fs::remove_file(Path::new(&source))
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };
    removal.map_err(|error| {
        RuntimeError::Bsl(format!("Ошибка удаления файла '{source}': {error}"))
    })
}

fn wildcard_match(text: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return true;
    }
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let mut current = vec![false; text.len() + 1];
    current[0] = true;
    for token in pattern {
        let mut next = vec![false; text.len() + 1];
        if token == '*' {
            let mut matched = false;
            for (index, current_value) in current.iter().enumerate() {
                if *current_value {
                    matched = true;
                }
                next[index] = matched;
            }
        } else {
            for index in 1..=text.len() {
                if current[index - 1] && (token == '?' || token == text[index - 1]) {
                    next[index] = true;
                }
            }
        }
        current = next;
    }
    current[text.len()]
}

pub(crate) fn search_files(directory: &str, mask: &str) -> Result<Vec<String>, RuntimeError> {
    let directory = sanitize_path(directory);
    let mask = sanitize_path(mask);
    if directory.is_empty() {
        return Ok(Vec::new());
    }
    let entries = match fs::read_dir(Path::new(&directory)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(RuntimeError::Bsl(format!(
                "Ошибка чтения каталога '{directory}': {error}"
            )))
        }
    };
    let mut matches = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let file_name = entry.file_name().to_string_lossy().to_string();
        if wildcard_match(&file_name, &mask) {
            let full_path = sanitize_path(&entry.path().to_string_lossy());
            matches.push(full_path);
        }
    }
    matches.sort_by(|left, right| {
        left.to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left.cmp(right))
    });
    Ok(matches)
}

pub(crate) fn join_paths(parts: &[String]) -> String {
    let mut path = std::path::PathBuf::new();
    for part in parts {
        let cleaned = sanitize_path(part);
        path.push(cleaned);
    }
    sanitize_path(&path.to_string_lossy())
}

pub(crate) fn current_directory() -> Result<String, RuntimeError> {
    let text = std::env::current_dir()
        .map_err(|error| {
            RuntimeError::Bsl(format!("Ошибка получения текущего каталога: {error}"))
        })?
        .to_string_lossy()
        .to_string();
    Ok(strip_trailing_separators(&sanitize_path(&text)))
}

pub(crate) fn set_current_directory(raw: &str) -> Result<(), RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl(
            "Не указан путь текущего каталога".to_string(),
        ));
    }
    std::env::set_current_dir(Path::new(&source)).map_err(|error| {
        RuntimeError::Bsl(format!(
            "Ошибка установки текущего каталога '{source}': {error}"
        ))
    })
}

pub(crate) fn program_directory() -> Result<String, RuntimeError> {
    let executable = std::env::current_exe().map_err(|error| {
        RuntimeError::Bsl(format!("Ошибка определения каталога программы: {error}"))
    })?;
    let directory = executable
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or(executable);
    let text = sanitize_path(&directory.to_string_lossy());
    Ok(strip_trailing_separators(&text))
}

pub(crate) fn path_separator() -> String {
    std::path::MAIN_SEPARATOR.to_string()
}

pub(crate) fn is_file_path(raw: &str) -> bool {
    metadata_for(raw).is_some_and(|metadata| metadata.is_file())
}

pub(crate) fn is_directory_path(raw: &str) -> bool {
    metadata_for(raw).is_some_and(|metadata| metadata.is_dir())
}
