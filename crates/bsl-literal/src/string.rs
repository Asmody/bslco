use crate::error::RuntimeError;

fn invalid_literal(message: &str) -> RuntimeError {
    RuntimeError::InvalidOperand(format!("Некорректный строковый литерал: {message}"))
}

fn skip_trivia(bytes: &[u8], mut pos: usize) -> usize {
    loop {
        if pos >= bytes.len() {
            return pos;
        }
        match bytes[pos] {
            b' ' | b'\t' | b'\r' | b'\n' => pos += 1,
            b'/' if bytes.get(pos + 1) == Some(&b'/') => {
                pos += 2;
                while pos < bytes.len() && bytes[pos] != b'\n' && bytes[pos] != b'\r' {
                    pos += 1;
                }
            }
            _ => return pos,
        }
    }
}

/// Mirrors the lexer's multiline continuation scan: from a newline, skip line
/// endings, indentation, blank lines and comment-only lines until a line that
/// starts with `|`. Returns the position right after `|`.
fn find_multiline_continuation(bytes: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        if pos >= bytes.len() {
            return None;
        }
        if bytes[pos] == b'\r' {
            pos += 1;
        }
        if bytes.get(pos) == Some(&b'\n') {
            pos += 1;
        }
        if pos >= bytes.len() {
            return None;
        }
        while matches!(bytes.get(pos), Some(b' ') | Some(b'\t')) {
            pos += 1;
        }
        match bytes.get(pos) {
            Some(b'|') => return Some(pos + 1),
            Some(b'/') if bytes.get(pos + 1) == Some(&b'/') => {
                while pos < bytes.len() && bytes[pos] != b'\n' && bytes[pos] != b'\r' {
                    pos += 1;
                }
            }
            Some(b'\r') | Some(b'\n') => {}
            _ => return None,
        }
    }
}

/// Decodes a raw BSL string literal (one or more adjacent string tokens as
/// sliced from source, including trivia between them). Segment quotes are
/// stripped, doubled quotes become a single quote, adjacent string tokens are
/// joined with `\n`, and multiline `|` continuations keep a single `\n` with
/// the pipe marker and indentation removed.
pub fn decode_string_literal(raw: &str) -> Result<String, RuntimeError> {
    let bytes = raw.as_bytes();
    let mut pos = skip_trivia(bytes, 0);
    if bytes.get(pos) != Some(&b'"') {
        return Err(invalid_literal("ожидалась открывающая кавычка"));
    }
    let mut result = String::new();
    loop {
        if bytes.get(pos) != Some(&b'"') {
            return Err(invalid_literal("ожидалась открывающая кавычка"));
        }
        pos += 1;
        loop {
            if pos >= bytes.len() {
                return Err(invalid_literal("незавершённый литерал"));
            }
            match bytes[pos] {
                b'"' => {
                    if bytes.get(pos + 1) == Some(&b'"') {
                        result.push('"');
                        pos += 2;
                    } else {
                        pos += 1;
                        break;
                    }
                }
                b'\r' | b'\n' => {
                    if let Some(next) = find_multiline_continuation(bytes, pos) {
                        result.push('\n');
                        pos = next;
                    } else {
                        return Err(invalid_literal("незавершённый литерал"));
                    }
                }
                _ => {
                    let ch = raw[pos..]
                        .chars()
                        .next()
                        .ok_or_else(|| invalid_literal("неожиданный конец литерала"))?;
                    result.push(ch);
                    pos += ch.len_utf8();
                }
            }
        }
        pos = skip_trivia(bytes, pos);
        if pos >= bytes.len() {
            break;
        }
        if bytes[pos] == b'"' {
            result.push('\n');
            continue;
        }
        return Err(invalid_literal("неожиданные символы после литерала"));
    }
    Ok(result)
}

/// Canonical BSL string literal encoding for a decoded value. Round-trips with
/// [`decode_string_literal`]: quotes are doubled and newlines become `|`
/// continuations.
pub fn encode_string_literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\"\""),
            '\n' => out.push_str("\n|"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_quotes_newlines_and_adjacent_tokens() {
        assert_eq!(decode_string_literal("\"abc\"").unwrap(), "abc");
        assert_eq!(decode_string_literal("\"\"").unwrap(), "");
        assert_eq!(decode_string_literal("\"a\"\"b\"").unwrap(), "a\"b");
        assert_eq!(
            decode_string_literal("\"a\" \"b\"").unwrap(),
            "a\nb",
            "adjacent string tokens are joined with a newline"
        );
        assert_eq!(
            decode_string_literal("\"a\n|b\"").unwrap(),
            "a\nb",
            "multiline continuation keeps a newline"
        );
    }

    #[test]
    fn encode_roundtrips_decoded_values() {
        for value in ["", "abc", "a\"b", "a\nb", "a\n|b", "\n", "a\n\nb", "да"] {
            let raw = encode_string_literal(value);
            assert_eq!(decode_string_literal(&raw).unwrap(), value, "raw={raw:?}");
        }
        assert_eq!(encode_string_literal("a\"b"), "\"a\"\"b\"");
        assert_eq!(encode_string_literal("a\nb"), "\"a\n|b\"");
    }

    #[test]
    fn rejects_malformed_literals() {
        assert!(decode_string_literal("\"unterminated").is_err());
        assert!(decode_string_literal("abc").is_err());
        assert!(decode_string_literal("\"a\"x").is_err());
    }
}
