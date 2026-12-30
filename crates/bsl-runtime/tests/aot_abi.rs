use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use bsl_abi::{FrameDesc, Rt, Status, Value, ValueTag, STATUS_BSL, STATUS_INTERNAL, STATUS_OK};
use bsl_runtime::aot::*;
use bsl_runtime::{
    parse_date_literal, parse_number_literal, type_name, value_to_string, AotRuntime,
    CallableValue, DateLiteral, Heap, HostObject, ModuleState, NumberLiteral, Runtime,
    RuntimeError,
};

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

fn text(rt: *mut Rt, value: Value) -> String {
    let heap = &aot(rt).runtime.heap;
    value_to_string(heap, value).expect("value_to_string")
}

fn describe(rt: *mut Rt) -> String {
    aot(rt).exception_description().unwrap_or_default()
}

fn const_string(rt: *mut Rt, raw: &str) -> Value {
    let mut out = Value::undefined();
    let status = bsl_const_string(rt, raw.as_ptr(), raw.len() as u32, &mut out);
    assert_eq!(status, STATUS_OK, "const string {raw:?}");
    out
}

fn const_number(rt: *mut Rt, raw: &str) -> Value {
    let mut out = Value::undefined();
    let status = bsl_const_number(rt, raw.as_ptr(), raw.len() as u32, &mut out);
    assert_eq!(status, STATUS_OK, "const number {raw:?}");
    out
}

fn const_date(rt: *mut Rt, raw: &str) -> Value {
    let mut out = Value::undefined();
    let status = bsl_const_date(rt, raw.as_ptr(), raw.len() as u32, &mut out);
    assert_eq!(status, STATUS_OK, "const date {raw:?}");
    out
}

fn call_builtin(rt: *mut Rt, name: &str, args: &[Value], out: &mut Value) -> Status {
    let args_ptr = if args.is_empty() {
        std::ptr::null()
    } else {
        args.as_ptr()
    };
    bsl_call_builtin(
        rt,
        name.as_ptr(),
        name.len() as u32,
        args_ptr,
        args.len() as u32,
        out,
    )
}

fn call_builtin_with_raw(
    rt: *mut Rt,
    name: &str,
    args: *const Value,
    argc: u32,
    out: &mut Value,
) -> Status {
    bsl_call_builtin(rt, name.as_ptr(), name.len() as u32, args, argc, out)
}

fn call_dynamic(rt: *mut Rt, callee: &Value, args: &[Value], out: &mut Value) -> Status {
    let args_ptr = if args.is_empty() {
        std::ptr::null()
    } else {
        args.as_ptr()
    };
    bsl_call_dynamic(rt, callee, args_ptr, args.len() as u32, out)
}

fn new_object(rt: *mut Rt, type_name: &str, args: &[Value]) -> Value {
    let args_ptr = if args.is_empty() {
        std::ptr::null()
    } else {
        args.as_ptr()
    };
    let mut out = Value::undefined();
    let status = bsl_new(
        rt,
        type_name.as_ptr(),
        type_name.len() as u32,
        args_ptr,
        args.len() as u32,
        &mut out,
    );
    assert_eq!(status, STATUS_OK, "new {type_name}");
    out
}

fn bound_method(rt: *mut Rt, receiver: Value, name: &str) -> Value {
    let mut out = Value::undefined();
    let status = bsl_member_get(rt, &receiver, name.as_ptr(), name.len() as u32, &mut out);
    assert_eq!(status, STATUS_OK, "member {name}");
    out
}

fn builtin_value(rt: *mut Rt, name: &str, args: &[Value]) -> Value {
    let mut out = Value::undefined();
    let status = call_builtin(rt, name, args, &mut out);
    assert_eq!(status, STATUS_OK, "builtin {name}");
    out
}

fn error_builtin(rt: *mut Rt, name: &str, args: &[Value]) -> String {
    let value = builtin_value(rt, name, args);
    text(rt, value)
}

fn slot_ptr(slot: &mut Value) -> *mut Value {
    slot as *mut Value
}

extern "C-unwind" fn dummy_entry(
    _rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    STATUS_OK
}

// ---------------------------------------------------------------------------
// Tests for the Runtime output buffer / Сообщить capture.
// ---------------------------------------------------------------------------

#[test]
fn runtime_report_captures_output_and_exposes_buffer_api() {
    let mut rt = Runtime::new();
    let text = rt.alloc_string("тест");
    let status = rt.alloc_string("статус");

    assert_eq!(rt.output(), "");
    assert_eq!(
        rt.call_builtin("Сообщить", &[text]).unwrap().tag(),
        ValueTag::Undefined
    );
    assert_eq!(rt.output(), "тест\n");
    assert_eq!(
        rt.call_builtin("Сообщить", &[text, status]).unwrap().tag(),
        ValueTag::Undefined
    );
    assert_eq!(rt.output(), "тест\nтест\n");

    assert_eq!(rt.take_output(), "тест\nтест\n");
    assert_eq!(rt.output(), "");

    let number = Value::int(42);
    rt.call_builtin("Сообщить", &[number]).unwrap();
    assert_eq!(rt.output(), "42\n");
    rt.clear_output();
    assert_eq!(rt.output(), "");

    assert!(matches!(
        rt.call_builtin("Сообщить", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        rt.call_builtin("Сообщить", &[text, status, text]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert_eq!(rt.output(), "");
}

#[test]
fn aot_output_capture_and_flush_helpers() {
    let rt = new_rt(0);
    let mut out = Value::undefined();

    let greeting = const_string(rt, "\"привет\"");
    assert_eq!(
        call_builtin(rt, "Сообщить", &[greeting], &mut out),
        STATUS_OK
    );
    assert_eq!(out.tag(), ValueTag::Undefined);
    assert_eq!(bsl_rt_output_capture(rt), "привет\n");

    let number = Value::int(42);
    let status = const_string(rt, "\"статус\"");
    assert_eq!(
        call_builtin(rt, "Сообщить", &[number, status], &mut out),
        STATUS_OK
    );
    assert_eq!(bsl_rt_output_capture(rt), "привет\n42\n");

    bsl_rt_flush_output(rt);
    assert_eq!(bsl_rt_output_capture(rt), "");
    assert_eq!(aot(rt).output, "");

    // Flushing/flushing null and printing null are safe no-ops.
    bsl_rt_flush_output(std::ptr::null_mut());
    bsl_rt_print_exception(std::ptr::null_mut());
    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Module registration and initialization states.
// ---------------------------------------------------------------------------

static ENTRY_OK_CALLS: AtomicUsize = AtomicUsize::new(0);

extern "C-unwind" fn entry_ok(
    rt: *mut Rt,
    args: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    assert!(args.is_null());
    assert_eq!(argc, 0);
    assert!(out.is_null());
    ENTRY_OK_CALLS.fetch_add(1, Ordering::SeqCst);
    let raw = "\"инициализировано\"";
    let mut value = Value::undefined();
    let status = bsl_const_string(rt, raw.as_ptr(), raw.len() as u32, &mut value);
    if status != STATUS_OK {
        return status;
    }
    bsl_global_set(rt, 0, 0, &value)
}

#[test]
fn module_init_runs_once_and_preserves_globals() {
    ENTRY_OK_CALLS.store(0, Ordering::SeqCst);
    let rt = new_rt(1);
    let mut out = Value::undefined();

    let status = bsl_rt_register_module(rt, 0, 1, entry_ok);
    assert_eq!(status, STATUS_OK);
    assert_eq!(aot(rt).modules[0], ModuleState::Uninitialized);

    assert_eq!(bsl_ensure_module(rt, 0), STATUS_OK);
    assert_eq!(ENTRY_OK_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(aot(rt).modules[0], ModuleState::Initialized);

    assert_eq!(bsl_global_get(rt, 0, 0, &mut out), STATUS_OK);
    assert_eq!(text(rt, out), "инициализировано");

    assert_eq!(bsl_ensure_module(rt, 0), STATUS_OK);
    assert_eq!(ENTRY_OK_CALLS.load(Ordering::SeqCst), 1);

    // Unknown modules are BSL errors, matching the VM.
    assert_eq!(bsl_ensure_module(rt, 5), STATUS_BSL);
    assert!(describe(rt).contains("Неизвестный модуль"));
    free_rt(rt);
}

static ORDER_LOG: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static GC_STRESS_ENV_LOCK: Mutex<()> = Mutex::new(());
static ORDER_CALLS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

fn report(rt: *mut Rt, raw_literal: &str) -> Status {
    let raw = format!("\"{raw_literal}\"");
    let mut value = Value::undefined();
    let status = bsl_const_string(rt, raw.as_ptr(), raw.len() as u32, &mut value);
    if status != STATUS_OK {
        return status;
    }
    let mut out = Value::undefined();
    bsl_call_builtin(
        rt,
        "Сообщить".as_ptr(),
        "Сообщить".len() as u32,
        &value,
        1,
        &mut out,
    )
}

extern "C-unwind" fn entry_order0(
    rt: *mut Rt,
    _args: *const Value,
    argc: u32,
    _out: *mut Value,
) -> Status {
    assert_eq!(argc, 0);
    ORDER_CALLS[0].fetch_add(1, Ordering::SeqCst);
    ORDER_LOG.lock().unwrap().push(0);
    report(rt, "модуль 0")
}

extern "C-unwind" fn entry_order1(
    rt: *mut Rt,
    _args: *const Value,
    argc: u32,
    _out: *mut Value,
) -> Status {
    assert_eq!(argc, 0);
    ORDER_CALLS[1].fetch_add(1, Ordering::SeqCst);
    let status = bsl_ensure_module(rt, 0);
    if status != STATUS_OK {
        return status;
    }
    ORDER_LOG.lock().unwrap().push(1);
    report(rt, "модуль 1")
}

#[test]
fn module_init_dependencies_are_lazy_and_output_ordered() {
    ORDER_LOG.lock().unwrap().clear();
    ORDER_CALLS[0].store(0, Ordering::SeqCst);
    ORDER_CALLS[1].store(0, Ordering::SeqCst);

    let rt = new_rt(2);
    assert_eq!(bsl_rt_register_module(rt, 0, 0, entry_order0), STATUS_OK);
    assert_eq!(bsl_rt_register_module(rt, 1, 0, entry_order1), STATUS_OK);

    assert_eq!(bsl_ensure_module(rt, 1), STATUS_OK);
    assert_eq!(*ORDER_LOG.lock().unwrap(), vec![0, 1]);
    assert_eq!(ORDER_CALLS[0].load(Ordering::SeqCst), 1);
    assert_eq!(ORDER_CALLS[1].load(Ordering::SeqCst), 1);
    assert_eq!(bsl_rt_output_capture(rt), "модуль 0\nмодуль 1\n");

    // Ensuring both again is idempotent.
    assert_eq!(bsl_ensure_module(rt, 0), STATUS_OK);
    assert_eq!(bsl_ensure_module(rt, 1), STATUS_OK);
    assert_eq!(ORDER_CALLS[0].load(Ordering::SeqCst), 1);
    assert_eq!(ORDER_CALLS[1].load(Ordering::SeqCst), 1);
    free_rt(rt);
}

static CYCLE_CALLS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

extern "C-unwind" fn entry_cycle0(
    rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    CYCLE_CALLS[0].fetch_add(1, Ordering::SeqCst);
    bsl_ensure_module(rt, 1)
}

extern "C-unwind" fn entry_cycle1(
    rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    CYCLE_CALLS[1].fetch_add(1, Ordering::SeqCst);
    bsl_ensure_module(rt, 0)
}

#[test]
fn module_init_cycle_is_a_catchable_bsl_error() {
    CYCLE_CALLS[0].store(0, Ordering::SeqCst);
    CYCLE_CALLS[1].store(0, Ordering::SeqCst);
    let rt = new_rt(2);
    assert_eq!(bsl_rt_register_module(rt, 0, 0, entry_cycle0), STATUS_OK);
    assert_eq!(bsl_rt_register_module(rt, 1, 0, entry_cycle1), STATUS_OK);

    assert_eq!(bsl_ensure_module(rt, 0), STATUS_BSL);
    assert!(describe(rt).contains("Циклическая инициализация модуля"));
    assert_eq!(aot(rt).modules[0], ModuleState::Initializing);
    assert_eq!(aot(rt).modules[1], ModuleState::Initializing);
    assert_eq!(CYCLE_CALLS[0].load(Ordering::SeqCst), 1);
    assert_eq!(CYCLE_CALLS[1].load(Ordering::SeqCst), 1);

    // The failed module remains in the initializing state like the VM.
    assert_eq!(bsl_ensure_module(rt, 0), STATUS_BSL);
    assert_eq!(CYCLE_CALLS[0].load(Ordering::SeqCst), 1);
    free_rt(rt);
}

static FAIL_CALLS: AtomicUsize = AtomicUsize::new(0);

extern "C-unwind" fn entry_fail(
    rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    FAIL_CALLS.fetch_add(1, Ordering::SeqCst);
    let message = "сбой инициализации";
    bsl_raise_message(rt, message.as_ptr(), message.len() as u32)
}

#[test]
fn module_init_error_propagates_and_keeps_exception_description() {
    FAIL_CALLS.store(0, Ordering::SeqCst);
    let rt = new_rt(1);
    assert_eq!(bsl_rt_register_module(rt, 0, 0, entry_fail), STATUS_OK);

    assert_eq!(bsl_ensure_module(rt, 0), STATUS_BSL);
    assert_eq!(describe(rt), "сбой инициализации");
    assert_eq!(FAIL_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(aot(rt).modules[0], ModuleState::Initializing);

    // A retry reports the cycle error rather than invoking the entry again.
    assert_eq!(bsl_ensure_module(rt, 0), STATUS_BSL);
    assert!(describe(rt).contains("Циклическая инициализация модуля"));
    assert_eq!(FAIL_CALLS.load(Ordering::SeqCst), 1);
    free_rt(rt);
}

extern "C-unwind" fn entry_internal(
    rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    let mut out = Value::undefined();
    let name = "Вычислить";
    bsl_call_builtin(
        rt,
        name.as_ptr(),
        name.len() as u32,
        std::ptr::null(),
        0,
        &mut out,
    )
}

#[test]
fn module_init_internal_status_is_not_a_bsl_exception() {
    let rt = new_rt(1);
    assert_eq!(bsl_rt_register_module(rt, 0, 0, entry_internal), STATUS_OK);
    assert_eq!(bsl_ensure_module(rt, 0), STATUS_INTERNAL);
    assert_eq!(aot(rt).current_exception, None);
    assert!(aot(rt)
        .internal_error
        .as_deref()
        .unwrap_or("")
        .contains("Вычислить"));
    assert!(bsl_rt_internal_error(rt)
        .unwrap_or_default()
        .contains("Вычислить"));
    free_rt(rt);
}

extern "C-unwind" fn entry_panic(
    _rt: *mut Rt,
    _args: *const Value,
    _argc: u32,
    _out: *mut Value,
) -> Status {
    panic!("намеренная паника модуля")
}

#[test]
fn module_init_panic_is_caught_at_guarded_boundary() {
    let rt = new_rt(1);
    assert_eq!(bsl_rt_register_module(rt, 0, 0, entry_panic), STATUS_OK);
    assert_eq!(bsl_ensure_module(rt, 0), STATUS_INTERNAL);
    assert_eq!(aot(rt).current_exception, None);
    assert!(aot(rt)
        .internal_error
        .as_deref()
        .unwrap_or("")
        .contains("Паника"));
    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Local/global slots and alias Ref semantics.
// ---------------------------------------------------------------------------

#[test]
fn local_slots_use_alias_ref_semantics_and_raw_ssa_values_stay_raw() {
    let rt = new_rt(1);
    let mut slots = [Value::int(5), Value::undefined(), Value::undefined()];
    let desc = FrameDesc {
        slot_count: slots.len() as u32,
        slots_offset: 0,
    };
    bsl_frame_push(rt, slots.as_mut_ptr(), &desc);

    let mut out = Value::undefined();
    assert_eq!(
        bsl_local_get(rt, slots.as_mut_ptr(), 0, &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::int(5));

    let new_value = Value::int(7);
    assert_eq!(
        bsl_local_set(rt, slots.as_mut_ptr(), 0, &new_value),
        STATUS_OK
    );
    assert_eq!(
        bsl_local_get(rt, slots.as_mut_ptr(), 0, &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::int(7));

    // RefMakeLocal wraps the named slot's value and stores the alias marker
    // in the named slot itself.
    let mut reference = Value::undefined();
    assert_eq!(
        bsl_ref_make_local(rt, slots.as_mut_ptr(), 0, &mut reference),
        STATUS_OK
    );
    assert_eq!(reference.tag(), ValueTag::Ref);
    assert_eq!(slots[0], reference);

    // Re-making returns the same alias without allocating a new cell.
    let mut again = Value::undefined();
    assert_eq!(
        bsl_ref_make_local(rt, slots.as_mut_ptr(), 0, &mut again),
        STATUS_OK
    );
    assert_eq!(again, reference);

    // Named local get/set dereference the alias; raw load/store does not.
    assert_eq!(
        bsl_local_get(rt, slots.as_mut_ptr(), 0, &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::int(7));
    let nine = Value::int(9);
    assert_eq!(bsl_local_set(rt, slots.as_mut_ptr(), 0, &nine), STATUS_OK);
    assert_eq!(slots[0], reference);
    let mut deref = Value::undefined();
    assert_eq!(bsl_ref_get(rt, &reference, &mut deref), STATUS_OK);
    assert_eq!(deref, Value::int(9));

    // Passing a RefMakeSlot value in a raw SSA temp slot and storing it into a
    // callee named by-ref slot keeps the alias (nested byref).
    slots[1] = reference; // raw SSA temp holding Ref
    let mut callee_slots = [slots[1], Value::undefined()];
    let callee_desc = FrameDesc {
        slot_count: 2,
        slots_offset: 0,
    };
    bsl_frame_push(rt, callee_slots.as_mut_ptr(), &callee_desc);
    assert_eq!(
        bsl_local_set(rt, callee_slots.as_mut_ptr(), 0, &Value::int(11)),
        STATUS_OK
    );
    let mut callee_ref = Value::undefined();
    assert_eq!(
        bsl_ref_make_local(rt, callee_slots.as_mut_ptr(), 0, &mut callee_ref),
        STATUS_OK
    );
    assert_eq!(callee_ref, reference);
    assert_eq!(bsl_ref_get(rt, &reference, &mut deref), STATUS_OK);
    assert_eq!(deref, Value::int(11));
    bsl_frame_pop(rt);

    // Ref make member/index.
    let structure = new_object(rt, "Структура", &[]);
    let field_name = "Поле";
    let mut member_ref = Value::undefined();
    assert_eq!(
        bsl_ref_make_member(
            rt,
            &structure,
            field_name.as_ptr(),
            field_name.len() as u32,
            &mut member_ref
        ),
        STATUS_OK
    );
    assert_eq!(member_ref.tag(), ValueTag::Ref);
    let initial = Value::int(1);
    assert_eq!(bsl_ref_set(rt, &member_ref, &initial), STATUS_OK);
    let mut field = Value::undefined();
    assert_eq!(
        bsl_member_get(
            rt,
            &structure,
            field_name.as_ptr(),
            field_name.len() as u32,
            &mut field
        ),
        STATUS_OK
    );
    assert_eq!(field, Value::int(1));
    assert_eq!(bsl_ref_get(rt, &member_ref, &mut field), STATUS_OK);
    assert_eq!(field, Value::int(1));

    let array = new_object(rt, "Массив", &[Value::int(3)]);
    let index = Value::int(0);
    let mut index_ref = Value::undefined();
    assert_eq!(
        bsl_ref_make_index(rt, &array, &index, &mut index_ref),
        STATUS_OK
    );
    assert_eq!(index_ref.tag(), ValueTag::Ref);
    assert_eq!(bsl_ref_set(rt, &index_ref, &Value::int(77)), STATUS_OK);
    assert_eq!(bsl_ref_get(rt, &index_ref, &mut out), STATUS_OK);
    assert_eq!(out, Value::int(77));

    // Ref errors are BSL errors.
    let not_ref = Value::int(1);
    assert_eq!(bsl_ref_get(rt, &not_ref, &mut out), STATUS_BSL);
    assert_eq!(bsl_ref_set(rt, &not_ref, &Value::int(2)), STATUS_BSL);

    bsl_frame_pop(rt);
    free_rt(rt);
}

#[test]
fn global_slots_use_alias_ref_and_bounds_errors_are_bsl() {
    let rt = new_rt(1);
    assert_eq!(bsl_rt_register_module(rt, 0, 2, dummy_entry), STATUS_OK);

    let mut out = Value::undefined();
    let initial = Value::int(10);
    assert_eq!(bsl_global_set(rt, 0, 0, &initial), STATUS_OK);
    assert_eq!(bsl_global_get(rt, 0, 0, &mut out), STATUS_OK);
    assert_eq!(out, Value::int(10));

    let mut reference = Value::undefined();
    assert_eq!(bsl_ref_make_global(rt, 0, 0, &mut reference), STATUS_OK);
    assert_eq!(reference.tag(), ValueTag::Ref);
    assert_eq!(bsl_ref_make_global(rt, 0, 0, &mut out), STATUS_OK);
    assert_eq!(out, reference);

    assert_eq!(bsl_global_get(rt, 0, 0, &mut out), STATUS_OK);
    assert_eq!(out, Value::int(10));
    assert_eq!(bsl_global_set(rt, 0, 0, &Value::int(20)), STATUS_OK);
    let mut deref = Value::undefined();
    assert_eq!(bsl_ref_get(rt, &reference, &mut deref), STATUS_OK);
    assert_eq!(deref, Value::int(20));

    // Global setters run without implicit ensure.
    assert_eq!(bsl_global_get(rt, 0, 0, &mut out), STATUS_OK);
    assert_eq!(out, Value::int(20));

    assert_eq!(bsl_global_get(rt, 0, 9, &mut out), STATUS_BSL);
    assert!(describe(rt).contains("Глобальный слот"));
    assert_eq!(bsl_global_set(rt, 0, 9, &initial), STATUS_BSL);
    assert_eq!(bsl_ref_make_global(rt, 0, 9, &mut out), STATUS_BSL);
    assert_eq!(bsl_global_get(rt, 3, 0, &mut out), STATUS_BSL);

    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Shadow frames, GC roots and safepoints.
// ---------------------------------------------------------------------------

struct RootHost {
    root: Value,
}

impl HostObject for RootHost {
    fn type_name(&self) -> &str {
        "ТестХост"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        _name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember("хост".to_string()))
    }

    fn call_method(
        &mut self,
        _heap: &mut Heap,
        _name: &str,
        _args: &[Value],
    ) -> Result<Value, RuntimeError> {
        Err(RuntimeError::UnknownMethod("хост".to_string()))
    }

    fn roots(&self, out: &mut Vec<Value>) {
        out.push(self.root);
    }
}

#[test]
fn gc_stress_safepoint_roots_frames_globals_named_hosts_exceptions() {
    let rt = new_rt(1);
    assert_eq!(bsl_rt_register_module(rt, 0, 2, dummy_entry), STATUS_OK);
    aot(rt).set_gc_stress(true);
    assert!(aot(rt).gc_stress);
    assert!(aot(rt).runtime.heap.gc_stress());

    let local_string = aot(rt).runtime.alloc_string("локальная");
    let local_array = aot(rt).runtime.alloc_array(vec![Value::int(5)]);
    let ref_string = aot(rt).runtime.alloc_string("локальная-ссылка");
    let ref_id = aot(rt).runtime.make_ref_cell(ref_string);
    let local_ref = Value::ref_value(ref_id);

    let mut slots = [local_string, local_array, local_ref];
    let desc = FrameDesc {
        slot_count: slots.len() as u32,
        slots_offset: 0,
    };
    bsl_frame_push(rt, slots.as_mut_ptr(), &desc);

    let global_string = aot(rt).runtime.alloc_string("глобальная");
    let global_ref_string = aot(rt).runtime.alloc_string("глобальная-ссылка");
    let global_ref_id = aot(rt).runtime.make_ref_cell(global_ref_string);
    assert_eq!(bsl_global_set(rt, 0, 0, &global_string), STATUS_OK);
    let global_ref = Value::ref_value(global_ref_id);
    assert_eq!(bsl_global_set(rt, 0, 1, &global_ref), STATUS_OK);

    let named = aot(rt).runtime.alloc_string("именованная");
    aot(rt)
        .runtime
        .set_named_global("тестовая_глобальная", named);

    let host_root = aot(rt).runtime.alloc_string("корень-хоста");
    aot(rt)
        .runtime
        .add_host(Box::new(RootHost { root: host_root }));

    let exception_string = aot(rt).runtime.alloc_string("текущее-исключение");
    assert_eq!(bsl_raise_value(rt, &exception_string), STATUS_BSL);
    bsl_safepoint(rt);
    assert!(aot(rt).collections >= 1);
    assert!(aot(rt).runtime.heap.collections() >= 1);
    assert_eq!(describe(rt), "текущее-исключение");

    let mut caught = Value::undefined();
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(text(rt, caught), "текущее-исключение");
    bsl_safepoint(rt);
    assert_eq!(text(rt, caught), "текущее-исключение");

    // Everything rooted must still be alive and usable after collections.
    assert_eq!(text(rt, slots[0]), "локальная");
    assert_eq!(text(rt, slots[1]), "Массив");
    let mut global_out = Value::undefined();
    assert_eq!(bsl_global_get(rt, 0, 0, &mut global_out), STATUS_OK);
    assert_eq!(text(rt, global_out), "глобальная");
    let mut global_ref_out = Value::undefined();
    assert_eq!(bsl_global_get(rt, 0, 1, &mut global_ref_out), STATUS_OK);
    assert_eq!(text(rt, global_ref_out), "глобальная-ссылка");
    let named_out = aot(rt)
        .runtime
        .global_property("тестовая_глобальная")
        .unwrap();
    assert_eq!(text(rt, named_out), "именованная");
    let host_out = aot(rt).runtime.host_roots();
    assert_eq!(host_out.len(), 1);
    assert_eq!(text(rt, host_out[0]), "корень-хоста");
    assert_eq!(text(rt, local_ref), "Ссылка");
    let mut ref_loaded = Value::undefined();
    assert_eq!(bsl_ref_get(rt, &local_ref, &mut ref_loaded), STATUS_OK);
    assert_eq!(text(rt, ref_loaded), "локальная-ссылка");

    // An unrooted object is collected at the next stress safepoint.
    let unrooted = aot(rt).runtime.alloc_string("мусор");
    let unrooted_id = unrooted.heap_obj().unwrap();
    assert!(aot(rt).runtime.heap.get(unrooted_id).is_ok());
    let before = aot(rt).collections;
    bsl_safepoint(rt);
    assert!(aot(rt).collections > before);
    assert!(aot(rt).runtime.heap.get(unrooted_id).is_err());

    // Popping the frame drops its slots from the roots.
    let frame_string = aot(rt).runtime.alloc_string("кадр");
    let frame_id = frame_string.heap_obj().unwrap();
    let mut frame_slots = [frame_string];
    let frame_desc = FrameDesc {
        slot_count: 1,
        slots_offset: 0,
    };
    bsl_frame_push(rt, frame_slots.as_mut_ptr(), &frame_desc);
    bsl_safepoint(rt);
    assert!(aot(rt).runtime.heap.get(frame_id).is_ok());
    bsl_frame_pop(rt);
    bsl_safepoint(rt);
    assert!(aot(rt).runtime.heap.get(frame_id).is_err());

    // Zero-slot frames are allowed with a null slot array.
    let frames_before = aot(rt).frames.len();
    let zero_desc = FrameDesc {
        slot_count: 0,
        slots_offset: 0,
    };
    bsl_frame_push(rt, std::ptr::null_mut(), &zero_desc);
    assert_eq!(aot(rt).frames.len(), frames_before + 1);
    bsl_safepoint(rt);
    bsl_frame_pop(rt);
    assert_eq!(aot(rt).frames.len(), frames_before);

    // Null desc is a no-op; a null slot array with a nonzero count is rejected.
    bsl_frame_push(rt, std::ptr::null_mut(), std::ptr::null());
    let bad_desc = FrameDesc {
        slot_count: 2,
        slots_offset: 0,
    };
    bsl_frame_push(rt, std::ptr::null_mut(), &bad_desc);
    assert_eq!(aot(rt).frames.len(), frames_before);

    // Popping the main frame and safepointing collects its unique values.
    bsl_frame_pop(rt);
    bsl_safepoint(rt);
    assert!(aot(rt)
        .runtime
        .heap
        .get(local_string.heap_obj().unwrap())
        .is_err());

    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Exceptions.
// ---------------------------------------------------------------------------

#[test]
fn exceptions_raise_catch_end_try_rethrow_and_descriptions() {
    let rt = new_rt(0);
    let zero_desc = FrameDesc {
        slot_count: 0,
        slots_offset: 0,
    };
    bsl_frame_push(rt, std::ptr::null_mut(), &zero_desc);

    let mut value = Value::int(999);
    bsl_current_exception_value(rt, &mut value);
    assert_eq!(value, Value::undefined());
    assert_eq!(error_builtin(rt, "ОписаниеОшибки", &[]), "");

    let message = "бум";
    assert_eq!(
        bsl_raise_message(rt, message.as_ptr(), message.len() as u32),
        STATUS_BSL
    );
    assert_eq!(describe(rt), "бум");
    bsl_current_exception_value(rt, &mut value);
    assert_eq!(text(rt, value), "бум");
    assert_eq!(error_builtin(rt, "ОписаниеОшибки", &[]), "бум");

    let info = builtin_value(rt, "ИнформацияОбОшибке", &[]);
    let mut description = Value::undefined();
    assert_eq!(
        bsl_member_get(
            rt,
            &info,
            "Описание".as_ptr(),
            "Описание".len() as u32,
            &mut description
        ),
        STATUS_OK
    );
    assert_eq!(text(rt, description), "бум");
    assert_eq!(
        error_builtin(rt, "ПодробноеПредставлениеОшибки", &[info]),
        "бум"
    );

    let mut caught = Value::undefined();
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(text(rt, caught), "бум");
    assert_eq!(describe(rt), "бум");
    assert_eq!(error_builtin(rt, "ОписаниеОшибки", &[]), "бум");

    bsl_end_try(rt);
    bsl_current_exception_value(rt, &mut value);
    assert_eq!(value, Value::undefined());
    assert_eq!(describe(rt), "");
    assert_eq!(error_builtin(rt, "ОписаниеОшибки", &[]), "");

    // Nested caught stack precedence: current exception beats caught stack,
    // then the caught stack top is restored.
    assert_eq!(
        bsl_raise_message(rt, "внешняя".as_ptr(), "внешняя".len() as u32),
        STATUS_BSL
    );
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(text(rt, caught), "внешняя");
    assert_eq!(
        bsl_raise_message(rt, "внутренняя".as_ptr(), "внутренняя".len() as u32),
        STATUS_BSL
    );
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(text(rt, caught), "внутренняя");
    assert_eq!(describe(rt), "внутренняя");
    bsl_end_try(rt);
    assert_eq!(describe(rt), "внешняя");
    bsl_end_try(rt);
    assert_eq!(describe(rt), "");

    // Rethrow copies the caught top into current_exception without popping it.
    assert_eq!(
        bsl_raise_message(rt, "переброс".as_ptr(), "переброс".len() as u32),
        STATUS_BSL
    );
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(bsl_raise_current(rt), STATUS_BSL);
    assert_eq!(describe(rt), "переброс");
    assert_eq!(
        aot(rt).current_exception.map(|v| text(rt, v)),
        Some("переброс".to_string())
    );

    bsl_end_try(rt);
    assert_eq!(describe(rt), "переброс");
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(text(rt, caught), "переброс");
    bsl_end_try(rt);
    assert_eq!(describe(rt), "");

    // Bare raise without a pending exception raises Undefined, whose
    // description is empty (matching the VM).
    assert_eq!(bsl_raise_current(rt), STATUS_BSL);
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(caught, Value::undefined());
    assert_eq!(describe(rt), "");
    bsl_end_try(rt);

    // Values are raised as-is: a number has description "123".
    let number = Value::int(123);
    assert_eq!(bsl_raise_value(rt, &number), STATUS_BSL);
    assert_eq!(describe(rt), "123");
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(caught, Value::int(123));
    assert_eq!(error_builtin(rt, "ОписаниеОшибки", &[]), "123");
    assert_eq!(
        error_builtin(
            rt,
            "ПодробноеПредставлениеОшибки",
            &[builtin_value(rt, "ИнформацияОбОшибке", &[])]
        ),
        "123"
    );
    bsl_end_try(rt);

    // Empty message raise is allowed (null pointer with zero length).
    assert_eq!(bsl_raise_message(rt, std::ptr::null(), 0), STATUS_BSL);
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(text(rt, caught), "");
    bsl_end_try(rt);

    // RuntimeError mapping: all RuntimeErrors become BSL exceptions.
    assert_eq!(
        bsl_binary(rt, 3, &Value::int(1), &Value::int(0), &mut value),
        STATUS_BSL
    );
    assert_eq!(describe(rt), "Деление на ноль");
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(text(rt, caught), "Деление на ноль");
    assert_eq!(error_builtin(rt, "ОписаниеОшибки", &[]), "Деление на ноль");
    bsl_end_try(rt);

    // Unknown member on global property maps to the VM's message.
    let mut out = Value::undefined();
    assert_eq!(
        bsl_global_property(rt, "Нет".as_ptr(), "Нет".len() as u32, &mut out),
        STATUS_BSL
    );
    assert_eq!(describe(rt), "Свойство не найдено");
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    bsl_end_try(rt);

    // Internal/unsupported errors are never installed as current exception.
    assert_eq!(
        call_builtin(rt, "Вычислить", &[Value::int(1)], &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(aot(rt).current_exception, None);
    assert!(aot(rt)
        .internal_error
        .as_deref()
        .unwrap_or("")
        .contains("Вычислить"));

    // Per-frame caught stacks are independent.
    let frame1_desc = FrameDesc {
        slot_count: 0,
        slots_offset: 0,
    };
    bsl_frame_pop(rt);
    bsl_frame_push(rt, std::ptr::null_mut(), &frame1_desc);
    assert_eq!(
        bsl_raise_message(rt, "кадр1".as_ptr(), "кадр1".len() as u32),
        STATUS_BSL
    );
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(describe(rt), "кадр1");
    bsl_frame_push(rt, std::ptr::null_mut(), &frame1_desc);
    bsl_current_exception_value(rt, &mut value);
    assert_eq!(value, Value::undefined());
    assert_eq!(error_builtin(rt, "ОписаниеОшибки", &[]), "");
    bsl_frame_pop(rt);
    assert_eq!(describe(rt), "кадр1");
    bsl_frame_pop(rt);
    bsl_frame_pop(rt);

    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Constants / unary / binary / bool / new / member / index / iterators.
// ---------------------------------------------------------------------------

#[test]
fn shared_date_and_number_literal_parity_rules() {
    assert_eq!(
        parse_date_literal("'20240101'").unwrap(),
        DateLiteral::Date(1_704_067_200)
    );
    assert_eq!(
        parse_date_literal("'202401011200'").unwrap(),
        DateLiteral::Date(1_704_110_400)
    );
    assert_eq!(
        parse_date_literal("'20240101120030'").unwrap(),
        DateLiteral::Date(1_704_110_430)
    );
    assert_eq!(
        parse_date_literal("'2024 год 01 месяц 01 число 12 часов 00 минут 30 секунд'").unwrap(),
        DateLiteral::Date(1_704_110_430)
    );
    assert_eq!(
        parse_date_literal("'00000000'").unwrap(),
        DateLiteral::Empty
    );
    assert_eq!(
        parse_date_literal("'00000000000000'").unwrap(),
        DateLiteral::Empty
    );
    assert!(parse_date_literal("'20241301'").is_err());
    assert!(parse_date_literal("'20240230'").is_err());
    assert!(parse_date_literal("'123'").is_err());
    assert!(parse_date_literal("'00000101'").is_err());

    assert_eq!(parse_number_literal("42").unwrap(), NumberLiteral::Int(42));
    assert_eq!(
        parse_number_literal("  -7 ").unwrap(),
        NumberLiteral::Int(-7)
    );
    match parse_number_literal("1.5").unwrap() {
        NumberLiteral::Decimal(decimal) => assert_eq!(decimal.to_string(), "1.5"),
        other => panic!("expected Decimal, got {other:?}"),
    }
    match parse_number_literal("1e3").unwrap() {
        NumberLiteral::Decimal(decimal) => assert_eq!(decimal.to_string(), "1000"),
        other => panic!("expected Decimal, got {other:?}"),
    }
    match parse_number_literal("1.5e-2").unwrap() {
        NumberLiteral::Decimal(decimal) => assert_eq!(decimal.to_string(), "0.015"),
        other => panic!("expected Decimal, got {other:?}"),
    }
    match parse_number_literal("9223372036854775808").unwrap() {
        NumberLiteral::Decimal(decimal) => {
            assert_eq!(decimal.to_string(), "9223372036854775808")
        }
        other => panic!("expected Decimal, got {other:?}"),
    }
    assert!(parse_number_literal("1e100000").is_err());
    assert!(parse_number_literal("").is_err());
    // BSL accepts a trailing decimal point (OneScript oracle: `17.` prints 17).
    match parse_number_literal("17.").unwrap() {
        NumberLiteral::Int(17) => {}
        other => panic!("expected Int(17), got {other:?}"),
    }
}

#[test]
fn aot_constants_match_vm_shared_rules() {
    let rt = new_rt(0);
    let mut out = Value::undefined();

    // String literals.
    assert_eq!(
        bsl_const_string(rt, "\"привет\"".as_ptr(), 14, &mut out),
        STATUS_OK
    );
    assert_eq!(text(rt, out), "привет");
    assert_eq!(
        bsl_const_string(rt, "\"a\"\"b\"".as_ptr(), 6, &mut out),
        STATUS_OK
    );
    assert_eq!(text(rt, out), "a\"b");
    assert_eq!(
        bsl_const_string(
            rt,
            "\"Первая\"\n\"Вторая\"".as_ptr(),
            "\"Первая\"\n\"Вторая\"".len() as u32,
            &mut out
        ),
        STATUS_OK
    );
    assert_eq!(text(rt, out), "Первая\nВторая");
    assert_eq!(
        bsl_const_string(rt, "abc".as_ptr(), 3, &mut out),
        STATUS_BSL
    );
    assert!(describe(rt).contains("Некорректный строковый литерал"));
    bsl_end_try(rt);

    // Number literals.
    assert_eq!(bsl_const_number(rt, "42".as_ptr(), 2, &mut out), STATUS_OK);
    assert_eq!(out, Value::int(42));
    assert_eq!(
        bsl_const_number(rt, "  -7 ".as_ptr(), 5, &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::int(-7));
    assert_eq!(bsl_const_number(rt, "1.5".as_ptr(), 3, &mut out), STATUS_OK);
    assert_eq!(out.tag(), ValueTag::Decimal);
    assert_eq!(text(rt, out), "1.5");
    assert_eq!(bsl_const_number(rt, "1e3".as_ptr(), 3, &mut out), STATUS_OK);
    assert_eq!(out.tag(), ValueTag::Decimal);
    assert_eq!(text(rt, out), "1000");
    assert_eq!(
        bsl_const_number(rt, "1.5e-2".as_ptr(), 6, &mut out),
        STATUS_OK
    );
    assert_eq!(out.tag(), ValueTag::Decimal);
    assert_eq!(text(rt, out), "0.015");
    assert_eq!(
        bsl_const_number(rt, "9223372036854775808".as_ptr(), 19, &mut out),
        STATUS_OK
    );
    assert_eq!(out.tag(), ValueTag::Decimal);
    assert_eq!(text(rt, out), "9223372036854775808");
    assert_eq!(
        bsl_const_number(rt, "1e100000".as_ptr(), 8, &mut out),
        STATUS_BSL
    );
    assert!(describe(rt).contains("Недопустимый операнд"));
    bsl_end_try(rt);
    assert_eq!(bsl_const_number(rt, "17.".as_ptr(), 3, &mut out), STATUS_OK);
    assert_eq!(out, Value::int(17));
    bsl_end_try(rt);
    assert_eq!(
        bsl_const_number(rt, std::ptr::null(), 0, &mut out),
        STATUS_BSL
    );
    bsl_end_try(rt);

    // Date literals.
    assert_eq!(const_number(rt, "42"), Value::int(42));
    assert_eq!(
        bsl_const_date(rt, "'20240101'".as_ptr(), 10, &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::date(1_704_067_200));
    assert_eq!(const_date(rt, "'20240101'"), Value::date(1_704_067_200));
    assert_eq!(
        bsl_const_date(rt, "'20240101120030'".as_ptr(), 16, &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::date(1_704_110_430));
    assert_eq!(
        bsl_const_date(rt, "'00000000'".as_ptr(), 10, &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::empty_date());
    assert_eq!(
        bsl_const_date(rt, "'20241301'".as_ptr(), 10, &mut out),
        STATUS_BSL
    );
    assert!(describe(rt).contains("Некорректный литерал даты"));
    bsl_end_try(rt);

    free_rt(rt);
}

#[test]
fn unary_binary_and_condition_helpers() {
    let rt = new_rt(0);
    let mut out = Value::undefined();
    let mut flag = -1i32;

    // Unary Plus/Minus/Not.
    let string_number = const_string(rt, "\" 7 \"");
    assert_eq!(bsl_unary(rt, 0, &string_number, &mut out), STATUS_OK);
    assert_eq!(out, Value::int(7));
    assert_eq!(bsl_unary(rt, 1, &Value::int(5), &mut out), STATUS_OK);
    assert_eq!(out, Value::int(-5));
    assert_eq!(bsl_unary(rt, 2, &Value::int(0), &mut out), STATUS_OK);
    assert_eq!(out, Value::bool(true));
    assert_eq!(bsl_unary(rt, 1, &Value::undefined(), &mut out), STATUS_BSL);
    bsl_end_try(rt);
    assert_eq!(bsl_unary(rt, 99, &Value::int(1), &mut out), STATUS_INTERNAL);
    assert!(aot(rt).internal_error.is_some());

    // Binary arithmetic/string/compare/logic.
    assert_eq!(
        bsl_binary(rt, 0, &Value::int(2), &Value::int(3), &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::int(5));
    let left = const_string(rt, "\"привет\"");
    let right = const_string(rt, "\" мир\"");
    assert_eq!(bsl_binary(rt, 0, &left, &right, &mut out), STATUS_OK);
    assert_eq!(text(rt, out), "привет мир");
    assert_eq!(
        bsl_binary(rt, 7, &Value::int(2), &Value::int(3), &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::bool(true));
    assert_eq!(
        bsl_binary(rt, 11, &Value::bool(true), &Value::int(1), &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::bool(true));
    assert_eq!(
        bsl_binary(rt, 3, &Value::int(7), &Value::int(2), &mut out),
        STATUS_OK
    );
    assert_eq!(out.tag(), ValueTag::Decimal);
    assert_eq!(text(rt, out), "3.5");
    assert_eq!(
        bsl_binary(rt, 3, &Value::int(1), &Value::int(0), &mut out),
        STATUS_BSL
    );
    assert_eq!(describe(rt), "Деление на ноль");
    bsl_end_try(rt);
    assert_eq!(
        bsl_binary(rt, 99, &Value::int(1), &Value::int(1), &mut out),
        STATUS_INTERNAL
    );

    // to_bool and condition handle any Value, not just Bool.
    let cases = [
        (Value::undefined(), 0),
        (Value::null(), 0),
        (Value::bool(false), 0),
        (Value::bool(true), 1),
        (Value::int(0), 0),
        (Value::int(2), 1),
        (const_string(rt, "\"\""), 0),
        (const_string(rt, "\"x\""), 1),
        (Value::empty_date(), 0),
        (Value::date(1), 1),
        (new_object(rt, "Массив", &[]), 1),
    ];
    for (value, expected) in cases {
        flag = -1;
        assert_eq!(bsl_to_bool(rt, &value, &mut flag), STATUS_OK);
        assert_eq!(flag, expected);
        flag = -1;
        assert_eq!(bsl_condition(rt, &value, &mut flag), STATUS_OK);
        assert_eq!(flag, expected);
    }
    let array = new_object(rt, "Массив", &[Value::int(1)]);
    let mut ref_value = Value::undefined();
    assert_eq!(
        bsl_ref_make_index(rt, &array, &Value::int(0), &mut ref_value),
        STATUS_OK
    );
    assert_eq!(bsl_to_bool(rt, &ref_value, &mut flag), STATUS_OK);
    assert_eq!(flag, 1);

    free_rt(rt);
}

#[test]
fn new_member_index_and_iterator_helpers() {
    let rt = new_rt(0);
    let mut out = Value::undefined();

    let array = new_object(rt, "Массив", &[Value::int(3)]);
    let mut count = Value::undefined();
    assert_eq!(
        bsl_member_get(
            rt,
            &array,
            "Количество".as_ptr(),
            "Количество".len() as u32,
            &mut count
        ),
        STATUS_OK
    );
    assert_eq!(count.tag(), ValueTag::Obj); // BoundMethod
    assert_eq!(
        bsl_call_dynamic(rt, &count, std::ptr::null(), 0, &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::int(3));

    assert_eq!(
        bsl_index_get(rt, &array, &Value::int(1), &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::undefined());
    assert_eq!(
        bsl_index_set(rt, &array, &Value::int(1), &Value::int(42)),
        STATUS_OK
    );
    assert_eq!(
        bsl_index_get(rt, &array, &Value::int(1), &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::int(42));
    assert_eq!(
        bsl_index_get(rt, &array, &Value::int(9), &mut out),
        STATUS_BSL
    );
    assert!(describe(rt).contains("Индекс вне диапазона"));
    bsl_end_try(rt);

    let structure = new_object(rt, "Структура", &[]);
    let name = "Поле";
    assert_eq!(
        bsl_member_set(
            rt,
            &structure,
            name.as_ptr(),
            name.len() as u32,
            &Value::int(8)
        ),
        STATUS_OK
    );
    assert_eq!(
        bsl_member_get(rt, &structure, name.as_ptr(), name.len() as u32, &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::int(8));
    assert_eq!(
        bsl_member_get(rt, &structure, "Нет".as_ptr(), "Нет".len() as u32, &mut out),
        STATUS_BSL
    );
    bsl_end_try(rt);

    // Unknown type is a BSL error (RuntimeError::UnknownType -> STATUS_BSL).
    assert_eq!(
        bsl_new(
            rt,
            "Нет".as_ptr(),
            "Нет".len() as u32,
            std::ptr::null(),
            0,
            &mut out
        ),
        STATUS_BSL
    );
    assert!(describe(rt).contains("Неизвестный тип"));
    bsl_end_try(rt);

    // Iterators.
    let mut iterator = Value::undefined();
    assert_eq!(bsl_iterator_create(rt, &array, &mut iterator), STATUS_OK);
    let mut value = Value::undefined();
    let mut done = Value::undefined();
    assert_eq!(
        bsl_iterator_next(rt, &iterator, &mut value, &mut done),
        STATUS_OK
    );
    assert_eq!(value, Value::undefined());
    assert_eq!(done, Value::bool(false));
    assert_eq!(
        bsl_iterator_next(rt, &iterator, &mut value, &mut done),
        STATUS_OK
    );
    assert_eq!(value, Value::int(42));
    assert_eq!(done, Value::bool(false));
    assert_eq!(
        bsl_iterator_next(rt, &iterator, &mut value, &mut done),
        STATUS_OK
    );
    assert_eq!(value, Value::undefined());
    assert_eq!(done, Value::bool(false));
    assert_eq!(
        bsl_iterator_next(rt, &iterator, &mut value, &mut done),
        STATUS_OK
    );
    assert_eq!(value, Value::undefined());
    assert_eq!(done, Value::bool(true));

    let mut iterator2 = Value::undefined();
    assert_eq!(bsl_iterator_create(rt, &array, &mut iterator2), STATUS_OK);
    assert_eq!(bsl_iterator_close(rt, &iterator2), STATUS_OK);
    assert_eq!(
        bsl_iterator_next(rt, &iterator2, &mut value, &mut done),
        STATUS_OK
    );
    assert_eq!(done, Value::bool(true));
    assert_eq!(
        bsl_iterator_create(rt, &Value::int(1), &mut iterator),
        STATUS_BSL
    );
    bsl_end_try(rt);
    assert_eq!(
        bsl_iterator_next(rt, &Value::int(1), &mut value, &mut done),
        STATUS_BSL
    );
    bsl_end_try(rt);

    free_rt(rt);
}

#[test]
fn global_property_and_builtin_helpers() {
    let rt = new_rt(0);
    let mut out = Value::undefined();

    let name = "НаправлениеПоиска";
    assert_eq!(
        bsl_global_property(rt, name.as_ptr(), name.len() as u32, &mut out),
        STATUS_OK
    );
    assert_eq!(out.tag(), ValueTag::Obj);
    let mut member = Value::undefined();
    assert_eq!(
        bsl_member_get(
            rt,
            &out,
            "СНачала".as_ptr(),
            "СНачала".len() as u32,
            &mut member
        ),
        STATUS_OK
    );
    assert_eq!(member, Value::int(0));

    assert_eq!(
        bsl_global_property(rt, "Нет".as_ptr(), "Нет".len() as u32, &mut out),
        STATUS_BSL
    );
    assert_eq!(describe(rt), "Свойство не найдено");
    bsl_end_try(rt);

    let value = const_string(rt, "\"абв\"");
    assert_eq!(call_builtin(rt, "СтрДлина", &[value], &mut out), STATUS_OK);
    assert_eq!(out, Value::int(3));
    assert_eq!(
        call_builtin(rt, "НеизвестнаяФункция", &[], &mut out),
        STATUS_BSL
    );
    assert!(describe(rt).contains("Неизвестный метод"));
    let mut caught = Value::undefined();
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    bsl_end_try(rt);

    // ТекущийСценарий is natively supported and reports script metadata.
    let script_path = "каталог/сценарий.os";
    assert_eq!(
        bsl_rt_set_script_path(rt, script_path.as_ptr(), script_path.len() as u32),
        STATUS_OK
    );
    let mut script = Value::undefined();
    assert_eq!(
        call_builtin(rt, "ТекущийСценарий", &[], &mut script),
        STATUS_OK
    );
    assert_eq!(script.tag(), ValueTag::Obj);
    for (member, expected) in [
        ("Источник", "каталог/сценарий.os"),
        ("Каталог", "каталог"),
        ("Имя", "сценарий.os"),
    ] {
        let mut value = Value::undefined();
        assert_eq!(
            bsl_member_get(
                rt,
                &script,
                member.as_ptr(),
                member.len() as u32,
                &mut value
            ),
            STATUS_OK,
            "{member}"
        );
        assert_eq!(text(rt, value), expected, "{member}");
    }

    // VM-only builtins return STATUS_INTERNAL with a deterministic message.
    for name in [
        "Вычислить",
        "Eval",
        "Выполнить",
        "ПодключитьСценарий",
        "ЗагрузитьСценарий",
        "ЗагрузитьСценарийИзСтроки",
        "Рефлектор",
    ] {
        aot(rt).internal_error = None;
        assert_eq!(
            call_builtin(rt, name, &[], &mut out),
            STATUS_INTERNAL,
            "{name}"
        );
        assert!(
            aot(rt)
                .internal_error
                .as_deref()
                .unwrap_or("")
                .contains(name),
            "internal error for {name}"
        );
        assert_eq!(aot(rt).current_exception, None, "{name}");
    }

    free_rt(rt);
}

#[test]
fn current_script_builtin_enforces_zero_arity() {
    let rt = new_rt(0);
    let args = [Value::int(1)];
    let name = "ТекущийСценарий";
    let mut out = Value::int(7);
    assert_eq!(
        bsl_call_builtin(
            rt,
            name.as_ptr(),
            name.len() as u32,
            args.as_ptr(),
            args.len() as u32,
            &mut out,
        ),
        STATUS_BSL
    );
    let expected = "Неверное количество аргументов 'ТекущийСценарий': передано 1, ожидается 0";
    assert_eq!(
        aot(rt).current_exception_description().as_deref(),
        Some(expected)
    );
    assert_eq!(aot(rt).internal_error, None);
    assert_eq!(
        out,
        Value::int(7),
        "arity error must not return a structure"
    );
    let mut caught = Value::undefined();
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(text(rt, caught), expected);
    assert_eq!(aot(rt).current_exception, None);
    bsl_end_try(rt);
    free_rt(rt);
}

#[test]
fn start_script_builtin_reports_entry_path_and_enforces_zero_arity() {
    let rt = new_rt(0);
    let path = "каталог/старт.os";
    assert_eq!(
        bsl_rt_set_script_path(rt, path.as_ptr(), path.len() as u32),
        STATUS_OK
    );
    for name in ["СтартовыйСценарий", "EntryScript"] {
        let mut script = Value::undefined();
        assert_eq!(
            call_builtin(rt, name, &[], &mut script),
            STATUS_OK,
            "{name}"
        );
        assert_eq!(script.tag(), ValueTag::Obj, "{name}");
        for (member, expected) in [
            ("Источник", "каталог/старт.os"),
            ("Каталог", "каталог"),
            ("Имя", "старт.os"),
        ] {
            let mut value = Value::undefined();
            assert_eq!(
                bsl_member_get(
                    rt,
                    &script,
                    member.as_ptr(),
                    member.len() as u32,
                    &mut value,
                ),
                STATUS_OK,
                "{name}.{member}"
            );
            assert_eq!(text(rt, value), expected, "{name}.{member}");
        }
    }

    let args = [Value::int(1)];
    let name = "СтартовыйСценарий";
    let mut out = Value::int(7);
    assert_eq!(
        bsl_call_builtin(
            rt,
            name.as_ptr(),
            name.len() as u32,
            args.as_ptr(),
            args.len() as u32,
            &mut out,
        ),
        STATUS_BSL
    );
    assert_eq!(
        aot(rt).current_exception_description().as_deref(),
        Some("Неверное количество аргументов 'СтартовыйСценарий': передано 1, ожидается 0")
    );
    free_rt(rt);
}

#[test]
fn call_dynamic_handles_bound_methods_builtins_and_unsupported_callables() {
    let rt = new_rt(0);
    let mut out = Value::undefined();

    // BoundMethod on a runtime array.
    let array = new_object(rt, "Массив", &[]);
    let add = bound_method(rt, array, "Добавить");
    assert_eq!(
        call_dynamic(rt, &add, &[Value::int(5)], &mut out),
        STATUS_OK
    );
    let count = bound_method(rt, array, "Количество");
    assert_eq!(call_dynamic(rt, &count, &[], &mut out), STATUS_OK);
    assert_eq!(out, Value::int(1));

    // BoundMethod on a runtime object that throws a RuntimeError maps to BSL.
    let bad = aot(rt).runtime.make_bound_method(array, "НетТакогоМетода");
    assert_eq!(call_dynamic(rt, &bad, &[], &mut out), STATUS_BSL);
    assert!(describe(rt).contains("Неизвестный метод"));
    let mut caught = Value::undefined();
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    bsl_end_try(rt);

    // CallableValue::Builtin dispatches through the builtin helper rules.
    let builtin = aot(rt).runtime.alloc_callable(CallableValue::Builtin {
        id: 0,
        name: "СтрДлина".to_string(),
    });
    let arg = const_string(rt, "\"абвг\"");
    assert_eq!(call_dynamic(rt, &builtin, &[arg], &mut out), STATUS_OK);
    assert_eq!(out, Value::int(4));

    let vm_only = aot(rt).runtime.alloc_callable(CallableValue::Builtin {
        id: 1,
        name: "Вычислить".to_string(),
    });
    assert_eq!(call_dynamic(rt, &vm_only, &[], &mut out), STATUS_INTERNAL);
    assert!(aot(rt)
        .internal_error
        .as_deref()
        .unwrap_or("")
        .contains("Вычислить"));

    // ScriptInstance and module/export callables are unsupported in M4a.
    let instance = aot(rt).runtime.alloc_script_instance(0, "Сценарий", None);
    assert_eq!(call_dynamic(rt, &instance, &[], &mut out), STATUS_INTERNAL);
    assert!(aot(rt).internal_error.is_some());
    aot(rt).internal_error = None;
    let instance_method = aot(rt).runtime.make_bound_method(instance, "Метод");
    assert_eq!(
        call_dynamic(rt, &instance_method, &[], &mut out),
        STATUS_INTERNAL
    );
    assert!(aot(rt).internal_error.is_some());
    aot(rt).internal_error = None;

    for callable in [
        CallableValue::ModuleMethod {
            module: 0,
            symbol: 0,
            name: "Метод".to_string(),
        },
        CallableValue::ExportMethod {
            module: 0,
            export: 0,
            name: "Экспорт".to_string(),
        },
    ] {
        let value = aot(rt).runtime.alloc_callable(callable);
        aot(rt).internal_error = None;
        assert_eq!(call_dynamic(rt, &value, &[], &mut out), STATUS_INTERNAL);
        assert!(aot(rt).internal_error.is_some());
    }

    // Non-callable values are BSL errors like the VM.
    assert_eq!(call_dynamic(rt, &Value::int(1), &[], &mut out), STATUS_BSL);
    assert_eq!(describe(rt), "Значение не является функцией");
    bsl_end_try(rt);

    // Builtin special cases through dynamic callable.
    let description_builtin = aot(rt).runtime.alloc_callable(CallableValue::Builtin {
        id: 2,
        name: "ОписаниеОшибки".to_string(),
    });
    assert_eq!(
        bsl_raise_message(rt, "динамическая".as_ptr(), "динамическая".len() as u32),
        STATUS_BSL
    );
    assert_eq!(
        call_dynamic(rt, &description_builtin, &[], &mut out),
        STATUS_OK
    );
    assert_eq!(text(rt, out), "динамическая");
    let mut caught = Value::undefined();
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    bsl_end_try(rt);

    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Re-entrant module entry frame/builtin usage from entry.
// ---------------------------------------------------------------------------

#[test]
fn zero_slot_frames_work_for_exception_scopes_and_pop_safety() {
    let rt = new_rt(0);
    let desc = FrameDesc {
        slot_count: 0,
        slots_offset: 0,
    };
    bsl_frame_push(rt, std::ptr::null_mut(), &desc);
    assert_eq!(aot(rt).frames.len(), 1);
    let mut caught = Value::undefined();
    assert_eq!(bsl_raise_message(rt, "zero".as_ptr(), 4), STATUS_BSL);
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(text(rt, caught), "zero");
    bsl_end_try(rt);
    bsl_end_try(rt);
    bsl_frame_pop(rt);
    bsl_frame_pop(rt);
    assert_eq!(aot(rt).frames.len(), 0);
    free_rt(rt);
}

// ---------------------------------------------------------------------------
// Null pointers, invalid inputs and FFI panic safety.
// ---------------------------------------------------------------------------

#[test]
fn null_required_pointers_map_to_internal_and_void_helpers_noop() {
    let rt = new_rt(1);
    let mut out = Value::undefined();
    let mut flag = 0i32;
    let value = Value::int(1);

    // Status helpers with null rt return STATUS_INTERNAL without panicking.
    assert_eq!(bsl_ensure_module(std::ptr::null_mut(), 0), STATUS_INTERNAL);
    assert_eq!(
        bsl_rt_register_module(std::ptr::null_mut(), 0, 0, dummy_entry),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_const_string(std::ptr::null_mut(), b"\"a\"".as_ptr(), 3, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_const_number(std::ptr::null_mut(), b"1".as_ptr(), 1, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_const_date(std::ptr::null_mut(), b"'20240101'".as_ptr(), 10, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_unary(std::ptr::null_mut(), 0, &value, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_binary(std::ptr::null_mut(), 0, &value, &value, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_to_bool(std::ptr::null_mut(), &value, &mut flag),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_condition(std::ptr::null_mut(), &value, &mut flag),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_new(
            std::ptr::null_mut(),
            b"X".as_ptr(),
            1,
            std::ptr::null(),
            0,
            &mut out
        ),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_member_get(std::ptr::null_mut(), &value, b"x".as_ptr(), 1, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_member_set(std::ptr::null_mut(), &value, b"x".as_ptr(), 1, &value),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_index_get(std::ptr::null_mut(), &value, &value, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_index_set(std::ptr::null_mut(), &value, &value, &value),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_local_get(std::ptr::null_mut(), std::ptr::null_mut(), 0, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_local_set(std::ptr::null_mut(), std::ptr::null_mut(), 0, &value),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_global_get(std::ptr::null_mut(), 0, 0, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_global_set(std::ptr::null_mut(), 0, 0, &value),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_ref_make_local(std::ptr::null_mut(), std::ptr::null_mut(), 0, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_ref_make_global(std::ptr::null_mut(), 0, 0, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_ref_make_member(std::ptr::null_mut(), &value, b"x".as_ptr(), 1, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_ref_make_index(std::ptr::null_mut(), &value, &value, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_rt_set_script_path(std::ptr::null_mut(), b"x".as_ptr(), 1),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_ref_get(std::ptr::null_mut(), &value, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_ref_set(std::ptr::null_mut(), &value, &value),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_iterator_create(std::ptr::null_mut(), &value, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_iterator_next(std::ptr::null_mut(), &value, &mut out, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_iterator_close(std::ptr::null_mut(), &value),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_global_property(std::ptr::null_mut(), b"x".as_ptr(), 1, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_call_builtin(
            std::ptr::null_mut(),
            b"x".as_ptr(),
            1,
            std::ptr::null(),
            0,
            &mut out
        ),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_call_dynamic(std::ptr::null_mut(), &value, std::ptr::null(), 0, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_raise_value(std::ptr::null_mut(), &value),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_raise_message(std::ptr::null_mut(), b"x".as_ptr(), 1),
        STATUS_INTERNAL
    );
    assert_eq!(bsl_raise_current(std::ptr::null_mut()), STATUS_INTERNAL);
    assert_eq!(
        bsl_catch_exception(std::ptr::null_mut(), &mut out),
        STATUS_INTERNAL
    );

    // Void helpers with null rt are no-ops.
    bsl_frame_push(
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        &FrameDesc {
            slot_count: 0,
            slots_offset: 0,
        },
    );
    bsl_frame_pop(std::ptr::null_mut());
    bsl_safepoint(std::ptr::null_mut());
    bsl_end_try(std::ptr::null_mut());
    bsl_current_exception_value(std::ptr::null_mut(), &mut out);
    assert_eq!(out, Value::undefined());
    bsl_current_exception_value(std::ptr::null_mut(), std::ptr::null_mut());

    // Null required pointers with a valid rt produce STATUS_INTERNAL.
    assert_eq!(
        bsl_const_string(rt, std::ptr::null(), 1, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_const_number(rt, b"1".as_ptr(), 1, std::ptr::null_mut()),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_const_string(rt, b"\"a\"".as_ptr(), 3, std::ptr::null_mut()),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_const_date(rt, b"'20240101'".as_ptr(), 10, std::ptr::null_mut()),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_unary(rt, 0, std::ptr::null(), &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_unary(rt, 0, &value, std::ptr::null_mut()),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_binary(rt, 0, std::ptr::null(), &value, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_to_bool(rt, &value, std::ptr::null_mut()),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_condition(rt, std::ptr::null(), &mut flag),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_new(rt, b"X".as_ptr(), 1, &value, 1, std::ptr::null_mut()),
        STATUS_INTERNAL
    );
    // args_ptr null with argc > 0 is rejected.
    assert_eq!(
        bsl_new(
            rt,
            "Массив".as_ptr(),
            "Массив".len() as u32,
            std::ptr::null(),
            1,
            &mut out
        ),
        STATUS_INTERNAL
    );
    assert_eq!(
        call_builtin_with_raw(rt, "СтрДлина", std::ptr::null(), 1, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_call_dynamic(rt, &value, std::ptr::null(), 1, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_local_get(rt, std::ptr::null_mut(), 0, &mut out),
        STATUS_INTERNAL
    );
    let mut slot = Value::int(1);
    assert_eq!(
        bsl_local_set(rt, slot_ptr(&mut slot), 0, std::ptr::null()),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_local_get(rt, slot_ptr(&mut slot), 0, std::ptr::null_mut()),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_iterator_next(rt, &Value::int(1), &mut out, std::ptr::null_mut()),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_catch_exception(rt, std::ptr::null_mut()),
        STATUS_INTERNAL
    );

    // Invalid UTF-8 in C strings is an internal error.
    let invalid = [0xFFu8, 0xFE];
    assert_eq!(
        bsl_const_string(rt, invalid.as_ptr(), invalid.len() as u32, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_global_property(rt, invalid.as_ptr(), invalid.len() as u32, &mut out),
        STATUS_INTERNAL
    );

    // Invalid pointer/count combinations do not panic.
    bsl_current_exception_value(rt, std::ptr::null_mut());
    bsl_end_try(rt);
    bsl_frame_pop(rt);

    free_rt(rt);
    bsl_rt_free(std::ptr::null_mut());
}

#[test]
fn bsl_rt_new_reads_gc_stress_env_and_test_apis_handle_null() {
    let _env_guard = GC_STRESS_ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = std::env::var("BSLCO_GC_STRESS").ok();
    std::env::set_var("BSLCO_GC_STRESS", "1");
    let stressed = new_rt(0);
    let stressed_flag = aot(stressed).gc_stress;
    let stressed_heap = aot(stressed).runtime.heap.gc_stress();
    free_rt(stressed);

    std::env::set_var("BSLCO_GC_STRESS", "0");
    let normal = new_rt(0);
    let normal_flag = aot(normal).gc_stress;
    free_rt(normal);

    match previous {
        Some(value) => std::env::set_var("BSLCO_GC_STRESS", value),
        None => std::env::remove_var("BSLCO_GC_STRESS"),
    }

    assert!(stressed_flag);
    assert!(stressed_heap);
    assert!(!normal_flag);
    assert_eq!(bsl_rt_internal_error(std::ptr::null_mut()), None);
    assert_eq!(bsl_rt_output_capture(std::ptr::null_mut()), "");
}

#[test]
fn exit_description_prefers_internal_error_over_current_exception() {
    let rt = new_rt(0);
    let mut out = Value::undefined();

    let eval_name = "Вычислить";
    assert_eq!(call_builtin(rt, eval_name, &[], &mut out), STATUS_INTERNAL);
    let internal = aot(rt).internal_error.clone().expect("internal error text");
    assert!(internal.contains("Вычислить"), "internal error: {internal}");

    let caught = const_string(rt, "\"внутренняя-ловушка\"");
    assert_eq!(bsl_raise_value(rt, &caught), STATUS_BSL);
    assert_eq!(aot(rt).current_exception, Some(caught));
    assert_eq!(
        aot(rt).current_exception_description().as_deref(),
        Some("внутренняя-ловушка")
    );

    // Process-exit reporting must prefer the internal error so STATUS_INTERNAL
    // never masquerades as a BSL exception that happened to be in flight.
    assert_eq!(
        aot(rt).exit_description().as_deref(),
        Some(internal.as_str())
    );
    free_rt(rt);

    // Without an internal error the same helper reports the BSL exception.
    let rt = new_rt(0);
    let boom = const_string(rt, "\"бум\"");
    assert_eq!(bsl_raise_value(rt, &boom), STATUS_BSL);
    assert_eq!(aot(rt).exit_description().as_deref(), Some("бум"));
    free_rt(rt);
}

#[test]
fn aot_output_method_syncs_direct_runtime_mutations() {
    let rt = new_rt(0);
    let mut out = Value::undefined();

    let first = const_string(rt, "\"первая\"");
    assert_eq!(call_builtin(rt, "Сообщить", &[first], &mut out), STATUS_OK);

    // A test or host driving Runtime directly bypasses the AOT helper mirror.
    let second = aot(rt).runtime.alloc_string("вторая");
    aot(rt)
        .runtime_mut()
        .call_builtin("Сообщить", &[second])
        .expect("direct Runtime::call_builtin");
    assert_eq!(aot(rt).runtime.output(), "вторая\n");
    assert_eq!(aot(rt).output, "первая\n");

    // AotRuntime::output() must sync from the shared Runtime buffer first.
    assert_eq!(aot(rt).output(), "первая\nвторая\n");
    assert_eq!(aot(rt).output, "первая\nвторая\n");
    free_rt(rt);
}

#[test]
fn fail_internal_helper_sets_message_and_returns_internal_status() {
    let rt = new_rt(0);
    let message = "Достигнута недостижимая инструкция";
    assert_eq!(
        bsl_fail_internal(rt, message.as_ptr(), message.len() as u32),
        STATUS_INTERNAL
    );
    assert_eq!(aot(rt).internal_error.as_deref(), Some(message));
    assert_eq!(aot(rt).exit_description().as_deref(), Some(message));

    assert_eq!(
        bsl_fail_internal(std::ptr::null_mut(), message.as_ptr(), message.len() as u32),
        STATUS_INTERNAL
    );

    let invalid = [0xFFu8];
    assert_eq!(
        bsl_fail_internal(rt, invalid.as_ptr(), invalid.len() as u32),
        STATUS_INTERNAL
    );
    assert!(aot(rt)
        .internal_error
        .as_deref()
        .unwrap_or("")
        .contains("UTF-8"));
    free_rt(rt);
}

#[test]
fn bsl_new_rejects_reflector_without_allocating_object() {
    let rt = new_rt(0);
    let live_before = aot(rt).runtime.heap.live_count();
    let mut out = Value::int(123);
    for name in ["Рефлектор", "рефлектор", "Reflector", "REFLECTOR"] {
        aot(rt).internal_error = None;
        assert_eq!(
            bsl_new(
                rt,
                name.as_ptr(),
                name.len() as u32,
                std::ptr::null(),
                0,
                &mut out
            ),
            STATUS_INTERNAL,
            "{name}"
        );
        assert_eq!(
            aot(rt).internal_error.as_deref(),
            Some("Создание объекта типа 'Рефлектор' не поддерживается в AOT-режиме")
        );
        assert_eq!(aot(rt).current_exception, None);
        assert_eq!(out, Value::int(123));
    }
    assert_eq!(aot(rt).runtime.heap.live_count(), live_before);
    free_rt(rt);
}

#[test]
fn stale_exception_handle_description_falls_back_to_empty_string() {
    let rt = new_rt(0);
    let stale = Value::obj(bsl_abi::ObjId {
        index: 424_242,
        generation: 0,
    });
    assert_eq!(bsl_raise_value(rt, &stale), STATUS_BSL);
    assert_eq!(aot(rt).current_exception_description().as_deref(), Some(""));
    assert_eq!(aot(rt).exit_description().as_deref(), Some(""));
    free_rt(rt);
}

#[test]
fn aot_date_ticks_json_writer_and_m3c_helpers() {
    let rt = new_rt(0);
    let mut out = Value::undefined();
    let ticks_per_second = bsl_runtime::datetime::TICKS_PER_SECOND;

    let date = const_date(rt, "'20240101120030'");
    let base_seconds = 1_704_110_430i64;
    assert_eq!(date.as_date_ticks(), Some(base_seconds * ticks_per_second));
    let delta = const_number(rt, "0.00005");
    let add = bsl_abi::AotBinaryOp::Add as u32;
    let sub = bsl_abi::AotBinaryOp::Sub as u32;
    let mut shifted = Value::undefined();
    assert_eq!(bsl_binary(rt, add, &date, &delta, &mut shifted), STATUS_OK);
    assert_eq!(
        shifted.as_date_ticks(),
        Some(base_seconds * ticks_per_second + 1)
    );
    let mut difference = Value::undefined();
    assert_eq!(
        bsl_binary(rt, sub, &shifted, &date, &mut difference),
        STATUS_OK
    );
    assert_eq!(difference.tag(), ValueTag::Decimal);
    assert_eq!(text(rt, difference), "0.0001");

    assert_eq!(call_builtin(rt, "Год", &[date], &mut out), STATUS_OK);
    assert_eq!(out, Value::int(2024));
    let one_and_nine = const_number(rt, "1.9");
    assert_eq!(
        call_builtin(rt, "Цел", &[one_and_nine], &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::int(1));
    assert_eq!(call_builtin(rt, "XMLСтрока", &[date], &mut out), STATUS_OK);
    assert_eq!(text(rt, out), "2024-01-01T12:00:30");

    let writer = new_object(rt, "ЗаписьJSON", &[]);
    let open = bound_method(rt, writer, "УстановитьСтроку");
    assert_eq!(
        bsl_call_dynamic(rt, &open, std::ptr::null(), 0, &mut out),
        STATUS_OK
    );
    assert_eq!(
        call_builtin(rt, "ЗаписатьJSON", &[writer, date], &mut out),
        STATUS_OK
    );
    let close = bound_method(rt, writer, "Закрыть");
    assert_eq!(
        bsl_call_dynamic(rt, &close, std::ptr::null(), 0, &mut out),
        STATUS_OK
    );
    assert_eq!(text(rt, out), "\"2024-01-01T12:00:30\"");

    assert_eq!(
        call_builtin(rt, "УниверсальноеВремя", &[date], &mut out),
        STATUS_OK
    );
    let utc = out;
    assert_eq!(
        call_builtin(rt, "МестноеВремя", &[utc], &mut out),
        STATUS_OK
    );
    assert_eq!(out.as_date_ticks(), date.as_date_ticks());

    assert_eq!(
        call_builtin(rt, "ЗначениеЗаполнено", &[date], &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::bool(true));
    let year_one = const_date(rt, "'00010101'");
    assert_eq!(
        call_builtin(rt, "ЗначениеЗаполнено", &[year_one], &mut out),
        STATUS_OK
    );
    assert_eq!(out, Value::bool(false));

    free_rt(rt);
}

#[test]
fn located_raise_creates_error_info_rich_descriptions_and_cause_semantics() {
    let rt = new_rt(0);
    let zero_desc = FrameDesc {
        slot_count: 0,
        slots_offset: 0,
    };
    bsl_frame_push(rt, std::ptr::null_mut(), &zero_desc);

    let module = "main";
    let source_line = "    ВызватьИсключение \"бум\";";
    let value = aot(rt).runtime.alloc_string("бум");
    assert_eq!(
        bsl_raise_value_at(
            rt,
            &value,
            module.as_ptr(),
            module.len() as u32,
            7,
            source_line.as_ptr(),
            source_line.len() as u32,
        ),
        STATUS_BSL
    );
    assert_eq!(describe(rt), "бум");
    assert_eq!(
        error_builtin(rt, "ОписаниеОшибки", &[]),
        "{Модуль main, Ошибка в строке: 7, бум}"
    );
    let info = builtin_value(rt, "ИнформацияОбОшибке", &[]);
    assert_eq!(type_name(&aot(rt).runtime.heap, info), "ИнформацияОбОшибке");
    assert_eq!(
        error_builtin(rt, "КраткоеПредставлениеОшибки", &[info]),
        "бум"
    );
    let detailed = error_builtin(rt, "ПодробноеПредставлениеОшибки", &[info]);
    assert!(
        detailed.starts_with("{Модуль main, Ошибка в строке: 7\n"),
        "detailed: {detailed:?}"
    );
    assert!(detailed.contains(source_line), "detailed: {detailed:?}");
    assert!(detailed.ends_with("бум}"), "detailed: {detailed:?}");
    let mut description = Value::undefined();
    assert_eq!(
        bsl_member_get(
            rt,
            &info,
            "Описание".as_ptr(),
            "Описание".len() as u32,
            &mut description
        ),
        STATUS_OK
    );
    assert_eq!(text(rt, description), "бум");
    let mut cause = Value::undefined();
    assert_eq!(
        bsl_member_get(
            rt,
            &info,
            "Причина".as_ptr(),
            "Причина".len() as u32,
            &mut cause
        ),
        STATUS_OK
    );
    assert_eq!(cause, Value::undefined());

    // The current exception is the same ErrorInfo object.
    let mut original = Value::undefined();
    assert_eq!(bsl_catch_exception(rt, &mut original), STATUS_OK);
    assert_eq!(original, info);
    bsl_end_try(rt);

    // Re-raising an ErrorInfo without a cause wraps it with cause identity.
    let rethrow_line = "    ВызватьИсключение ИнформацияОбОшибке;";
    assert_eq!(
        bsl_raise_value_at(
            rt,
            &original,
            module.as_ptr(),
            module.len() as u32,
            9,
            rethrow_line.as_ptr(),
            rethrow_line.len() as u32,
        ),
        STATUS_BSL
    );
    assert_eq!(
        error_builtin(rt, "ОписаниеОшибки", &[]),
        "{Модуль main, Ошибка в строке: 9, бум}"
    );
    let wrapped = builtin_value(rt, "ИнформацияОбОшибке", &[]);
    assert_ne!(wrapped, original);
    let mut wrapped_cause = Value::undefined();
    assert_eq!(
        bsl_member_get(
            rt,
            &wrapped,
            "Причина".as_ptr(),
            "Причина".len() as u32,
            &mut wrapped_cause
        ),
        STATUS_OK
    );
    assert_eq!(wrapped_cause, original);
    assert_eq!(
        type_name(&aot(rt).runtime.heap, wrapped_cause),
        "ИнформацияОбОшибке"
    );
    let mut caught = Value::undefined();
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(caught, wrapped);
    bsl_end_try(rt);

    // Constructor with an explicit cause preserves identity when re-raised.
    let new_text = aot(rt).runtime.alloc_string("новая ошибка");
    let stack = aot(rt).runtime.alloc_array(Vec::new());
    let constructed = new_object(rt, "ИнформацияОбОшибке", &[new_text, stack, original]);
    let constructed_line = "ВызватьИсключение Объект;";
    assert_eq!(
        bsl_raise_value_at(
            rt,
            &constructed,
            module.as_ptr(),
            module.len() as u32,
            11,
            constructed_line.as_ptr(),
            constructed_line.len() as u32,
        ),
        STATUS_BSL
    );
    assert_eq!(
        text(rt, builtin_value(rt, "ИнформацияОбОшибке", &[])),
        "новая ошибка"
    );
    let mut constructed_cause = Value::undefined();
    assert_eq!(
        bsl_member_get(
            rt,
            &constructed,
            "Причина".as_ptr(),
            "Причина".len() as u32,
            &mut constructed_cause
        ),
        STATUS_OK
    );
    assert_eq!(constructed_cause, original);
    assert_eq!(bsl_catch_exception(rt, &mut caught), STATUS_OK);
    assert_eq!(caught, constructed);
    bsl_end_try(rt);

    bsl_frame_pop(rt);
    free_rt(rt);
}

#[test]
fn aot_const_caches_validate_reused_buffer_contents() {
    let rt = new_rt(0);

    let mut raw = b"\"aaa\"".to_vec();
    let mut out = Value::undefined();
    assert_eq!(
        bsl_const_string(rt, raw.as_ptr(), raw.len() as u32, &mut out),
        STATUS_OK
    );
    assert_eq!(text(rt, out), "aaa");
    raw.copy_from_slice(b"\"bbb\"");
    assert_eq!(
        bsl_const_string(rt, raw.as_ptr(), raw.len() as u32, &mut out),
        STATUS_OK
    );
    assert_eq!(text(rt, out), "bbb");

    let mut number = b"100".to_vec();
    assert_eq!(
        bsl_const_number(rt, number.as_ptr(), number.len() as u32, &mut out),
        STATUS_OK
    );
    assert_eq!(out.as_int(), Some(100));
    number.copy_from_slice(b"200");
    assert_eq!(
        bsl_const_number(rt, number.as_ptr(), number.len() as u32, &mut out),
        STATUS_OK
    );
    assert_eq!(out.as_int(), Some(200));

    free_rt(rt);
}

#[test]
fn local_slot_access_rejects_foreign_slots_pointers() {
    // The bounds check must not be skipped when the slots pointer does not
    // match any active frame: a foreign pointer gets STATUS_INTERNAL instead
    // of an unchecked indexed dereference.
    let rt = new_rt(0);
    let mut out = Value::undefined();
    let mut foreign = [Value::undefined(); 4];
    let value = Value::int(1);
    assert_eq!(
        bsl_local_get(rt, foreign.as_mut_ptr(), 0, &mut out),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_local_set(rt, foreign.as_mut_ptr(), 0, &value),
        STATUS_INTERNAL
    );
    assert_eq!(
        bsl_ref_make_local(rt, foreign.as_mut_ptr(), 0, &mut out),
        STATUS_INTERNAL
    );
}
