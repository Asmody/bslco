mod common;

use common::{build_vm, run_export_text};

#[test]
fn nested_snippet_recursion_respects_max_call_depth() {
    std::env::set_var("BSLCO_MAX_CALL_DEPTH", "32");
    let source = r#"
Функция Рек(Н)
    Если Н <= 0 Тогда
        Возврат 0;
    Иначе
        Возврат Вычислить("Рек(" + (Н - 1) + ")");
    КонецЕсли;
КонецФункции

Функция Тест() Экспорт
    Попытка
        Рек(100);
        Возврат "нет";
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции
"#;
    let _vm = build_vm(&[("main.os", source)]);
    let message = run_export_text(&[("main.os", source)], "main", "Тест", vec![]).unwrap();
    std::env::remove_var("BSLCO_MAX_CALL_DEPTH");
    assert!(
        message.contains("Превышена максимальная глубина вызовов (32)"),
        "{message}"
    );
}
