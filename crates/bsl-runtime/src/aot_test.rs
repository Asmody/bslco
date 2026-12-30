//! Static AOT test runner exposed through `bsl_run_test_module`.
//!
//! The runner installs fresh unit-test host objects, invokes the module's
//! `ПолучитьСписокТестов` export and each exported test method directly via
//! `NativeEntry`, records assertion failures and uncaught BSL exceptions, and
//! appends deterministic `AOT-FAIL`/`AOT-REPORT` lines to the captured output.
//!
//! These are `#[no_mangle]` C ABI symbols with the same pointer contract as
//! the rest of the AOT helpers (see `aot.rs`); clippy's
//! `not_unsafe_ptr_arg_deref` is silenced for the module.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

use bsl_abi::{NativeExport, Rt, Status, Value, STATUS_BSL, STATUS_INTERNAL, STATUS_OK};

use crate::aot::AotRuntime;
use crate::test_host::{
    cleanup_temp_files, extract_test_names, AssertRootHost, UnitTestHost, UnitTestState,
};

const LIST_EXPORT_NAME: &str = "ПолучитьСписокТестов";
const LIST_EXPORT_NAME_LOWER: &str = "получитьсписоктестов";

struct Failure {
    test: String,
    message: String,
}

struct RunnerCleanup {
    rt: *mut Rt,
    state: Option<Rc<RefCell<UnitTestState>>>,
}

impl Drop for RunnerCleanup {
    fn drop(&mut self) {
        if self.rt.is_null() {
            return;
        }
        if let Some(state) = &self.state {
            cleanup_temp_files(state);
            if let Ok(mut state) = state.try_borrow_mut() {
                state.current_test = None;
            }
        }
        // SAFETY: `rt` is the live runtime pointer supplied to the runner and
        // no `&mut AotRuntime` is alive while the guard is dropped.
        let aot = unsafe { &mut *self.rt.cast::<AotRuntime>() };
        aot.test_roots.clear();
    }
}

fn record_internal(rt: *mut Rt, message: impl Into<String>) -> Status {
    if rt.is_null() {
        return STATUS_INTERNAL;
    }
    // SAFETY: caller provides a live runtime pointer; no borrow is held across
    // native calls.
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    aot.fail_internal(message)
}

fn read_export_name(export: &NativeExport) -> Result<String, String> {
    if export.name_len == 0 {
        return Ok(String::new());
    }
    if export.name_ptr.is_null() {
        return Err("Нулевой указатель имени экспорта".to_string());
    }
    if export.name_len as usize > isize::MAX as usize {
        return Err("Некорректная длина имени экспорта".to_string());
    }
    // SAFETY: non-null pointer with a non-zero length from a validated export
    // table; the ABI requires UTF-8 bytes for `name_len` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(export.name_ptr, export.name_len as usize) };
    std::str::from_utf8(bytes)
        .map(str::to_string)
        .map_err(|error| format!("Некорректная UTF-8 строка имени экспорта: {error}"))
}

fn collect_new_failures(
    state: &Rc<RefCell<UnitTestState>>,
    before: usize,
    test: &str,
    failures: &mut Vec<Failure>,
) -> bool {
    let mut state = state.borrow_mut();
    let mut any = false;
    for message in state.failures.drain(before..) {
        failures.push(Failure {
            test: test.to_string(),
            message,
        });
        any = true;
    }
    any
}

fn normalize_message(message: &str) -> String {
    let mut normalized = String::with_capacity(message.len());
    for ch in message.chars() {
        match ch {
            '\r' => normalized.push_str("\\r"),
            '\n' => normalized.push_str("\\n"),
            _ => normalized.push(ch),
        }
    }
    normalized
}

/// Runs a statically compiled test module's export table.
///
/// # Safety
///
/// `rt` must be a live pointer returned by [`crate::aot::bsl_rt_new`], and each
/// export name pointer must reference `name_len` readable UTF-8 bytes.
pub(crate) unsafe fn run_test_module(rt: *mut Rt, exports: &[NativeExport]) -> Status {
    if rt.is_null() {
        return STATUS_INTERNAL;
    }
    let mut cleanup = RunnerCleanup { rt, state: None };

    let mut export_indices: HashMap<String, usize> = HashMap::with_capacity(exports.len());
    for (index, export) in exports.iter().enumerate() {
        let name = match read_export_name(export) {
            Ok(name) => name,
            Err(message) => return record_internal(rt, message),
        };
        let lower = crate::ops::lower_name(&name).into_owned();
        export_indices.entry(lower).or_insert(index);
    }

    let state = Rc::new(RefCell::new(UnitTestState::default()));
    cleanup.state = Some(state.clone());
    let unit_host;
    let assert_host;
    {
        // SAFETY: no other AotRuntime reference is alive here.
        let aot = &mut *rt.cast::<AotRuntime>();
        unit_host = aot.runtime.add_host(Box::new(UnitTestHost {
            state: state.clone(),
        }));
        assert_host = aot
            .runtime
            .add_host(Box::new(AssertRootHost::new(state.clone())));
        aot.runtime.set_named_global("Ожидаем", assert_host);
        aot.test_roots.clear();
        aot.test_roots.push(unit_host);
        aot.test_roots.push(assert_host);
    }

    let Some(&list_index) = export_indices.get(LIST_EXPORT_NAME_LOWER) else {
        return record_internal(
            rt,
            format!("В таблице экспортов не найден метод '{LIST_EXPORT_NAME}'"),
        );
    };

    let list_fn = exports[list_index].function;
    let mut list_out = Value::undefined();
    let list_args = [unit_host];
    // No `&mut AotRuntime` may be alive across the native call.
    let list_status = list_fn(rt, list_args.as_ptr(), 1, &mut list_out);
    // Root the returned list immediately, before any other runtime entry point.
    {
        let aot = &mut *rt.cast::<AotRuntime>();
        aot.test_roots.push(list_out);
    }
    match list_status {
        STATUS_OK => {}
        STATUS_BSL => return STATUS_BSL,
        other => {
            let aot = &mut *rt.cast::<AotRuntime>();
            if aot.internal_error.is_none() {
                aot.internal_error =
                    Some(format!("Ошибка получения списка тестов: статус {other}"));
            }
            return STATUS_INTERNAL;
        }
    }

    let extraction = {
        let aot = &*rt.cast::<AotRuntime>();
        extract_test_names(&aot.runtime.heap, list_out)
    };
    {
        let aot = &mut *rt.cast::<AotRuntime>();
        let _ = aot.test_roots.pop();
    }
    let names = match extraction {
        Ok(names) => names,
        Err(message) => {
            return record_internal(rt, format!("Некорректный список тестов: {message}"));
        }
    };

    let mut failures = Vec::new();
    {
        let mut state_ref = state.borrow_mut();
        for message in state_ref.failures.drain(..) {
            failures.push(Failure {
                test: "<setup>".to_string(),
                message,
            });
        }
    }

    let total_tests = names.len();
    let mut failed_tests = 0usize;
    for name in &names {
        state.borrow_mut().current_test = Some(name.clone());
        let before = state.borrow().failures.len();
        let lower = crate::ops::lower_name(name);
        let Some(&export_index) = export_indices.get(lower.as_ref()) else {
            return record_internal(rt, format!("В таблице экспортов не найден метод '{name}'"));
        };
        let test_fn = exports[export_index].function;
        let mut test_out = Value::undefined();
        // No `&mut AotRuntime` may be alive across the native call.
        let status = test_fn(rt, std::ptr::null(), 0, &mut test_out);
        let mut test_failed = false;
        match status {
            STATUS_OK => {
                test_failed |= collect_new_failures(&state, before, name, &mut failures);
            }
            STATUS_BSL => {
                let _ = collect_new_failures(&state, before, name, &mut failures);
                let description = {
                    let aot = &mut *rt.cast::<AotRuntime>();
                    let description = aot.current_exception_description().unwrap_or_default();
                    aot.current_exception = None;
                    description
                };
                failures.push(Failure {
                    test: name.clone(),
                    message: description,
                });
                test_failed = true;
            }
            other => {
                let aot = &mut *rt.cast::<AotRuntime>();
                if aot.internal_error.is_none() {
                    aot.internal_error = Some(format!(
                        "Метод '{name}' завершился с некорректным статусом {other}"
                    ));
                }
                return STATUS_INTERNAL;
            }
        }
        cleanup_temp_files(&state);
        state.borrow_mut().current_test = None;
        if test_failed {
            failed_tests += 1;
        }
    }

    let checks = state.borrow().checks;
    let passed_tests = total_tests - failed_tests;
    let mut report = String::new();
    for failure in &failures {
        let message = normalize_message(&failure.message);
        let _ = writeln!(report, "AOT-FAIL {}: {}", failure.test, message);
    }
    let _ = writeln!(
        report,
        "AOT-REPORT total={total_tests} passed={passed_tests} failed={failed_tests} checks={checks}"
    );
    {
        let aot = &mut *rt.cast::<AotRuntime>();
        aot.append_output(&report);
    }
    {
        let aot = &mut *rt.cast::<AotRuntime>();
        aot.current_exception = None;
    }
    if failed_tests > 0 || !failures.is_empty() {
        STATUS_BSL
    } else {
        STATUS_OK
    }
}

/// Runs a statically compiled test module export table.
///
/// Returns [`STATUS_OK`] when all tests pass, [`STATUS_BSL`] for test/setup
/// failures, or [`STATUS_INTERNAL`] for invalid inputs and internal errors.
#[no_mangle]
pub extern "C" fn bsl_run_test_module(
    rt: *mut Rt,
    exports_ptr: *const NativeExport,
    exports_len: u32,
) -> Status {
    if rt.is_null() {
        return STATUS_INTERNAL;
    }
    // SAFETY: `rt` is non-null; shadow frames present before the runner run
    // belong to the caller and must survive a panic unwind above them.
    let entry_frame_depth = unsafe { (&mut *rt.cast::<AotRuntime>()).frames.len() };
    let result = catch_unwind(AssertUnwindSafe(|| {
        if exports_len > 0 {
            if exports_ptr.is_null() {
                return record_internal(rt, "Нулевой указатель таблицы экспортов");
            }
            if !(exports_ptr as usize).is_multiple_of(std::mem::align_of::<NativeExport>()) {
                return record_internal(rt, "Некорректное выравнивание таблицы экспортов");
            }
            if exports_len as usize > isize::MAX as usize / std::mem::size_of::<NativeExport>() {
                return record_internal(rt, "Некорректная длина таблицы экспортов");
            }
        }
        let exports: &[NativeExport] = if exports_len == 0 {
            &[]
        } else {
            // SAFETY: non-null, aligned and length-checked above.
            unsafe { std::slice::from_raw_parts(exports_ptr, exports_len as usize) }
        };
        // SAFETY: the external ABI contract requires a live runtime pointer and
        // readable export names.
        unsafe { run_test_module(rt, exports) }
    }));
    match result {
        Ok(status) => status,
        Err(_) => {
            // SAFETY: `rt` is non-null; any runner-local guard already cleaned
            // up on unwind, and this final pass clears roots defensively.
            unsafe {
                let aot = &mut *rt.cast::<AotRuntime>();
                aot.frames.truncate(entry_frame_depth);
                aot.call_depth = aot.call_depth.min(entry_frame_depth);
                aot.test_roots.clear();
                aot.internal_error =
                    Some("Паника во время выполнения AOT-тест-раннера".to_string());
            }
            STATUS_INTERNAL
        }
    }
}
