use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use bsl_conformance::run_test_file;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_v12_http_{name}_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

const GZIP_JSON: &str =
    "1f8b08000000000002ffab564aafca2c28484d51b22a292a4dad05005392988b10000000";

fn decode_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

fn parse_request(stream: &mut std::net::TcpStream) -> (String, Vec<u8>) {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let read = stream.read(&mut chunk).expect("read request");
        assert!(read > 0, "connection closed before headers");
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position + 4;
        }
    };
    let header_text = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = header_text.lines();
    let request_line = lines.next().unwrap_or_default();
    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();
    let content_length = lines
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    let mut body = buffer[header_end..].to_vec();
    while body.len() < content_length {
        let read = stream.read(&mut chunk).expect("read request body");
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(content_length);
    (path, body)
}

fn start_server() -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local http fixture");
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let gzip = decode_hex(GZIP_JSON);
        for _ in 0..3 {
            let (mut stream, _) = listener.accept().expect("accept request");
            let (path, body) = parse_request(&mut stream);
            let (headers, response_body): (String, Vec<u8>) = match path.as_str() {
                "/gzip" => (
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        gzip.len()
                    ),
                    gzip.clone(),
                ),
                "/echo" => {
                    let mut headers = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    headers.insert_str(0, "");
                    (headers, body)
                }
                _ => {
                    let body = b"plain".to_vec();
                    (
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        ),
                        body,
                    )
                }
            };
            let mut response = headers.into_bytes();
            response.extend_from_slice(&response_body);
            let _ = stream.write_all(&response);
            let _ = stream.flush();
        }
    });
    (port, handle)
}

#[test]
fn http_proxy_body_streams_and_gzip_work() {
    let (port, server) = start_server();
    let dir = temp_dir("basic");
    let script = format!(
        r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    Тесты = Новый Массив;
    Тесты.Добавить("ТестПрокси");
    Тесты.Добавить("ТестПотокЗапроса");
    Тесты.Добавить("ТестGzipИПотокиОтвета");
    Возврат Тесты;
КонецФункции

Процедура ТестПрокси() Экспорт
    Прокси = Новый ИнтернетПрокси(Ложь);
    Прокси.Установить("http", "proxy.server.lan", 8080, "someuser", "somepassword", Ложь);
    юТест.ПроверитьРавенство(Прокси.Пользователь("http"), "someuser");
    юТест.ПроверитьРавенство(Прокси.Пароль("http"), "somepassword");
    юТест.ПроверитьРавенство(Прокси.Сервер("http"), "proxy.server.lan");
    юТест.ПроверитьРавенство(Прокси.Порт("http"), 8080);
    Соединение = Новый HTTPСоединение("http://localhost", , , , Прокси);
    юТест.ПроверитьРавенство(Соединение.Сервер, "localhost");
КонецПроцедуры

Процедура ТестПотокЗапроса() Экспорт
    Запрос = Новый HTTPЗапрос;
    Поток = Запрос.ПолучитьТелоКакПоток();
    юТест.ПроверитьРавенство(ТипЗнч(Поток), Тип("Поток"));
    юТест.ПроверитьИстину(Поток.ДоступнаЗапись);
    Запись = Новый ЗаписьДанных(Поток);
    Запись.ЗаписатьСтроку("Привет, Мир!", КодировкаТекста.UTF8, "");
    Запись.Закрыть();
    юТест.ПроверитьРавенство(Запрос.ПолучитьТелоКакСтроку(), "Привет, Мир!");
КонецПроцедуры

Процедура ТестGzipИПотокиОтвета() Экспорт
    Соединение = Новый HTTPСоединение("http://127.0.0.1:{port}");
    Ответ = Соединение.Получить(Новый HTTPЗапрос("/gzip"));
    юТест.ПроверитьРавенство(Ответ.ПолучитьТелоКакСтроку(), "{{""gzipped"":true}}");
    ПотокОтвета = Ответ.ПолучитьТелоКакПоток();
    юТест.ПроверитьРавенство(ТипЗнч(ПотокОтвета), Тип("Поток"));
    юТест.ПроверитьИстину(ПотокОтвета.ДоступноЧтение);
    юТест.ПроверитьЛожь(ПотокОтвета.ДоступнаЗапись);
    ПотокОтвета.Закрыть();

    Ответ2 = Соединение.Получить(Новый HTTPЗапрос("/get"));
    юТест.ПроверитьРавенство(Ответ2.ПолучитьТелоКакСтроку(), "plain");

    Запрос = Новый HTTPЗапрос("/echo");
    Поток = Запрос.ПолучитьТелоКакПоток();
    Запись = Новый ЗаписьДанных(Поток);
    Запись.ЗаписатьСтроку("stream-body", КодировкаТекста.UTF8, "");
    Запись.Закрыть();
    Ответ3 = Соединение.ОтправитьДляОбработки(Запрос);
    юТест.ПроверитьРавенство(Ответ3.ПолучитьТелоКакСтроку(), "stream-body");
КонецПроцедуры
"#,
        port = port
    );
    let path = dir.join("http.os");
    fs::write(&path, script).unwrap();
    let report = run_test_file(&path).expect("run_test_file should succeed");
    let _ = server.join();
    assert_eq!(report.total_tests, 3, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}
