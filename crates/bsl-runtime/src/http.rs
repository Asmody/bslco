//! Minimal std-only HTTP/1.1 client and HTTP context objects.
//!
//! Only `http://` requests are implemented over `std::net::TcpStream`.
//! `https://` URLs are parsed but requests return a deterministic BSL error
//! because TLS is not implemented. The client sends `Connection: close`,
//! supports `Content-Length`, chunked transfer encoding and read-to-EOF
//! bodies, and applies connect/read/write timeouts.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::args::{bool_arg, bsl, is_missing};
use crate::error::RuntimeError;
use crate::filesystem;
use crate::heap::{
    BinaryDataState, HeapObject, HttpConnectionState, HttpRequestState, HttpResponseState,
    InternetProxyState, MemoryStreamInner, MemoryStreamState, ProxyEntryState,
};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

/// Default HTTP timeout used when no timeout was configured.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const HTTPS_ERROR: &str = "Протокол HTTPS не поддерживается: TLS недоступен";

/// Hard limits applied to peer-controlled response metadata and bodies.
const MAX_STATUS_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADER_LINE_BYTES: usize = 16 * 1024;
const MAX_HEADER_COUNT: usize = 256;
const MAX_HEADER_TOTAL_BYTES: usize = 64 * 1024;
const MAX_CHUNK_LINE_BYTES: usize = 1024;
const MAX_CHUNK_SIZE_BYTES: usize = 8 * 1024 * 1024;
const MAX_RESPONSE_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy)]
struct ResponseLimits {
    max_status_line: usize,
    max_header_line: usize,
    max_header_count: usize,
    max_header_total: usize,
    max_chunk_line: usize,
    max_chunk_size: usize,
    max_body: usize,
}

impl Default for ResponseLimits {
    fn default() -> Self {
        Self {
            max_status_line: MAX_STATUS_LINE_BYTES,
            max_header_line: MAX_HEADER_LINE_BYTES,
            max_header_count: MAX_HEADER_COUNT,
            max_header_total: MAX_HEADER_TOTAL_BYTES,
            max_chunk_line: MAX_CHUNK_LINE_BYTES,
            max_chunk_size: MAX_CHUNK_SIZE_BYTES,
            max_body: MAX_RESPONSE_BODY_BYTES,
        }
    }
}

/// Parsed absolute HTTP/HTTPS URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub port_explicit: bool,
    pub path: String,
}

/// Raw HTTP response returned by [`request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponseData {
    pub status: i64,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Returns whether a BSL string looks like an `http://` or `https://` URL.
pub fn is_http_url(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 7
        && (bytes[..7].eq_ignore_ascii_case(b"http://")
            || (bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://")))
}

fn host_for_authority(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

fn contains_control_or_whitespace(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_control() || character.is_whitespace())
}

fn validate_url_text(raw: &str) -> Result<(), RuntimeError> {
    if contains_control_or_whitespace(raw) {
        return Err(bsl(format!("Недопустимые символы в URL: '{raw}'")));
    }
    Ok(())
}

fn validate_host(host: &str, raw: &str) -> Result<(), RuntimeError> {
    if host.is_empty() {
        return Err(bsl(format!("Не указан хост в URL: '{raw}'")));
    }
    if contains_control_or_whitespace(host) || host.contains(['[', ']', '/', '?', '#', '@', ':']) {
        return Err(bsl(format!("Некорректный хост в URL: '{raw}'")));
    }
    Ok(())
}

fn parse_port(text: &str, raw: &str) -> Result<u16, RuntimeError> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(bsl(format!("Некорректный порт в URL: '{raw}'")));
    }
    let port = text
        .parse::<u16>()
        .map_err(|_| bsl(format!("Некорректный порт в URL: '{raw}'")))?;
    if port == 0 {
        return Err(bsl(format!("Некорректный порт в URL: '{raw}'")));
    }
    Ok(port)
}

fn is_token_char(character: char) -> bool {
    character.is_ascii_alphanumeric()
        || matches!(
            character,
            '!' | '#'
                | '$'
                | '%'
                | '&'
                | '\''
                | '*'
                | '+'
                | '-'
                | '.'
                | '^'
                | '_'
                | '`'
                | '|'
                | '~'
        )
}

fn validate_method(method: &str) -> Result<(), RuntimeError> {
    if method.is_empty() || !method.chars().all(is_token_char) {
        return Err(bsl(format!("Некорректный HTTP-метод: '{method}'")));
    }
    Ok(())
}

fn validate_header_name(name: &str) -> Result<(), RuntimeError> {
    if name.is_empty() || !name.chars().all(is_token_char) {
        return Err(bsl(format!("Некорректное имя HTTP-заголовка: '{name}'")));
    }
    Ok(())
}

fn validate_header_value(value: &str) -> Result<(), RuntimeError> {
    if value.chars().any(char::is_control) {
        return Err(bsl(
            "Недопустимые управляющие символы в значении HTTP-заголовка".to_string(),
        ));
    }
    Ok(())
}

fn validate_target(target: &str) -> Result<(), RuntimeError> {
    if target.is_empty() || contains_control_or_whitespace(target) || !target.starts_with('/') {
        return Err(bsl(format!("Некорректный путь HTTP-запроса: '{target}'")));
    }
    Ok(())
}

fn validate_credential(value: &str, label: &str) -> Result<(), RuntimeError> {
    if contains_control_or_whitespace(value) {
        return Err(bsl(format!(
            "Недопустимые символы в {label} HTTP-соединения"
        )));
    }
    Ok(())
}

/// Parses an absolute `http://` or `https://` URL.
pub fn parse_url(raw: &str) -> Result<ParsedUrl, RuntimeError> {
    validate_url_text(raw)?;
    let text = raw;
    let Some(scheme_end) = text.find("://") else {
        return Err(bsl(format!("Некорректный URL: '{raw}'")));
    };
    let scheme = text[..scheme_end].to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => 80u16,
        "https" => 443u16,
        _ => return Err(bsl(format!("Неподдерживаемая схема URL: '{raw}'"))),
    };
    let rest = &text[scheme_end + 3..];
    let split = rest
        .char_indices()
        .find(|(_, character)| matches!(character, '/' | '?' | '#'))
        .map(|(index, _)| index);
    let (authority_raw, target_raw) = match split {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    let authority = match authority_raw.rfind('@') {
        Some(index) => &authority_raw[index + 1..],
        None => authority_raw,
    };
    if authority.is_empty() {
        return Err(bsl(format!("Не указан хост в URL: '{raw}'")));
    }
    let (host, port, port_explicit) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let Some(close) = after_bracket.find(']') else {
            return Err(bsl(format!("Некорректный IPv6-адрес в URL: '{raw}'")));
        };
        let host = &after_bracket[..close];
        if host.is_empty() || host.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(bsl(format!("Некорректный IPv6-адрес в URL: '{raw}'")));
        }
        let remainder = &after_bracket[close + 1..];
        if let Some(port_text) = remainder.strip_prefix(':') {
            (host.to_string(), parse_port(port_text, raw)?, true)
        } else if remainder.is_empty() {
            (host.to_string(), default_port, false)
        } else {
            return Err(bsl(format!("Некорректный URL: '{raw}'")));
        }
    } else {
        if authority.matches(':').count() > 1 {
            return Err(bsl(format!(
                "Некорректный URL (незаключённый IPv6-адрес или лишние двоеточия): '{raw}'"
            )));
        }
        if let Some((host_part, port_part)) = authority.split_once(':') {
            validate_host(host_part, raw)?;
            (host_part.to_string(), parse_port(port_part, raw)?, true)
        } else {
            validate_host(authority, raw)?;
            (authority.to_string(), default_port, false)
        }
    };
    let without_fragment = target_raw.split('#').next().unwrap_or("");
    let path = if without_fragment.is_empty() || without_fragment == "?" {
        "/".to_string()
    } else if without_fragment.starts_with('?') {
        format!("/{without_fragment}")
    } else {
        without_fragment.to_string()
    };
    Ok(ParsedUrl {
        scheme,
        host,
        port,
        port_explicit,
        path,
    })
}

fn timeout_or_default(timeout: Option<Duration>) -> Duration {
    match timeout {
        Some(duration) if duration.is_zero() => Duration::from_millis(1),
        Some(duration) => duration,
        None => DEFAULT_TIMEOUT,
    }
}

fn io_error(context: &str, error: std::io::Error) -> RuntimeError {
    if matches!(
        error.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        bsl(format!("Таймаут HTTP: {context}"))
    } else {
        bsl(format!("Ошибка HTTP ({context}): {error}"))
    }
}

fn contains_ascii_case_insensitive(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// Overall response deadline: one request must not take longer than the
/// effective timeout, even if the server dribbles bytes. Each blocking read
/// re-arms the stream timeout to the smaller of the per-operation cap and
/// the time remaining until the deadline (audit item 2.11).
#[derive(Clone, Copy)]
pub(crate) struct ResponseClock {
    op_timeout: Duration,
    deadline: Option<Instant>,
}

impl ResponseClock {
    pub(crate) fn new(op_timeout: Duration, deadline: Option<Instant>) -> Self {
        Self {
            op_timeout,
            deadline,
        }
    }

    /// A clock for in-memory readers (tests): never arms a timeout.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self {
            op_timeout: Duration::from_secs(3600),
            deadline: None,
        }
    }
}

trait HttpRead: BufRead {
    fn arm_read(&mut self, clock: &ResponseClock);
}

impl HttpRead for BufReader<TcpStream> {
    fn arm_read(&mut self, clock: &ResponseClock) {
        let remaining = remaining_until(clock.deadline, clock.op_timeout);
        let effective = remaining.min(clock.op_timeout);
        if effective.is_zero() {
            let _ = self
                .get_ref()
                .set_read_timeout(Some(Duration::from_millis(1)));
        } else {
            let _ = self.get_ref().set_read_timeout(Some(effective));
        }
    }
}

impl HttpRead for std::io::Cursor<&[u8]> {
    fn arm_read(&mut self, _clock: &ResponseClock) {}
}

fn read_line_bounded<R: HttpRead>(
    reader: &mut R,
    max_bytes: usize,
    context: &str,
    clock: &ResponseClock,
) -> Result<Option<String>, RuntimeError> {
    let mut line = Vec::new();
    loop {
        // Arm per blocking read: a dribbling server must not reset the
        // deadline with every slow but successful byte.
        reader.arm_read(clock);
        let available = reader
            .fill_buf()
            .map_err(|error| io_error(context, error))?;
        if available.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            return Err(bsl(format!("Неожиданный конец HTTP-ответа ({context})")));
        }
        if let Some(index) = available.iter().position(|&byte| byte == b'\n') {
            let take = index + 1;
            if line.len() + take > max_bytes {
                return Err(bsl(format!(
                    "Превышен допустимый размер строки HTTP-ответа ({context})"
                )));
            }
            line.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(Some(decode_http_line(line)));
        }
        let take = available.len();
        if line.len() + take > max_bytes {
            return Err(bsl(format!(
                "Превышен допустимый размер строки HTTP-ответа ({context})"
            )));
        }
        line.extend_from_slice(available);
        reader.consume(take);
    }
}

fn decode_http_line(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => error
            .into_bytes()
            .into_iter()
            .map(|byte| char::from(byte))
            .collect(),
    }
}

struct ResponseHead {
    status: u16,
    headers: Vec<(String, String)>,
    content_length: Option<usize>,
    is_chunked: bool,
    header_count: usize,
    header_bytes: usize,
}

fn read_response_head<R: HttpRead>(
    reader: &mut R,
    limits: &ResponseLimits,
    max_body: Option<usize>,
    clock: &ResponseClock,
) -> Result<ResponseHead, RuntimeError> {
    let Some(status_line) = read_line_bounded(
        reader,
        limits.max_status_line,
        "чтение строки состояния",
        clock,
    )?
    else {
        return Err(bsl("Пустой ответ HTTP-сервера".to_string()));
    };
    let status_line = status_line.trim_end_matches(['\r', '\n']);
    let mut parts = status_line.split_whitespace();
    let version = parts.next().unwrap_or("");
    if !version
        .as_bytes()
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"HTTP/"))
    {
        return Err(bsl(format!(
            "Некорректная строка состояния HTTP: '{status_line}'"
        )));
    }
    let status_text = parts.next().unwrap_or("");
    let status = status_text
        .parse::<u16>()
        .map_err(|_| bsl(format!("Некорректный статус HTTP: '{status_line}'")))?;

    let mut response_headers = Vec::new();
    let mut header_count = 0usize;
    let mut header_bytes = 0usize;
    loop {
        let Some(line) =
            read_line_bounded(reader, limits.max_header_line, "чтение заголовков", clock)?
        else {
            return Err(bsl(
                "Неожиданный конец HTTP-ответа (заголовки не завершены)".to_string(),
            ));
        };
        let line_len = line.len();
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        header_count += 1;
        if header_count > limits.max_header_count {
            return Err(bsl("Слишком много заголовков HTTP-ответа".to_string()));
        }
        header_bytes = header_bytes
            .checked_add(line_len)
            .ok_or_else(|| bsl("Превышен допустимый размер заголовков HTTP-ответа".to_string()))?;
        if header_bytes > limits.max_header_total {
            return Err(bsl(
                "Превышен допустимый размер заголовков HTTP-ответа".to_string()
            ));
        }
        if let Some((name, value)) = line.split_once(':') {
            response_headers.push((name.trim().to_string(), value.trim().to_string()));
        }
    }

    let content_length_headers = response_headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .count();
    if content_length_headers > 1 {
        return Err(bsl("Дублирующийся Content-Length HTTP-ответа".to_string()));
    }
    let is_chunked = header_value(&response_headers, "transfer-encoding")
        .map(|value| contains_ascii_case_insensitive(value.as_bytes(), b"chunked"))
        .unwrap_or(false);
    let content_length = match header_value(&response_headers, "content-length") {
        Some(value) => {
            let text = value.trim();
            if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(bsl("Некорректный Content-Length HTTP-ответа".to_string()));
            }
            let length = text.parse::<usize>().map_err(|_| {
                bsl("Превышен допустимый размер тела HTTP-ответа (Content-Length)".to_string())
            })?;
            if max_body.is_some_and(|limit| length > limit) {
                return Err(bsl(
                    "Превышен допустимый размер тела HTTP-ответа (Content-Length)".to_string(),
                ));
            }
            Some(length)
        }
        None => None,
    };
    Ok(ResponseHead {
        status,
        headers: response_headers,
        content_length,
        is_chunked,
        header_count,
        header_bytes,
    })
}

fn read_exact_body<R: HttpRead>(
    reader: &mut R,
    length: usize,
    io_context: &str,
    eof_message: &str,
    clock: &ResponseClock,
    sink: &mut impl FnMut(&[u8]) -> Result<(), RuntimeError>,
) -> Result<(), RuntimeError> {
    let mut remaining = length;
    let mut buffer = [0u8; 8192];
    while remaining > 0 {
        reader.arm_read(clock);
        let want = remaining.min(buffer.len());
        let count = reader
            .read(&mut buffer[..want])
            .map_err(|error| io_error(io_context, error))?;
        if count == 0 {
            return Err(bsl(eof_message.to_string()));
        }
        sink(&buffer[..count])?;
        remaining -= count;
    }
    Ok(())
}

fn read_response_body<R: HttpRead>(
    reader: &mut R,
    is_head: bool,
    limits: &ResponseLimits,
    head: &mut ResponseHead,
    max_body: Option<usize>,
    clock: &ResponseClock,
    mut sink: impl FnMut(&[u8]) -> Result<(), RuntimeError>,
) -> Result<(), RuntimeError> {
    if is_head {
        return Ok(());
    }
    let is_chunked = head.is_chunked;
    let content_length = head.content_length;
    if is_chunked {
        let mut total = 0usize;
        loop {
            let Some(size_line) = read_line_bounded(
                reader,
                limits.max_chunk_line,
                "чтение chunked-ответа",
                clock,
            )?
            else {
                return Err(bsl(
                    "Неожиданный конец HTTP-ответа (ожидался размер chunk-блока)".to_string(),
                ));
            };
            let size_text = size_line.trim().split(';').next().unwrap_or("").trim();
            if size_text.is_empty() || !size_text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(bsl("Некорректный chunked-ответ HTTP".to_string()));
            }
            let size = usize::from_str_radix(size_text, 16)
                .map_err(|_| bsl("Некорректный chunked-ответ HTTP".to_string()))?;
            if size == 0 {
                loop {
                    let Some(trailer_line) = read_line_bounded(
                        reader,
                        limits.max_header_line,
                        "чтение chunked-заголовков",
                        clock,
                    )?
                    else {
                        return Err(bsl(
                            "Неожиданный конец HTTP-ответа (chunked-заголовки не завершены)"
                                .to_string(),
                        ));
                    };
                    let trailer_len = trailer_line.len();
                    let trailer = trailer_line.trim_end_matches(['\r', '\n']);
                    if trailer.is_empty() {
                        break;
                    }
                    head.header_count += 1;
                    if head.header_count > limits.max_header_count {
                        return Err(bsl("Слишком много заголовков HTTP-ответа".to_string()));
                    }
                    head.header_bytes =
                        head.header_bytes.checked_add(trailer_len).ok_or_else(|| {
                            bsl("Превышен допустимый размер заголовков HTTP-ответа".to_string())
                        })?;
                    if head.header_bytes > limits.max_header_total {
                        return Err(bsl(
                            "Превышен допустимый размер заголовков HTTP-ответа".to_string()
                        ));
                    }
                }
                break;
            }
            if size > limits.max_chunk_size {
                return Err(bsl(
                    "Превышен допустимый размер chunk-блока HTTP-ответа".to_string()
                ));
            }
            let new_total = total
                .checked_add(size)
                .ok_or_else(|| bsl("Превышен допустимый размер тела HTTP-ответа".to_string()))?;
            if max_body.is_some_and(|limit| new_total > limit) {
                return Err(bsl(
                    "Превышен допустимый размер тела HTTP-ответа".to_string()
                ));
            }
            read_exact_body(
                reader,
                size,
                "чтение chunked-тела",
                "Неожиданный конец HTTP-ответа (чтение chunked-тела)",
                clock,
                &mut sink,
            )?;
            total = new_total;
            let Some(crlf) = read_line_bounded(reader, 16, "чтение chunked-разделителя", clock)?
            else {
                return Err(bsl(
                    "Неожиданный конец HTTP-ответа (ожидался разделитель после chunk-блока)"
                        .to_string(),
                ));
            };
            if crlf != "\r\n" && crlf != "\n" {
                return Err(bsl(
                    "Некорректный chunked-ответ HTTP: отсутствует CRLF после chunk-блока"
                        .to_string(),
                ));
            }
        }
    } else if let Some(length) = content_length {
        read_exact_body(
            reader,
            length,
            "чтение тела ответа",
            "Неожиданный конец HTTP-ответа (чтение тела ответа)",
            clock,
            &mut sink,
        )?;
    } else {
        let mut total = 0usize;
        let mut buffer = [0u8; 8192];
        loop {
            reader.arm_read(clock);
            let count = reader
                .read(&mut buffer)
                .map_err(|error| io_error("чтение тела ответа", error))?;
            if count == 0 {
                break;
            }
            total = total
                .checked_add(count)
                .ok_or_else(|| bsl("Превышен допустимый размер тела HTTP-ответа".to_string()))?;
            if max_body.is_some_and(|limit| total > limit) {
                return Err(bsl(
                    "Превышен допустимый размер тела HTTP-ответа".to_string()
                ));
            }
            sink(&buffer[..count])?;
        }
    }
    Ok(())
}

fn read_response<R: HttpRead>(
    reader: &mut R,
    is_head: bool,
    limits: &ResponseLimits,
    clock: &ResponseClock,
) -> Result<HttpResponseData, RuntimeError> {
    let mut head = read_response_head(reader, limits, Some(limits.max_body), clock)?;
    let mut response_body = Vec::new();
    if !is_head {
        if let Some(length) = head.content_length {
            response_body.reserve(length.min(64 * 1024));
        }
        read_response_body(
            reader,
            is_head,
            limits,
            &mut head,
            Some(limits.max_body),
            clock,
            |chunk| {
                response_body.extend_from_slice(chunk);
                Ok(())
            },
        )?;
    }
    Ok(HttpResponseData {
        status: i64::from(head.status),
        headers: head.headers,
        body: response_body,
    })
}

fn remaining_until(deadline: Option<Instant>, fallback: Duration) -> Duration {
    match deadline {
        Some(deadline) => deadline.saturating_duration_since(Instant::now()),
        None => fallback,
    }
}

fn resolve_addresses(
    host: &str,
    port: u16,
    deadline: Option<Instant>,
    effective_timeout: Duration,
) -> Result<Vec<SocketAddr>, RuntimeError> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let remaining = remaining_until(deadline, effective_timeout);
    if remaining.is_zero() {
        return Err(bsl(format!("Таймаут подключения к {host}:{port}")));
    }
    let host_owned = host.to_string();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let result = (host_owned.as_str(), port)
            .to_socket_addrs()
            .map(|addresses| addresses.collect::<Vec<_>>())
            .map_err(|error| error.to_string());
        let _ = sender.send(result);
    });
    match receiver.recv_timeout(remaining) {
        Ok(Ok(addresses)) => Ok(addresses),
        Ok(Err(error)) => Err(bsl(format!("Не удалось разрешить хост '{host}': {error}"))),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            Err(bsl(format!("Таймаут подключения к {host}:{port}")))
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(bsl(format!("Не удалось разрешить хост '{host}'")))
        }
    }
}

fn send_request(
    url: &str,
    method: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout: Option<Duration>,
) -> Result<(BufReader<TcpStream>, bool, ResponseClock), RuntimeError> {
    let parsed = parse_url(url)?;
    if parsed.scheme == "https" {
        return Err(bsl(HTTPS_ERROR));
    }
    validate_method(method)?;
    let target = if parsed.path.is_empty() {
        "/"
    } else {
        parsed.path.as_str()
    };
    validate_target(target)?;
    let mut declared_content_length: Option<usize> = None;
    for (name, value) in headers {
        validate_header_name(name)?;
        validate_header_value(value)?;
        if name.eq_ignore_ascii_case("content-length") {
            if declared_content_length.is_some() {
                return Err(bsl("Дублирующийся Content-Length HTTP-запроса".to_string()));
            }
            let text = value.trim();
            if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(bsl("Некорректный Content-Length HTTP-запроса".to_string()));
            }
            let length = text
                .parse::<usize>()
                .map_err(|_| bsl("Превышен допустимый Content-Length HTTP-запроса".to_string()))?;
            if let Some(body) = body {
                if body.len() != length {
                    return Err(bsl(
                        "Content-Length HTTP-запроса не совпадает с размером тела".to_string(),
                    ));
                }
            }
            declared_content_length = Some(length);
        }
    }
    let effective_timeout = timeout_or_default(timeout);
    let deadline = Instant::now().checked_add(effective_timeout);
    let addresses = resolve_addresses(&parsed.host, parsed.port, deadline, effective_timeout)?;
    if addresses.is_empty() {
        return Err(bsl(format!("Не удалось разрешить хост '{}'", parsed.host)));
    }
    let mut last_connect_error = None;
    let mut timed_out = false;
    let mut stream = None;
    for address in addresses {
        let remaining = remaining_until(deadline, effective_timeout);
        if remaining.is_zero() {
            timed_out = true;
            break;
        }
        match TcpStream::connect_timeout(&address, remaining) {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(error) => {
                if error.kind() == std::io::ErrorKind::TimedOut {
                    timed_out = true;
                    break;
                }
                last_connect_error = Some(error);
            }
        }
    }
    let mut stream = stream.ok_or_else(|| {
        let timed_out = timed_out
            || last_connect_error
                .as_ref()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::TimedOut);
        let detail = last_connect_error
            .as_ref()
            .map(|error| error.to_string())
            .unwrap_or_else(|| "нет доступных адресов".to_string());
        if timed_out {
            bsl(format!(
                "Таймаут подключения к {}:{}",
                parsed.host, parsed.port
            ))
        } else {
            bsl(format!(
                "Ошибка подключения к {}:{}: {detail}",
                parsed.host, parsed.port
            ))
        }
    })?;
    stream
        .set_read_timeout(Some(effective_timeout))
        .map_err(|error| io_error("настройка таймаута чтения", error))?;
    stream
        .set_write_timeout(Some(effective_timeout))
        .map_err(|error| io_error("настройка таймаута записи", error))?;

    let default_port = if parsed.scheme == "https" { 443 } else { 80 };
    let host = host_for_authority(&parsed.host);
    let host_header = if parsed.port_explicit || parsed.port != default_port {
        format!("{host}:{}", parsed.port)
    } else {
        host
    };
    let mut head = String::with_capacity(
        64 + method.len() + target.len() + host_header.len() + headers.len() * 24,
    );
    head.push_str(method);
    head.push(' ');
    head.push_str(target);
    head.push_str(" HTTP/1.1\r\nHost: ");
    head.push_str(&host_header);
    head.push_str("\r\nConnection: close\r\nAccept-Encoding: identity\r\n");
    for (name, value) in headers {
        // The client owns these request lines: a duplicate `Host` makes the
        // request invalid (proxies disagree on which host wins), and we do
        // not speak chunked encoding (audit item 2.11).
        if name.eq_ignore_ascii_case("host") || name.eq_ignore_ascii_case("transfer-encoding") {
            continue;
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    if let Some(body) = body {
        if declared_content_length.is_none() {
            head.push_str("Content-Length: ");
            head.push_str(&body.len().to_string());
            head.push_str("\r\n");
        }
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|error| io_error("отправка запроса", error))?;
    if let Some(body) = body {
        stream
            .write_all(body)
            .map_err(|error| io_error("отправка тела запроса", error))?;
    }
    stream
        .flush()
        .map_err(|error| io_error("отправка запроса", error))?;

    let reader = BufReader::new(stream);
    let is_head = method.eq_ignore_ascii_case("HEAD");
    let clock = ResponseClock::new(effective_timeout, deadline);
    Ok((reader, is_head, clock))
}

/// Performs one HTTP request against a URL.
pub fn request(
    url: &str,
    method: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout: Option<Duration>,
) -> Result<HttpResponseData, RuntimeError> {
    let (mut reader, is_head, clock) = send_request(url, method, headers, body, timeout)?;
    read_response(&mut reader, is_head, &ResponseLimits::default(), &clock)
}

fn download_url_to_file(
    url: &str,
    destination: &str,
    timeout: Option<Duration>,
    failure_prefix: &str,
) -> Result<(), RuntimeError> {
    let (mut reader, _, clock) = send_request(url, "GET", &[], None, timeout)?;
    let limits = ResponseLimits::default();
    let mut head = read_response_head(&mut reader, &limits, None, &clock)?;
    if !(200..=299).contains(&head.status) {
        return Err(bsl(format!("{failure_prefix}: статус {}", head.status)));
    }
    filesystem::write_binary_file_streaming(destination, |file| {
        read_response_body(
            &mut reader,
            false,
            &limits,
            &mut head,
            None,
            &clock,
            |chunk| {
                file.write_all(chunk).map_err(|error| {
                    RuntimeError::Bsl(format!("Ошибка записи в файл '{destination}': {error}"))
                })
            },
        )
    })
}

/// Copies an HTTP(S) URL into a local file, streaming the response body.
pub fn copy_url_to_file(
    url: &str,
    destination: &str,
    timeout: Option<Duration>,
) -> Result<(), RuntimeError> {
    download_url_to_file(url, destination, timeout, "Ошибка копирования по HTTP")
}

/// Moves an HTTP(S) URL into a local file: GET to the destination, then DELETE
/// the source URL. A non-2xx DELETE status raises a BSL error that names the
/// status and leaves the downloaded destination in place.
pub fn move_url_to_file(
    url: &str,
    destination: &str,
    timeout: Option<Duration>,
) -> Result<(), RuntimeError> {
    download_url_to_file(url, destination, timeout, "Ошибка перемещения по HTTP")?;
    let delete_response = request(url, "DELETE", &[], None, timeout)?;
    if !(200..=299).contains(&delete_response.status) {
        return Err(bsl(format!(
            "Не удалось удалить источник по HTTP: статус {}",
            delete_response.status
        )));
    }
    Ok(())
}

fn string_value(runtime: &Runtime, value: Value, context: &str) -> Result<String, RuntimeError> {
    if value.tag() != ValueTag::Str {
        return Err(bsl(format!(
            "Неверный тип аргумента {context}: ожидалась Строка, получено {}",
            ops::type_name(&runtime.heap, value)
        )));
    }
    ops::decode_string(&runtime.heap, value)
}

fn optional_string_arg(
    runtime: &Runtime,
    value: Option<&Value>,
    label: &str,
) -> Result<Option<String>, RuntimeError> {
    match value {
        None => Ok(None),
        Some(value) if is_missing(*value) => Ok(None),
        Some(value) => Ok(Some(string_value(runtime, *value, label)?)),
    }
}

fn parse_timeout_value(runtime: &Runtime, value: Value) -> Result<Option<u64>, RuntimeError> {
    if is_missing(value) {
        return Ok(None);
    }
    let seconds = ops::index_to_i64(&runtime.heap, value).map_err(|_| {
        bsl(format!(
            "Неверный тип аргумента таймаута: получено {}",
            ops::type_name(&runtime.heap, value)
        ))
    })?;
    if seconds <= 0 {
        Ok(None)
    } else {
        Ok(Some(seconds as u64))
    }
}

pub(crate) fn new_connection_object(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::InsufficientArguments(
            "HTTPСоединение".to_string(),
        ));
    }
    if args.len() > 6 {
        return Err(bsl(
            "Слишком много фактических параметров для конструктора HTTPСоединение".to_string(),
        ));
    }
    let raw_address = string_value(runtime, args[0], "адреса")?;
    let normalized = if raw_address.contains("://") {
        raw_address.clone()
    } else {
        format!("http://{raw_address}")
    };
    let parsed = parse_url(&normalized)?;
    let mut port = parsed.port;
    if let Some(value) = args.get(1) {
        if !is_missing(*value) {
            let explicit = ops::index_to_i64(&runtime.heap, *value).map_err(|_| {
                bsl(format!(
                    "Неверный тип аргумента порта: получено {}",
                    ops::type_name(&runtime.heap, *value)
                ))
            })?;
            if !(1..=65535).contains(&explicit) {
                return Err(bsl(format!("Некорректный порт: {explicit}")));
            }
            port = explicit as u16;
        }
    }
    let user = optional_string_arg(runtime, args.get(2), "пользователя")?;
    let password = optional_string_arg(runtime, args.get(3), "пароля")?;
    let proxy = match args.get(4).copied() {
        None => None,
        Some(value) if is_missing(value) => None,
        Some(value) if value.tag() == ValueTag::Str => {
            Some(string_value(runtime, value, "прокси")?)
        }
        Some(value) if value.tag() == ValueTag::Obj => {
            let proxy_id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match runtime.heap.get(proxy_id)? {
                HeapObject::InternetProxy(state) => state
                    .entries
                    .get(&parsed.scheme)
                    .map(|entry| format!("{}:{}", entry.server, entry.port)),
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "ИнтернетПрокси или Строка",
                        actual: ops::type_name(&runtime.heap, value),
                    })
                }
            }
        }
        Some(value) => {
            return Err(RuntimeError::TypeMismatch {
                expected: "ИнтернетПрокси или Строка",
                actual: ops::type_name(&runtime.heap, value),
            })
        }
    };
    let timeout_seconds = match args.get(5) {
        Some(value) => parse_timeout_value(runtime, *value)?,
        None => None,
    };
    let state = HttpConnectionState {
        address: raw_address,
        scheme: parsed.scheme,
        host: parsed.host,
        port,
        user,
        password,
        proxy,
        timeout_seconds,
        allow_redirects: true,
    };
    let id = runtime
        .heap
        .alloc(HeapObject::HttpConnection(Box::new(state)));
    Ok(Value::obj(id))
}

pub(crate) fn new_proxy_object(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() > 1 {
        return Err(bsl(
            "Слишком много фактических параметров для конструктора ИнтернетПрокси".to_string(),
        ));
    }
    let use_default = bool_arg(&runtime.heap, args.first().copied(), true)?;
    let state = InternetProxyState {
        use_default,
        entries: HashMap::new(),
    };
    let id = runtime
        .heap
        .alloc(HeapObject::InternetProxy(Box::new(state)));
    Ok(Value::obj(id))
}

fn proxy_state(runtime: &Runtime, id: ObjId) -> Result<InternetProxyState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::InternetProxy(state) => Ok((**state).clone()),
        _ => Err(bsl("Ожидался объект ИнтернетПрокси".to_string())),
    }
}

pub(crate) fn proxy_member_get(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = proxy_state(runtime, id)?;
    match ops::lower_name(name).as_str() {
        "использоватьпроксипоумолчанию" | "usedefaultproxy" => {
            Ok(Some(Value::bool(state.use_default)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn is_proxy_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "установить"
            | "set"
            | "пользователь"
            | "user"
            | "пароль"
            | "password"
            | "сервер"
            | "server"
            | "порт"
            | "port"
    )
}

pub(crate) fn call_proxy_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let mut state = proxy_state(runtime, id)?;
    match ops::lower_name(name).as_str() {
        "установить" | "set" => {
            expect_arg_count(name, &args, 3, 6)?;
            let protocol = string_value(runtime, args[0], "протокола")?.to_lowercase();
            let server = string_value(runtime, args[1], "сервера прокси")?;
            let port = ops::index_to_i64(&runtime.heap, args[2]).map_err(|_| {
                bsl(format!(
                    "Неверный тип порта прокси: получено {}",
                    ops::type_name(&runtime.heap, args[2])
                ))
            })?;
            if !(1..=65535).contains(&port) {
                return Err(bsl(format!("Некорректный порт прокси: {port}")));
            }
            let user = optional_string_arg(runtime, args.get(3), "пользователя прокси")?;
            let password = optional_string_arg(runtime, args.get(4), "пароля прокси")?;
            state.entries.insert(
                protocol,
                ProxyEntryState {
                    server,
                    port: port as u16,
                    user,
                    password,
                },
            );
            match runtime.heap.get_mut(id)? {
                HeapObject::InternetProxy(slot) => **slot = state,
                _ => return Err(bsl("Ожидался объект ИнтернетПрокси".to_string())),
            }
            Ok(Value::undefined())
        }
        "пользователь" | "user" | "пароль" | "password" | "сервер" | "server" | "порт" | "port" =>
        {
            expect_arg_count(name, &args, 1, 1)?;
            let protocol = string_value(runtime, args[0], "протокола")?.to_lowercase();
            let Some(entry) = state.entries.get(&protocol) else {
                return Ok(Value::undefined());
            };
            let value = match ops::lower_name(name).as_str() {
                "пользователь" | "user" => match &entry.user {
                    Some(user) => runtime.alloc_string(user),
                    None => Value::undefined(),
                },
                "пароль" | "password" => match &entry.password {
                    Some(password) => runtime.alloc_string(password),
                    None => Value::undefined(),
                },
                "сервер" | "server" => runtime.alloc_string(&entry.server),
                _ => Value::int(i64::from(entry.port)),
            };
            Ok(value)
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn new_request_object(
    runtime: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() > 1 {
        return Err(bsl("Неверный тип аргумента".to_string()));
    }
    let path = match args.first().copied() {
        None => String::new(),
        Some(value) if is_missing(value) => String::new(),
        Some(value) => string_value(runtime, value, "пути запроса")?,
    };
    let state = HttpRequestState {
        path,
        body: None,
        headers: Vec::new(),
    };
    let id = runtime.heap.alloc(HeapObject::HttpRequest(Box::new(state)));
    Ok(Value::obj(id))
}

fn connection_state(runtime: &Runtime, id: ObjId) -> Result<HttpConnectionState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::HttpConnection(state) => Ok((**state).clone()),
        _ => Err(bsl("Ожидался объект HTTPСоединение".to_string())),
    }
}

fn request_state(runtime: &Runtime, id: ObjId) -> Result<HttpRequestState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::HttpRequest(state) => Ok((**state).clone()),
        _ => Err(bsl("Ожидался объект HTTPЗапрос".to_string())),
    }
}

fn response_state(runtime: &Runtime, id: ObjId) -> Result<HttpResponseState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::HttpResponse(state) => Ok(state.clone()),
        _ => Err(bsl("Ожидался объект HTTPОтвет".to_string())),
    }
}

fn update_connection(
    runtime: &mut Runtime,
    id: ObjId,
    state: HttpConnectionState,
) -> Result<(), RuntimeError> {
    match runtime.heap.get_mut(id)? {
        HeapObject::HttpConnection(slot) => {
            *slot = Box::new(state);
            Ok(())
        }
        _ => Err(bsl("Ожидался объект HTTPСоединение".to_string())),
    }
}

fn update_request(
    runtime: &mut Runtime,
    id: ObjId,
    state: HttpRequestState,
) -> Result<(), RuntimeError> {
    match runtime.heap.get_mut(id)? {
        HeapObject::HttpRequest(slot) => {
            *slot = Box::new(state);
            Ok(())
        }
        _ => Err(bsl("Ожидался объект HTTPЗапрос".to_string())),
    }
}

pub(crate) fn connection_member_get(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = connection_state(runtime, id)?;
    let value = match crate::ops::lower_name(name).as_str() {
        "порт" | "port" => Value::int(i64::from(state.port)),
        "сервер" | "host" => runtime.alloc_string(&state.host),
        "пользователь" | "user" => {
            runtime.alloc_string(state.user.as_deref().unwrap_or(""))
        }
        "пароль" | "password" => {
            runtime.alloc_string(state.password.as_deref().unwrap_or(""))
        }
        "прокси" | "proxy" => match &state.proxy {
            Some(proxy) => runtime.alloc_string(proxy),
            None => Value::undefined(),
        },
        "таймаут" | "timeout" => match state.timeout_seconds {
            Some(seconds) => Value::int(seconds as i64),
            None => Value::undefined(),
        },
        "разрешитьавтоматическоеперенаправление" | "allowautoredirect" => {
            Value::bool(state.allow_redirects)
        }
        "адрес" | "address" => runtime.alloc_string(&state.address),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

pub(crate) fn connection_member_set(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    let value = runtime.deref_value(value)?;
    let mut state = connection_state(runtime, id)?;
    match crate::ops::lower_name(name).as_str() {
        "порт" | "port" => {
            let port = ops::index_to_i64(&runtime.heap, value).map_err(|_| {
                bsl(format!(
                    "Недопустимый порт: {}",
                    ops::type_name(&runtime.heap, value)
                ))
            })?;
            if !(1..=65535).contains(&port) {
                return Err(bsl(format!("Некорректный порт: {port}")));
            }
            state.port = port as u16;
        }
        "сервер" | "host" => {
            state.host = string_value(runtime, value, "сервера")?;
        }
        "пользователь" | "user" => {
            state.user = Some(string_value(runtime, value, "пользователя")?);
        }
        "пароль" | "password" => {
            state.password = Some(string_value(runtime, value, "пароля")?);
        }
        "прокси" | "proxy" => {
            if is_missing(value) {
                state.proxy = None;
            } else {
                state.proxy = Some(string_value(runtime, value, "прокси")?);
            }
        }
        "таймаут" | "timeout" => {
            state.timeout_seconds = parse_timeout_value(runtime, value)?;
        }
        "разрешитьавтоматическоеперенаправление" | "allowautoredirect" =>
        {
            state.allow_redirects = ops::to_bool(&runtime.heap, value)?;
        }
        _ => return Err(RuntimeError::UnknownMember(name.to_string())),
    }
    update_connection(runtime, id, state)
}

pub(crate) fn is_connection_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "получить"
            | "get"
            | "записать"
            | "put"
            | "отправитьдляобработки"
            | "post"
            | "удалить"
            | "delete"
            | "изменить"
            | "patch"
            | "получитьзаголовки"
            | "head"
            | "вызватьhttpметод"
            | "callhttpmethod"
    )
}

fn expect_arg_count(
    name: &str,
    args: &[Value],
    min: usize,
    max: usize,
) -> Result<(), RuntimeError> {
    if args.len() < min {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > max {
        return Err(RuntimeError::TypeMismatch {
            expected: "ожидалось другое число аргументов",
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

fn response_object(runtime: &mut Runtime, data: HttpResponseData) -> Value {
    let id = runtime
        .heap
        .alloc(HeapObject::HttpResponse(HttpResponseState {
            status: data.status,
            headers: data.headers,
            body: data.body.into(),
        }));
    Value::obj(id)
}

const MAX_REDIRECTS: usize = 10;

fn resolve_redirect_url(base: &str, location: &str) -> Result<String, RuntimeError> {
    if location.contains("://") {
        return Ok(location.to_string());
    }
    let parsed = parse_url(base)?;
    if let Some(scheme_relative) = location.strip_prefix("//") {
        return Ok(format!("{}://{}", parsed.scheme, scheme_relative));
    }
    let host = host_for_authority(&parsed.host);
    let authority = if parsed.port_explicit {
        format!("{host}:{}", parsed.port)
    } else {
        host
    };
    if location.starts_with('/') {
        return Ok(format!("{}://{}{}", parsed.scheme, authority, location));
    }
    if location.starts_with('#') {
        let without_fragment = base.split('#').next().unwrap_or(base);
        return Ok(format!("{without_fragment}{location}"));
    }
    let path_without_query = parsed.path.split('?').next().unwrap_or("/");
    let directory_end = path_without_query
        .rfind('/')
        .map(|index| index + 1)
        .unwrap_or(0);
    let mut path = String::from(&path_without_query[..directory_end]);
    path.push_str(location);
    Ok(format!("{}://{}{}", parsed.scheme, authority, path))
}

fn combined_url(state: &HttpConnectionState, path: &str) -> String {
    if is_http_url(path) {
        return path.to_string();
    }
    let host = host_for_authority(&state.host);
    let mut url = String::with_capacity(state.scheme.len() + host.len() + 16 + path.len());
    url.push_str(&state.scheme);
    url.push_str("://");
    url.push_str(&host);
    url.push(':');
    url.push_str(&state.port.to_string());
    if path.is_empty() {
        url.push('/');
    } else if path.starts_with('/') {
        url.push_str(path);
    } else {
        url.push('/');
        url.push_str(path);
    }
    url
}

fn request_object_state(runtime: &Runtime, value: Value) -> Result<HttpRequestState, RuntimeError> {
    if value.tag() == ValueTag::Obj {
        if let Some(id) = value.as_obj() {
            if let Ok(HeapObject::HttpRequest(state)) = runtime.heap.get(id) {
                return Ok((**state).clone());
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "HTTPЗапрос",
        actual: ops::type_name(&runtime.heap, value),
    })
}

fn standard_http_method(name: &str) -> Option<&'static str> {
    Some(match name {
        "получить" | "get" => "GET",
        "записать" | "put" => "PUT",
        "отправитьдляобработки" | "post" => "POST",
        "удалить" | "delete" => "DELETE",
        "изменить" | "patch" => "PATCH",
        "получитьзаголовки" | "head" => "HEAD",
        _ => return None,
    })
}

pub(crate) fn call_connection_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let state = connection_state(runtime, id)?;
    if state
        .proxy
        .as_deref()
        .is_some_and(|proxy| !proxy.trim().is_empty())
    {
        return Err(bsl("Прокси не поддерживается в HTTP-клиенте".to_string()));
    }
    let lower = crate::ops::lower_name(name);
    let (method, request_data) = if let Some(method) = standard_http_method(lower.as_ref()) {
        expect_arg_count(name, &args, 1, 1)?;
        (method.to_string(), request_object_state(runtime, args[0])?)
    } else if matches!(lower.as_str(), "вызватьhttpметод" | "callhttpmethod") {
        expect_arg_count(name, &args, 2, 2)?;
        let method = string_value(runtime, args[0], "HTTP-метода")?;
        (
            method.to_ascii_uppercase(),
            request_object_state(runtime, args[1])?,
        )
    } else {
        return Err(RuntimeError::UnknownMethod(name.to_string()));
    };
    let mut headers = request_data.headers.clone();
    if let Some(user) = state.user.as_deref() {
        validate_credential(user, "имени пользователя")?;
    }
    if let Some(password) = state.password.as_deref() {
        validate_credential(password, "пароле")?;
    }
    if let Some(user) = state.user.as_deref() {
        if !user.is_empty() {
            let password = state.password.as_deref().unwrap_or("");
            let credentials = format!("{user}:{password}");
            headers.push((
                "Authorization".to_string(),
                format!(
                    "Basic {}",
                    crate::encoding::base64_encode(credentials.as_bytes())
                ),
            ));
        }
    }
    let has_body = !matches!(method.as_str(), "GET" | "HEAD");
    let body: Option<Vec<u8>> = if has_body {
        request_data
            .body
            .as_ref()
            .map(|stream| stream.inner.borrow().data.clone())
    } else {
        None
    };
    let mut url = combined_url(&state, &request_data.path);
    let timeout = state.timeout_seconds.map(Duration::from_secs);
    let mut current_method = method;
    let mut current_headers = headers;
    let mut current_body = body;
    let mut redirects = 0usize;
    let mut data = loop {
        let data = request(
            &url,
            &current_method,
            &current_headers,
            current_body.as_deref(),
            timeout,
        )?;
        if !state.allow_redirects || !matches!(data.status, 301 | 302 | 303 | 307 | 308) {
            break data;
        }
        let Some(location) = header_value(&data.headers, "location").map(str::trim) else {
            break data;
        };
        if location.is_empty() {
            break data;
        }
        redirects += 1;
        if redirects > MAX_REDIRECTS {
            return Err(bsl("Превышено количество перенаправлений HTTP".to_string()));
        }
        let next_url = resolve_redirect_url(&url, location)?;
        let next_parsed = parse_url(&next_url)?;
        if next_parsed.scheme == "https" {
            return Err(bsl(HTTPS_ERROR));
        }
        let same_origin = parse_url(&url)
            .map(|current| {
                current.scheme == next_parsed.scheme
                    && current.host.eq_ignore_ascii_case(&next_parsed.host)
                    && current.port == next_parsed.port
            })
            .unwrap_or(false);
        if !same_origin {
            current_headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
        }
        if data.status == 303
            || (matches!(data.status, 301 | 302)
                && current_method != "GET"
                && current_method != "HEAD")
        {
            current_method = "GET".to_string();
            current_body = None;
            current_headers.retain(|(name, _)| {
                !name.eq_ignore_ascii_case("content-length")
                    && !name.eq_ignore_ascii_case("content-type")
                    && !name.eq_ignore_ascii_case("transfer-encoding")
            });
        }
        url = next_url;
    };
    if current_method != "HEAD"
        && header_value(&data.headers, "content-encoding")
            .map(|value| value.to_ascii_lowercase().contains("gzip"))
            .unwrap_or(false)
    {
        data.body = crate::gzip::decompress_gzip(&data.body)?;
    }
    Ok(response_object(runtime, data))
}

pub(crate) fn request_member_get(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = request_state(runtime, id)?;
    let value = match crate::ops::lower_name(name).as_str() {
        "адресресурса" | "resourceaddress" => runtime.alloc_string(&state.path),
        "заголовки" | "headers" => {
            let entries: Vec<(Value, Value)> = state
                .headers
                .iter()
                .map(|(key, value)| {
                    let key = runtime.alloc_string(key);
                    let value = runtime.alloc_string(value);
                    (key, value)
                })
                .collect();
            let state = crate::collections::build_map_state(&runtime.heap, entries)?;
            let map_id = runtime.heap.alloc(HeapObject::Map(Box::new(state)));
            Value::obj(map_id)
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

pub(crate) fn request_member_set(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    let value = runtime.deref_value(value)?;
    let mut state = request_state(runtime, id)?;
    match crate::ops::lower_name(name).as_str() {
        "адресресурса" | "resourceaddress" => {
            state.path = string_value(runtime, value, "адреса ресурса")?;
        }
        _ => return Err(RuntimeError::UnknownMember(name.to_string())),
    }
    update_request(runtime, id, state)
}

pub(crate) fn is_request_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "установитьтелоизстроки"
            | "setbodyfromstring"
            | "установитьтелоиздвоичныхданных"
            | "setbodyfrombinarydata"
            | "получитьтелокакстроку"
            | "getbodyasstring"
            | "получитьтелокакдвоичныеданные"
            | "getbodyasbinarydata"
            | "получитьимяфайлатела"
            | "getbodyfilename"
            | "получитьтелокакпоток"
            | "getbodyasstream"
            | "закрыть"
            | "close"
    )
}

fn request_body_binary(runtime: &mut Runtime, bytes: &[u8]) -> Value {
    let id = runtime.heap.alloc(HeapObject::BinaryData(BinaryDataState {
        data: bytes.to_vec(),
    }));
    Value::obj(id)
}

fn body_memory_stream(bytes: Vec<u8>, writable: bool) -> MemoryStreamState {
    MemoryStreamState {
        inner: std::rc::Rc::new(std::cell::RefCell::new(MemoryStreamInner {
            data: bytes,
            pos: 0,
            closed: false,
        })),
        writable,
    }
}

pub(crate) fn call_request_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let mut state = request_state(runtime, id)?;
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "установитьтелоизстроки" | "setbodyfromstring" => {
            expect_arg_count(name, &args, 1, 3)?;
            let text = string_value(runtime, args[0], "тела запроса")?;
            let encoding = crate::streams::optional_text_encoding(runtime, args.get(1).copied())?;
            let add_bom = crate::streams::parse_bom_flag(runtime, args.get(2).copied())?;
            state.body = Some(body_memory_stream(
                crate::streams::string_to_binary_bytes(&text, encoding, add_bom),
                true,
            ));
            update_request(runtime, id, state)?;
            Ok(Value::undefined())
        }
        "установитьтелоиздвоичныхданных" | "setbodyfrombinarydata" => {
            expect_arg_count(name, &args, 1, 1)?;
            match args[0]
                .as_obj()
                .and_then(|obj| match runtime.heap.get(obj) {
                    Ok(HeapObject::BinaryData(data)) => Some(data.data.clone()),
                    _ => None,
                }) {
                Some(data) => {
                    state.body = Some(body_memory_stream(data, true));
                    update_request(runtime, id, state)?;
                    Ok(Value::undefined())
                }
                None => Err(RuntimeError::TypeMismatch {
                    expected: "ДвоичныеДанные",
                    actual: ops::type_name(&runtime.heap, args[0]),
                }),
            }
        }
        "получитьтелокакстроку" | "getbodyasstring" => {
            expect_arg_count(name, &args, 0, 0)?;
            match &state.body {
                Some(stream) => {
                    let inner = stream.inner.borrow();
                    let text = crate::streams::binary_bytes_to_string(&inner.data, None);
                    Ok(runtime.alloc_string(&text))
                }
                None => Ok(Value::undefined()),
            }
        }
        "получитьтелокакдвоичныеданные" | "getbodyasbinarydata" => {
            expect_arg_count(name, &args, 0, 0)?;
            match &state.body {
                Some(stream) => {
                    let data = stream.inner.borrow().data.clone();
                    Ok(request_body_binary(runtime, &data))
                }
                None => Ok(Value::undefined()),
            }
        }
        "получитьимяфайлатела" | "getbodyfilename" => {
            expect_arg_count(name, &args, 0, 0)?;
            Ok(Value::undefined())
        }
        "получитьтелокакпоток" | "getbodyasstream" => {
            expect_arg_count(name, &args, 0, 1)?;
            if state.body.is_none() {
                state.body = Some(body_memory_stream(Vec::new(), true));
                update_request(runtime, id, state.clone())?;
            }
            let stream = state
                .body
                .as_ref()
                .cloned()
                .unwrap_or_else(|| body_memory_stream(Vec::new(), true));
            let ordinal = runtime.heap.alloc(HeapObject::MemoryStream(stream));
            Ok(Value::obj(ordinal))
        }
        "закрыть" | "close" => {
            expect_arg_count(name, &args, 0, 0)?;
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn response_member_get(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = response_state(runtime, id)?;
    let value = match crate::ops::lower_name(name).as_str() {
        "кодсостояния" | "statuscode" => Value::int(state.status),
        "заголовки" | "headers" => {
            let entries: Vec<(Value, Value)> = state
                .headers
                .iter()
                .map(|(key, value)| {
                    let key = runtime.alloc_string(key);
                    let value = runtime.alloc_string(value);
                    (key, value)
                })
                .collect();
            let state = crate::collections::build_map_state(&runtime.heap, entries)?;
            let map_id = runtime.heap.alloc(HeapObject::Map(Box::new(state)));
            Value::obj(map_id)
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

pub(crate) fn is_response_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "получитьтелокакстроку"
            | "getbodyasstring"
            | "получитьтелокакдвоичныеданные"
            | "getbodyasbinarydata"
            | "получитьтелокакпоток"
            | "getbodyasstream"
            | "получитьимяфайлатела"
            | "getbodyfilename"
            | "закрыть"
            | "close"
    )
}

pub(crate) fn call_response_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let state = response_state(runtime, id)?;
    match crate::ops::lower_name(name).as_str() {
        "получитьтелокакстроку" | "getbodyasstring" => {
            expect_arg_count(name, &args, 0, 0)?;
            let text = crate::streams::binary_bytes_to_string(&state.body, None);
            Ok(runtime.alloc_string(&text))
        }
        "получитьтелокакдвоичныеданные" | "getbodyasbinarydata" => {
            expect_arg_count(name, &args, 0, 0)?;
            Ok(request_body_binary(runtime, &state.body))
        }
        "получитьтелокакпоток" | "getbodyasstream" => {
            expect_arg_count(name, &args, 0, 1)?;
            let stream = body_memory_stream(state.body.to_vec(), false);
            let ordinal = runtime.heap.alloc(HeapObject::MemoryStream(stream));
            Ok(Value::obj(ordinal))
        }
        "получитьимяфайлатела" | "getbodyfilename" => {
            expect_arg_count(name, &args, 0, 0)?;
            Ok(Value::undefined())
        }
        "закрыть" | "close" => {
            expect_arg_count(name, &args, 0, 0)?;
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn parse_with_limits(
        response: &[u8],
        limits: &ResponseLimits,
    ) -> Result<HttpResponseData, RuntimeError> {
        let mut reader = Cursor::new(response);
        read_response(&mut reader, false, limits, &ResponseClock::for_tests())
    }

    #[test]
    fn read_response_enforces_body_limits() {
        let limits = ResponseLimits {
            max_body: 8,
            ..ResponseLimits::default()
        };

        let content_length = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n123456789";
        let error = parse_with_limits(content_length, &limits).expect_err("content-length cap");
        assert!(error.to_string().contains("Превышен"), "{error}");

        let read_to_eof = b"HTTP/1.1 200 OK\r\n\r\n123456789";
        let error = parse_with_limits(read_to_eof, &limits).expect_err("read-to-end cap");
        assert!(error.to_string().contains("Превышен"), "{error}");

        let chunked_total = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n12345\r\n4\r\n6789\r\n0\r\n\r\n";
        let chunk_limits = ResponseLimits {
            max_body: 8,
            max_chunk_size: 8,
            ..ResponseLimits::default()
        };
        let error = parse_with_limits(chunked_total, &chunk_limits).expect_err("chunk total cap");
        assert!(error.to_string().contains("Превышен"), "{error}");

        let chunk_size =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\n123456789\r\n0\r\n\r\n";
        let chunk_limits = ResponseLimits {
            max_chunk_size: 8,
            ..ResponseLimits::default()
        };
        let error = parse_with_limits(chunk_size, &chunk_limits).expect_err("chunk size cap");
        assert!(error.to_string().contains("Превышен"), "{error}");
    }

    #[test]
    fn read_response_enforces_line_and_header_limits() {
        let status_limit = ResponseLimits {
            max_status_line: 8,
            ..ResponseLimits::default()
        };
        let error = parse_with_limits(b"HTTP/1.1 200 OK\r\n\r\n", &status_limit)
            .expect_err("status line cap");
        assert!(error.to_string().contains("Превышен"), "{error}");

        let header_line_limit = ResponseLimits {
            max_header_line: 8,
            ..ResponseLimits::default()
        };
        let error = parse_with_limits(
            b"HTTP/1.1 200 OK\r\nX-Long: value\r\n\r\n",
            &header_line_limit,
        )
        .expect_err("header line cap");
        assert!(error.to_string().contains("Превышен"), "{error}");

        let header_count_limit = ResponseLimits {
            max_header_count: 1,
            ..ResponseLimits::default()
        };
        let error = parse_with_limits(
            b"HTTP/1.1 200 OK\r\nA: 1\r\nB: 2\r\n\r\n",
            &header_count_limit,
        )
        .expect_err("header count cap");
        assert!(error.to_string().contains("Слишком много"), "{error}");

        let header_total_limit = ResponseLimits {
            max_header_total: 10,
            ..ResponseLimits::default()
        };
        let error = parse_with_limits(
            b"HTTP/1.1 200 OK\r\nA: 12345678\r\n\r\n",
            &header_total_limit,
        )
        .expect_err("header total cap");
        assert!(error.to_string().contains("Превышен"), "{error}");
    }
}
