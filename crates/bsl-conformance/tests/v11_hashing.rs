use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::run_test_file;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_v11_hashing_{name}_{}_{id}",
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
    Тесты.Добавить("ТестMD5ПоКускам");
    Тесты.Добавить("ТестCRC32");
    Тесты.Добавить("ТестHexСтрока");
    Возврат Тесты;
КонецФункции

Процедура ТестMD5ПоКускам() Экспорт
    Х = Новый ХешированиеДанных(ХешФункция.MD5);
    Х.Добавить("123");
    Х.Добавить("456");
    Х.Добавить("789");
    юТест.ПроверитьРавенство(Х.ХешСуммаСтрокой, "25F9E794323B453885F5181F1B624D0B");
    юТест.ПроверитьРавенство(Строка(Х.ХешСумма), "25 F9 E7 94 32 3B 45 38 85 F5 18 1F 1B 62 4D 0B");
КонецПроцедуры

Процедура ТестCRC32() Экспорт
    Х = Новый ХешированиеДанных(ХешФункция.CRC32);
    Х.Добавить("123456789");
    юТест.ПроверитьРавенство(Х.ХешСумма, 3421780262);
    юТест.ПроверитьРавенство(Х.ХешСуммаСтрокой, "CBF43926");
КонецПроцедуры

Процедура ТестHexСтрока() Экспорт
    Х = Новый ХешированиеДанных(ХешФункция.SHA256);
    Х.Добавить("");
    юТест.ПроверитьРавенство(Х.ХешСуммаСтрокой,
        "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855");
КонецПроцедуры
"#;

#[test]
fn hashing_provider_works() {
    let dir = temp_dir("basic");
    let path = dir.join("hash.os");
    fs::write(&path, SCRIPT).unwrap();
    let report = run_test_file(&path).expect("run_test_file should succeed");
    assert_eq!(report.total_tests, 3, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}
