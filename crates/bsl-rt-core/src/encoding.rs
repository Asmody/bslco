//! Shared encoding helpers: standard Base64 and canonical UUID parsing and
//! formatting. Implementations are std-only and exposed for reuse by runtime
//! builtins, XML conversion and other modules.

use crate::error::RuntimeError;
use crate::heap::TextEncoding;

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes raw bytes as standard Base64 (uppercase alphabet, `=` padding).
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let (chunks, remainder) = bytes.as_chunks::<3>();
    for chunk in chunks {
        let value = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        output.push(BASE64_ALPHABET[((value >> 18) & 63) as usize] as char);
        output.push(BASE64_ALPHABET[((value >> 12) & 63) as usize] as char);
        output.push(BASE64_ALPHABET[((value >> 6) & 63) as usize] as char);
        output.push(BASE64_ALPHABET[(value & 63) as usize] as char);
    }
    match remainder {
        [first] => {
            let value = u32::from(*first) << 16;
            output.push(BASE64_ALPHABET[((value >> 18) & 63) as usize] as char);
            output.push(BASE64_ALPHABET[((value >> 12) & 63) as usize] as char);
            output.push('=');
            output.push('=');
        }
        [first, second] => {
            let value = (u32::from(*first) << 16) | (u32::from(*second) << 8);
            output.push(BASE64_ALPHABET[((value >> 18) & 63) as usize] as char);
            output.push(BASE64_ALPHABET[((value >> 12) & 63) as usize] as char);
            output.push(BASE64_ALPHABET[((value >> 6) & 63) as usize] as char);
            output.push('=');
        }
        _ => {}
    }
    output
}

fn invalid_base64() -> RuntimeError {
    RuntimeError::Bsl("Некорректная строка Base64".to_string())
}

fn is_base64_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decodes standard Base64 text. ASCII whitespace and line breaks are
/// ignored; invalid characters, malformed lengths and misplaced or trailing
/// padding are rejected with a BSL error.
fn decode_base64_chunk(
    chunk: &[u8; 4],
    is_last: bool,
    output: &mut Vec<u8>,
) -> Result<(), RuntimeError> {
    let first = base64_value(chunk[0]).ok_or_else(invalid_base64)?;
    let second = base64_value(chunk[1]).ok_or_else(invalid_base64)?;
    if chunk[2] == b'=' {
        if !is_last || chunk[3] != b'=' {
            return Err(invalid_base64());
        }
        output.push((first << 2) | (second >> 4));
        return Ok(());
    }
    let third = base64_value(chunk[2]).ok_or_else(invalid_base64)?;
    if chunk[3] == b'=' {
        if !is_last {
            return Err(invalid_base64());
        }
        output.push((first << 2) | (second >> 4));
        output.push(((second & 0x0F) << 4) | (third >> 2));
        return Ok(());
    }
    let fourth = base64_value(chunk[3]).ok_or_else(invalid_base64)?;
    output.push((first << 2) | (second >> 4));
    output.push(((second & 0x0F) << 4) | (third >> 2));
    output.push(((third & 0x03) << 6) | fourth);
    Ok(())
}

pub fn base64_decode(text: &str) -> Result<Vec<u8>, RuntimeError> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if !bytes.iter().any(|byte| is_base64_whitespace(*byte)) {
        if bytes.len() % 4 != 0 {
            return Err(invalid_base64());
        }
        let mut output = Vec::with_capacity(bytes.len() / 4 * 3);
        let chunk_count = bytes.len() / 4;
        for (index, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
            let array = [chunk[0], chunk[1], chunk[2], chunk[3]];
            decode_base64_chunk(&array, index + 1 == chunk_count, &mut output)?;
        }
        return Ok(output);
    }
    let mut significant = 0usize;
    for &byte in bytes {
        if !is_base64_whitespace(byte) {
            significant += 1;
        }
    }
    if significant == 0 {
        return Ok(Vec::new());
    }
    if significant % 4 != 0 {
        return Err(invalid_base64());
    }
    let mut output = Vec::with_capacity(significant / 4 * 3);
    let mut chunk = [0u8; 4];
    let mut filled = 0usize;
    let mut processed = 0usize;
    for &byte in bytes {
        if is_base64_whitespace(byte) {
            continue;
        }
        chunk[filled] = byte;
        filled += 1;
        processed += 1;
        if filled == 4 {
            decode_base64_chunk(&chunk, processed == significant, &mut output)?;
            filled = 0;
        }
    }
    Ok(output)
}

fn invalid_uuid(text: &str) -> RuntimeError {
    RuntimeError::Bsl(format!("Некорректный уникальный идентификатор: '{text}'"))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Parses a canonical hyphenated UUID (`8-4-4-4-12` hex digits, lowercase or
/// uppercase) into its 16 bytes.
pub fn parse_uuid(text: &str) -> Result<[u8; 16], RuntimeError> {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return Err(invalid_uuid(text));
    }
    let mut digits = [0u8; 32];
    let mut count = 0usize;
    for (index, &byte) in bytes.iter().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return Err(invalid_uuid(text));
            }
            continue;
        }
        let value = hex_value(byte).ok_or_else(|| invalid_uuid(text))?;
        digits[count] = value;
        count += 1;
    }
    let mut output = [0u8; 16];
    for index in 0..16 {
        output[index] = (digits[index * 2] << 4) | digits[index * 2 + 1];
    }
    Ok(output)
}

/// Formats 16 UUID bytes as lowercase hyphenated canonical text.
pub fn format_uuid(bytes: &[u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(36);
    for (index, &byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            output.push('-');
        }
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0F) as usize] as char);
    }
    output
}

/// URL percent-encoding mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlEncodingMode {
    /// `КодировкаURL`: only ASCII alphanumerics and `-_.~` stay literal.
    Standard,
    /// `URLВКодировкеURL`: additionally keeps `!'()*%` literal.
    InUrl,
}

fn is_url_unreserved(byte: u8, mode: UrlEncodingMode) -> bool {
    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
        return true;
    }
    matches!(mode, UrlEncodingMode::InUrl)
        && matches!(byte, b'!' | b'\'' | b'(' | b')' | b'*' | b'%')
}

/// Percent-encodes a UTF-8 string using uppercase hex digits.
pub fn url_encode(text: &str, mode: UrlEncodingMode) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut output = String::with_capacity(text.len());
    for &byte in text.as_bytes() {
        if is_url_unreserved(byte, mode) {
            output.push(byte as char);
        } else {
            output.push('%');
            output.push(HEX[(byte >> 4) as usize] as char);
            output.push(HEX[(byte & 0x0F) as usize] as char);
        }
    }
    output
}

/// Decodes `%XX` triplets (case-insensitive) from a UTF-8 string.
///
/// Malformed or incomplete percent sequences are passed through literally.
/// Decoded bytes are interpreted as UTF-8, replacing invalid sequences with
/// U+FFFD instead of failing.
pub fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    if !bytes.contains(&b'%') {
        return text.to_string();
    }
    let mut output = Vec::with_capacity(bytes.len());
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos] == b'%' && pos + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex_value(bytes[pos + 1]), hex_value(bytes[pos + 2]))
            {
                output.push((high << 4) | low);
                pos += 3;
                continue;
            }
        }
        output.push(bytes[pos]);
        pos += 1;
    }
    match String::from_utf8(output) {
        Ok(decoded) => decoded,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    }
}

pub fn text_encoding_info(raw: &str) -> Option<(&'static str, TextEncoding)> {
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

pub fn text_encoding_from_name(raw: &str) -> Option<TextEncoding> {
    text_encoding_info(raw).map(|(_, encoding)| encoding)
}
