use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use bsl_abi::{
    NativeEntry, NativeExport, Rt, Status, STATUS_BSL, STATUS_INTERNAL, STATUS_OK, Value,
};
use bsl_runtime::aot::{
    bsl_call_builtin, bsl_member_get, bsl_rt_free, bsl_rt_internal_error, bsl_rt_new,
    bsl_rt_output_capture, bsl_rt_set_script_path, bsl_safepoint, AotRuntime,
};
use bsl_runtime::aot_test::bsl_run_test_module;
use bsl_runtime::{value_to_string, HeapObject};

thread_local! {
    static SAVED_UNIT_HOST: RefCell<Option<Value>> = RefCell::new(None);
}

static SETUP_TEMP_PATH: Mutex<Option<String>> = Mutex::new(None);
static ABORT_TEMP_PATH: Mutex<Option<String>> = Mutex::new(None);

fn new_rt(module_count: u32) -> *mut Rt {
    let rt = bsl_rt_new(module_count);
    assert!(!rt.is_null());
    rt
}

fn free_rt(rt: *mut Rt) {
    bsl_rt_free(rt);
}

fn aot<'a>(rt: *mut Rt) -> &'a mut AotRuntime {
    assert!(!rt.is_null());
    unsafe { &mut *rt.cast::<AotRuntime>() }
}

fn export(name: &'static str, function: NativeEntry) -> NativeExport {
    NativeExport {
        name_ptr: name.as_ptr(),
        name_len: name.len() as u32,
        reserved: 0,
        function,
    }
}

fn run_exports(rt: *mut Rt, exports: &[NativeExport]) -> Status {
    bsl_run_test_module(rt, exports.as_ptr(), exports.len() as u32)
}

fn output(rt: *mut Rt) -> String {
    bsl_rt_output_capture(rt)
}

fn text_of(rt: *mut Rt, value: Value) -> String {
    let aot = unsafe { &*rt.cast::<AotRuntime>() };
    value_to_string(&aot.runtime.heap, value).expect("value_to_string")
}

fn field(rt: *mut Rt, object: Value, name: &str) -> String {
    let mut out = Value::undefined();
    let status = bsl_member_get(
        rt,
        &object,
        name.as_ptr(),
        name.len() as u32,
        &mut out,
    );
    assert_eq!(status, STATUS_OK, "member {name}");
    text_of(rt, out)
}

fn current_script(rt: *mut Rt) -> Value {
    let name = "ТекущийСценарий";
    let mut out = Value::undefined();
    let status = bsl_call_builtin(
        rt,
        name.as_ptr(),
        name.len() as u32,
        std::ptr::null(),
        0,
        &mut out,
    );
    assert_eq!(status, STATUS_OK, "ТекущийСценарий");
    out
}

fn save_unit_host(value: Value) {
    SAVED_UNIT_HOST.with(|slot| *slot.borrow_mut() = Some(value));
}

fn saved_unit_host() -> Value {
    SAVED_UNIT_HOST.with(|slot| slot.borrow().clone().expect("unit host saved"))
}

fn write_temp_via_host(rt: *mut Rt, host: Value) -> String {
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    let name_value = aot
        .runtime
        .call_method(host, "ИмяВременногоФайла", &[])
        .expect("ИмяВременногоФайла");
    let path = value_to_string(&aot.runtime.heap, name_value).expect("temp path text");
    fs::write(&path, b"temp").expect("write temp file");
    path
}

fn call_assertion(rt: *mut Rt, actual: Value, comment: Option<&str>, expected: Value) -> Status {
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    let Some(assert_host) = aot.runtime.named_globals.get("ожидаем").copied() else {
        return STATUS_INTERNAL;
    };
    let args = match comment {
        Some(text) => {
            let comment_value = aot.runtime.alloc_string(text);
            vec![actual, comment_value]
        }
        None => vec![actual],
    };
    let assertion = match aot.runtime.call_method(assert_host, "Что", &args) {
        Ok(value) => value,
        Err(_) => return STATUS_INTERNAL,
    };
    match aot.runtime.call_method(assertion, "Равно", &[expected]) {
        Ok(_) => STATUS_OK,
        Err(_) => STATUS_INTERNAL,
    }
}

fn allocate_list(rt: *mut Rt, names: &[&str]) -> Value {
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    let mut values = Vec::with_capacity(names.len());
    for name in names {
        values.push(aot.runtime.alloc_string(name));
    }
    aot.runtime.alloc_array(values)
}

// ---------------------------------------------------------------------------
// Passing tests, output ordering and case-insensitive export lookup.
// ---------------------------------------------------------------------------

extern "C-unwind" fn list_two_tests(
    rt: *mut Rt,
    args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let host = unsafe { *args };
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    let Some(host_id) = host.as_obj() else {
        return aot.fail_internal("unit test host is not an object");
    };
    match aot.runtime.heap.get(host_id) {
        Ok(HeapObject::Host { type_name, .. }) if type_name == "ЮнитТестирование" => {}
        _ => return aot.fail_internal("unit test host was not installed"),
    }
    let first = aot.runtime.alloc_string("Тест1");
    let second = aot.runtime.alloc_string("Тест2");
    let list = aot.runtime.alloc_array(vec![first, second]);
    unsafe { *out = list };
    STATUS_OK
}

extern "C-unwind" fn test_prints(
    rt: *mut Rt,
    args: *const Value,
    argc: u32,
    _out: *mut Value,
) -> Status {
    assert!(args.is_null());
    assert_eq!(argc, 0);
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    let text = aot.runtime.alloc_string("привет");
    let _ = aot.runtime.call_builtin("Сообщить", &[text]);
    STATUS_OK
}

extern "C-unwind" fn test_success(
    _rt: *mut Rt,
    args: *const Value,
    argc: u32,
    _out: *mut Value,
) -> Status {
    assert!(args.is_null());
    assert_eq!(argc, 0);
    STATUS_OK
}

#[test]
fn run_test_module_reports_passing_tests_and_preserves_output_order() {
    let rt = new_rt(1);
    let exports = [
        export("ПолучитьСписокТестов", list_two_tests),
        export("Тест1", test_prints),
        export("Тест2", test_success),
    ];
    assert_eq!(run_exports(rt, &exports), STATUS_OK);
    assert_eq!(
        output(rt),
        "привет\nAOT-REPORT total=2 passed=2 failed=0 checks=0\n"
    );
    assert_eq!(aot(rt).internal_error(), None);
    assert_eq!(aot(rt).current_exception, None);
    free_rt(rt);
}

extern "C-unwind" fn list_lowercase_name(
    rt: *mut Rt,
    _args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let list = allocate_list(rt, &["теста"]);
    unsafe { *out = list };
    STATUS_OK
}

#[test]
fn export_lookup_is_case_insensitive() {
    let rt = new_rt(0);
    let exports = [
        export("получитьсписоктестов", list_lowercase_name),
        export("ТЕСТА", test_success),
    ];
    assert_eq!(run_exports(rt, &exports), STATUS_OK);
    assert_eq!(
        output(rt),
        "AOT-REPORT total=1 passed=1 failed=0 checks=0\n"
    );
    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Failures, exceptions, normalization and counts.
// ---------------------------------------------------------------------------

extern "C-unwind" fn list_mixed_tests(
    rt: *mut Rt,
    args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let host = unsafe { *args };
    save_unit_host(host);
    let list = allocate_list(rt, &["ТестОк", "ТестПадает", "ТестИсключение"]);
    unsafe { *out = list };
    STATUS_OK
}

extern "C-unwind" fn test_assertion_failure(
    rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    call_assertion(
        rt,
        Value::int(1),
        Some("первая\r\nвторая"),
        Value::int(2),
    )
}

extern "C-unwind" fn test_raises_exception(
    rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    aot.fail_bsl_message("бум\nвторая")
}

#[test]
fn run_test_module_records_failures_exceptions_and_summary_counts() {
    let rt = new_rt(1);
    let exports = [
        export("ПолучитьСписокТестов", list_mixed_tests),
        export("ТестОк", test_success),
        export("ТестПадает", test_assertion_failure),
        export("ТестИсключение", test_raises_exception),
    ];
    assert_eq!(run_exports(rt, &exports), STATUS_BSL);
    assert_eq!(
        output(rt),
        "AOT-FAIL ТестПадает: первая\\r\\nвторая: ожидалось '2', получено '1'\n\
         AOT-FAIL ТестИсключение: бум\\nвторая\n\
         AOT-REPORT total=3 passed=1 failed=2 checks=1\n"
    );
    assert_eq!(aot(rt).internal_error(), None);
    assert_eq!(aot(rt).current_exception, None);
    free_rt(rt);
}

extern "C-unwind" fn list_with_setup_failure(
    rt: *mut Rt,
    _args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let status = call_assertion(rt, Value::int(1), None, Value::int(2));
    if status != STATUS_OK {
        return status;
    }
    let list = allocate_list(rt, &["Тест1"]);
    unsafe { *out = list };
    STATUS_OK
}

#[test]
fn setup_failures_are_reported_separately_without_failing_tests() {
    let rt = new_rt(0);
    let exports = [
        export("ПолучитьСписокТестов", list_with_setup_failure),
        export("Тест1", test_success),
    ];
    assert_eq!(run_exports(rt, &exports), STATUS_BSL);
    assert_eq!(
        output(rt),
        "AOT-FAIL <setup>: ожидалось '2', получено '1'\n\
         AOT-REPORT total=1 passed=1 failed=0 checks=1\n"
    );
    assert_eq!(aot(rt).internal_error(), None);
    assert_eq!(aot(rt).current_exception, None);
    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Setup/list errors and internal aborts.
// ---------------------------------------------------------------------------

#[test]
fn run_test_module_reports_missing_list_export_deterministically() {
    let rt = new_rt(0);
    let before_roots = aot(rt).collect_roots().len();
    let exports = [export("Тест1", test_success)];
    assert_eq!(run_exports(rt, &exports), STATUS_INTERNAL);
    assert_eq!(
        aot(rt).internal_error(),
        Some("В таблице экспортов не найден метод 'ПолучитьСписокТестов'")
    );
    assert_eq!(output(rt), "");
    assert_eq!(aot(rt).current_exception, None);
    assert_eq!(aot(rt).collect_roots().len(), before_roots + 1);
    free_rt(rt);
}

extern "C-unwind" fn list_raises_with_temp(
    rt: *mut Rt,
    args: *const Value,
    argc: u32,
    _out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let host = unsafe { *args };
    let path = write_temp_via_host(rt, host);
    *SETUP_TEMP_PATH.lock().expect("lock") = Some(path);
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    aot.fail_bsl_message("ошибка списка")
}

#[test]
fn setup_list_exception_preserves_exception_and_cleans_up() {
    let rt = new_rt(0);
    *SETUP_TEMP_PATH.lock().expect("lock") = None;
    let before_roots = aot(rt).collect_roots().len();
    let exports = [export("ПолучитьСписокТестов", list_raises_with_temp)];
    assert_eq!(run_exports(rt, &exports), STATUS_BSL);
    let path = SETUP_TEMP_PATH
        .lock()
        .expect("lock")
        .clone()
        .expect("temp path recorded");
    assert!(!Path::new(&path).exists(), "temp file should be removed");
    assert_eq!(
        aot(rt).current_exception_description().as_deref(),
        Some("ошибка списка")
    );
    assert!(aot(rt).current_exception.is_some());
    assert_eq!(aot(rt).internal_error(), None);
    assert_eq!(output(rt), "");
    // Named global `Ожидаем` and the preserved current exception remain rooted;
    // the test-runner host roots are cleared.
    assert_eq!(aot(rt).collect_roots().len(), before_roots + 2);
    free_rt(rt);
}

extern "C-unwind" fn list_returns_non_array(
    rt: *mut Rt,
    _args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let _ = rt;
    unsafe { *out = Value::int(5) };
    STATUS_OK
}

#[test]
fn invalid_test_list_is_internal_error_and_cleans_up() {
    let rt = new_rt(0);
    let before_roots = aot(rt).collect_roots().len();
    let exports = [export("ПолучитьСписокТестов", list_returns_non_array)];
    assert_eq!(run_exports(rt, &exports), STATUS_INTERNAL);
    assert_eq!(
        aot(rt).internal_error(),
        Some(
            "Некорректный список тестов: ПолучитьСписокТестов должен вернуть Массив, получен тип Число"
        )
    );
    assert_eq!(output(rt), "");
    assert_eq!(aot(rt).current_exception, None);
    assert_eq!(aot(rt).collect_roots().len(), before_roots + 1);
    free_rt(rt);
}

extern "C-unwind" fn list_missing_method(
    rt: *mut Rt,
    _args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let list = allocate_list(rt, &["ОтсутствующийМетод"]);
    unsafe { *out = list };
    STATUS_OK
}

#[test]
fn missing_test_method_is_internal_error_and_cleans_up() {
    let rt = new_rt(0);
    let before_roots = aot(rt).collect_roots().len();
    let exports = [export("ПолучитьСписокТестов", list_missing_method)];
    assert_eq!(run_exports(rt, &exports), STATUS_INTERNAL);
    assert_eq!(
        aot(rt).internal_error(),
        Some("В таблице экспортов не найден метод 'ОтсутствующийМетод'")
    );
    assert_eq!(output(rt), "");
    assert_eq!(aot(rt).collect_roots().len(), before_roots + 1);
    free_rt(rt);
}

extern "C-unwind" fn list_abort_test(
    rt: *mut Rt,
    args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let host = unsafe { *args };
    save_unit_host(host);
    let list = allocate_list(rt, &["ТестАвария"]);
    unsafe { *out = list };
    STATUS_OK
}

extern "C-unwind" fn test_aborts_with_temp(
    rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    let host = saved_unit_host();
    let path = write_temp_via_host(rt, host);
    *ABORT_TEMP_PATH.lock().expect("lock") = Some(path);
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    aot.fail_internal("катастрофа")
}

#[test]
fn test_internal_status_aborts_without_report_and_cleans_up() {
    let rt = new_rt(0);
    *ABORT_TEMP_PATH.lock().expect("lock") = None;
    let before_roots = aot(rt).collect_roots().len();
    let exports = [
        export("ПолучитьСписокТестов", list_abort_test),
        export("ТестАвария", test_aborts_with_temp),
    ];
    assert_eq!(run_exports(rt, &exports), STATUS_INTERNAL);
    assert_eq!(aot(rt).internal_error(), Some("катастрофа"));
    let path = ABORT_TEMP_PATH
        .lock()
        .expect("lock")
        .clone()
        .expect("temp path recorded");
    assert!(!Path::new(&path).exists(), "temp file should be removed");
    assert_eq!(output(rt), "");
    assert_eq!(aot(rt).collect_roots().len(), before_roots + 1);
    free_rt(rt);
}

extern "C-unwind" fn list_status_seven(
    rt: *mut Rt,
    _args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let list = allocate_list(rt, &["ТестКод7"]);
    unsafe { *out = list };
    STATUS_OK
}

extern "C-unwind" fn test_returns_status_seven(
    _rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    7
}

#[test]
fn unexpected_test_status_aborts_with_deterministic_internal_error() {
    let rt = new_rt(0);
    let before_roots = aot(rt).collect_roots().len();
    let exports = [
        export("ПолучитьСписокТестов", list_status_seven),
        export("ТестКод7", test_returns_status_seven),
    ];
    assert_eq!(run_exports(rt, &exports), STATUS_INTERNAL);
    assert_eq!(
        aot(rt).internal_error(),
        Some("Метод 'ТестКод7' завершился с некорректным статусом 7")
    );
    assert_eq!(output(rt), "");
    assert_eq!(aot(rt).collect_roots().len(), before_roots + 1);
    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Argument and export-table validation.
// ---------------------------------------------------------------------------

#[test]
fn run_test_module_validates_rt_and_export_table_arguments() {
    let rt = new_rt(1);
    let exports = [export("ПолучитьСписокТестов", list_two_tests)];
    assert_eq!(
        bsl_run_test_module(
            std::ptr::null_mut(),
            exports.as_ptr(),
            exports.len() as u32
        ),
        STATUS_INTERNAL
    );
    assert_eq!(bsl_rt_internal_error(std::ptr::null_mut()), None);

    // Null pointer with zero length is an empty export table, not a slice.
    assert_eq!(bsl_run_test_module(rt, std::ptr::null(), 0), STATUS_INTERNAL);
    assert_eq!(
        aot(rt).internal_error(),
        Some("В таблице экспортов не найден метод 'ПолучитьСписокТестов'")
    );

    // Null pointer with non-zero length is rejected before slicing.
    assert_eq!(bsl_run_test_module(rt, std::ptr::null(), 1), STATUS_INTERNAL);
    assert_eq!(
        aot(rt).internal_error(),
        Some("Нулевой указатель таблицы экспортов")
    );

    // Misaligned pointer is rejected before slicing.
    let storage = [0u64; 8];
    let misaligned =
        unsafe { (storage.as_ptr() as *const u8).add(1) as *const NativeExport };
    assert_eq!(bsl_run_test_module(rt, misaligned, 1), STATUS_INTERNAL);
    assert_eq!(
        aot(rt).internal_error(),
        Some("Некорректное выравнивание таблицы экспортов")
    );

    // Invalid name pointers/UTF-8 are rejected without calling entries.
    let bad_name = [NativeExport {
        name_ptr: std::ptr::null(),
        name_len: 1,
        reserved: 0,
        function: test_success,
    }];
    assert_eq!(run_exports(rt, &bad_name), STATUS_INTERNAL);
    assert_eq!(
        aot(rt).internal_error(),
        Some("Нулевой указатель имени экспорта")
    );

    let invalid_utf8 = [0xFFu8, 0xFE];
    let bad_utf8 = [NativeExport {
        name_ptr: invalid_utf8.as_ptr(),
        name_len: invalid_utf8.len() as u32,
        reserved: 0,
        function: test_success,
    }];
    assert_eq!(run_exports(rt, &bad_utf8), STATUS_INTERNAL);
    assert!(aot(rt)
        .internal_error()
        .unwrap_or("")
        .contains("Некорректная UTF-8 строка имени экспорта"));
    assert_eq!(output(rt), "");
    free_rt(rt);
}

// ---------------------------------------------------------------------------
// GC stress and script path metadata.
// ---------------------------------------------------------------------------

extern "C-unwind" fn list_gc_stress(
    rt: *mut Rt,
    args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert_eq!(argc, 1);
    let host = unsafe { *args };
    for _ in 0..4 {
        bsl_safepoint(rt);
    }
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    let Some(host_id) = host.as_obj() else {
        return aot.fail_internal("unit test host is not an object");
    };
    match aot.runtime.heap.get(host_id) {
        Ok(HeapObject::Host { type_name, .. }) if type_name == "ЮнитТестирование" => {}
        _ => return aot.fail_internal("unit test host was collected"),
    }
    let name = aot.runtime.alloc_string("ТестGC");
    let list = aot.runtime.alloc_array(vec![name]);
    unsafe { *out = list };
    STATUS_OK
}

extern "C-unwind" fn test_gc_stress(
    rt: *mut Rt,
    args: *const Value,
    argc: u32,
    _out: *mut Value,
) -> Status {
    assert!(args.is_null());
    assert_eq!(argc, 0);
    for _ in 0..4 {
        bsl_safepoint(rt);
    }
    call_assertion(rt, Value::int(7), None, Value::int(7))
}

#[test]
fn run_test_module_roots_hosts_and_report_under_gc_stress() {
    let rt = new_rt(1);
    aot(rt).set_gc_stress(true);
    let exports = [
        export("ПолучитьСписокТестов", list_gc_stress),
        export("ТестGC", test_gc_stress),
    ];
    assert_eq!(run_exports(rt, &exports), STATUS_OK);
    assert_eq!(
        output(rt),
        "AOT-REPORT total=1 passed=1 failed=0 checks=1\n"
    );
    assert!(aot(rt).collections() > 0, "GC stress should collect");
    assert!(aot(rt).gc_stress());
    assert_eq!(aot(rt).internal_error(), None);
    free_rt(rt);
}

#[test]
fn script_path_helper_feeds_current_script_metadata() {
    let rt = new_rt(0);

    // Default metadata is empty when no script path was set.
    assert_eq!(aot(rt).script_path(), None);
    let script = current_script(rt);
    assert_eq!(field(rt, script, "Источник"), "");
    assert_eq!(field(rt, script, "Каталог"), "");
    assert_eq!(field(rt, script, "Имя"), "");

    let path = if cfg!(windows) {
        r"C:\Проекты\Тест\сценарий.os"
    } else {
        "/проекты/тест/сценарий.os"
    };
    let expected_catalog = if cfg!(windows) {
        r"C:\Проекты\Тест"
    } else {
        "/проекты/тест"
    };
    assert_eq!(
        bsl_rt_set_script_path(rt, path.as_ptr(), path.len() as u32),
        STATUS_OK
    );
    assert_eq!(aot(rt).script_path(), Some(Path::new(path)));

    let name = "ТЕКУЩИЙСЦЕНАРИЙ";
    let mut out = Value::undefined();
    assert_eq!(
        bsl_call_builtin(
            rt,
            name.as_ptr(),
            name.len() as u32,
            std::ptr::null(),
            0,
            &mut out
        ),
        STATUS_OK
    );
    assert_eq!(field(rt, out, "Источник"), path);
    assert_eq!(field(rt, out, "Каталог"), expected_catalog);
    assert_eq!(field(rt, out, "Имя"), "сценарий.os");

    // Cyrillic/backslash text round-trips in Источник on every platform.
    let backslash = r"C:\Проекты\сценарий.os";
    assert_eq!(
        bsl_rt_set_script_path(rt, backslash.as_ptr(), backslash.len() as u32),
        STATUS_OK
    );
    let script = current_script(rt);
    assert_eq!(field(rt, script, "Источник"), backslash);

    // Null pointer with zero length stores an empty path.
    assert_eq!(bsl_rt_set_script_path(rt, std::ptr::null(), 0), STATUS_OK);
    assert_eq!(aot(rt).script_path(), Some(Path::new("")));
    let script = current_script(rt);
    assert_eq!(field(rt, script, "Источник"), "");
    assert_eq!(field(rt, script, "Каталог"), "");
    assert_eq!(field(rt, script, "Имя"), "");

    // Null pointer with non-zero length and invalid UTF-8 fail internally and
    // leave the stored path unchanged.
    assert_eq!(
        bsl_rt_set_script_path(rt, std::ptr::null(), 1),
        STATUS_INTERNAL
    );
    assert_eq!(aot(rt).internal_error(), Some("Нулевой указатель строки"));
    assert_eq!(aot(rt).script_path(), Some(Path::new("")));
    aot(rt).internal_error = None;

    let invalid = [0xFFu8, 0xFE];
    assert_eq!(
        bsl_rt_set_script_path(rt, invalid.as_ptr(), invalid.len() as u32),
        STATUS_INTERNAL
    );
    assert!(aot(rt)
        .internal_error()
        .unwrap_or("")
        .contains("Некорректная UTF-8 строка"));
    assert_eq!(aot(rt).script_path(), Some(Path::new("")));

    // Null runtime is a status-only failure.
    assert_eq!(
        bsl_rt_set_script_path(std::ptr::null_mut(), path.as_ptr(), path.len() as u32),
        STATUS_INTERNAL
    );
    free_rt(rt);
}
