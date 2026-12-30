use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsl_runtime::http::{parse_url, request};
use bsl_runtime::{Runtime, RuntimeError, Value};

struct OneShotServer {
    addr: SocketAddr,
    handle: Option<JoinHandle<()>>,
}

impl OneShotServer {
    fn start(response: Vec<u8>) -> (Self, Arc<Mutex<Vec<Vec<u8>>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind one-shot server");
        let addr = listener.local_addr().expect("local addr");
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_thread = Arc::clone(&captured);
        let handle = thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        request.extend_from_slice(&buffer[..read]);
                        if request.windows(4).any(|window| window == b"\r\n\r\n") {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            captured_thread.lock().unwrap().push(request);
            let _ = stream.write_all(&response);
            let _ = stream.flush();
        });
        (
            Self {
                addr,
                handle: Some(handle),
            },
            captured,
        )
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for OneShotServer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn expect_bsl_error(result: Result<Value, RuntimeError>, label: &str) {
    match result {
        Err(RuntimeError::Bsl(_)) => {}
        other => panic!("{label}: expected BSL error, got {other:?}"),
    }
}

#[test]
fn parse_url_rejects_malformed_hosts_ports_and_controls() {
    let bad_urls = [
        "http://host\r\n/path",
        "http://host\n/path",
        "http://host\0/path",
        "http://ho st/path",
        "http://host /path",
        "http://host/pa th",
        "http://host/pa\tth",
        "http://host/pa\r\nth",
        "http://host:abc/path",
        "http://host:/path",
        "http://host:0/path",
        "http://host:65536/path",
        "http://host:999999999999999999999/path",
        "http://host:+80/path",
        "http://:80/path",
        "http:///path",
        "http://::1/path",
        "http://2001:db8::1/path",
        "http://host:80:90/path",
        "http://[::1/path",
        "http://[not-ipv6]/path",
        "http://[::1]junk/path",
        "http://[::1]:/path",
        "http://[::1]:0/path",
        "ftp://host/path",
    ];
    for bad in bad_urls {
        assert!(parse_url(bad).is_err(), "URL must be rejected: {bad:?}");
    }

    let ipv6 = parse_url("http://[::1]:8080/x").expect("bracketed IPv6 with port");
    assert_eq!(ipv6.host, "::1");
    assert_eq!(ipv6.port, 8080);
    assert_eq!(ipv6.path, "/x");
    let ipv6_default = parse_url("http://[::1]/x").expect("bracketed IPv6 default port");
    assert_eq!(ipv6_default.host, "::1");
    assert_eq!(ipv6_default.port, 80);
    let named = parse_url("http://host:8080/x").expect("named host with port");
    assert_eq!(named.host, "host");
    assert_eq!(named.port, 8080);
}

#[test]
fn request_rejects_injection_in_url_method_and_headers_before_network() {
    let timeout = Some(Duration::from_millis(100));

    for method in ["", "GET\r\nX: y", "GET /", "GE(T)", "GET\0", "GET\t"] {
        let error = request("http://127.0.0.1:1/", method, &[], None, timeout)
            .expect_err("invalid method must fail");
        let message = error.to_string();
        assert!(
            message.contains("HTTP-метод"),
            "method {method:?} error: {message}"
        );
    }

    let bad_headers: &[(&str, &str)] = &[
        ("X-Test\r\nInjected", "ok"),
        ("X-Test", "ok\r\nInjected: yes"),
        ("X Test", "ok"),
        ("", "ok"),
        ("X-Test", "a\0b"),
        ("X-Test", "a\tb"),
    ];
    for (name, value) in bad_headers {
        let headers = [(name.to_string(), value.to_string())];
        let error = request("http://127.0.0.1:1/", "GET", &headers, None, timeout)
            .expect_err("invalid header must fail");
        let message = error.to_string();
        assert!(
            message.contains("заголовк"),
            "header {name:?}/{value:?} error: {message}"
        );
    }

    for url in ["http://127.0.0.1:1/pa\nth", "http://127.0.0.1:1/pa th"] {
        let error =
            request(url, "GET", &[], None, timeout).expect_err("invalid URL path must fail");
        assert!(
            !error.to_string().contains("подключ"),
            "invalid URL {url:?} must fail validation: {error}"
        );
    }
}

#[test]
fn request_rejects_invalid_credentials_and_custom_method() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let address = s(&mut rt, "http://127.0.0.1:1");
    let bad_user = s(&mut rt, "user\r\nX-Injected: yes");
    let connection = rt
        .new_object("HTTPСоединение", &[address, Value::omitted(), bad_user])
        .expect("connection with bad user");
    let path = s(&mut rt, "/");
    let request_object = rt
        .new_object("HTTPЗапрос", &[path])
        .expect("request object");
    let error = rt
        .call_method(connection, "Получить", &[request_object])
        .expect_err("bad user must be rejected");
    assert!(error.to_string().contains("пользовател"), "error: {error}");

    let address = s(&mut rt, "http://127.0.0.1:1");
    let user = s(&mut rt, "user");
    let bad_password = s(&mut rt, "pass\0word");
    let connection = rt
        .new_object(
            "HTTPСоединение",
            &[address, Value::omitted(), user, bad_password],
        )
        .expect("connection with bad password");
    let path = s(&mut rt, "/");
    let request_object = rt
        .new_object("HTTPЗапрос", &[path])
        .expect("request object");
    let error = rt
        .call_method(connection, "Получить", &[request_object])
        .expect_err("bad password must be rejected");
    assert!(error.to_string().contains("парол"), "error: {error}");

    let address = s(&mut rt, "http://127.0.0.1:1");
    let connection = rt
        .new_object("HTTPСоединение", &[address])
        .expect("plain connection");
    let path = s(&mut rt, "/");
    let request_object = rt
        .new_object("HTTPЗапрос", &[path])
        .expect("request object");
    let bad_method = s(&mut rt, "BAD METHOD");
    expect_bsl_error(
        rt.call_method(
            connection,
            "ВызватьHTTPМетод",
            &[bad_method, request_object],
        ),
        "invalid custom method",
    );

    let (server, captured) = OneShotServer::start(
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec(),
    );
    let url = s(&mut rt, &server.url());
    let connection = rt
        .new_object("HTTPСоединение", &[url])
        .expect("server connection");
    let path = s(&mut rt, "/custom?x=1");
    let request_object = rt
        .new_object("HTTPЗапрос", &[path])
        .expect("request object");
    let method = s(&mut rt, "OPTIONS");
    let response = rt
        .call_method(connection, "ВызватьHTTPМетод", &[method, request_object])
        .expect("valid custom method");
    let status = rt.member_get(response, "КодСостояния").unwrap();
    assert_eq!(status.as_int(), Some(200));
    let captured = captured.lock().unwrap();
    let raw = String::from_utf8_lossy(captured.first().expect("captured request"));
    assert!(
        raw.starts_with("OPTIONS /custom?x=1 HTTP/1.1\r\n"),
        "raw request: {raw:?}"
    );
}

#[test]
fn http_truncated_responses_are_bsl_errors() {
    let responses: &[(&str, &[u8])] = &[
        ("empty response", b""),
        ("partial status line", b"HTTP/1.1 200 OK"),
        (
            "truncated headers",
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n",
        ),
        (
            "headers without terminator",
            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n",
        ),
        (
            "truncated content-length body",
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc",
        ),
        (
            "chunked eof before size",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
        ),
        (
            "chunked eof before terminal zero",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n",
        ),
        (
            "chunked eof in body",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhe",
        ),
        (
            "chunked missing crlf after data",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello",
        ),
        (
            "chunked bad crlf after data",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhelloX\r\n0\r\n\r\n",
        ),
        (
            "chunked premature eof before terminal crlf",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n",
        ),
    ];

    for (label, response) in responses {
        let (server, _captured) = OneShotServer::start(response.to_vec());
        let result = request(
            &server.url(),
            "GET",
            &[],
            None,
            Some(Duration::from_secs(2)),
        );
        match result {
            Err(RuntimeError::Bsl(_)) => {}
            other => panic!("{label}: expected BSL error, got {other:?}"),
        }
    }
}

#[test]
fn http_valid_chunked_and_content_length_responses_work() {
    let (server, _captured) = OneShotServer::start(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nX-Test: yes\r\n\r\n4;ext=1\r\nWiki\r\n5\r\npedia\r\n0\r\nX-Trailer: t\r\n\r\n"
            .to_vec(),
    );
    let response = request(
        &server.url(),
        "GET",
        &[],
        None,
        Some(Duration::from_secs(2)),
    )
    .expect("valid chunked response");
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"Wikipedia");
    assert_eq!(
        response
            .headers
            .iter()
            .find(|(name, _)| name == "X-Test")
            .map(|(_, value)| value.as_str()),
        Some("yes")
    );

    let (server, _captured) = OneShotServer::start(
        b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
    );
    let response = request(
        &server.url(),
        "GET",
        &[],
        None,
        Some(Duration::from_secs(2)),
    )
    .expect("valid empty content-length response");
    assert_eq!(response.status, 204);
    assert!(response.body.is_empty());
}

#[test]
fn http_rejects_oversized_response_metadata() {
    let huge_content_length = b"HTTP/1.1 200 OK\r\nContent-Length: 999999999999\r\n\r\n".to_vec();
    let (server, _captured) = OneShotServer::start(huge_content_length);
    assert!(
        request(&server.url(), "GET", &[], None, None).is_err(),
        "oversized Content-Length must fail"
    );

    let (server, _captured) =
        OneShotServer::start(b"HTTP/1.1 200 OK\r\nContent-Length: abc\r\n\r\n".to_vec());
    assert!(
        request(&server.url(), "GET", &[], None, None).is_err(),
        "invalid Content-Length must fail"
    );

    let (server, _captured) = OneShotServer::start(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n800001\r\n".to_vec(),
    );
    assert!(
        request(&server.url(), "GET", &[], None, None).is_err(),
        "oversized chunk size must fail"
    );

    let mut oversized_line = b"HTTP/1.1 200 OK\r\nX-Big: ".to_vec();
    oversized_line.extend(std::iter::repeat_n(b'A', 20_000));
    oversized_line.extend_from_slice(b"\r\n\r\n");
    let (server, _captured) = OneShotServer::start(oversized_line);
    assert!(
        request(&server.url(), "GET", &[], None, None).is_err(),
        "oversized header line must fail"
    );

    let mut too_many_headers = b"HTTP/1.1 200 OK\r\n".to_vec();
    for index in 0..300 {
        too_many_headers.extend_from_slice(format!("X-H{index}: v\r\n").as_bytes());
    }
    too_many_headers.extend_from_slice(b"\r\n");
    let (server, _captured) = OneShotServer::start(too_many_headers);
    assert!(
        request(&server.url(), "GET", &[], None, None).is_err(),
        "too many headers must fail"
    );
}

struct SequenceServer {
    addr: SocketAddr,
    handle: Option<JoinHandle<()>>,
}

impl SequenceServer {
    fn start(responses: Vec<Vec<u8>>) -> (Self, Arc<Mutex<Vec<Vec<u8>>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind sequence server");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let addr = listener.local_addr().expect("local addr");
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_thread = Arc::clone(&captured);
        let handle = thread::spawn(move || {
            let started = std::time::Instant::now();
            let mut index = 0usize;
            while index < responses.len() && started.elapsed() < Duration::from_secs(5) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                        let mut request = Vec::new();
                        let mut buffer = [0u8; 1024];
                        loop {
                            match stream.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(read) => {
                                    request.extend_from_slice(&buffer[..read]);
                                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        captured_thread.lock().unwrap().push(request);
                        let _ = stream.write_all(&responses[index]);
                        let _ = stream.flush();
                        index += 1;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        (
            Self {
                addr,
                handle: Some(handle),
            },
            captured,
        )
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for SequenceServer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[test]
fn http_headers_accept_latin1_and_reject_duplicate_content_length() {
    let (server, _captured) = OneShotServer::start(
        b"HTTP/1.1 200 OK\r\nX-Latin: caf\xE9\r\nContent-Length: 2\r\n\r\nok".to_vec(),
    );
    let response = request(
        &server.url(),
        "GET",
        &[],
        None,
        Some(Duration::from_secs(2)),
    )
    .expect("latin1 header response");
    assert_eq!(
        response
            .headers
            .iter()
            .find(|(name, _)| name == "X-Latin")
            .map(|(_, value)| value.as_str()),
        Some("caf\u{00e9}")
    );

    let (server, _captured) = OneShotServer::start(
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\nok".to_vec(),
    );
    let error = request(
        &server.url(),
        "GET",
        &[],
        None,
        Some(Duration::from_secs(2)),
    )
    .expect_err("duplicate response Content-Length must fail");
    assert!(error.to_string().contains("Дублирующийся Content-Length"));

    let duplicate = [
        ("Content-Length".to_string(), "2".to_string()),
        ("content-length".to_string(), "2".to_string()),
    ];
    let error = request(
        "http://127.0.0.1:1/",
        "POST",
        &duplicate,
        Some(b"ok"),
        Some(Duration::from_millis(100)),
    )
    .expect_err("duplicate request Content-Length must fail before connect");
    assert!(error.to_string().contains("Дублирующийся Content-Length"));

    let mismatch = [("Content-Length".to_string(), "3".to_string())];
    let error = request(
        "http://127.0.0.1:1/",
        "POST",
        &mismatch,
        Some(b"ok"),
        Some(Duration::from_millis(100)),
    )
    .expect_err("mismatched request Content-Length must fail before connect");
    assert!(error.to_string().contains("не совпадает"));

    let (server, captured) =
        OneShotServer::start(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec());
    let matching = [("Content-Length".to_string(), "0".to_string())];
    let response = request(
        &server.url(),
        "POST",
        &matching,
        Some(b""),
        Some(Duration::from_secs(2)),
    )
    .expect("matching Content-Length request");
    assert_eq!(response.status, 200);
    let captured = captured.lock().unwrap();
    let raw = String::from_utf8_lossy(captured.first().expect("captured request"));
    assert_eq!(
        raw.to_ascii_lowercase().matches("content-length:").count(),
        1,
        "client must not append a second Content-Length header: {raw:?}"
    );
}

#[test]
fn http_connection_follows_redirects_unless_disabled() {
    let (server, captured) = SequenceServer::start(vec![
        b"HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            .to_vec(),
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec(),
    ]);
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let url = s(&mut rt, &server.url());
    let connection = rt.new_object("HTTPСоединение", &[url]).expect("connection");
    let path = s(&mut rt, "/start");
    let request_object = rt.new_object("HTTPЗапрос", &[path]).expect("request");
    let response = rt
        .call_method(connection, "Получить", &[request_object])
        .expect("redirected response");
    assert_eq!(
        rt.member_get(response, "КодСостояния").unwrap().as_int(),
        Some(200)
    );
    let captured = captured.lock().unwrap();
    assert_eq!(captured.len(), 2);
    assert!(String::from_utf8_lossy(&captured[0]).starts_with("GET /start HTTP/1.1\r\n"));
    assert!(String::from_utf8_lossy(&captured[1]).starts_with("GET /final HTTP/1.1\r\n"));

    let (server, captured) = OneShotServer::start(
        b"HTTP/1.1 307 Temporary Redirect\r\nLocation: http://example.invalid/next\r\nContent-Length: 0\r\n\r\n"
            .to_vec(),
    );
    let url = s(&mut rt, &server.url());
    let connection = rt.new_object("HTTPСоединение", &[url]).expect("connection");
    rt.member_set(
        connection,
        "РазрешитьАвтоматическоеПеренаправление",
        Value::bool(false),
    )
    .expect("disable redirects");
    let path = s(&mut rt, "/start");
    let request_object = rt.new_object("HTTPЗапрос", &[path]).expect("request");
    let response = rt
        .call_method(connection, "Получить", &[request_object])
        .expect("non-redirected response");
    assert_eq!(
        rt.member_get(response, "КодСостояния").unwrap().as_int(),
        Some(307)
    );
    let headers = rt.member_get(response, "Заголовки").unwrap();
    let location_key = s(&mut rt, "Location");
    let location = rt
        .call_method(headers, "Получить", &[location_key])
        .expect("Location header");
    assert_eq!(
        bsl_runtime::value_to_string(&rt.heap, location).unwrap(),
        "http://example.invalid/next"
    );
    assert_eq!(captured.lock().unwrap().len(), 1);
}

#[test]
fn user_host_and_transfer_encoding_are_not_duplicated() {
    let (server, captured) =
        OneShotServer::start(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec());
    let headers = [
        ("Host".to_string(), "evil.example.com".to_string()),
        ("Transfer-Encoding".to_string(), "chunked".to_string()),
    ];
    let timeout = Some(Duration::from_secs(2));
    let response = request(&server.url(), "GET", &headers, None, timeout).unwrap();
    assert_eq!(response.status, 200);
    let raw = captured.lock().unwrap();
    let request = String::from_utf8_lossy(&raw[0]).to_lowercase();
    assert_eq!(
        request.matches("host:").count(),
        1,
        "only the client's Host line may be sent: {request}"
    );
    assert!(
        !request.contains("transfer-encoding"),
        "the client must not speak chunked encoding: {request}"
    );
}

#[test]
fn slow_drip_response_hits_overall_deadline() {
    // A server that never finishes the status line: the overall deadline
    // must abort the request instead of dribbling forever (audit item 2.11).
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind slow server");
    let addr = listener.local_addr().expect("local addr");
    let handle = thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    request.extend_from_slice(&buffer[..read]);
                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        // Send half a status line, then drip one byte every 100 ms forever.
        let _ = stream.write_all(b"HTTP/1.1 200 O");
        let _ = stream.flush();
        for _ in 0..600 {
            thread::sleep(Duration::from_millis(100));
            // Stop as soon as the client disconnects: the test joins this
            // thread, and a dead socket must not keep it sleeping.
            if stream.write_all(b"K").is_err() {
                break;
            }
        }
    });
    let started = std::time::Instant::now();
    let error = request(
        &format!("http://{addr}"),
        "GET",
        &[],
        None,
        Some(Duration::from_secs(1)),
    )
    .expect_err("the dribbling response must hit the deadline");
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(3),
        "the deadline must abort promptly, took {elapsed:?}"
    );
    let message = error.to_string();
    assert!(
        message.contains("Таймаут HTTP"),
        "expected a timeout diagnostic, got: {message}"
    );
    handle.join().ok();
}
