use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_runtime::test_host::{
    cleanup_temp_files, extract_test_names, CodeChecker, UnitTestHost, UnitTestState,
};
use bsl_runtime::{HostObject, ObjId, Runtime, RuntimeError, Value};

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(1);

const AOT_UNSUPPORTED: &str =
    "ПроверитьКодСОшибкой не поддерживается в статической AOT-сборке";

#[test]
fn default_state_check_code_records_aot_unsupported_failure_without_executing() {
    let mut rt = Runtime::new();
    let code = rt.alloc_string("ВызватьИсключение \"Бум\"");
    let expected = rt.alloc_string("Бум");
    let state = Rc::new(RefCell::new(UnitTestState::default()));
    assert!(state.borrow().code_checker.is_none());
    let mut host = UnitTestHost {
        state: state.clone(),
    };

    let result = host.call_method(&mut rt.heap, "ПроверитьКодСОшибкой", &[code, expected]);

    assert!(
        matches!(result, Ok(value) if value.tag() == bsl_runtime::ValueTag::Undefined),
        "expected Ok(Undefined), got {result:?}"
    );
    assert_eq!(state.borrow().checks, 1);
    assert_eq!(state.borrow().failures, vec![AOT_UNSUPPORTED.to_string()]);
}

#[test]
fn check_code_argument_validation_is_preserved_for_both_checker_modes() {
    for with_checker in [false, true] {
        let mut rt = Runtime::new();
        let text = rt.alloc_string("А = 1;");
        let number = Value::int(42);
        let calls = Rc::new(RefCell::new(0usize));
        let state = if with_checker {
            let calls_clone = Rc::clone(&calls);
            let checker: CodeChecker = Rc::new(move |_, _| {
                *calls_clone.borrow_mut() += 1;
                Ok(())
            });
            Rc::new(RefCell::new(UnitTestState::with_code_checker(checker)))
        } else {
            Rc::new(RefCell::new(UnitTestState::default()))
        };
        let mut host = UnitTestHost {
            state: state.clone(),
        };

        let no_args = host
            .call_method(&mut rt.heap, "ПроверитьКодСОшибкой", &[])
            .expect_err("missing both arguments must fail");
        assert_eq!(
            no_args.to_string(),
            "Недостаточно аргументов: ПроверитьКодСОшибкой"
        );
        assert!(matches!(no_args, RuntimeError::InsufficientArguments(_)));

        let missing_expected = host
            .call_method(&mut rt.heap, "ПроверитьКодСОшибкой", &[text])
            .expect_err("missing expected argument must fail");
        assert_eq!(
            missing_expected.to_string(),
            "Недостаточно аргументов: ПроверитьКодСОшибкой"
        );

        let non_string_code = host
            .call_method(&mut rt.heap, "ПроверитьКодСОшибкой", &[number, text])
            .expect_err("non-string code must fail");
        assert_eq!(
            non_string_code.to_string(),
            "Ожидался тип Строка, получен Число"
        );
        assert!(matches!(
            non_string_code,
            RuntimeError::TypeMismatch {
                expected: "Строка",
                ..
            }
        ));

        let non_string_expected = host
            .call_method(&mut rt.heap, "ПроверитьКодСОшибкой", &[text, number])
            .expect_err("non-string expected text must fail");
        assert_eq!(
            non_string_expected.to_string(),
            "Ожидался тип Строка, получен Число"
        );

        assert_eq!(state.borrow().checks, 0);
        assert!(state.borrow().failures.is_empty());
        assert_eq!(*calls.borrow(), 0);
    }
}

#[test]
fn check_code_with_checker_invokes_callback_and_records_returned_failure() {
    let mut rt = Runtime::new();
    let code = rt.alloc_string("ВызватьИсключение \"Бум\"");
    let expected = rt.alloc_string("Бум");
    let other_expected = rt.alloc_string("Другое");
    let seen = Rc::new(RefCell::new(Vec::new()));
    let seen_clone = Rc::clone(&seen);
    let checker: CodeChecker = Rc::new(move |code, expected| {
        seen_clone
            .borrow_mut()
            .push((code.to_string(), expected.to_string()));
        if expected == "Другое" {
            Err(format!(
                "Ожидалась ошибка с текстом '{expected}', получено: что-то"
            ))
        } else {
            Ok(())
        }
    });
    let state = Rc::new(RefCell::new(UnitTestState::with_code_checker(checker)));
    let mut host = UnitTestHost {
        state: state.clone(),
    };

    host.call_method(&mut rt.heap, "ПроверитьКодСОшибкой", &[code, expected])
        .expect("matching snippet should succeed");
    assert_eq!(state.borrow().checks, 1);
    assert!(state.borrow().failures.is_empty());
    assert_eq!(
        seen.borrow().as_slice(),
        [(
            "ВызватьИсключение \"Бум\"".to_string(),
            "Бум".to_string()
        )]
    );

    host.call_method(
        &mut rt.heap,
        "ПроверитьКодСОшибкой",
        &[code, other_expected],
    )
    .expect("callback failure is recorded, not returned as RuntimeError");
    assert_eq!(state.borrow().checks, 2);
    assert_eq!(
        state.borrow().failures,
        vec!["Ожидалась ошибка с текстом 'Другое', получено: что-то".to_string()]
    );
    assert_eq!(seen.borrow().len(), 2);
}

#[test]
fn state_debug_and_clone_preserve_expected_fields() {
    let default_debug = format!("{:?}", UnitTestState::default());
    assert!(default_debug.contains("checks: 0"), "{default_debug}");
    assert!(
        default_debug.contains("code_checker: false"),
        "{default_debug}"
    );

    let checker: CodeChecker = Rc::new(|_, _| Ok(()));
    let state = UnitTestState::with_code_checker(checker);
    let debug = format!("{state:?}");
    assert!(debug.contains("code_checker: true"), "{debug}");
    let cloned = state.clone();
    assert!(cloned.code_checker.is_some());
    assert!(cloned.failures.is_empty());
}

#[test]
fn extract_test_names_accepts_string_array_and_reports_exact_errors() {
    let mut rt = Runtime::new();
    let first = rt.alloc_string("Тест1");
    let second = rt.alloc_string("ТестВторой");
    let list = rt.alloc_array(vec![first, second]);

    assert_eq!(
        extract_test_names(&rt.heap, list).expect("string array should be accepted"),
        vec!["Тест1".to_string(), "ТестВторой".to_string()]
    );

    let not_array = Value::int(42);
    assert_eq!(
        extract_test_names(&rt.heap, not_array).unwrap_err(),
        "ПолучитьСписокТестов должен вернуть Массив, получен тип Число"
    );

    let structure = rt.alloc_structure();
    assert_eq!(
        extract_test_names(&rt.heap, structure).unwrap_err(),
        "ПолучитьСписокТестов должен вернуть Массив, получено значение типа Структура"
    );

    let bad_item = rt.alloc_array(vec![first, Value::int(7)]);
    assert_eq!(
        extract_test_names(&rt.heap, bad_item).unwrap_err(),
        "Элемент списка тестов 1 не является строкой (тип Число)"
    );

    let invalid_id = ObjId {
        index: 999,
        generation: 0,
    };
    assert_eq!(
        extract_test_names(&rt.heap, Value::obj(invalid_id)).unwrap_err(),
        "Не удалось прочитать список тестов: Некорректная ссылка на объект кучи"
    );

    let bad_string_item = rt.alloc_array(vec![Value::string(invalid_id)]);
    assert_eq!(
        extract_test_names(&rt.heap, bad_string_item).unwrap_err(),
        "Не удалось прочитать элемент списка тестов 0: Некорректная ссылка на объект кучи"
    );
}

#[test]
fn cleanup_temp_files_removes_registered_file_and_clears_list() {
    let id = NEXT_TEMP.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "bslco_test_host_cleanup_{}_{}.tmp",
        std::process::id(),
        id
    ));
    let _ = fs::remove_file(&path);
    fs::write(&path, b"data").expect("write temp file");
    assert!(path.exists(), "temp file should exist before cleanup");

    let state = Rc::new(RefCell::new(UnitTestState::default()));
    state.borrow_mut().temp_files.push(path.clone());

    cleanup_temp_files(&state);

    assert!(!path.exists(), "registered temp file should be removed");
    assert!(state.borrow().temp_files.is_empty());

    state.borrow_mut().temp_files.push(path);
    cleanup_temp_files(&state);
    assert!(state.borrow().temp_files.is_empty());
}

#[test]
fn prebrat_test_records_failure_and_requires_message() {
    let mut rt = Runtime::new();
    let message = rt.alloc_string("остановка теста");
    let state = Rc::new(RefCell::new(UnitTestState::default()));
    let mut host = UnitTestHost {
        state: state.clone(),
    };

    let result = host
        .call_method(&mut rt.heap, "ПрерватьТест", &[message])
        .expect("ПрерватьТест must return Undefined");
    assert_eq!(result.tag(), bsl_runtime::ValueTag::Undefined);
    assert_eq!(state.borrow().checks, 1);
    assert_eq!(
        state.borrow().failures,
        vec!["остановка теста".to_string()]
    );

    let missing = host
        .call_method(&mut rt.heap, "прерватьтест", &[])
        .expect_err("message is required");
    assert_eq!(
        missing.to_string(),
        "Недостаточно аргументов: прерватьтест"
    );
    assert_eq!(state.borrow().checks, 1);
    assert_eq!(
        state.borrow().failures,
        vec!["остановка теста".to_string()]
    );
}

#[test]
fn check_type_accepts_errorinfo_alias() {
    let mut rt = Runtime::new();
    let info = rt
        .new_object("ИнформацияОбОшибке", &[])
        .expect("error info object");
    let expected = rt.alloc_string("ErrorInfo");
    let state = Rc::new(RefCell::new(UnitTestState::default()));
    let mut host = UnitTestHost {
        state: state.clone(),
    };

    host.call_method(&mut rt.heap, "ПроверитьТип", &[info, expected])
        .expect("ПроверитьТип with ErrorInfo alias");

    assert_eq!(state.borrow().checks, 1);
    assert!(state.borrow().failures.is_empty());
}
