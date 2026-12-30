use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use crate::args::single_builtin_arg;
use crate::error::RuntimeError;
use crate::heap::{FileState, Heap, HeapObject, TextEncoding};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

/// Truncates a path string at the first NUL character, preserving its prefix.
pub(crate) fn sanitize_path(raw: &str) -> String {
    match raw.find('\0') {
        Some(index) => raw[..index].to_string(),
        None => raw.to_string(),
    }
}

/// Converts a sanitized BSL path to an OS path. On Windows, verbatim prefixes
/// (`\\?\` / `\\?\UNC\`) are stripped for actual filesystem calls because
/// verbatim paths reject the forward-slash mixtures that scripts commonly
/// concatenate onto `ТекущийСценарий().Источник`.
pub(crate) fn os_path(raw: &str) -> std::path::PathBuf {
    let source = match raw.find('\0') {
        Some(index) => &raw[..index],
        None => raw,
    };
    if cfg!(windows) {
        if let Some(rest) = source.strip_prefix("\\\\?\\UNC\\") {
            return std::path::PathBuf::from(format!("\\\\{rest}"));
        }
        if let Some(rest) = source.strip_prefix("\\\\?\\") {
            return std::path::PathBuf::from(rest);
        }
    }
    std::path::PathBuf::from(source)
}

/// Normalizes a path spelling for the per-runtime file lock registry using
/// the same OS path mapping as filesystem access, plus lexical cleanup of
/// separators and `.`/`..` components. Windows keys are case-folded because
/// its filesystem is case-insensitive.
pub(crate) fn normalize_lock_key(raw: &str) -> String {
    let path = os_path(raw);
    let mut normalized = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let can_pop = matches!(
                    normalized.components().next_back(),
                    Some(Component::Normal(_))
                );
                if can_pop {
                    normalized.pop();
                } else {
                    normalized.push(component.as_os_str());
                }
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    let key = normalized.to_string_lossy().into_owned();
    if cfg!(windows) {
        key.to_lowercase()
    } else {
        key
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
    match stripped
        .char_indices()
        .rev()
        .find(|(_, character)| is_separator(*character))
    {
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
    let extension = extension.map(normalize_temp_extension).unwrap_or_default();
    let sequence = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
    let file_name = format!("bslco_{}_{}{}", std::process::id(), sequence, extension);
    let path = Path::new(&temp_directory()).join(file_name);
    sanitize_path(&path.to_string_lossy())
}

fn metadata_for(raw: &str) -> Option<fs::Metadata> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return None;
    }
    fs::metadata(os_path(&source)).ok()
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
    fs::metadata(os_path(&source))
        .map_err(|error| RuntimeError::Bsl(format!("Файл не найден '{source}': {error}")))
}

fn system_time_to_seconds(time: std::time::SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_secs()).ok(),
        Err(error) => i64::try_from(error.duration().as_secs())
            .ok()
            .map(|seconds| -seconds),
    }
}

fn utc_seconds_to_local_ticks(seconds: i64) -> i64 {
    let ticks = seconds.saturating_mul(crate::datetime::TICKS_PER_SECOND);
    crate::datetime::local_from_utc_ticks(ticks)
}

/// Returns the file modification time as naive-local ticks so it aligns with
/// `ТекущаяДата` and `МестноеВремя` conversions.
pub(crate) fn modified_time(raw: &str) -> Option<i64> {
    let metadata = metadata_for(raw)?;
    let time = metadata.modified().ok()?;
    Some(utc_seconds_to_local_ticks(system_time_to_seconds(time)?))
}

/// Returns the file creation time as naive-local ticks so it aligns with
/// `ТекущаяДата` and `МестноеВремя` conversions.
pub(crate) fn created_time(raw: &str) -> Option<i64> {
    let metadata = metadata_for(raw)?;
    let time = metadata.created().or_else(|_| metadata.modified()).ok()?;
    Some(utc_seconds_to_local_ticks(system_time_to_seconds(time)?))
}

pub(crate) const UTF8_BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// Opens a text file for a writer and keeps the handle open for subsequent
/// writes. In truncate mode the file is recreated and any initial BOM bytes
/// are written immediately; append mode preserves existing contents and never
/// writes an initial BOM.
pub(crate) fn open_text_file_for_writer(
    raw: &str,
    append: bool,
    initial_bytes: &[u8],
) -> Result<fs::File, RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl(
            "Недостаточно фактических параметров: не указан путь файла".to_string(),
        ));
    }
    if append {
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(os_path(&source))
            .map_err(|error| {
                RuntimeError::Bsl(format!("Ошибка открытия файла '{source}': {error}"))
            })
    } else {
        let mut file = fs::File::create(os_path(&source)).map_err(|error| {
            RuntimeError::Bsl(format!("Ошибка создания файла '{source}': {error}"))
        })?;
        if !initial_bytes.is_empty() {
            std::io::Write::write_all(&mut file, initial_bytes).map_err(|error| {
                RuntimeError::Bsl(format!("Ошибка записи в файл '{source}': {error}"))
            })?;
        }
        Ok(file)
    }
}

/// Writes raw bytes to a file, creating or truncating it. Paths are sanitized
/// with NUL-safe truncation.
pub(crate) fn write_binary_file(raw: &str, bytes: &[u8]) -> Result<(), RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl("Не указан путь файла".to_string()));
    }
    fs::write(os_path(&source), bytes)
        .map_err(|error| RuntimeError::Bsl(format!("Ошибка записи в файл '{source}': {error}")))
}

/// Streams bytes into a staging file next to `raw` and installs it only after
/// writing succeeds, preserving an existing destination on read/write errors.
pub(crate) fn write_binary_file_streaming(
    raw: &str,
    write: impl FnOnce(&mut fs::File) -> Result<(), RuntimeError>,
) -> Result<(), RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl("Не указан путь файла".to_string()));
    }
    let destination = os_path(&source);
    let (temp_path, mut file) = create_staging_file(&destination, &source)?;
    let write_result = write(&mut file).and_then(|_| {
        std::io::Write::flush(&mut file)
            .map_err(|error| RuntimeError::Bsl(format!("Ошибка записи в файл '{source}': {error}")))
    });
    drop(file);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp_path, &destination) {
        let _ = fs::remove_file(&temp_path);
        return Err(RuntimeError::Bsl(format!(
            "Ошибка записи в файл '{source}': {error}"
        )));
    }
    Ok(())
}

pub(crate) fn read_binary_file(raw: &str) -> Result<Vec<u8>, RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl("Не указан путь файла".to_string()));
    }
    fs::read(os_path(&source))
        .map_err(|error| RuntimeError::Bsl(format!("Ошибка чтения файла '{source}': {error}")))
}

/// Windows-1251 byte to Unicode mapping for 0x80..=0xBF. Bytes 0x00..=0x7F are
/// ASCII and 0xC0..=0xFF map directly onto U+0410..=U+044F.
const CP1251_HIGH: [char; 64] = [
    '\u{0402}', '\u{0403}', '\u{201A}', '\u{0453}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{20AC}', '\u{2030}', '\u{0409}', '\u{2039}', '\u{040A}', '\u{040C}', '\u{040B}', '\u{040F}',
    '\u{0452}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{0098}', '\u{2122}', '\u{0459}', '\u{203A}', '\u{045A}', '\u{045C}', '\u{045B}', '\u{045F}',
    '\u{00A0}', '\u{040E}', '\u{045E}', '\u{0408}', '\u{00A4}', '\u{0490}', '\u{00A6}', '\u{00A7}',
    '\u{0401}', '\u{00A9}', '\u{0404}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{0407}',
    '\u{00B0}', '\u{00B1}', '\u{0406}', '\u{0456}', '\u{0491}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{0451}', '\u{2116}', '\u{0454}', '\u{00BB}', '\u{0458}', '\u{0405}', '\u{0455}', '\u{0457}',
];

fn cp1251_char(byte: u8) -> char {
    if byte < 0x80 {
        byte as char
    } else if byte < 0xC0 {
        CP1251_HIGH[(byte - 0x80) as usize]
    } else {
        char::from_u32(0x0410 + (byte as u32 - 0xC0)).unwrap_or('\u{FFFD}')
    }
}

fn decode_cp1251(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| cp1251_char(byte)).collect()
}

fn decode_cp1251_units(bytes: &[u8]) -> Vec<u16> {
    let mut units = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        if byte < 0x80 {
            units.push(u16::from(byte));
        } else if byte >= 0xC0 {
            units.push(0x0410 + u16::from(byte - 0xC0));
        } else {
            let mut buffer = [0u16; 2];
            units.extend_from_slice(cp1251_char(byte).encode_utf16(&mut buffer));
        }
    }
    units
}

fn cp1251_byte(character: char) -> u8 {
    let code = character as u32;
    if code < 0x80 {
        code as u8
    } else if (0x0410..=0x044F).contains(&code) {
        (0xC0 + (code - 0x0410)) as u8
    } else if character == '\u{0401}' {
        0xA8
    } else if character == '\u{0451}' {
        0xB8
    } else if let Some(index) = CP1251_HIGH.iter().position(|&c| c == character) {
        0x80 + index as u8
    } else {
        b'?'
    }
}

fn encode_cp1251(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    for character in text.chars() {
        bytes.push(cp1251_byte(character));
    }
    bytes
}

const CP866_BOX_B0: [char; 32] = [
    '\u{2591}', '\u{2592}', '\u{2593}', '\u{2502}', '\u{2524}', '\u{2561}', '\u{2562}', '\u{2556}',
    '\u{2555}', '\u{2563}', '\u{2551}', '\u{2557}', '\u{255D}', '\u{255C}', '\u{255B}', '\u{2510}',
    '\u{2514}', '\u{2534}', '\u{252C}', '\u{251C}', '\u{2500}', '\u{253C}', '\u{255E}', '\u{255F}',
    '\u{255A}', '\u{2554}', '\u{2569}', '\u{2566}', '\u{2560}', '\u{2550}', '\u{256C}', '\u{2567}',
];
const CP866_BOX_D0: [char; 16] = [
    '\u{2568}', '\u{2564}', '\u{2565}', '\u{2559}', '\u{2558}', '\u{2552}', '\u{2553}', '\u{256B}',
    '\u{256A}', '\u{2518}', '\u{250C}', '\u{2588}', '\u{2584}', '\u{258C}', '\u{2590}', '\u{2580}',
];
const CP866_SPECIAL_F0: [char; 16] = [
    '\u{0401}', '\u{0451}', '\u{0404}', '\u{0454}', '\u{0407}', '\u{0457}', '\u{040E}', '\u{045E}',
    '\u{00B0}', '\u{2219}', '\u{00B7}', '\u{221A}', '\u{2116}', '\u{00A4}', '\u{25A0}', '\u{00A0}',
];

fn cp866_char(byte: u8) -> char {
    match byte {
        0x00..=0x7F => byte as char,
        0x80..=0x9F => char::from_u32(0x0410 + (byte as u32 - 0x80)).unwrap(),
        0xA0..=0xAF => char::from_u32(0x0430 + (byte as u32 - 0xA0)).unwrap(),
        0xB0..=0xCF => CP866_BOX_B0[(byte - 0xB0) as usize],
        0xD0..=0xDF => CP866_BOX_D0[(byte - 0xD0) as usize],
        0xE0..=0xEF => char::from_u32(0x0440 + (byte as u32 - 0xE0)).unwrap(),
        0xF0..=0xFF => CP866_SPECIAL_F0[(byte - 0xF0) as usize],
    }
}

fn cp866_byte(character: char) -> u8 {
    let code = character as u32;
    if code < 0x80 {
        return code as u8;
    }
    if (0x0410..=0x041F).contains(&code) {
        return (0x80 + code - 0x0410) as u8;
    }
    if (0x0420..=0x042F).contains(&code) {
        return (0x90 + code - 0x0420) as u8;
    }
    if (0x0430..=0x043F).contains(&code) {
        return (0xA0 + code - 0x0430) as u8;
    }
    if (0x0440..=0x044F).contains(&code) {
        return (0xE0 + code - 0x0440) as u8;
    }
    if let Some(index) = CP866_BOX_B0.iter().position(|&c| c == character) {
        return 0xB0 + index as u8;
    }
    if let Some(index) = CP866_BOX_D0.iter().position(|&c| c == character) {
        return 0xD0 + index as u8;
    }
    if let Some(index) = CP866_SPECIAL_F0.iter().position(|&c| c == character) {
        return 0xF0 + index as u8;
    }
    b'?'
}

fn decode_cp866(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| cp866_char(byte)).collect()
}

fn decode_cp866_units(bytes: &[u8]) -> Vec<u16> {
    let mut units = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        if byte < 0x80 {
            units.push(u16::from(byte));
        } else {
            let mut buffer = [0u16; 2];
            units.extend_from_slice(cp866_char(byte).encode_utf16(&mut buffer));
        }
    }
    units
}

fn encode_cp866(text: &str) -> Vec<u8> {
    text.chars().map(cp866_byte).collect()
}

fn decode_utf16_bytes(bytes: &[u8], big_endian: bool) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.as_chunks::<2>().0 {
        units.push(if big_endian {
            u16::from_be_bytes([chunk[0], chunk[1]])
        } else {
            u16::from_le_bytes([chunk[0], chunk[1]])
        });
    }
    String::from_utf16_lossy(&units)
}

fn decode_utf32_le(bytes: &[u8]) -> String {
    let mut text = String::new();
    for chunk in bytes.as_chunks::<4>().0 {
        let code = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if let Some(character) = char::from_u32(code) {
            text.push(character);
        } else {
            text.push('\u{FFFD}');
        }
    }
    text
}

fn decode_utf32_be(bytes: &[u8]) -> String {
    let mut text = String::new();
    for chunk in bytes.as_chunks::<4>().0 {
        let code = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if let Some(character) = char::from_u32(code) {
            text.push(character);
        } else {
            text.push('\u{FFFD}');
        }
    }
    text
}

/// Decodes raw bytes to a BSL string using OneScript's binary-to-string
/// encoding rules: multi-byte BOMs override the requested encoding, while
/// single-byte encodings (`ANSI`, `OEM`) decode raw bytes.
pub(crate) fn decode_binary_text(bytes: &[u8], encoding: Option<TextEncoding>) -> String {
    match encoding {
        Some(TextEncoding::Ansi) => decode_cp1251(bytes),
        Some(TextEncoding::Oem) => decode_cp866(bytes),
        _ => {
            if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
                return String::from_utf8_lossy(&bytes[3..]).into_owned();
            }
            if bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
                return decode_utf32_le(&bytes[4..]);
            }
            if bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
                return decode_utf32_be(&bytes[4..]);
            }
            if bytes.starts_with(&[0xFF, 0xFE]) {
                return decode_utf16_bytes(&bytes[2..], false);
            }
            if bytes.starts_with(&[0xFE, 0xFF]) {
                return decode_utf16_bytes(&bytes[2..], true);
            }
            match encoding {
                Some(TextEncoding::Utf16) => decode_utf16_bytes(bytes, false),
                Some(TextEncoding::Utf16Be) => decode_utf16_bytes(bytes, true),
                Some(TextEncoding::Utf32) => decode_utf32_le(bytes),
                _ => String::from_utf8_lossy(bytes).into_owned(),
            }
        }
    }
}

/// Encodes a string to bytes using the requested BinaryData encoding.
pub(crate) fn encode_binary_text(text: &str, encoding: TextEncoding, add_bom: bool) -> Vec<u8> {
    match encoding {
        TextEncoding::Ansi => encode_cp1251(text),
        TextEncoding::Oem => encode_cp866(text),
        TextEncoding::Utf8NoBom => text.as_bytes().to_vec(),
        TextEncoding::Utf8 => {
            let mut out = Vec::new();
            if add_bom {
                out.extend_from_slice(&UTF8_BOM);
            }
            out.extend_from_slice(text.as_bytes());
            out
        }
        TextEncoding::Utf16 => {
            let mut out = Vec::new();
            if add_bom {
                out.extend_from_slice(&[0xFF, 0xFE]);
            }
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            out
        }
        TextEncoding::Utf16Be => {
            let mut out = Vec::new();
            if add_bom {
                out.extend_from_slice(&[0xFE, 0xFF]);
            }
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            out
        }
        TextEncoding::Utf32 => {
            let mut out = Vec::new();
            if add_bom {
                out.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x00]);
            }
            for character in text.chars() {
                out.extend_from_slice(&(character as u32).to_le_bytes());
            }
            out
        }
    }
}

/// Encodes UTF-16 code units directly into the requested text encoding,
/// avoiding an intermediate `String` for TextDocument/TextWriter paths.
pub(crate) fn encode_utf16_into(units: &[u16], encoding: TextEncoding, out: &mut Vec<u8>) {
    match encoding {
        TextEncoding::Ansi => {
            for decoded in char::decode_utf16(units.iter().copied()) {
                match decoded {
                    Ok(character) => out.push(cp1251_byte(character)),
                    Err(_) => out.push(b'?'),
                }
            }
        }
        TextEncoding::Oem => {
            for decoded in char::decode_utf16(units.iter().copied()) {
                match decoded {
                    Ok(character) => out.push(cp866_byte(character)),
                    Err(_) => out.push(b'?'),
                }
            }
        }
        TextEncoding::Utf16 => {
            for unit in units {
                out.extend_from_slice(&unit.to_le_bytes());
            }
        }
        TextEncoding::Utf16Be => {
            for unit in units {
                out.extend_from_slice(&unit.to_be_bytes());
            }
        }
        TextEncoding::Utf32 => {
            for decoded in char::decode_utf16(units.iter().copied()) {
                match decoded {
                    Ok(character) => out.extend_from_slice(&(character as u32).to_le_bytes()),
                    Err(_) => out.extend_from_slice(&(0xFFFDu32).to_le_bytes()),
                }
            }
        }
        TextEncoding::Utf8 | TextEncoding::Utf8NoBom => {
            let mut index = 0usize;
            while index < units.len() {
                let unit = units[index];
                if unit < 0x80 {
                    out.push(unit as u8);
                    index += 1;
                    continue;
                }
                match char::decode_utf16(units[index..].iter().copied()).next() {
                    Some(Ok(character)) => {
                        let mut buffer = [0u8; 4];
                        out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
                        index += character.len_utf16();
                    }
                    Some(Err(error)) => {
                        let _ = error;
                        out.extend_from_slice("\u{FFFD}".as_bytes());
                        index += 1;
                    }
                    None => break,
                }
            }
        }
    }
}

/// Encodes text bytes using the requested writer encoding. The UTF-8 BOM is
/// handled separately by the writer lifecycle, so both UTF-8 variants produce
/// raw UTF-8 payload bytes here.
pub(crate) fn encode_text(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Ansi => encode_cp1251(text),
        TextEncoding::Oem => encode_cp866(text),
        TextEncoding::Utf8NoBom | TextEncoding::Utf8 => text.as_bytes().to_vec(),
        other => encode_binary_text(text, other, false),
    }
}

/// Decodes text bytes directly to UTF-16 units, avoiding an intermediate
/// `String` allocation for readers and text documents.
pub(crate) fn decode_text_units(bytes: &[u8], encoding: Option<TextEncoding>) -> Vec<u16> {
    match encoding {
        Some(TextEncoding::Ansi) => decode_cp1251_units(bytes),
        Some(TextEncoding::Oem) => decode_cp866_units(bytes),
        _ => decode_binary_text(bytes, encoding).encode_utf16().collect(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileLockKind {
    Reader { exclusive: bool },
    Writer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileLockEntry {
    owner: ObjId,
    kind: FileLockKind,
}

/// Logical per-runtime registry of file handles held open by text readers and
/// writers. Exclusive accesses are checked against active handles and every
/// owner releases its entries explicitly through the text object lifecycle.
#[derive(Debug)]
pub(crate) struct FileLocks {
    entries: HashMap<String, Vec<FileLockEntry>>,
    next_prune_len: usize,
}

impl Default for FileLocks {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            next_prune_len: 64,
        }
    }
}

fn lock_conflicts(existing: FileLockKind, new: FileLockKind) -> bool {
    match new {
        FileLockKind::Reader { exclusive: false } => {
            matches!(existing, FileLockKind::Reader { exclusive: true })
        }
        FileLockKind::Reader { exclusive: true } => true,
        FileLockKind::Writer => match existing {
            FileLockKind::Writer => true,
            FileLockKind::Reader { exclusive } => exclusive,
        },
    }
}

impl FileLocks {
    fn prune_stale(&mut self, heap: &Heap) {
        self.entries.retain(|_, entries| {
            entries.retain(|entry| heap.get(entry.owner).is_ok());
            !entries.is_empty()
        });
    }

    pub(crate) fn acquire(
        &mut self,
        heap: &Heap,
        path: &str,
        owner: ObjId,
        kind: FileLockKind,
    ) -> Result<(), RuntimeError> {
        let source = sanitize_path(path);
        let key = normalize_lock_key(&source);
        let has_conflict = |entries: &[FileLockEntry]| {
            entries
                .iter()
                .any(|entry| entry.owner != owner && lock_conflicts(entry.kind, kind))
        };
        if self
            .entries
            .get(&key)
            .is_some_and(|entries| has_conflict(entries))
        {
            // Only the conflicting path needs stale-owner cleanup on the
            // hot path; this keeps opening N distinct files O(N) instead of
            // scanning every lock entry on every acquire.
            let empty = if let Some(entries) = self.entries.get_mut(&key) {
                entries.retain(|entry| heap.get(entry.owner).is_ok());
                entries.is_empty()
            } else {
                false
            };
            if empty {
                self.entries.remove(&key);
            }
            if self
                .entries
                .get(&key)
                .is_some_and(|entries| has_conflict(entries))
            {
                return Err(RuntimeError::Bsl(format!(
                    "Файл '{source}' уже открыт другим объектом"
                )));
            }
        }
        self.entries
            .entry(key)
            .or_default()
            .push(FileLockEntry { owner, kind });
        if self.entries.len() >= self.next_prune_len {
            self.prune_stale(heap);
            self.next_prune_len = self.entries.len().saturating_mul(2).max(64);
        }
        Ok(())
    }

    pub(crate) fn release_owner(&mut self, owner: ObjId) {
        self.entries.retain(|_, entries| {
            entries.retain(|entry| entry.owner != owner);
            !entries.is_empty()
        });
    }
}

pub(crate) fn create_directory(raw: &str) -> Result<(), RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl(
            "Не указан путь создаваемого каталога".to_string(),
        ));
    }
    fs::create_dir_all(os_path(&source))
        .map_err(|error| RuntimeError::Bsl(format!("Ошибка создания каталога '{source}': {error}")))
}

pub(crate) fn delete_path(raw: &str) -> Result<(), RuntimeError> {
    let source = sanitize_path(raw);
    if source.is_empty() {
        return Ok(());
    }
    let target_path = os_path(&source);
    let removal = match fs::symlink_metadata(&target_path) {
        Ok(metadata) => {
            if metadata.is_dir() {
                fs::remove_dir_all(&target_path)
            } else {
                fs::remove_file(&target_path)
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };
    removal.map_err(|error| RuntimeError::Bsl(format!("Ошибка удаления файла '{source}': {error}")))
}

struct WildcardPattern {
    /// `None` means "match every name" (`""` or `*.*`).
    chars: Option<Vec<char>>,
}

impl WildcardPattern {
    fn new(pattern: &str) -> Self {
        if pattern.is_empty() || pattern == "*.*" {
            Self { chars: None }
        } else {
            Self {
                chars: Some(pattern.chars().flat_map(char::to_lowercase).collect()),
            }
        }
    }

    fn matches(&self, text: &str) -> bool {
        let Some(pattern) = &self.chars else {
            return true;
        };
        let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
        let mut pattern_index = 0usize;
        let mut text_index = 0usize;
        let mut star_index = None;
        let mut star_match = 0usize;
        while text_index < text.len() {
            if pattern_index < pattern.len()
                && (pattern[pattern_index] == '?' || pattern[pattern_index] == text[text_index])
            {
                pattern_index += 1;
                text_index += 1;
            } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
                star_index = Some(pattern_index);
                pattern_index += 1;
                star_match = text_index;
            } else if let Some(star) = star_index {
                pattern_index = star + 1;
                star_match += 1;
                text_index = star_match;
            } else {
                return false;
            }
        }
        while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            pattern_index += 1;
        }
        pattern_index == pattern.len()
    }
}

fn sort_paths(matches: &mut Vec<String>) {
    let mut keyed: Vec<(String, String)> = matches
        .drain(..)
        .map(|path| (path.to_lowercase(), path))
        .collect();
    keyed.sort();
    matches.extend(keyed.into_iter().map(|(_, path)| path));
}

fn collect_search_entries(
    entries: fs::ReadDir,
    pattern: &WildcardPattern,
    recursive: bool,
    matches: &mut Vec<String>,
) {
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let file_name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let file_type = entry.file_type().ok();
        let is_dir = file_type.as_ref().is_some_and(|kind| kind.is_dir());
        let is_file = match &file_type {
            Some(kind) if kind.is_file() => true,
            Some(kind) if kind.is_dir() => false,
            _ => entry
                .metadata()
                .map(|metadata| metadata.is_file())
                .unwrap_or(false),
        };
        if is_file && pattern.matches(&file_name) {
            matches.push(sanitize_path(&path.to_string_lossy()));
        }
        if recursive && is_dir {
            if let Ok(child_entries) = fs::read_dir(&path) {
                collect_search_entries(child_entries, pattern, recursive, matches);
            }
        }
    }
}

fn search_files_collect(
    directory: &str,
    mask: &str,
    recursive: bool,
) -> Result<Vec<String>, RuntimeError> {
    let directory = sanitize_path(directory);
    let mask = sanitize_path(mask);
    if directory.is_empty() {
        return Ok(Vec::new());
    }
    let entries = match fs::read_dir(os_path(&directory)) {
        Ok(entries) => entries,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(Vec::new())
        }
        Err(error) => {
            return Err(RuntimeError::Bsl(format!(
                "Ошибка чтения каталога '{directory}': {error}"
            )))
        }
    };
    let pattern = WildcardPattern::new(&mask);
    let mut matches = Vec::new();
    collect_search_entries(entries, &pattern, recursive, &mut matches);
    Ok(matches)
}

pub(crate) fn search_files(
    directory: &str,
    mask: &str,
    recursive: bool,
) -> Result<Vec<String>, RuntimeError> {
    let mut matches = search_files_collect(directory, mask, recursive)?;
    sort_paths(&mut matches);
    Ok(matches)
}

/// Returns the platform all-files mask (`*.*` on Windows, `*` elsewhere).
pub(crate) fn all_files_mask() -> &'static str {
    if cfg!(windows) {
        "*.*"
    } else {
        "*"
    }
}

/// Implements `НайтиФайлы`. A single existing file argument returns that exact
/// sanitized input path without canonicalization; directories are searched for
/// files matching `mask` (all-files mask when omitted), optionally recursively.
pub(crate) fn find_files(
    path: &str,
    mask: Option<&str>,
    recursive: bool,
) -> Result<Vec<String>, RuntimeError> {
    let sanitized = sanitize_path(path);
    if sanitized.is_empty() {
        return Ok(Vec::new());
    }
    let metadata = match fs::metadata(os_path(&sanitized)) {
        Ok(metadata) => metadata,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(Vec::new())
        }
        Err(error) => {
            return Err(RuntimeError::Bsl(format!(
                "Ошибка чтения файла '{sanitized}': {error}"
            )))
        }
    };
    if metadata.is_file() {
        return Ok(if mask.is_none() {
            vec![sanitized]
        } else {
            Vec::new()
        });
    }
    if !metadata.is_dir() {
        return Ok(Vec::new());
    }
    let mask_text = mask
        .map(sanitize_path)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| all_files_mask().to_string());
    search_files(&sanitized, &mask_text, recursive)
}

/// Deletes files matching `mask` directly inside an existing directory.
/// Missing or non-directory paths are silent no-ops.
pub(crate) fn delete_files_matching(directory: &str, mask: &str) -> Result<(), RuntimeError> {
    let directory = sanitize_path(directory);
    if directory.is_empty() || !is_directory_path(&directory) {
        return Ok(());
    }
    let mask = sanitize_path(mask);
    let matches = search_files_collect(&directory, &mask, false)?;
    for path in matches {
        delete_path(&path)?;
    }
    Ok(())
}

/// Copies a local file, creating or overwriting the destination.
pub(crate) fn copy_file(source_raw: &str, destination_raw: &str) -> Result<(), RuntimeError> {
    let source = sanitize_path(source_raw);
    let destination = sanitize_path(destination_raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl(format!("Файл не найден: '{source}'")));
    }
    if destination.is_empty() {
        return Err(RuntimeError::Bsl("Не указан файл-приемник".to_string()));
    }
    let metadata = fs::metadata(os_path(&source))
        .map_err(|error| RuntimeError::Bsl(format!("Файл не найден '{source}': {error}")))?;
    if !metadata.is_file() {
        return Err(RuntimeError::Bsl(format!(
            "Источник не является файлом: '{source}'"
        )));
    }
    if same_file_path(&source, &destination) {
        return Ok(());
    }
    let source_path = os_path(&source);
    let destination_path = os_path(&destination);
    fs::copy(&source_path, &destination_path).map_err(|error| {
        RuntimeError::Bsl(format!(
            "Ошибка копирования файла '{source}' в '{destination}': {error}"
        ))
    })?;
    Ok(())
}

fn same_file_path(source: &str, destination: &str) -> bool {
    if normalize_lock_key(source) == normalize_lock_key(destination) {
        return true;
    }
    match (
        fs::canonicalize(os_path(source)),
        fs::canonicalize(os_path(destination)),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

static NEXT_MOVE_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoveCheckpoint {
    DirectRename,
    StageCopy,
    ReplaceDestination,
    InstallStaged,
}

fn move_temp_sibling(destination: &std::path::Path, tag: &str) -> std::path::PathBuf {
    let parent = match destination.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => std::path::Path::new("."),
    };
    let id = NEXT_MOVE_TEMP.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(".bslco-{tag}-{}-{id}.tmp", std::process::id()))
}

fn create_staging_file(
    destination_path: &std::path::Path,
    destination: &str,
) -> Result<(std::path::PathBuf, fs::File), RuntimeError> {
    for _ in 0..16 {
        let temp_path = move_temp_sibling(destination_path, "move");
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((temp_path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(RuntimeError::Bsl(format!(
                    "Ошибка создания временного файла для '{destination}': {error}"
                )))
            }
        }
    }
    Err(RuntimeError::Bsl(format!(
        "Ошибка создания временного файла для '{destination}'"
    )))
}

fn move_file_with(
    source_raw: &str,
    destination_raw: &str,
    mut checkpoint: impl FnMut(MoveCheckpoint) -> Result<(), RuntimeError>,
) -> Result<(), RuntimeError> {
    let source = sanitize_path(source_raw);
    let destination = sanitize_path(destination_raw);
    if source.is_empty() {
        return Err(RuntimeError::Bsl(format!("Файл не найден: '{source}'")));
    }
    if destination.is_empty() {
        return Err(RuntimeError::Bsl("Не указан файл-приемник".to_string()));
    }
    let metadata = fs::metadata(os_path(&source))
        .map_err(|error| RuntimeError::Bsl(format!("Файл не найден '{source}': {error}")))?;
    if !metadata.is_file() {
        return Err(RuntimeError::Bsl(format!(
            "Источник не является файлом: '{source}'"
        )));
    }
    if same_file_path(&source, &destination) {
        return Ok(());
    }
    let source_path = os_path(&source);
    let destination_path = os_path(&destination);
    match fs::symlink_metadata(&destination_path) {
        Ok(existing) if existing.is_dir() => {
            return Err(RuntimeError::Bsl(format!(
                "Приемник является каталогом: '{destination}'"
            )))
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(RuntimeError::Bsl(format!(
                "Ошибка проверки файла-приемника '{destination}': {error}"
            )))
        }
    }
    // Prefer an atomic rename; the OS replaces an existing destination file
    // where supported.
    let direct_rename_allowed = checkpoint(MoveCheckpoint::DirectRename).is_ok();
    if direct_rename_allowed && fs::rename(&source_path, &destination_path).is_ok() {
        return Ok(());
    }

    // Cross-device moves and rename failures fall back to a staged copy in the
    // destination directory followed by a safe replace. The existing
    // destination is never removed until the complete staged copy is ready,
    // and a failed install restores the previous destination.
    checkpoint(MoveCheckpoint::StageCopy)?;
    let mut input = fs::File::open(&source_path)
        .map_err(|error| RuntimeError::Bsl(format!("Ошибка чтения файла '{source}': {error}")))?;
    let (temp_path, mut output) = create_staging_file(&destination_path, &destination)?;
    let copy_result = std::io::copy(&mut input, &mut output).map_err(|error| {
        RuntimeError::Bsl(format!(
            "Ошибка копирования файла '{source}' в '{destination}': {error}"
        ))
    });
    drop(output);
    if let Err(error) = copy_result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    if let Err(error) = checkpoint(MoveCheckpoint::ReplaceDestination) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    let backup_path = move_temp_sibling(&destination_path, "backup");
    let backup_moved = match fs::symlink_metadata(&destination_path) {
        Ok(existing) if existing.is_dir() => {
            let _ = fs::remove_file(&temp_path);
            return Err(RuntimeError::Bsl(format!(
                "Приемник является каталогом: '{destination}'"
            )));
        }
        Ok(_) => match fs::rename(&destination_path, &backup_path) {
            Ok(()) => true,
            Err(error) => {
                let _ = fs::remove_file(&temp_path);
                return Err(RuntimeError::Bsl(format!(
                    "Ошибка замены файла-приемника '{destination}': {error}"
                )));
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => {
            let _ = fs::remove_file(&temp_path);
            return Err(RuntimeError::Bsl(format!(
                "Ошибка проверки файла-приемника '{destination}': {error}"
            )));
        }
    };

    if let Err(error) = checkpoint(MoveCheckpoint::InstallStaged) {
        let _ = fs::remove_file(&temp_path);
        if backup_moved {
            if let Err(restore_error) = fs::rename(&backup_path, &destination_path) {
                return Err(RuntimeError::Bsl(format!(
                    "Ошибка восстановления файла-приемника '{destination}' после '{error}': {restore_error}"
                )));
            }
        }
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp_path, &destination_path) {
        let _ = fs::remove_file(&temp_path);
        if backup_moved {
            let _ = fs::rename(&backup_path, &destination_path);
        }
        return Err(RuntimeError::Bsl(format!(
            "Ошибка замены файла-приемника '{destination}': {error}"
        )));
    }
    if let Err(error) = fs::remove_file(&source_path) {
        let _ = fs::remove_file(&destination_path);
        if backup_moved {
            let _ = fs::rename(&backup_path, &destination_path);
        }
        return Err(RuntimeError::Bsl(format!(
            "Ошибка удаления файла '{source}': {error}"
        )));
    }
    if backup_moved {
        let _ = fs::remove_file(&backup_path);
    }
    Ok(())
}

/// Moves a local file, overwriting an existing destination file and falling
/// back to a safe staged copy+delete when rename is not possible (for example
/// across filesystems).
pub(crate) fn move_file(source_raw: &str, destination_raw: &str) -> Result<(), RuntimeError> {
    move_file_with(source_raw, destination_raw, |_| Ok(()))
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
        .map_err(|error| RuntimeError::Bsl(format!("Ошибка получения текущего каталога: {error}")))?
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
    std::env::set_current_dir(os_path(&source)).map_err(|error| {
        RuntimeError::Bsl(format!(
            "Ошибка установки текущего каталога '{source}': {error}"
        ))
    })
}

pub(crate) fn program_directory() -> Result<String, RuntimeError> {
    if let Ok(directory) = std::env::var("BSLCO_PROGRAM_DIR") {
        if !directory.trim().is_empty() {
            let text = sanitize_path(directory.trim());
            return Ok(strip_trailing_separators(&text));
        }
    }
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

pub(crate) fn path_separator() -> &'static str {
    #[cfg(windows)]
    {
        "\\"
    }
    #[cfg(not(windows))]
    {
        "/"
    }
}

/// Maps a BSL text encoding name/alias to its canonical spelling and runtime
/// encoding enum. The name is trimmed and compared case-insensitively.
pub(crate) fn text_encoding_info(raw: &str) -> Option<(&'static str, TextEncoding)> {
    match crate::ops::lower_name(raw.trim()).as_str() {
        "utf-8" | "utf8" => Some(("UTF-8", TextEncoding::Utf8)),
        "utf8nobom" | "utf-8nobom" | "utf_8nobom" => Some(("UTF8NoBOM", TextEncoding::Utf8NoBom)),
        "ansi" => Some(("ANSI", TextEncoding::Ansi)),
        "windows-1251" | "windows1251" | "cp1251" => Some(("windows-1251", TextEncoding::Ansi)),
        "oem" | "cp866" | "866" => Some(("OEM", TextEncoding::Oem)),
        "utf-16" | "utf16" | "unicode" => Some(("UTF-16", TextEncoding::Utf16)),
        "utf-16be" | "utf16be" | "unicodefffe" => Some(("UTF-16BE", TextEncoding::Utf16Be)),
        "utf-32" | "utf32" => Some(("UTF-32", TextEncoding::Utf32)),
        _ => None,
    }
}

pub(crate) fn text_encoding_from_name(raw: &str) -> Option<TextEncoding> {
    text_encoding_info(raw).map(|(_, encoding)| encoding)
}

pub(crate) fn is_file_path(raw: &str) -> bool {
    metadata_for(raw).is_some_and(|metadata| metadata.is_file())
}

pub(crate) fn is_directory_path(raw: &str) -> bool {
    metadata_for(raw).is_some_and(|metadata| metadata.is_dir())
}

impl Runtime {
    pub(crate) fn builtin_temp_file_name(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 0 до 1 аргументов",
                actual: args.len().to_string(),
            });
        }
        let extension = match args.first().copied() {
            None => None,
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                ) =>
            {
                None
            }
            Some(value) if value.tag() == ValueTag::Str => {
                let raw = ops::decode_string(&self.heap, value)?;
                let cleaned = sanitize_path(&raw);
                let trimmed = cleaned.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            }
            Some(value) => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&self.heap, value),
                })
            }
        };
        Ok(self.alloc_string(&temp_file_name(extension.as_deref())))
    }

    pub(crate) fn builtin_delete_files(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 2 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 2 аргументов",
                actual: args.len().to_string(),
            });
        }
        let path_arg = args[0];
        if path_arg.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, path_arg),
            });
        }
        let text = ops::decode_string(&self.heap, path_arg)?;
        if args.len() == 2 {
            let mask_arg = args[1];
            let mask = match mask_arg.tag() {
                ValueTag::Str => ops::decode_string(&self.heap, mask_arg)?,
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
                    all_files_mask().to_string()
                }
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, mask_arg),
                    })
                }
            };
            delete_files_matching(&text, &mask)?;
        } else {
            delete_path(&text)?;
        }
        Ok(Value::undefined())
    }

    pub(crate) fn builtin_copy_file(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.len() < 2 {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 2 {
            return Err(RuntimeError::TypeMismatch {
                expected: "2 аргумента",
                actual: args.len().to_string(),
            });
        }
        for arg in args {
            if arg.tag() != ValueTag::Str {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&self.heap, *arg),
                });
            }
        }
        let source = ops::decode_string(&self.heap, args[0])?;
        let destination = ops::decode_string(&self.heap, args[1])?;
        if crate::http::is_http_url(&source) {
            crate::http::copy_url_to_file(&source, &destination, None)?;
        } else {
            copy_file(&source, &destination)?;
        }
        Ok(Value::undefined())
    }

    pub(crate) fn builtin_move_file(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.len() < 2 {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 2 {
            return Err(RuntimeError::TypeMismatch {
                expected: "2 аргумента",
                actual: args.len().to_string(),
            });
        }
        for arg in args {
            if arg.tag() != ValueTag::Str {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&self.heap, *arg),
                });
            }
        }
        let source = ops::decode_string(&self.heap, args[0])?;
        let destination = ops::decode_string(&self.heap, args[1])?;
        if crate::http::is_http_url(&source) {
            crate::http::move_url_to_file(&source, &destination, None)?;
        } else {
            move_file(&source, &destination)?;
        }
        Ok(Value::undefined())
    }

    pub(crate) fn builtin_environment_variable(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let arg = single_builtin_arg(name, args)?;
        if arg.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, arg),
            });
        }
        let variable = ops::decode_string(&self.heap, arg)?;
        match std::env::var_os(&variable) {
            Some(value) => Ok(self.alloc_string(&value.to_string_lossy())),
            None => Ok(Value::undefined()),
        }
    }

    pub(crate) fn builtin_create_directory(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "1 аргумент",
                actual: args.len().to_string(),
            });
        }
        let arg = args[0];
        if arg.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, arg),
            });
        }
        let text = ops::decode_string(&self.heap, arg)?;
        create_directory(&text)?;
        Ok(Value::undefined())
    }

    pub(crate) fn builtin_find_files(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 3 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 3 аргументов",
                actual: args.len().to_string(),
            });
        }
        let path_arg = args[0];
        if path_arg.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, path_arg),
            });
        }
        let path = ops::decode_string(&self.heap, path_arg)?;
        let mask = match args.get(1).copied() {
            None => None,
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                ) =>
            {
                None
            }
            Some(value) if value.tag() == ValueTag::Str => {
                Some(ops::decode_string(&self.heap, value)?)
            }
            Some(value) => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&self.heap, value),
                })
            }
        };
        let recursive = match args.get(2).copied() {
            None => false,
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                ) =>
            {
                false
            }
            Some(value) => ops::to_bool(&self.heap, value)?,
        };
        let paths = find_files(&path, mask.as_deref(), recursive)?;
        let mut items = Vec::with_capacity(paths.len());
        for path in paths {
            let id = self
                .heap
                .alloc(HeapObject::File(FileState { source: path }));
            items.push(Value::obj(id));
        }
        Ok(self.alloc_array(items))
    }

    pub(crate) fn builtin_path_kind(
        &mut self,
        name: &str,
        args: &[Value],
        directory: bool,
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "1 аргумент",
                actual: args.len().to_string(),
            });
        }
        if args[0].tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, args[0]),
            });
        }
        let raw = ops::decode_string(&self.heap, args[0])?;
        Ok(Value::bool(if directory {
            is_directory_path(&raw)
        } else {
            is_file_path(&raw)
        }))
    }
}

fn is_file_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "существует"
            | "exists"
            | "размер"
            | "size"
            | "этофайл"
            | "isfile"
            | "этокаталог"
            | "isdir"
            | "получитьвремясоздания"
            | "getcreationtime"
            | "получитьвремяизменения"
            | "getlastwritetime"
    )
}

fn file_source(runtime: &Runtime, id: ObjId) -> Result<String, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::File(state) => Ok(state.source.clone()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект Файл".to_string(),
        )),
    }
}

pub(crate) fn file_member_get(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Value, RuntimeError> {
    if is_file_method(name) {
        return Ok(runtime.make_bound_method(Value::obj(id), name));
    }
    let source = file_source(runtime, id)?;
    let parts = path_parts(&source);
    let value = match ops::lower_name(name).as_str() {
        "источник" => source,
        "полноеимя" => source.clone(),
        "путь" => parts.parent_trailing,
        "каталог" => parts.parent_plain,
        "имя" => parts.name,
        "имябезрасширения" => parts.stem,
        "расширение" => parts.extension,
        _ => return Err(RuntimeError::UnknownMember(name.to_string())),
    };
    Ok(runtime.alloc_string(&value))
}

pub(crate) fn call_file_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    if !args.is_empty() {
        return Err(RuntimeError::TypeMismatch {
            expected: "0 аргументов",
            actual: args.len().to_string(),
        });
    }
    let source = file_source(runtime, id)?;
    match ops::lower_name(name).as_str() {
        "существует" | "exists" => Ok(Value::bool(exists(&source))),
        "размер" | "size" => Ok(Value::int(file_size(&source))),
        "этофайл" | "isfile" => {
            let metadata = metadata_kind(&source)?;
            Ok(Value::bool(metadata.is_file()))
        }
        "этокаталог" | "isdir" => {
            let metadata = metadata_kind(&source)?;
            Ok(Value::bool(metadata.is_dir()))
        }
        "получитьвремясоздания" | "getcreationtime" => {
            match created_time(&source) {
                Some(ticks) => Ok(Value::date_ticks(ticks)),
                None => Ok(Value::undefined()),
            }
        }
        "получитьвремяизменения" | "getlastwritetime" => {
            match modified_time(&source) {
                Some(ticks) => Ok(Value::date_ticks(ticks)),
                None => Ok(Value::undefined()),
            }
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let id = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("bslco_fs_move_{name}_{}_{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    fn setup(name: &str) -> (std::path::PathBuf, String, String) {
        let dir = temp_dir(name);
        let source = dir.join("source.bin");
        let destination = dir.join("destination.bin");
        fs::write(&source, b"new-content").expect("write source");
        fs::write(&destination, b"old-content").expect("write destination");
        (
            dir,
            source.to_string_lossy().into_owned(),
            destination.to_string_lossy().into_owned(),
        )
    }

    fn assert_only_source_and_destination(dir: &std::path::Path) {
        let mut names: Vec<String> = fs::read_dir(dir)
            .expect("read temp dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec!["destination.bin".to_string(), "source.bin".to_string()]
        );
    }

    #[test]
    fn move_failure_during_staging_preserves_destination() {
        for failing_phase in [
            MoveCheckpoint::StageCopy,
            MoveCheckpoint::ReplaceDestination,
        ] {
            let (dir, source, destination) = setup("stage_fail");
            let error = move_file_with(&source, &destination, |phase| {
                if phase == MoveCheckpoint::DirectRename || phase == failing_phase {
                    Err(RuntimeError::Bsl(format!("injected {phase:?}")))
                } else {
                    Ok(())
                }
            })
            .expect_err("injected failure must abort");
            assert!(error.to_string().contains("injected"), "error: {error}");
            assert_eq!(fs::read(&destination).unwrap(), b"old-content");
            assert_eq!(fs::read(&source).unwrap(), b"new-content");
            assert_only_source_and_destination(&dir);
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn move_failure_installing_staged_file_restores_destination() {
        let (dir, source, destination) = setup("install_fail");
        let error = move_file_with(&source, &destination, |phase| match phase {
            MoveCheckpoint::DirectRename | MoveCheckpoint::InstallStaged => {
                Err(RuntimeError::Bsl(format!("injected {phase:?}")))
            }
            _ => Ok(()),
        })
        .expect_err("injected failure must abort");
        assert!(error.to_string().contains("injected"), "error: {error}");
        assert_eq!(fs::read(&destination).unwrap(), b"old-content");
        assert_eq!(fs::read(&source).unwrap(), b"new-content");
        assert_only_source_and_destination(&dir);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn move_missing_source_preserves_existing_destination() {
        let (dir, _source, destination) = setup("missing_source");
        let missing = dir.join("missing.bin");
        let missing_text = missing.to_string_lossy().into_owned();
        let error = move_file(&missing_text, &destination).expect_err("missing source");
        assert!(error.to_string().to_lowercase().contains("не найден"));
        assert_eq!(fs::read(&destination).unwrap(), b"old-content");
        assert!(!missing.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn move_to_directory_destination_preserves_directory_contents() {
        let (dir, source, _destination) = setup("dir_dest");
        let destination_dir = dir.join("destination_dir");
        fs::create_dir_all(&destination_dir).unwrap();
        let nested = destination_dir.join("keep.txt");
        fs::write(&nested, b"keep").unwrap();
        let destination_text = destination_dir.to_string_lossy().into_owned();
        let error = move_file(&source, &destination_text).expect_err("directory destination");
        assert!(error.to_string().contains("каталог"), "error: {error}");
        assert_eq!(fs::read(&nested).unwrap(), b"keep");
        assert_eq!(fs::read(&source).unwrap(), b"new-content");
        let _ = fs::remove_dir_all(&dir);
    }
}
