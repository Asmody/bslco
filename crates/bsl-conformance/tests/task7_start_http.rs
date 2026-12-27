use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsl_conformance::{
    compile_file, run_test_file, run_test_file_with_gc_stress, standard_registry,
};
use bsl_runtime::Runtime;
use bsl_vm::Vm;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);
static ENV_LOCK: Mutex<()> = Mutex::new(());

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_task7_start_http_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write_script(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

fn reference_tests_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(value) = std::env::var("BSLCO_REFERENCE_TESTS") {
        candidates.push(PathBuf::from(value));
    }
    candidates.push(PathBuf::from("C:/w/onescript/OneScript/tests"));
    candidates
        .into_iter()
        .find(|path| path.join("http.os").is_file())
}

fn forward_slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").replace('"', "\\\"")
}

struct LocalGetServer {
    base: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LocalGetServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local server");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("local addr");
        let base = format!("http://{addr}");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                        let mut buffer = Vec::new();
                        let mut chunk = [0u8; 1024];
                        loop {
                            match stream.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(read) => {
                                    buffer.extend_from_slice(&chunk[..read]);
                                    if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let request = String::from_utf8_lossy(&buffer);
                        let line = request.lines().next().unwrap_or("");
                        let mut parts = line.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let path = parts.next().unwrap_or("");
                        let path = path.split('?').next().unwrap_or(path);
                        let (status, body): (&str, &[u8]) = match (method, path) {
                            ("GET", "/get") => ("200 OK", b"{\"ok\": true}".as_slice()),
                            _ => ("404 Not Found", b"Not Found".as_slice()),
                        };
                        let header = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base,
            stop,
            handle: Some(handle),
        }
    }

    fn base_url(&self) -> &str {
        &self.base
    }
}

impl Drop for LocalGetServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct EnvGuard {
    previous: Option<OsString>,
}

impl EnvGuard {
    fn set(name: &str, value: &str) -> Self {
        let previous = std::env::var_os(name);
        std::env::set_var(name, value);
        Self { previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var("OS_HTTP_TEST_HOST", value),
            None => std::env::remove_var("OS_HTTP_TEST_HOST"),
        }
    }
}

const START_SIBLING_FIXTURE: &str = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестСценариев");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестСценариев() Экспорт
    Старт = СтартовыйСценарий();
    Тек = ТекущийСценарий();
    юТест.ПроверитьРавенство(Старт.Имя, "testrunner.os");
    юТест.ПроверитьРавенство(Тек.Имя, "main.os");
    юТест.ПроверитьИстину(Старт.Источник <> Тек.Источник);
КонецПроцедуры
"#;

const START_FALLBACK_FIXTURE: &str = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестСценариев");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестСценариев() Экспорт
    Старт = СтартовыйСценарий();
    Тек = ТекущийСценарий();
    юТест.ПроверитьРавенство(Старт.Имя, "main.os");
    юТест.ПроверитьРавенство(Тек.Имя, "main.os");
    юТест.ПроверитьРавенство(Старт.Источник, Тек.Источник);
КонецПроцедуры
"#;

#[test]
fn start_script_reports_sibling_testrunner_and_current_reports_module() {
    let dir = temp_dir("start_sibling");
    write_script(&dir, "testrunner.os", "// test runner fixture\n");
    let path = write_script(&dir, "main.os", START_SIBLING_FIXTURE);
    let report = run_test_file(&path).expect("run sibling start fixture");
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    assert_eq!(report.checks, 3, "report: {report:?}");

    let stress = run_test_file_with_gc_stress(&path).expect("run sibling start fixture stress");
    assert_eq!(stress.failed_tests, 0, "stress report: {stress:?}");
    assert!(stress.ok(), "stress report: {stress:?}");
    assert_eq!(stress.checks, report.checks, "stress checks");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn start_script_falls_back_to_canonical_test_file_without_testrunner() {
    let dir = temp_dir("start_fallback");
    let path = write_script(&dir, "main.os", START_FALLBACK_FIXTURE);
    let report = run_test_file(&path).expect("run fallback start fixture");
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    assert_eq!(report.checks, 3, "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn vm_start_script_path_defaults_to_compile_entry_and_is_overridable() {
    let dir = temp_dir("vm_start");
    let path = write_script(
        &dir,
        "main.os",
        "Сообщить(СтартовыйСценарий().Имя);\nСообщить(ТекущийСценарий().Имя);\n",
    );
    let program = compile_file(&path).expect("compile start script fixture");
    assert!(
        program
            .start_script_path
            .as_deref()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "main.os"),
        "compile_file should populate start script path: {:?}",
        program.start_script_path
    );

    let mut runtime = Runtime::new();
    runtime.install_standard_globals();
    let mut vm = Vm::new(program.clone(), runtime);
    vm.set_registry(standard_registry());
    vm.run_module_body().expect("run default start fixture");
    assert_eq!(vm.runtime().output(), "main.os\nmain.os\n");

    let mut runtime = Runtime::new();
    runtime.install_standard_globals();
    let mut vm = Vm::new(program.clone(), runtime);
    vm.set_registry(standard_registry());
    vm.set_start_script_path(Some(PathBuf::from("override.os")));
    vm.run_module_body().expect("run overridden start fixture");
    assert_eq!(vm.runtime().output(), "override.os\nmain.os\n");

    let mut runtime = Runtime::new();
    runtime.install_standard_globals();
    let mut vm = Vm::new(program, runtime);
    vm.set_registry(standard_registry());
    vm.set_start_script_path(None);
    vm.run_module_body().expect("run fallback start fixture");
    assert_eq!(vm.runtime().output(), "main.os\nmain.os\n");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reference_http_os_compiles_binds_and_dynamically_loads() {
    let Some(root) = reference_tests_dir() else {
        return;
    };
    let http_path = root.join("http.os");
    let program = compile_file(&http_path).unwrap_or_else(|error| {
        panic!("http.os must compile and bind without diagnostics: {error}")
    });
    assert_eq!(program.modules.len(), 1, "http.os is a single module");

    let dir = temp_dir("dynamic_http");
    let script = format!(
        "ПодключитьСценарий(\"{}\", \"http_тест\");\n",
        forward_slashes(&http_path)
    );
    let main_path = write_script(&dir, "main.os", &script);
    let program = compile_file(&main_path).expect("compile dynamic loader script");
    let mut runtime = Runtime::new();
    runtime.install_standard_globals();
    let mut vm = Vm::new(program, runtime);
    vm.set_registry(standard_registry());
    vm.run_module_body()
        .unwrap_or_else(|error| panic!("dynamic http.os bind must succeed: {error}"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reference_global_funcs_has_no_task7_bind_diagnostics() {
    let Some(root) = reference_tests_dir() else {
        return;
    };
    let path = root.join("global-funcs.os");
    match compile_file(&path) {
        Ok(_) => {}
        Err(error) => {
            let message = error.to_string();
            for name in [
                "СтартовыйСценарий",
                "КопироватьФайл",
                "ПереместитьФайл",
                "ПолучитьМаскуВсеФайлы",
                "НайтиФайлы",
                "УдалитьФайлы",
            ] {
                assert!(
                    !message.contains(name),
                    "task 7 global {name} still has bind diagnostics: {message}"
                );
            }
            panic!("global-funcs.os still has bind diagnostics: {message}");
        }
    }
}

#[test]
fn reference_http_os_select_host_uses_local_environment_host() {
    let _env_lock = ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(root) = reference_tests_dir() else {
        return;
    };
    let http_path = root.join("http.os");
    let server = LocalGetServer::start();
    let _env = EnvGuard::set("OS_HTTP_TEST_HOST", &server.base_url());

    let dir = temp_dir("http_select_host");
    let script = format!(
        "Перем Хост;\n\
         ПодключитьСценарий(\"{}\", \"http_тест\");\n\
         Хост = Новый http_тест().ВыбратьДоступныйХост();\n\
         Сообщить(\"CHOSEN=\" + Хост);\n",
        forward_slashes(&http_path)
    );
    let main_path = write_script(&dir, "main.os", &script);
    let program = compile_file(&main_path).expect("compile host probe script");
    let mut runtime = Runtime::new();
    runtime.install_standard_globals();
    let mut vm = Vm::new(program, runtime);
    vm.set_registry(standard_registry());
    vm.run_module_body()
        .unwrap_or_else(|error| panic!("ВыбратьДоступныйХост must succeed: {error}"));
    let output = vm.runtime().output().to_string();
    assert!(
        output.contains(&format!("CHOSEN={}", server.base_url())),
        "output: {output}"
    );
    assert!(
        output.contains("OS_HTTP_TEST_HOST"),
        "output should mention environment host: {output}"
    );
    let _ = fs::remove_dir_all(&dir);
}
