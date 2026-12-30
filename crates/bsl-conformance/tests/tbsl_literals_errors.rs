use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::{run_test_file, run_test_file_with_gc_stress, RunError};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_tbsl_err_{name}_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn compile_error_code(error: RunError) -> String {
    match error {
        RunError::Compile(bsl_conformance::CompileError::Diagnostics { diagnostics, .. }) => {
            diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code.to_string())
                .collect::<Vec<_>>()
                .join(",")
        }
        other => panic!("expected compile diagnostics, got {other:?}"),
    }
}

#[test]
fn strict_os_rejects_tbsl_only_syntax() {
    let dir = temp_dir("strict_os");
    for (index, source) in [
        "А = [1, 2];",
        "А = {a: 1};",
        "А = ...Б;",
        "А = 1; /* comment */",
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.join(format!("bad{index}.os"));
        fs::write(&path, source).unwrap();
        let result = run_test_file(&path);
        assert!(
            matches!(result, Err(RunError::Compile(_))),
            "{source}: {result:?}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn duplicate_struct_keys_without_spread_are_compile_error() {
    let dir = temp_dir("duplicate");
    let path = dir.join("bad.tbsl");
    fs::write(
        &path,
        "Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт\n\
         Возврат Новый Массив;\n\
         КонецФункции\n\
         Процедура Тест() Экспорт\n\
         А = {a: 1, a: 2};\n\
         КонецПроцедуры",
    )
    .unwrap();
    let result = run_test_file(&path);
    let code = match result {
        Err(error) => compile_error_code(error),
        Ok(report) => panic!("expected compile error, got {report:?}"),
    };
    assert!(
        code.contains("parse.duplicate_struct_key"),
        "diagnostics: {code}"
    );
    let _ = fs::remove_dir_all(&dir);
}

const RUNTIME_ERROR_SCRIPT: &str = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    Тесты = Новый Массив;
    Тесты.Добавить("ТестСпредНеМассив");
    Тесты.Добавить("ТестСпредНеПара");
    Тесты.Добавить("ТестЧастичнаяСборкаСИсключением");
    Возврат Тесты;
КонецФункции

Функция СБрос() Экспорт
    ВызватьИсключение "boom";
    Возврат 1;
КонецФункции

Процедура ТестСпредНеМассив() Экспорт
    БылоИсключение = Ложь;
    Попытка
        А = [...123];
    Исключение
        БылоИсключение = Истина;
    КонецПопытки;
    юТест.ПроверитьИстину(БылоИсключение);
КонецПроцедуры

Процедура ТестСпредНеПара() Экспорт
    БылоИсключение = Ложь;
    Попытка
        А = {...123};
    Исключение
        БылоИсключение = Истина;
    КонецПопытки;
    юТест.ПроверитьИстину(БылоИсключение);
КонецПроцедуры

Процедура ТестЧастичнаяСборкаСИсключением() Экспорт
    БылоИсключение = Ложь;
    Попытка
        А = [1, СБрос()];
    Исключение
        БылоИсключение = Истина;
    КонецПопытки;
    юТест.ПроверитьИстину(БылоИсключение);
    БылоИсключение = Ложь;
    Попытка
        А = {a: 1, ...СБрос()};
    Исключение
        БылоИсключение = Истина;
    КонецПопытки;
    юТест.ПроверитьИстину(БылоИсключение);
КонецПроцедуры
"#;

#[test]
fn invalid_spread_throws_bsl_exception_and_partial_build_unwinds() {
    let dir = temp_dir("runtime");
    let path = dir.join("runtime.tbsl");
    fs::write(&path, RUNTIME_ERROR_SCRIPT).unwrap();
    for report in [
        run_test_file(&path).expect("normal run"),
        run_test_file_with_gc_stress(&path).expect("stress run"),
    ] {
        assert_eq!(report.total_tests, 3, "{report:?}");
        assert_eq!(report.failed_tests, 0, "{report:?}");
        assert!(report.ok(), "{report:?}");
    }
    let _ = fs::remove_dir_all(&dir);
}
