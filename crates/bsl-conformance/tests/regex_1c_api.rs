use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::run_test_file;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

#[test]
fn one_c_regex_global_api_works_through_standard_conformance_pipeline() {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut dir = std::env::temp_dir();
    dir.push(format!(
        "bslco_regex_1c_api_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path: PathBuf = dir.join("main.os");
    let script = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестРегулярныеВыражения1С");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестРегулярныеВыражения1С() Экспорт
    Результат = СтрНайтиПоРегулярномуВыражению("abc 123", "(\d+)");
    юТест.ПроверитьРавенство(5, Результат.НачальнаяПозиция);
    юТест.ПроверитьРавенство(3, Результат.Длина);
    юТест.ПроверитьРавенство("123", Результат.Значение);
    Группы = Результат.ПолучитьГруппы();
    юТест.ПроверитьРавенство(2, Группы.Количество());
    юТест.ПроверитьРавенство(5, Группы[1].НачальнаяПозиция);
    юТест.ПроверитьРавенство("123", Группы[1].Значение);

    юТест.Проверить(СтрПодобнаПоРегулярномуВыражению("ABC", "abc", Истина));
    юТест.Проверить(StrLikeByRegularExpression("abc", "abc"));
    юТест.ПроверитьЛожь(СтрПодобнаПоРегулярномуВыражению("ABC", "abc"));
    юТест.ПроверитьЛожь(СтрПодобнаПоРегулярномуВыражению("xabc", "abc"));

    Все = СтрНайтиВсеПоРегулярномуВыражению("a1 b2", "([a-z])(\d)");
    юТест.ПроверитьРавенство(2, Все.Количество());
    юТест.ПроверитьРавенство("a1", Все[0].Значение);
    юТест.ПроверитьРавенство("b2", Все[1].Значение);

    Последнее = СтрНайтиПоРегулярномуВыражению(
        "abc abc", "abc", НаправлениеПоиска.СКонца);
    юТест.ПроверитьРавенство(5, Последнее.НачальнаяПозиция);

    Замена = СтрЗаменитьПоРегулярномуВыражению("a1 b2", "([a-z])(\d)", "$2$1-$0");
    юТест.ПроверитьРавенство("1a-a1 2b-b2", Замена);
КонецПроцедуры
"#;
    fs::write(&path, script).unwrap();
    let report = run_test_file(&path).expect("run 1C regex conformance script");
    assert_eq!(report.total_tests, 1, "report: {report:?}");
    assert_eq!(report.failed_tests, 0, "report: {report:?}");
    assert!(report.ok(), "report: {report:?}");
    let _ = fs::remove_dir_all(&dir);
}
