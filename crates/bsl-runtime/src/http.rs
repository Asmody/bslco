//! Minimal std-only HTTP/1.1 client and HTTP context objects.
//!
//! Only `http://` requests are implemented over `std::net::TcpStream`.
//! `https://` URLs are parsed but requests return a deterministic BSL error
//! because TLS is not implemented. The client sends `Connection: close`,
//! supports `Content-Length`, chunked transfer encoding and read-to-EOF
//! bodies, and applies connect/read/write timeouts.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::error::RuntimeError;
use crate::filesystem;
use crate::heap::{
    BinaryDataState, HeapObject, HttpConnectionState, HttpRequestState, HttpResponseState,
    MemoryStreamInner, MemoryStreamState,
};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};

/// Default HTTP timeout used when no timeout was configured.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const HTTPS_ERROR: &str = "Протокол HTTPS не поддерживается: TLS недоступен";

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

fn bsl(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(message.into())
}

/// Returns whether a BSL string looks like an `http://` or `https://` URL.
pub fn is_http_url(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn host_for_authority(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

fn parse_port(text: &str, raw: &str) -> Result<u16, RuntimeError> {
    let port = text
        .parse::<u16>()
        .map_err(|_| bsl(format!("Некорректный порт в URL: '{raw}'")))?;
    if port == 0 {
        return Err(bsl(format!("Некорректный порт в URL: '{raw}'")));
    }
    Ok(port)
}

/// Parses an absolute `http://` or `https://` URL.
pub fn parse_url(raw: &str) -> Result<ParsedUrl, RuntimeError> {
    let text = raw.trim();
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
        let host = after_bracket[..close].to_string();
        let remainder = &after_bracket[close + 1..];
        if let Some(port_text) = remainder.strip_prefix(':') {
            (host, parse_port(port_text, raw)?, true)
        } else if remainder.is_empty() {
            (host, default_port, false)
        } else {
            return Err(bsl(format!("Некорректный URL: '{raw}'")));
        }
    } else if let Some((host_part, port_part)) = authority.rsplit_once(':') {
        if !port_part.is_empty() && port_part.chars().all(|character| character.is_ascii_digit()) {
            (
                host_part.to_string(),
                parse_port(port_part, raw)?,
                true,
            )
        } else {
            (authority.to_string(), default_port, false)
        }
    } else {
        (authority.to_string(), default_port, false)
    };
    if host.is_empty() {
        return Err(bsl(format!("Не указан хост в URL: '{raw}'")));
    }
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

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// Performs one HTTP request against a URL.
pub fn request(
    url: &str,
    method: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout: Option<Duration>,
) -> Result<HttpResponseData, RuntimeError> {
    let parsed = parse_url(url)?;
    if parsed.scheme == "https" {
        return Err(bsl(HTTPS_ERROR));
    }
    let effective_timeout = timeout_or_default(timeout);
    let addresses: Vec<SocketAddr> = (parsed.host.as_str(), parsed.port)
        .to_socket_addrs()
        .map_err(|error| {
            bsl(format!(
                "Не удалось разрешить хост '{}': {error}",
                parsed.host
            ))
        })?
        .collect();
    if addresses.is_empty() {
        return Err(bsl(format!(
            "Не удалось разрешить хост '{}'",
            parsed.host
        )));
    }
    let mut last_connect_error = None;
    let mut stream = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, effective_timeout) {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(error) => last_connect_error = Some(error),
        }
    }
    let mut stream = stream.ok_or_else(|| {
        let timed_out = last_connect_error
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

    let method = method.trim();
    if method.is_empty() {
        return Err(bsl("Пустой HTTP-метод".to_string()));
    }
    let target = if parsed.path.is_empty() {
        "/"
    } else {
        parsed.path.as_str()
    };
    let default_port = if parsed.scheme == "https" { 443 } else { 80 };
    let host = host_for_authority(&parsed.host);
    let host_header = if parsed.port_explicit || parsed.port != default_port {
        format!("{host}:{}", parsed.port)
    } else {
        host
    };
    let mut head = format!(
        "{method} {target} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\nAccept-Encoding: identity\r\n"
    );
    for (name, value) in headers {
        if !name.is_empty() {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    if let Some(body) = body {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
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

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    let bytes_read = reader
        .read_line(&mut status_line)
        .map_err(|error| io_error("чтение строки состояния", error))?;
    if bytes_read == 0 {
        return Err(bsl("Пустой ответ HTTP-сервера".to_string()));
    }
    let status_line = status_line.trim_end_matches(['\r', '\n']);
    let mut parts = status_line.split_whitespace();
    let version = parts.next().unwrap_or("");
    if !version.to_ascii_uppercase().starts_with("HTTP/") {
        return Err(bsl(format!(
            "Некорректная строка состояния HTTP: '{status_line}'"
        )));
    }
    let status_text = parts.next().unwrap_or("");
    let status = status_text
        .parse::<u16>()
        .map_err(|_| bsl(format!("Некорректный статус HTTP: '{status_line}'")))?;

    let mut response_headers = Vec::new();
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|error| io_error("чтение заголовков", error))?;
        if read == 0 {
            break;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            response_headers.push((name.trim().to_string(), value.trim().to_string()));
        }
    }

    let mut response_body = Vec::new();
    let is_head = method.eq_ignore_ascii_case("HEAD");
    let is_chunked = header_value(&response_headers, "transfer-encoding")
        .map(|value| value.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false);
    let content_length = header_value(&response_headers, "content-length")
        .and_then(|value| value.trim().parse::<usize>().ok());
    if !is_head {
        if is_chunked {
            loop {
                let mut size_line = String::new();
                let read = reader
                    .read_line(&mut size_line)
                    .map_err(|error| io_error("чтение chunked-ответа", error))?;
                if read == 0 {
                    break;
                }
                let size_text = size_line
                    .trim()
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim();
                let size = usize::from_str_radix(size_text, 16)
                    .map_err(|_| bsl("Некорректный chunked-ответ HTTP".to_string()))?;
                if size == 0 {
                    loop {
                        let mut trailer = String::new();
                        let read = reader
                            .read_line(&mut trailer)
                            .map_err(|error| io_error("чтение chunked-заголовков", error))?;
                        if read == 0 || trailer.trim().is_empty() {
                            break;
                        }
                    }
                    break;
                }
                let mut chunk = vec![0u8; size];
                reader
                    .read_exact(&mut chunk)
                    .map_err(|error| io_error("чтение chunked-тела", error))?;
                response_body.extend_from_slice(&chunk);
                let mut crlf = String::new();
                reader
                    .read_line(&mut crlf)
                    .map_err(|error| io_error("чтение chunked-разделителя", error))?;
            }
        } else if let Some(length) = content_length {
            let mut body = vec![0u8; length];
            reader
                .read_exact(&mut body)
                .map_err(|error| io_error("чтение тела ответа", error))?;
            response_body = body;
        } else {
            reader
                .read_to_end(&mut response_body)
                .map_err(|error| io_error("чтение тела ответа", error))?;
        }
    }

    Ok(HttpResponseData {
        status: i64::from(status),
        headers: response_headers,
        body: response_body,
    })
}

/// Copies an HTTP(S) URL into a local file.
pub fn copy_url_to_file(
    url: &str,
    destination: &str,
    timeout: Option<Duration>,
) -> Result<(), RuntimeError> {
    let response = request(url, "GET", &[], None, timeout)?;
    if !(200..=299).contains(&response.status) {
        return Err(bsl(format!(
            "Ошибка копирования по HTTP: статус {}",
            response.status
        )));
    }
    filesystem::write_binary_file(destination, &response.body)
}

/// Moves an HTTP(S) URL into a local file: GET to the destination, then DELETE
/// the source URL. A non-2xx DELETE status raises a BSL error that names the
/// status and leaves the downloaded destination in place.
pub fn move_url_to_file(
    url: &str,
    destination: &str,
    timeout: Option<Duration>,
) -> Result<(), RuntimeError> {
    let response = request(url, "GET", &[], None, timeout)?;
    if !(200..=299).contains(&response.status) {
        return Err(bsl(format!(
            "Ошибка перемещения по HTTP: статус {}",
            response.status
        )));
    }
    filesystem::write_binary_file(destination, &response.body)?;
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

fn is_missing(value: Value) -> bool {
    matches!(
        value.tag(),
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
    )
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
    let proxy = optional_string_arg(runtime, args.get(4), "прокси")?;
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
    let id = runtime.heap.alloc(HeapObject::HttpConnection(state));
    Ok(Value::obj(id))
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
    let id = runtime.heap.alloc(HeapObject::HttpRequest(state));
    Ok(Value::obj(id))
}

fn connection_state(runtime: &Runtime, id: ObjId) -> Result<HttpConnectionState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::HttpConnection(state) => Ok(state.clone()),
        _ => Err(bsl("Ожидался объект HTTPСоединение".to_string())),
    }
}

fn request_state(runtime: &Runtime, id: ObjId) -> Result<HttpRequestState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::HttpRequest(state) => Ok(state.clone()),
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
            *slot = state;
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
            *slot = state;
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
    let value = match name.to_lowercase().as_str() {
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
    match name.to_lowercase().as_str() {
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
        "разрешитьавтоматическоеперенаправление" | "allowautoredirect" => {
            state.allow_redirects = ops::to_bool(&runtime.heap, value)?;
        }
        _ => return Err(RuntimeError::UnknownMember(name.to_string())),
    }
    update_connection(runtime, id, state)
}

pub(crate) fn is_connection_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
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
    let id = runtime.heap.alloc(HeapObject::HttpResponse(HttpResponseState {
        status: data.status,
        headers: data.headers,
        body: data.body,
    }));
    Value::obj(id)
}

fn combined_url(state: &HttpConnectionState, path: &str) -> String {
    if is_http_url(path) {
        return path.to_string();
    }
    let path = if path.is_empty() {
        "/".to_string()
    } else if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    let host = host_for_authority(&state.host);
    format!("{}://{}:{}{}", state.scheme, host, state.port, path)
}

fn request_object_state(runtime: &Runtime, value: Value) -> Result<HttpRequestState, RuntimeError> {
    if value.tag() == ValueTag::Obj {
        if let Some(id) = value.as_obj() {
            if let Ok(HeapObject::HttpRequest(state)) = runtime.heap.get(id) {
                return Ok(state.clone());
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "HTTPЗапрос",
        actual: ops::type_name(&runtime.heap, value),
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
    let lower = name.to_lowercase();
    let (method, request_data) = match lower.as_str() {
        "получить" | "get" => {
            expect_arg_count(name, &args, 1, 1)?;
            ("GET".to_string(), request_object_state(runtime, args[0])?)
        }
        "записать" | "put" => {
            expect_arg_count(name, &args, 1, 1)?;
            ("PUT".to_string(), request_object_state(runtime, args[0])?)
        }
        "отправитьдляобработки" | "post" => {
            expect_arg_count(name, &args, 1, 1)?;
            ("POST".to_string(), request_object_state(runtime, args[0])?)
        }
        "удалить" | "delete" => {
            expect_arg_count(name, &args, 1, 1)?;
            ("DELETE".to_string(), request_object_state(runtime, args[0])?)
        }
        "изменить" | "patch" => {
            expect_arg_count(name, &args, 1, 1)?;
            ("PATCH".to_string(), request_object_state(runtime, args[0])?)
        }
        "получитьзаголовки" | "head" => {
            expect_arg_count(name, &args, 1, 1)?;
            ("HEAD".to_string(), request_object_state(runtime, args[0])?)
        }
        "вызватьhttpметод" | "callhttpmethod" => {
            expect_arg_count(name, &args, 2, 2)?;
            let method = string_value(runtime, args[0], "HTTP-метода")?;
            (method.to_ascii_uppercase(), request_object_state(runtime, args[1])?)
        }
        _ => return Err(RuntimeError::UnknownMethod(name.to_string())),
    };
    let mut headers = request_data.headers.clone();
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
    let body = if has_body {
        request_data.body.as_deref()
    } else {
        None
    };
    let url = combined_url(&state, &request_data.path);
    let timeout = state.timeout_seconds.map(Duration::from_secs);
    let data = request(&url, &method, &headers, body, timeout)?;
    Ok(response_object(runtime, data))
}

pub(crate) fn request_member_get(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = request_state(runtime, id)?;
    let value = match name.to_lowercase().as_str() {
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
            let map_id = runtime.heap.alloc(HeapObject::Map(entries));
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
    match name.to_lowercase().as_str() {
        "адресресурса" | "resourceaddress" => {
            state.path = string_value(runtime, value, "адреса ресурса")?;
        }
        _ => return Err(RuntimeError::UnknownMember(name.to_string())),
    }
    update_request(runtime, id, state)
}

pub(crate) fn is_request_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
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
    let id = runtime
        .heap
        .alloc(HeapObject::BinaryData(BinaryDataState {
            data: bytes.to_vec(),
        }));
    Value::obj(id)
}

fn request_body_stream(runtime: &mut Runtime, bytes: &[u8]) -> Value {
    let state = MemoryStreamState {
        inner: std::rc::Rc::new(std::cell::RefCell::new(MemoryStreamInner {
            data: bytes.to_vec(),
            pos: 0,
            closed: false,
        })),
        writable: true,
    };
    let id = runtime.heap.alloc(HeapObject::MemoryStream(state));
    Value::obj(id)
}

pub(crate) fn call_request_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    let mut state = request_state(runtime, id)?;
    let lower = name.to_lowercase();
    match lower.as_str() {
        "установитьтелоизстроки" | "setbodyfromstring" => {
            expect_arg_count(name, &args, 1, 3)?;
            let text = string_value(runtime, args[0], "тела запроса")?;
            let encoding = crate::streams::optional_text_encoding(runtime, args.get(1).copied())?;
            let add_bom = crate::streams::parse_bom_flag(runtime, args.get(2).copied())?;
            state.body = Some(crate::streams::string_to_binary_bytes(
                &text, encoding, add_bom,
            ));
            update_request(runtime, id, state)?;
            Ok(Value::undefined())
        }
        "установитьтелоиздвоичныхданных" | "setbodyfrombinarydata" => {
            expect_arg_count(name, &args, 1, 1)?;
            match args[0].as_obj().and_then(|obj| match runtime.heap.get(obj) {
                Ok(HeapObject::BinaryData(data)) => Some(data.data.clone()),
                _ => None,
            }) {
                Some(data) => {
                    state.body = Some(data);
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
                Some(bytes) => {
                    let text = crate::streams::binary_bytes_to_string(bytes, None);
                    Ok(runtime.alloc_string(&text))
                }
                None => Ok(Value::undefined()),
            }
        }
        "получитьтелокакдвоичныеданные" | "getbodyasbinarydata" => {
            expect_arg_count(name, &args, 0, 0)?;
            match &state.body {
                Some(bytes) => Ok(request_body_binary(runtime, bytes)),
                None => Ok(Value::undefined()),
            }
        }
        "получитьимяфайлатела" | "getbodyfilename" => {
            expect_arg_count(name, &args, 0, 0)?;
            Ok(Value::undefined())
        }
        "получитьтелокакпоток" | "getbodyasstream" => {
            expect_arg_count(name, &args, 0, 1)?;
            let bytes = state.body.clone().unwrap_or_default();
            if state.body.is_none() {
                state.body = Some(Vec::new());
                update_request(runtime, id, state)?;
            }
            Ok(request_body_stream(runtime, &bytes))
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
    let value = match name.to_lowercase().as_str() {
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
            let map_id = runtime.heap.alloc(HeapObject::Map(entries));
            Value::obj(map_id)
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

pub(crate) fn is_response_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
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
    match name.to_lowercase().as_str() {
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
            Ok(request_body_stream(runtime, &state.body))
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
