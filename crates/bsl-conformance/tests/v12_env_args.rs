use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::{
    run_script_file_with_args, run_test_file, run_test_file_with_gc_stress, ScriptOutcome,
};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_v12_env_{name}_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

const ENV_TEST: &str = r#"Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    Тесты = Новый Массив;
    Тесты.Добавить("ТестПеременныеСреды");
    Тесты.Добавить("ТестАргументыПустыВТесте");
    Возврат Тесты;
КонецФункции

Процедура ТестПеременныеСреды() Экспорт
    Переменные = ПеременныеСреды();
    юТест.ПроверитьИстину(Переменные.Количество() > 0);
    УстановитьПеременнуюСреды("BSLCO_TMP_VAR", "42", РасположениеПеременнойСреды.Процесс);
    юТест.ПроверитьРавенство(ПолучитьПеременнуюСреды("BSLCO_TMP_VAR"), "42");
    УстановитьПеременнуюСреды("BSLCO_TMP_VAR2", "77");
    юТест.ПроверитьРавенство(ПолучитьПеременнуюСреды("BSLCO_TMP_VAR2"), "77");
КонецПроцедуры

Процедура ТестАргументыПустыВТесте() Экспорт
    юТест.ПроверитьРавенство(ТипЗнч(АргументыКоманднойСтроки), Тип("ФиксированныйМассив"));
    юТест.ПроверитьРавенство(АргументыКоманднойСтроки.Количество(), 0);
КонецПроцедуры
"#;

#[test]
fn env_builtins_work_in_tests_normal_and_gc_stress() {
    let dir = temp_dir("test");
    let path = dir.join("env.os");
    fs::write(&path, ENV_TEST).unwrap();
    for report in [
        run_test_file(&path).expect("normal"),
        run_test_file_with_gc_stress(&path).expect("stress"),
    ] {
        assert_eq!(report.total_tests, 2, "{report:?}");
        assert_eq!(report.failed_tests, 0, "{report:?}");
        assert!(report.ok(), "{report:?}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn command_line_args_and_exit_code_work_for_run_script() {
    let dir = temp_dir("args");
    let script = dir.join("args.os");
    fs::write(
        &script,
        "Перем А, Арг;\nА = АргументыКоманднойСтроки;\nСообщить(ТипЗнч(А));\n\
         Сообщить(А.Количество());\nДля Каждого Арг Из А Цикл\n    Сообщить(Арг);\nКонецЦикла;\n",
    )
    .unwrap();
    let run = run_script_file_with_args(&script, &["one".to_string(), "two words".to_string()])
        .expect("run");
    assert_eq!(run.output, "ФиксированныйМассив\n2\none\ntwo words\n");
    assert_eq!(run.outcome, ScriptOutcome::Success);

    let exit_script = dir.join("exit.os");
    fs::write(
        &exit_script,
        "Сообщить(\"before\");\nЗавершитьРаботу(7);\nСообщить(\"after\");\n",
    )
    .unwrap();
    let run = run_script_file_with_args(&exit_script, &[]).expect("exit run");
    assert_eq!(run.output, "before\n");
    assert_eq!(run.outcome, ScriptOutcome::Exit(7));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn exit_is_not_catchable_by_bsl_try() {
    let dir = temp_dir("exit_uncatchable");
    let script = dir.join("exit_catch.os");
    fs::write(
        &script,
        "Сообщить(\"before\");\n\
         Попытка\n\
             ЗавершитьРаботу(7);\n\
         Исключение\n\
             Сообщить(\"caught\");\n\
         КонецПопытки;\n\
         Сообщить(\"after\");\n",
    )
    .unwrap();
    let run = run_script_file_with_args(&script, &[]).expect("run");
    assert_eq!(run.output.trim(), "before");
    assert_eq!(run.outcome, ScriptOutcome::Exit(7));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn exit_is_rejected_in_test_mode() {
    let dir = temp_dir("exit_test");
    let script = dir.join("exit_test.os");
    fs::write(
        &script,
        "Перем юТест;\n\
         Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт\n\
             юТест = ЮнитТестирование;\n\
             Тесты = Новый Массив;\n\
             Тесты.Добавить(\"ТестВыход\");\n\
             Возврат Тесты;\n\
         КонецФункции\n\
         Процедура ТестВыход() Экспорт\n\
             ЗавершитьРаботу(1);\n\
         КонецПроцедуры\n",
    )
    .unwrap();
    let report = run_test_file(&script).expect("test run");
    assert_eq!(report.total_tests, 1);
    assert_eq!(report.failed_tests, 1, "{report:?}");
    assert!(
        report.failures[0]
            .message
            .contains("не поддерживается в тестовом режиме"),
        "{report:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}
