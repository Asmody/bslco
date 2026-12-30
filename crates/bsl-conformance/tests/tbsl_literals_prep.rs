use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::run_test_file;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_tbsl_prep_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

const SCRIPT: &str = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    Тесты = Новый Массив;
    Тесты.Добавить("ТестИтерацияСтруктуры");
    Тесты.Добавить("ТестИтерацияСоответствия");
    Тесты.Добавить("ТестИтерацияФиксированныхКоллекций");
    Возврат Тесты;
КонецФункции

Процедура ТестИтерацияСтруктуры() Экспорт
    С = Новый Структура("A, B", 1, 2);
    Пары = Новый Массив;
    Для Каждого Пара Из С Цикл
        Пары.Добавить(Пара.Ключ + "=" + Строка(Пара.Значение));
    КонецЦикла;
    юТест.ПроверитьРавенство(Пары.Количество(), 2);
    юТест.ПроверитьРавенство(Пары[0], "A=1");
    юТест.ПроверитьРавенство(Пары[1], "B=2");
КонецПроцедуры

Процедура ТестИтерацияСоответствия() Экспорт
    М = Новый Соответствие;
    М.Вставить("Ключ", 7);
    Для Каждого Пара Из М Цикл
        юТест.ПроверитьРавенство(Пара.Ключ, "Ключ");
        юТест.ПроверитьРавенство(Пара.Значение, 7);
    КонецЦикла;
КонецПроцедуры

Процедура ТестИтерацияФиксированныхКоллекций() Экспорт
    ФС = Новый ФиксированнаяСтруктура(Новый Структура("X", 1));
    ФМ = Новый ФиксированноеСоответствие(Новый Соответствие);
    Количество = 0;
    Для Каждого Пара Из ФС Цикл
        Количество = Количество + 1;
        юТест.ПроверитьРавенство(Пара.Ключ, "X");
    КонецЦикла;
    Для Каждого Пара Из ФМ Цикл
        Количество = Количество + 1;
    КонецЦикла;
    юТест.ПроверитьРавенство(Количество, 1);
КонецПроцедуры
"#;

#[test]
fn key_value_iteration_prep_works_on_structures_and_maps() {
    let dir = temp_dir("iteration");
    let path = dir.join("prep.os");
    fs::write(&path, SCRIPT).unwrap();
    let report = run_test_file(&path).expect("run_test_file should succeed");
    assert_eq!(report.total_tests, 3, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}
