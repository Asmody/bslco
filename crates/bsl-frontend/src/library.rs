//! Discovery of OneScript library search directories.
//!
//! OneScript looks up libraries (`#Использовать <имя>`) in directories listed
//! by `lib.additional` first and in `lib.system` afterwards. Both settings come
//! from configuration sources, in increasing priority:
//!
//! 1. `oscript.cfg` next to the running executable (system config);
//! 2. `oscript.cfg` next to the entry script (per-project config);
//! 3. the `OSCRIPT_CONFIG` environment variable (`key=value;...`);
//! 4. bslco-specific `BSLCO_LIB_SYSTEM` / `BSLCO_LIB_ADDITIONAL` overrides.
//!
//! Paths in a config file are resolved relative to that file's directory, as
//! OneScript's `CfgFileConfigProvider` does. The bundled bslco standard
//! library directory (see [`stdlib_path`]) is appended as the last search
//! directory so that `#Использовать asserts` keeps working when no OneScript
//! installation is configured.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::program::stdlib_path;

/// Builds the ordered list of library search directories for `entry`.
pub fn library_search_paths(entry: &Path) -> Vec<PathBuf> {
    let mut config = Config::default();

    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        config.load_file(&exe_dir.join("oscript.cfg"));
    }

    let canonical_entry = std::fs::canonicalize(entry).unwrap_or_else(|_| entry.to_path_buf());
    if let Some(entry_dir) = canonical_entry.parent() {
        config.load_file(&entry_dir.join("oscript.cfg"));
    }

    if let Ok(value) = std::env::var("OSCRIPT_CONFIG") {
        for (key, value) in parse_parameter_list(&value) {
            config.set(&key, value, None);
        }
    }

    if let Ok(value) = std::env::var("BSLCO_LIB_SYSTEM") {
        config.set("lib.system", value, None);
    }
    if let Ok(value) = std::env::var("BSLCO_LIB_ADDITIONAL") {
        config.set("lib.additional", value, None);
    }

    let mut paths: Vec<PathBuf> = Vec::new();
    for additional in config.path_list("lib.additional") {
        push_unique(&mut paths, additional);
    }
    if let Some(system) = config.path("lib.system") {
        push_unique(&mut paths, system);
    }
    push_unique(&mut paths, stdlib_path());
    paths
}

fn push_unique(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.iter().any(|existing| existing == &path) {
        paths.push(path);
    }
}

#[derive(Default)]
struct Config {
    values: HashMap<String, (String, Option<PathBuf>)>,
}

impl Config {
    fn load_file(&mut self, path: &Path) {
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        let text = String::from_utf8_lossy(bytes);
        let base = path.parent().map(Path::to_path_buf);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            self.set(
                &key.trim().to_lowercase(),
                value.trim().to_string(),
                base.clone(),
            );
        }
    }

    fn set(&mut self, key: &str, value: String, base: Option<PathBuf>) {
        self.values.insert(key.to_lowercase(), (value, base));
    }

    fn path(&self, key: &str) -> Option<PathBuf> {
        let (value, base) = self.values.get(key)?;
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        Some(resolve_path(value, base.as_deref()))
    }

    fn path_list(&self, key: &str) -> Vec<PathBuf> {
        let Some((value, base)) = self.values.get(key) else {
            return Vec::new();
        };
        value
            .split(';')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(|item| resolve_path(item, base.as_deref()))
            .collect()
    }
}

fn resolve_path(value: &str, base: Option<&Path>) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        return path;
    }
    match base {
        Some(base) => base.join(path),
        None => path,
    }
}

/// Minimal port of OneScript's `FormatParametersList`: a whitespace-tolerant
/// `key = value; key2 = "quoted value"` list used by `OSCRIPT_CONFIG`.
fn parse_parameter_list(input: &str) -> Vec<(String, String)> {
    let mut result = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() || !chars[index].is_alphabetic() {
            break;
        }
        let key_start = index;
        while index < chars.len()
            && (chars[index].is_alphanumeric() || chars[index] == '.' || chars[index] == '_')
        {
            index += 1;
        }
        let key: String = chars[key_start..index].iter().collect();
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() || chars[index] != '=' {
            break;
        }
        index += 1;
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        let mut value = String::new();
        if index < chars.len() && (chars[index] == '"' || chars[index] == '\'') {
            let quote = chars[index];
            index += 1;
            while index < chars.len() {
                if chars[index] == quote {
                    if index + 1 < chars.len() && chars[index + 1] == quote {
                        value.push(quote);
                        index += 2;
                        continue;
                    }
                    index += 1;
                    break;
                }
                value.push(chars[index]);
                index += 1;
            }
            while index < chars.len() && chars[index].is_whitespace() {
                index += 1;
            }
            if index < chars.len() && chars[index] == ';' {
                index += 1;
            }
        } else {
            while index < chars.len() && !chars[index].is_whitespace() && chars[index] != ';' {
                value.push(chars[index]);
                index += 1;
            }
            while index < chars.len() && chars[index].is_whitespace() {
                index += 1;
            }
            if index < chars.len() && chars[index] == ';' {
                index += 1;
            }
        }
        result.push((key.to_lowercase(), value));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_oscript_config_parameter_list() {
        let parsed = parse_parameter_list(
            "lib.system = C:\\OneScript\\lib; lib.additional = 'D:\\libs';lib.additional2=a b",
        );
        assert_eq!(
            parsed,
            vec![
                ("lib.system".to_string(), "C:\\OneScript\\lib".to_string()),
                ("lib.additional".to_string(), "D:\\libs".to_string()),
                ("lib.additional2".to_string(), "a".to_string()),
            ]
        );
    }

    #[test]
    fn resolves_config_paths_relative_to_the_config_dir() {
        let dir = std::env::temp_dir().join(format!("bslco_library_cfg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("oscript.cfg");
        std::fs::write(
            &cfg,
            "# comment\nlib.additional = ../modules\nlib.system = libs\n",
        )
        .unwrap();
        let mut config = Config::default();
        config.load_file(&cfg);
        assert_eq!(config.path("lib.system"), Some(dir.join("libs")));
        assert_eq!(
            config.path_list("lib.additional"),
            vec![dir.join("../modules")]
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
