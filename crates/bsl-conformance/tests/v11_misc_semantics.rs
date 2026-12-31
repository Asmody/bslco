use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::run_test_file;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_v11_misc_{name}_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

const SCRIPT: &str = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    Тесты = Новый Массив;
    Тесты.Добавить("ТестСтатусСообщения");
    Тесты.Добавить("ТестГенераторСлучайныхЧисел");
    Тесты.Добавить("ТестДействиеВызов");
    Тесты.Добавить("ТестСокрП");
    Возврат Тесты;
КонецФункции

Процедура ТестСтатусСообщения() Экспорт
    Сообщить("текст", СтатусСообщения.Обычное);
    Сообщить("важно", СтатусСообщения.Важное);
КонецПроцедуры

Процедура ТестГенераторСлучайныхЧисел() Экспорт
    Г1 = Новый ГенераторСлучайныхЧисел(42);
    Г2 = Новый ГенераторСлучайныхЧисел(42);
    юТест.ПроверитьРавенство(Г1.СлучайноеЧисло(), Г2.СлучайноеЧисло());
    Значение = Г1.СлучайноеЧисло(10, 20);
    юТест.ПроверитьИстину(Значение >= 10 И Значение <= 20);
КонецПроцедуры

Процедура ТестДействиеВызов() Экспорт
    М = Новый Массив;
    Д = Новый Действие(М, "Добавить");
    Д.Выполнить(1);
    юТест.ПроверитьРавенство(М.Количество(), 1);
КонецПроцедуры

Процедура ТестСокрП() Экспорт
    // OneScript oracle: СокрП trims the RIGHT side only,
    // СокрЛП trims both sides.
    юТест.ПроверитьРавенство(СокрП("  abc  "), "  abc");
    юТест.ПроверитьРавенство(СокрЛП("  abc  "), "abc");
КонецПроцедуры
"#;

#[test]
fn misc_semantics_work() {
    let dir = temp_dir("basic");
    let path = dir.join("misc.os");
    fs::write(&path, SCRIPT).unwrap();
    let report = run_test_file(&path).expect("run_test_file should succeed");
    assert_eq!(report.total_tests, 4, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}
