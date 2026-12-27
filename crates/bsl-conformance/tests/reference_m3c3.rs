//! VM reference parity suite for the remaining M3c waves.
//!
//! Starts a local std-only HTTP fixture, points `OS_HTTP_TEST_HOST` at it and
//! runs `date-behavior.os`, `math.os`, `regex.os`, `text-document.os` and
//! `global-funcs.os` on the VM both normally and with GC stress enabled.
//! Reference files are only read, never modified, and no internet access is
//! required.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsl_conformance::{run_test_file, run_test_file_with_gc_stress, RunError, TestReport};

const ENV_VAR: &str = "OS_HTTP_TEST_HOST";
static ENV_LOCK: Mutex<()> = Mutex::new(());

const IMAGE_BODY: &[u8] = b"\x89PNG\r\n\x1a\nbslc-local-http-fixture-image";

struct LocalHttpFixture {
    base_url: String,
    stop: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<String>>>,
    handle: Option<JoinHandle<()>>,
}

impl LocalHttpFixture {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local HTTP fixture");
        listener
            .set_nonblocking(true)
            .expect("set fixture listener nonblocking");
        let addr = listener.local_addr().expect("fixture local addr");
        let base_url = format!("http://{addr}");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let requests_thread = Arc::clone(&requests);
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _peer)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let mut buffer = Vec::new();
                        let mut chunk = [0u8; 2048];
                        loop {
                            match stream.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(read) => {
                                    buffer.extend_from_slice(&chunk[..read]);
                                    if buffer.windows(4).any(|window| window == b"\r\n\r\n")
                                        || buffer.len() > 64 * 1024
                                    {
                                        break;
                                    }
                                }
                                Err(error)
                                    if error.kind() == std::io::ErrorKind::WouldBlock
                                        || error.kind() == std::io::ErrorKind::TimedOut =>
                                {
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                        let request = String::from_utf8_lossy(&buffer);
                        let line = request.lines().next().unwrap_or("");
                        let mut parts = line.split_whitespace();
                        let method = parts.next().unwrap_or("").to_ascii_uppercase();
                        let target = parts.next().unwrap_or("");
                        let path = target.split('?').next().unwrap_or(target);
                        if let Ok(mut log) = requests_thread.lock() {
                            log.push(format!("{method} {target}"));
                        }
                        let (status, content_type, body): (&str, &str, &[u8]) =
                            match (method.as_str(), path) {
                                ("GET", "/get") => (
                                    "200 OK",
                                    "application/json",
                                    b"{\"ok\": true}".as_slice(),
                                ),
                                ("GET", "/image") => ("200 OK", "image/png", IMAGE_BODY),
                                ("DELETE", "/image") => (
                                    "405 Method Not Allowed",
                                    "text/plain",
                                    b"Method Not Allowed".as_slice(),
                                ),
                                _ => ("404 Not Found", "text/plain", b"Not Found".as_slice()),
                            };
                        let header = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base_url,
            stop,
            requests,
            handle: Some(handle),
        }
    }

    fn base_url(&self) -> &str {
        &self.base_url
    }

    fn request_log(&self) -> Vec<String> {
        self.requests
            .lock()
            .map(|requests| requests.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }
}

impl Drop for LocalHttpFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct EnvGuard {
    name: &'static str,
    previous: Option<OsString>,
}

impl EnvGuard {
    fn set(name: &'static str, value: &str) -> Self {
        let previous = std::env::var_os(name);
        std::env::set_var(name, value);
        Self { name, previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var(self.name, value),
            None => std::env::remove_var(self.name),
        }
    }
}

fn format_report(report: &TestReport) -> String {
    let failures = report
        .failures
        .iter()
        .map(|failure| format!("  test={:?} message={:?}", failure.test, failure.message))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "file={:?} module={:?} total={} passed={} failed={} checks={}\nfailures:\n{}",
        report.file,
        report.module,
        report.total_tests,
        report.passed_tests,
        report.failed_tests,
        report.checks,
        failures
    )
}

fn format_outcome(file: &str, result: &Result<TestReport, RunError>, requests: &[String]) -> String {
    let body = match result {
        Ok(report) => format_report(report),
        Err(error) => format!("error={error}"),
    };
    format!(
        "{file}: {body}\nfixture requests: {requests:?}"
    )
}

fn run_vm_pair(
    path: &Path,
    file: &str,
    expected_tests: usize,
    require_checks: bool,
    fixture: &LocalHttpFixture,
) {
    let normal = run_test_file(path);
    let stress = run_test_file_with_gc_stress(path);
    let requests = fixture.request_log();
    let context = format!(
        "normal:\n{}\nstress:\n{}",
        format_outcome(file, &normal, &requests),
        format_outcome(file, &stress, &requests)
    );

    let normal = normal.unwrap_or_else(|error| {
        panic!("{file}: run_test_file failed: {error}\n{context}")
    });
    let stress = stress.unwrap_or_else(|error| {
        panic!("{file}: run_test_file_with_gc_stress failed: {error}\n{context}")
    });

    assert_eq!(
        normal.total_tests, expected_tests,
        "{file}: unexpected normal total\n{context}"
    );
    assert_eq!(
        normal.failed_tests, 0,
        "{file}: normal reference tests failed\n{context}"
    );
    assert!(
        normal.ok(),
        "{file}: normal report is not ok\n{context}"
    );
    if require_checks {
        assert!(
            normal.checks > 0,
            "{file}: expected at least one normal assertion check\n{context}"
        );
    }

    assert_eq!(
        stress.total_tests, normal.total_tests,
        "{file}: stress total differs from normal\n{context}"
    );
    assert_eq!(
        stress.passed_tests, normal.passed_tests,
        "{file}: stress passed differs from normal\n{context}"
    );
    assert_eq!(
        stress.failed_tests, 0,
        "{file}: stress reference tests failed\n{context}"
    );
    assert_eq!(
        stress.checks, normal.checks,
        "{file}: stress checks differ from normal\n{context}"
    );
    assert!(
        stress.ok(),
        "{file}: stress report is not ok\n{context}"
    );
    assert_eq!(
        stress.failed_tests, normal.failed_tests,
        "{file}: stress failed differs from normal\n{context}"
    );
    if require_checks {
        assert!(
            stress.checks > 0,
            "{file}: expected at least one stress assertion check\n{context}"
        );
    }
}

#[test]
#[ignore = "requires BSLC_REFERENCE_TESTS pointing at OneScript tests directory"]
fn m3c3_reference_tests_pass_on_vm_normal_and_gc_stress() {
    let root = std::env::var("BSLC_REFERENCE_TESTS").expect("BSLC_REFERENCE_TESTS");
    let root = Path::new(&root);
    let targets: [(&str, usize, bool); 5] = [
        ("date-behavior.os", 20, true),
        ("math.os", 1, true),
        ("regex.os", 10, true),
        ("text-document.os", 16, true),
        ("global-funcs.os", 75, true),
    ];
    let expected_total: usize = targets.iter().map(|(_, count, _)| count).sum();
    assert_eq!(expected_total, 122, "M3c3 target table must total 122 tests");

    let _env_lock = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = LocalHttpFixture::start();
    let _env = EnvGuard::set(ENV_VAR, fixture.base_url());

    let mut total = 0usize;
    for (file, expected_tests, require_checks) in targets {
        let path = root.join(file);
        run_vm_pair(&path, file, expected_tests, require_checks, &fixture);
        total += expected_tests;
    }
    assert_eq!(total, expected_total, "unexpected total test count");
    let requests = fixture.request_log();
    assert!(
        requests.iter().any(|request| request.starts_with("GET /get")),
        "fixture must have served GET /get: {requests:?}"
    );
    assert!(
        requests.iter().any(|request| request.starts_with("GET /image")),
        "fixture must have served GET /image: {requests:?}"
    );
    assert!(
        requests
            .iter()
            .any(|request| request.starts_with("DELETE /image")),
        "fixture must have served DELETE /image: {requests:?}"
    );
}
