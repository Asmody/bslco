// The process fixtures exercise `cmd /c` and are Windows-only; everything
// below is gated to keep non-Windows lint runs free of unused items.
#![cfg(windows)]

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::run_test_file;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_v12_proc_{name}_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

#[cfg(windows)]
const SCRIPT: &str = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    Тесты = Новый Массив;
    Тесты.Добавить("ТестЗапуститьПриложение");
    Тесты.Добавить("ТестПроцессВывод");
    Возврат Тесты;
КонецФункции

Процедура ТестЗапуститьПриложение() Экспорт
    Файл = ПолучитьИмяВременногоФайла("txt");
    Код = ЗапуститьПриложение("cmd /c echo hello > """ + Файл + """", , Истина);
    юТест.ПроверитьРавенство(Код, 0);
    Чтение = Новый ЧтениеТекста(Файл);
    юТест.ПроверитьРавенство(СокрЛП(Чтение.Прочитать()), "hello");
    Чтение.Закрыть();
    УдалитьФайлы(Файл);
КонецПроцедуры

Процедура ТестПроцессВывод() Экспорт
    П = СоздатьПроцесс("cmd /c echo line1&& echo line2", , Истина);
    П.Запустить();
    П.ОжидатьЗавершения();
    юТест.ПроверитьИстину(П.Завершен);
    юТест.ПроверитьВхождение(П.ПотокВывода.Прочитать(), "line1");
КонецПроцедуры
"#;

#[cfg(windows)]
#[test]
fn process_api_runs_applications_and_captures_output() {
    let dir = temp_dir("basic");
    let path = dir.join("process.os");
    fs::write(&path, SCRIPT).unwrap();
    let report = run_test_file(&path).expect("run_test_file should succeed");
    assert_eq!(report.total_tests, 2, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}
