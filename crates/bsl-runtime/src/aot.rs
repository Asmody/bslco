//! AOT runtime layer and C ABI helpers.
//!
//! [`AotRuntime`] owns the shared [`Runtime`] plus everything native code
//! needs across calls: registered module entries and globals, module init
//! states, a shadow frame stack with per-frame caught-exception stacks, the
//! pending exception and internal-error states, captured `Сообщить` output and
//! the GC stress/safepoint counters. It is exposed to native code as the
//! opaque `*mut Rt` handle from `bsl-abi`; `bsl_rt_new` boxes it and
//! `bsl_rt_free` releases it.
//!
//! # Slot semantics
//!
//! A native frame's slot array holds both named variable slots
//! (`0..named_slots`) and raw AIR SSA temporary slots. Named local/global slots
//! encode by-reference aliases as `Value::ref_value(cell)`; `bsl_local_get/set`
//! and `bsl_global_get/set` dereference such alias `Ref` values, while
//! `bsl_ref_make_local/global` wrap the slot value in a ref cell (or return the
//! existing alias). SSA temporary slots may legitimately hold raw `Ref` values
//! returned by `RefMake*`, so generated code loads/stores those slots directly
//! with LLVM memory operations and `bsl_ref_get/set` operate on the raw value.
//!
//! # Calling convention
//!
//! Every helper is an `extern "C"`-compatible `C-unwind` symbol with explicit
//! C widths. Helpers do not catch panics individually: an unexpected panic
//! unwinds through generated native frames to the guarded runtime boundary
//! (`bsl_ensure_module`, `bsl_run_test_module`, or a main-called helper), which
//! records [`STATUS_INTERNAL`] with `internal_error` set. Normal C-level
//! failures map to [`STATUS_BSL`] after installing a BSL exception value, while
//! null required pointers, invalid operation codes, VM-only operations and
//! internal failures map to [`STATUS_INTERNAL`]. `RuntimeError` values from
//! runtime operations are always BSL exceptions (their `Display` text is
//! installed as the exception string; `RuntimeError::Bsl` is verbatim).
//!
//! `bsl_rt_new` installs standard globals and reads `BSLCO_GC_STRESS=1`.
//! `bsl_global_get/set` intentionally do not call `bsl_ensure_module`: they are
//! used inside the owning module and after main's module ensures; imported
//! variable access is expected to call `bsl_ensure_module` first.
//! VM-only global builtins (see [`bsl_stdlib::VM_ONLY_GLOBALS`]) and unsupported
//! dynamic callables return [`STATUS_INTERNAL`] with a deterministic
//! `internal_error` instead of entering BSL exception handling.
//! `ТекущийСценарий` is supported natively from script path metadata, and
//! `bsl_new` rejects reflector construction under the static-only policy.
//!
//! # Safety contract of the exported helpers
//!
//! These are `#[no_mangle]` C ABI symbols: the C caller cannot enforce Rust's
//! `unsafe` discipline, so clippy's `not_unsafe_ptr_arg_deref` (which fires on
//! safe-looking Rust signatures) is a false positive here, silenced at module
//! level. The pointer contract instead is: `rt` must be a live handle from
//! `bsl_rt_new`; `slots` pointers must belong to a registered frame;
//! `out`/`value` pointers must point to valid, correctly aligned `Value`s;
//! string/byte pointers must be readable for the given length. Violations are
//! handled defensively at run time (null checks, frame membership, bounds)
//! with [`STATUS_INTERNAL`], as documented per helper.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::HashMap;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub use bsl_abi::{
    FrameDesc, NativeEntry, Rt, Status, Value, ValueTag, DEFAULT_MAX_CALL_DEPTH, STATUS_BSL,
    STATUS_INTERNAL, STATUS_OK,
};

/// Reads the effective call-depth limit; same semantics as the VM's override
/// in `bsl-vm` so both backends agree on `BSLCO_MAX_CALL_DEPTH`.
fn max_call_depth_from_env() -> usize {
    match std::env::var("BSLCO_MAX_CALL_DEPTH") {
        Ok(value) => value
            .trim()
            .parse::<usize>()
            .map(|depth| depth.clamp(32, 1_048_576))
            .unwrap_or(DEFAULT_MAX_CALL_DEPTH),
        Err(_) => DEFAULT_MAX_CALL_DEPTH,
    }
}

use crate::error::RuntimeError;
use crate::error_info::{self, ErrorLocation};
use crate::heap::{CallableValue, HeapObject};
use crate::ops::{
    parse_date_literal, parse_number_literal, BinOp, DateLiteral, NumberLiteral, UnOp,
};
use crate::runtime::Runtime;

/// Initialization state of one AOT module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleState {
    Uninitialized,
    Initializing,
    Initialized,
}

/// One active native shadow frame. `slots` points at `slot_count` `Value`
/// slots (it may be null when `slot_count == 0`).
#[derive(Debug)]
pub struct AotFrame {
    pub slots: *mut Value,
    pub slot_count: u32,
    pub caught: Vec<Value>,
}

/// Runtime state for compiled native BSL code, exposed as `*mut Rt`.
pub struct AotRuntime {
    pub runtime: Runtime,
    pub modules: Vec<ModuleState>,
    pub module_globals: Vec<Vec<Value>>,
    pub module_entries: Vec<Option<NativeEntry>>,
    pub frames: Vec<AotFrame>,
    /// Current BSL call depth; each `bsl_frame_push` counts once. Kept in
    /// lockstep with the VM's `call_depth` for VM/AOT parity.
    pub call_depth: usize,
    /// Maximum BSL call depth (shared default with the VM; see `bsl-abi`).
    pub max_call_depth: usize,
    pub script_path: Option<PathBuf>,
    pub(crate) test_roots: Vec<Value>,
    pub current_exception: Option<Value>,
    pub internal_error: Option<String>,
    pub output: String,
    pub gc_stress: bool,
    pub collections: u64,
    pub safepoints: u64,
    /// Decoded string literals keyed by their emitted static buffer address
    /// and byte length; cached values are GC roots.
    const_strings: HashMap<(usize, u32), ConstCacheEntry>,
    /// Decoded numeric literals (both inline `Int` and heap `Decimal`) keyed
    /// by their emitted static buffer address and byte length; cached values
    /// are GC roots.
    const_decimals: HashMap<(usize, u32), ConstCacheEntry>,
    /// Decoded date literals keyed by their emitted static buffer address and
    /// byte length.
    const_dates: HashMap<(usize, u32), ConstCacheEntry>,
    /// Lowercased builtin names keyed by their emitted static buffer address
    /// and byte length, avoiding per-call allocations in AOT builtin calls.
    builtin_names: HashMap<(usize, u32), BuiltinCallInfo>,
}

#[derive(Clone)]
struct BuiltinCallInfo {
    hash: u64,
    lower: Rc<str>,
    id: Option<crate::builtins::BuiltinId>,
}

#[derive(Clone, Copy)]
struct ConstCacheEntry {
    hash: u64,
    value: Value,
}

fn bytes_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ (bytes.len() as u64);
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        let mut word = [0u8; 8];
        word.copy_from_slice(chunk);
        hash ^= u64::from_le_bytes(word);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    for &byte in chunks.remainder() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn raw_bytes<'a>(ptr: *const u8, len: u32) -> Result<&'a [u8], String> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err("Нулевой указатель строки".to_string());
    }
    Ok(unsafe { std::slice::from_raw_parts(ptr, len as usize) })
}

enum EnsureAction {
    Return(Status),
    Invoke(NativeEntry),
}

enum DynamicTarget {
    Bound { receiver: Value, name: String },
    Builtin { name: String },
    Unsupported(String),
    NotFunction,
}

impl AotRuntime {
    /// Creates the AOT runtime, installs standard globals and applies
    /// `BSLCO_GC_STRESS=1`.
    pub fn new(module_count: u32) -> Self {
        let gc_stress = std::env::var("BSLCO_GC_STRESS")
            .map(|value| value == "1")
            .unwrap_or(false);
        let mut runtime = Runtime::new();
        runtime.install_standard_globals();
        let args: Vec<String> = std::env::args().skip(1).collect();
        runtime.set_command_line_args(args);
        if gc_stress {
            runtime.heap.set_gc_stress(true);
        }
        let module_count = module_count as usize;
        AotRuntime {
            runtime,
            modules: vec![ModuleState::Uninitialized; module_count],
            module_globals: vec![Vec::new(); module_count],
            module_entries: vec![None; module_count],
            frames: Vec::new(),
            call_depth: 0,
            max_call_depth: max_call_depth_from_env(),
            script_path: None,
            test_roots: Vec::new(),
            current_exception: None,
            internal_error: None,
            output: String::new(),
            gc_stress,
            collections: 0,
            safepoints: 0,
            const_strings: HashMap::new(),
            const_decimals: HashMap::new(),
            const_dates: HashMap::new(),
            builtin_names: HashMap::new(),
        }
    }

    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut Runtime {
        &mut self.runtime
    }

    pub fn set_gc_stress(&mut self, enabled: bool) {
        self.gc_stress = enabled;
        self.runtime.heap.set_gc_stress(enabled);
    }

    /// Stores the script path metadata used by `ТекущийСценарий()`.
    pub fn set_script_path(&mut self, path: PathBuf) {
        self.script_path = Some(path);
    }

    /// Returns the stored script path metadata, if any.
    pub fn script_path(&self) -> Option<&Path> {
        self.script_path.as_deref()
    }

    pub fn collections(&self) -> u64 {
        self.collections
    }

    pub fn gc_stress(&self) -> bool {
        self.gc_stress
    }

    /// Returns the captured output, first syncing anything written directly to
    /// the shared [`Runtime`] output buffer.
    pub fn output(&mut self) -> &str {
        self.sync_runtime_output();
        &self.output
    }

    pub fn frames(&self) -> &[AotFrame] {
        &self.frames
    }

    pub fn internal_error(&self) -> Option<&str> {
        self.internal_error.as_deref()
    }

    pub fn module_state(&self, module_id: u32) -> Option<ModuleState> {
        self.modules.get(module_id as usize).copied()
    }

    /// Moves any output captured by the shared [`Runtime`] into this runtime's
    /// mirrored output buffer.
    pub fn sync_runtime_output(&mut self) {
        let captured = self.runtime.take_output();
        if !captured.is_empty() {
            self.output.push_str(&captured);
        }
    }

    /// Appends text to the captured output after syncing output written
    /// directly to the shared [`Runtime`] buffer, preserving ordering with
    /// `Сообщить`.
    pub fn append_output(&mut self, text: &str) {
        self.sync_runtime_output();
        self.output.push_str(text);
    }

    /// Returns the captured output, syncing from [`Runtime`] first.
    pub fn capture_output(&mut self) -> String {
        self.sync_runtime_output();
        self.output.clone()
    }

    /// Takes the captured output, leaving all output buffers empty.
    pub fn take_output(&mut self) -> String {
        self.sync_runtime_output();
        std::mem::take(&mut self.output)
    }

    /// Clears the captured output buffers.
    pub fn clear_output(&mut self) {
        self.runtime.clear_output();
        self.output.clear();
    }

    /// Returns the top caught exception of the current frame, else the pending
    /// current exception, matching the VM's precedence.
    pub fn current_exception_value(&self) -> Option<Value> {
        self.frames
            .last()
            .and_then(|frame| frame.caught.last().copied())
            .or(self.current_exception)
    }

    /// Renders only the current exception description (caught top first, then
    /// pending current exception), ignoring internal errors.
    pub fn current_exception_description(&self) -> Option<String> {
        self.current_exception_value()
            .map(|value| crate::ops::value_to_string(&self.runtime.heap, value).unwrap_or_default())
    }

    /// Renders the current exception description, else the internal-error
    /// description.
    pub fn exception_description(&self) -> Option<String> {
        self.current_exception_description()
            .or_else(|| self.internal_error.clone())
    }

    /// Renders the process-exit description: internal/AOT-unsupported errors
    /// take precedence over any pending or caught BSL exception, so a
    /// `STATUS_INTERNAL` exit never reports an in-flight BSL exception instead
    /// of the internal failure.
    pub fn exit_description(&self) -> Option<String> {
        self.internal_error
            .clone()
            .or_else(|| self.current_exception_description())
    }

    /// Installs a BSL exception string and returns [`STATUS_BSL`].
    pub fn fail_bsl_message(&mut self, message: impl Into<String>) -> Status {
        let message = message.into();
        let value = self.runtime.alloc_string(&message);
        self.current_exception = Some(value);
        STATUS_BSL
    }

    /// Maps a runtime error to a BSL exception string and returns
    /// [`STATUS_BSL`].
    pub fn fail_runtime(&mut self, error: RuntimeError) -> Status {
        self.fail_bsl_message(error.to_string())
    }

    /// Records an internal/AOT-unsupported failure and returns
    /// [`STATUS_INTERNAL`].
    pub fn fail_internal(&mut self, message: impl Into<String>) -> Status {
        self.internal_error = Some(message.into());
        STATUS_INTERNAL
    }

    /// Collects all GC roots: active frame slots, frame caught stacks, module
    /// globals, named globals, host roots, test roots and the current exception.
    pub fn collect_roots(&self) -> Vec<Value> {
        let mut roots = Vec::new();
        for frame in &self.frames {
            if !frame.slots.is_null() && frame.slot_count > 0 {
                let slots =
                    unsafe { std::slice::from_raw_parts(frame.slots, frame.slot_count as usize) };
                roots.extend_from_slice(slots);
            }
            roots.extend_from_slice(&frame.caught);
        }
        for globals in &self.module_globals {
            roots.extend_from_slice(globals);
        }
        if let Some(value) = self.current_exception {
            roots.push(value);
        }
        roots.extend_from_slice(&self.test_roots);
        roots.extend(self.const_strings.values().map(|entry| entry.value));
        roots.extend(self.const_decimals.values().map(|entry| entry.value));
        roots.extend(self.const_dates.values().map(|entry| entry.value));
        roots.extend(self.runtime.named_global_roots());
        roots.extend(self.runtime.host_roots());
        roots.extend(self.runtime.type_cache_roots());
        roots.extend(self.runtime.event_roots());
        roots
    }

    /// Runs a GC collection immediately and increments the collection count.
    pub fn collect_now(&mut self) -> usize {
        let roots = self.collect_roots();
        let freed = self.runtime.heap.collect(&roots);
        self.collections = self.collections.wrapping_add(1);
        freed
    }

    /// GC safepoint: collects on GC stress or when the allocation threshold is reached.
    pub fn safepoint(&mut self) {
        if self.runtime.heap.should_collect() {
            self.collect_now();
        }
        self.safepoints = self.safepoints.wrapping_add(1);
    }

    fn global_slot(&self, module_id: u32, global_index: u32) -> Result<Value, RuntimeError> {
        self.module_globals
            .get(module_id as usize)
            .and_then(|globals| globals.get(global_index as usize))
            .copied()
            .ok_or_else(|| {
                RuntimeError::InvalidOperand(format!("Глобальный слот {global_index} не найден"))
            })
    }

    fn global_slot_mut(
        &mut self,
        module_id: u32,
        global_index: u32,
    ) -> Result<&mut Value, RuntimeError> {
        self.module_globals
            .get_mut(module_id as usize)
            .and_then(|globals| globals.get_mut(global_index as usize))
            .ok_or_else(|| {
                RuntimeError::InvalidOperand(format!("Глобальный слот {global_index} не найден"))
            })
    }

    fn ensure_module_begin(&mut self, module_id: u32) -> EnsureAction {
        let index = module_id as usize;
        match self.modules.get(index).copied() {
            Some(ModuleState::Initialized) => return EnsureAction::Return(STATUS_OK),
            Some(ModuleState::Initializing) => {
                let name = format!("module_{module_id}");
                return EnsureAction::Return(
                    self.fail_bsl_message(format!("Циклическая инициализация модуля '{name}'")),
                );
            }
            Some(ModuleState::Uninitialized) => {}
            None => {
                return EnsureAction::Return(
                    self.fail_bsl_message(format!("Неизвестный модуль: {module_id}")),
                );
            }
        }
        let entry = self
            .module_entries
            .get(index)
            .copied()
            .flatten()
            .ok_or_else(|| format!("Неизвестный модуль: {module_id}"));
        let entry = match entry {
            Ok(entry) => entry,
            Err(message) => return EnsureAction::Return(self.fail_bsl_message(message)),
        };
        self.modules[index] = ModuleState::Initializing;
        EnsureAction::Invoke(entry)
    }

    fn ensure_module_finish(&mut self, module_id: u32, status: Status) -> Status {
        match status {
            STATUS_OK => {
                if let Some(state) = self.modules.get_mut(module_id as usize) {
                    *state = ModuleState::Initialized;
                }
                STATUS_OK
            }
            STATUS_BSL => {
                if self.current_exception.is_none() {
                    let _ =
                        self.fail_bsl_message(format!("Ошибка инициализации модуля {module_id}"));
                }
                STATUS_BSL
            }
            STATUS_INTERNAL => {
                if self.internal_error.is_none() {
                    self.internal_error = Some(format!("Ошибка инициализации модуля {module_id}"));
                }
                STATUS_INTERNAL
            }
            other => {
                self.internal_error = Some(format!(
                    "Некорректный статус инициализации модуля {module_id}: {other}"
                ));
                STATUS_INTERNAL
            }
        }
    }
}

fn read_value(ptr: *const Value) -> Option<Value> {
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { *ptr })
    }
}

fn read_utf8(ptr: *const u8, len: u32) -> Result<String, String> {
    borrow_utf8(ptr, len).map(str::to_string)
}

/// Borrows a UTF-8 string from an FFI `(*const u8, len)` pair without
/// allocating. The slice lives only as long as the caller's static buffer or
/// native stack frame that supplied the pointer.
fn borrow_utf8<'a>(ptr: *const u8, len: u32) -> Result<&'a str, String> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() {
        return Err("Нулевой указатель строки".to_string());
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    std::str::from_utf8(bytes).map_err(|error| format!("Некорректная UTF-8 строка: {error}"))
}

/// Borrows a `Value` argument slice from an FFI `(*const Value, count)` pair
/// without copying; valid for the duration of the helper call.
fn borrow_values<'a>(ptr: *const Value, count: u32) -> Result<&'a [Value], String> {
    if count == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err("Нулевой указатель аргументов".to_string());
    }
    Ok(unsafe { std::slice::from_raw_parts(ptr, count as usize) })
}

fn write_value(out: *mut Value, value: Value) {
    unsafe { *out = value };
}

/// Finds the shadow frame owning `slots_base`. The top frame is checked first
/// because almost every access targets the current function; deeper frames
/// are only scanned on recursion/method nesting.
fn find_frame(aot: &AotRuntime, slots_base: *mut Value) -> Option<&AotFrame> {
    if let Some(top) = aot.frames.last() {
        if top.slots == slots_base {
            return Some(top);
        }
    }
    aot.frames
        .iter()
        .rev()
        .skip(1)
        .find(|frame| frame.slots == slots_base)
}

fn record_panic(rt: *mut Rt) {
    if rt.is_null() {
        return;
    }
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    aot.internal_error = Some("Паника во время выполнения AOT-хелпера".to_string());
}

/// Drops shadow frames pushed above `depth` and restores the call-depth
/// counter after a panic unwound through generated frames (`bsl_frame_pop`
/// never ran on that path).
fn truncate_frames_after_panic(rt: *mut Rt, depth: usize) {
    if rt.is_null() {
        return;
    }
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    aot.frames.truncate(depth);
    aot.call_depth = aot.call_depth.min(depth);
}

/// Fast path for helpers called from generated native code. Panics (if any)
/// unwind through `C-unwind` helpers to the guarded module/test boundary.
fn with_rt_status<F>(rt: *mut Rt, f: F) -> Status
where
    F: FnOnce(&mut AotRuntime) -> Status,
{
    if rt.is_null() {
        return STATUS_INTERNAL;
    }
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    f(aot)
}

fn with_rt_void<F>(rt: *mut Rt, f: F)
where
    F: FnOnce(&mut AotRuntime),
{
    if rt.is_null() {
        return;
    }
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    f(aot);
}

/// Panic-guarded wrapper for helpers invoked directly by generated `main`
/// (outside a native module entry frame).
fn with_rt_status_caught<F>(rt: *mut Rt, f: F) -> Status
where
    F: FnOnce(&mut AotRuntime) -> Status,
{
    if rt.is_null() {
        return STATUS_INTERNAL;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
        f(aot)
    }));
    match result {
        Ok(status) => status,
        Err(_) => {
            record_panic(rt);
            STATUS_INTERNAL
        }
    }
}

fn with_rt_void_caught<F>(rt: *mut Rt, f: F)
where
    F: FnOnce(&mut AotRuntime),
{
    if rt.is_null() {
        return;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
        f(aot);
    }));
    if result.is_err() {
        record_panic(rt);
    }
}

fn is_script_instance(runtime: &Runtime, value: Value) -> bool {
    if value.tag() != ValueTag::Obj {
        return false;
    }
    let Some(id) = value.as_obj() else {
        return false;
    };
    matches!(runtime.heap.get(id), Ok(HeapObject::ScriptInstance { .. }))
}

fn is_vm_only_builtin(lower_name: &str) -> bool {
    bsl_stdlib::is_vm_only_global(lower_name)
}

fn dispatch_builtin(aot: &mut AotRuntime, name: &str, args: &[Value]) -> Result<Value, Status> {
    let lower = crate::ops::lower_name(name);
    let id = crate::builtins::lookup_builtin(&lower);
    dispatch_builtin_normalized(aot, name, &lower, id, args)
}

fn resolve_runtime_builtin(
    runtime: &mut Runtime,
    name: &str,
    id: Option<crate::builtins::BuiltinId>,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    match id {
        Some(id) => runtime.call_builtin_resolved(name, id, args),
        None => runtime.call_builtin_normalized(name, args),
    }
}

fn dispatch_builtin_normalized(
    aot: &mut AotRuntime,
    name: &str,
    lower: &str,
    id: Option<crate::builtins::BuiltinId>,
    args: &[Value],
) -> Result<Value, Status> {
    match lower {
        "описаниеошибки" => {
            let description = aot
                .current_exception_value()
                .map(|value| error_info::rich_description(&aot.runtime.heap, value))
                .unwrap_or_default();
            Ok(aot.runtime.alloc_string(&description))
        }
        "информацияобошибке" => match aot.current_exception_value() {
            Some(value) if error_info::is_error_info(&aot.runtime.heap, value) => Ok(value),
            Some(value) => {
                let description = error_info::short_description(&aot.runtime.heap, value);
                Ok(aot.runtime.alloc_error_info(&description))
            }
            None => Ok(aot.runtime.alloc_error_info("")),
        },
        "текущийсценарий" => {
            if !args.is_empty() {
                let message = format!(
                    "Неверное количество аргументов '{name}': передано {}, ожидается 0",
                    args.len()
                );
                return Err(aot.fail_bsl_message(message));
            }
            Ok(aot.runtime.alloc_current_script(aot.script_path.as_deref()))
        }
        "стартовыйсценарий" | "entryscript" => {
            if !args.is_empty() {
                let message = format!(
                    "Неверное количество аргументов '{name}': передано {}, ожидается 0",
                    args.len()
                );
                return Err(aot.fail_bsl_message(message));
            }
            Ok(aot.runtime.alloc_current_script(aot.script_path.as_deref()))
        }
        "подробноепредставлениеошибки" | "краткоепредставлениеошибки" =>
        {
            if args.len() != 1 {
                let message = format!(
                    "Неверное количество аргументов '{name}': передано {}, ожидается 1",
                    args.len()
                );
                return Err(aot.fail_bsl_message(message));
            }
            let result = resolve_runtime_builtin(&mut aot.runtime, lower, id, args);
            aot.sync_runtime_output();
            match result {
                Ok(value) => Ok(value),
                Err(error) => Err(aot.fail_runtime(error)),
            }
        }
        "завершитьработу" | "exit" => {
            let code = match args.first().copied() {
                None => 0,
                Some(value)
                    if matches!(
                        value.tag(),
                        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                    ) =>
                {
                    0
                }
                Some(value) => crate::ops::index_to_i64(&aot.runtime.heap, value)
                    .map_err(|error| aot.fail_runtime(error))?
                    as i32,
            };
            aot.sync_runtime_output();
            let mut stdout = std::io::stdout();
            let _ = stdout.write_all(aot.output.as_bytes());
            let _ = stdout.flush();
            std::process::exit(code);
        }
        _ if is_vm_only_builtin(lower) => Err(aot.fail_internal(format!(
            "Глобальная функция '{name}' не поддерживается в AOT-режиме"
        ))),
        _ => {
            let result = resolve_runtime_builtin(&mut aot.runtime, lower, id, args);
            aot.sync_runtime_output();
            match result {
                Ok(value) => Ok(value),
                Err(error) => Err(aot.fail_runtime(error)),
            }
        }
    }
}

/// Allocates a runtime with `module_count` module slots, installs standard
/// globals and reads `BSLCO_GC_STRESS=1`. Returns null if construction panics
/// (panics never unwind across the FFI boundary).
#[no_mangle]
pub extern "C-unwind" fn bsl_rt_new(module_count: u32) -> *mut Rt {
    match catch_unwind(AssertUnwindSafe(|| {
        Box::into_raw(Box::new(AotRuntime::new(module_count))).cast::<Rt>()
    })) {
        Ok(rt) => rt,
        Err(_) => std::ptr::null_mut(),
    }
}

/// Releases a runtime created by [`bsl_rt_new`]; null is a no-op.
#[no_mangle]
pub extern "C-unwind" fn bsl_rt_free(rt: *mut Rt) {
    if rt.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        drop(Box::from_raw(rt.cast::<AotRuntime>()));
    }));
}

/// Registers a module's global slot count and native entry pointer.
#[no_mangle]
pub extern "C-unwind" fn bsl_rt_register_module(
    rt: *mut Rt,
    module_id: u32,
    global_count: u32,
    entry: NativeEntry,
) -> Status {
    with_rt_status_caught(rt, |aot| {
        let index = module_id as usize;
        if index >= aot.modules.len() {
            return aot.fail_internal(format!("Неизвестный модуль: {module_id}"));
        }
        aot.modules[index] = ModuleState::Uninitialized;
        aot.module_globals[index] = vec![Value::undefined(); global_count as usize];
        aot.module_entries[index] = Some(entry);
        STATUS_OK
    })
}

/// Runs module initialization at most once, propagating BSL/internal statuses.
#[no_mangle]
pub extern "C-unwind" fn bsl_ensure_module(rt: *mut Rt, module_id: u32) -> Status {
    if rt.is_null() {
        return STATUS_INTERNAL;
    }
    let action = match catch_unwind(AssertUnwindSafe(|| {
        let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
        aot.ensure_module_begin(module_id)
    })) {
        Ok(action) => action,
        Err(_) => {
            record_panic(rt);
            return STATUS_INTERNAL;
        }
    };
    match action {
        EnsureAction::Return(status) => status,
        EnsureAction::Invoke(entry) => {
            let entry_frame_depth = unsafe { (&mut *rt.cast::<AotRuntime>()).frames.len() };
            let status = match catch_unwind(AssertUnwindSafe(|| {
                entry(rt, std::ptr::null(), 0, std::ptr::null_mut())
            })) {
                Ok(status) => status,
                Err(_) => {
                    truncate_frames_after_panic(rt, entry_frame_depth);
                    record_panic(rt);
                    STATUS_INTERNAL
                }
            };
            match catch_unwind(AssertUnwindSafe(|| {
                let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
                aot.ensure_module_finish(module_id, status)
            })) {
                Ok(status) => status,
                Err(_) => {
                    record_panic(rt);
                    STATUS_INTERNAL
                }
            }
        }
    }
}

/// Writes the captured output buffer to stdout and clears it.
#[no_mangle]
pub extern "C-unwind" fn bsl_rt_flush_output(rt: *mut Rt) {
    with_rt_void_caught(rt, |aot| {
        aot.sync_runtime_output();
        if !aot.output.is_empty() {
            let mut stdout = std::io::stdout();
            let _ = stdout.write_all(aot.output.as_bytes());
            let _ = stdout.flush();
        }
        aot.output.clear();
    });
}

/// Stores script path metadata used by `ТекущийСценарий()`.
///
/// A null pointer with zero length stores an empty path. A null pointer with a
/// non-zero length or invalid UTF-8 records an internal error and returns
/// [`STATUS_INTERNAL`].
#[no_mangle]
pub extern "C-unwind" fn bsl_rt_set_script_path(
    rt: *mut Rt,
    path_ptr: *const u8,
    path_len: u32,
) -> Status {
    with_rt_status_caught(rt, |aot| match read_utf8(path_ptr, path_len) {
        Ok(path) => {
            aot.set_script_path(PathBuf::from(path));
            STATUS_OK
        }
        Err(message) => aot.fail_internal(message),
    })
}

/// Writes the process-exit error description to stderr.
///
/// Internal/AOT-unsupported failures are printed in preference to any pending
/// or caught BSL exception; otherwise the current exception description is
/// printed.
#[no_mangle]
pub extern "C-unwind" fn bsl_rt_print_exception(rt: *mut Rt) {
    with_rt_void_caught(rt, |aot| {
        if let Some(description) = aot.exit_description() {
            let mut stderr = std::io::stderr();
            let _ = stderr.write_all(description.as_bytes());
            let _ = stderr.write_all(b"\n");
            let _ = stderr.flush();
        }
    });
}

/// Records a deterministic internal-error message and returns
/// [`STATUS_INTERNAL`]. Used by emitted code for unreachable branches and
/// other non-BSL failures so process exit status 2 has a non-empty diagnostic.
#[no_mangle]
pub extern "C-unwind" fn bsl_fail_internal(
    rt: *mut Rt,
    msg_ptr: *const u8,
    msg_len: u32,
) -> Status {
    with_rt_status(rt, |aot| match read_utf8(msg_ptr, msg_len) {
        Ok(message) => aot.fail_internal(message),
        Err(error) => aot.fail_internal(error),
    })
}

/// Registers a shadow frame covering `desc.slot_count` values at `slots`.
#[no_mangle]
pub extern "C-unwind" fn bsl_frame_push(
    rt: *mut Rt,
    slots: *mut Value,
    desc: *const FrameDesc,
) -> Status {
    with_rt_status(rt, |aot| {
        if aot.call_depth >= aot.max_call_depth {
            return aot.fail_bsl_message(format!(
                "Превышена максимальная глубина вызовов ({})",
                aot.max_call_depth
            ));
        }
        if desc.is_null() {
            return STATUS_OK;
        }
        let desc = unsafe { *desc };
        if slots.is_null() && desc.slot_count > 0 {
            return STATUS_OK;
        }
        aot.frames.push(AotFrame {
            slots,
            slot_count: desc.slot_count,
            caught: Vec::new(),
        });
        aot.call_depth += 1;
        STATUS_OK
    })
}

/// Removes the most recently pushed shadow frame.
#[no_mangle]
pub extern "C-unwind" fn bsl_frame_pop(rt: *mut Rt) {
    with_rt_void(rt, |aot| {
        aot.frames.pop();
        aot.call_depth = aot.call_depth.saturating_sub(1);
    });
}

/// GC safepoint; collects under GC stress or when the allocation threshold is reached.
#[no_mangle]
pub extern "C-unwind" fn bsl_safepoint(rt: *mut Rt) {
    with_rt_void(rt, |aot| {
        aot.safepoint();
    });
}

/// Reads a named local slot, dereferencing alias `Ref` values.
#[no_mangle]
pub extern "C-unwind" fn bsl_local_get(
    rt: *mut Rt,
    slots_base: *mut Value,
    slot_index: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if slots_base.is_null() || out.is_null() {
            return aot.fail_internal("Нулевой указатель в bsl_local_get");
        }
        // The bounds check must not be skipped when the slots pointer does
        // not match any active frame: a foreign pointer must be rejected,
        // never dereferenced with an unchecked index.
        let Some(frame) = find_frame(aot, slots_base) else {
            return aot.fail_internal("Слоты не принадлежат активному кадру");
        };
        if slot_index >= frame.slot_count {
            return aot.fail_runtime(RuntimeError::InvalidOperand(format!(
                "Локальный слот {slot_index} не найден"
            )));
        }
        let slot = unsafe { *slots_base.add(slot_index as usize) };
        let value = if slot.tag() == ValueTag::Ref {
            match aot.runtime.ref_get(slot) {
                Ok(value) => value,
                Err(error) => return aot.fail_runtime(error),
            }
        } else {
            slot
        };
        write_value(out, value);
        STATUS_OK
    })
}

/// Writes a named local slot, dereferencing alias `Ref` values.
#[no_mangle]
pub extern "C-unwind" fn bsl_local_set(
    rt: *mut Rt,
    slots_base: *mut Value,
    slot_index: u32,
    value: *const Value,
) -> Status {
    with_rt_status(rt, |aot| {
        let Some(value) = read_value(value) else {
            return aot.fail_internal("Нулевой указатель значения в bsl_local_set");
        };
        if slots_base.is_null() {
            return aot.fail_internal("Нулевой указатель слотов в bsl_local_set");
        }
        let Some(frame) = find_frame(aot, slots_base) else {
            return aot.fail_internal("Слоты не принадлежат активному кадру");
        };
        if slot_index >= frame.slot_count {
            return aot.fail_runtime(RuntimeError::InvalidOperand(format!(
                "Локальный слот {slot_index} не найден"
            )));
        }
        let slot = unsafe { &mut *slots_base.add(slot_index as usize) };
        let existing = *slot;
        if existing.tag() == ValueTag::Ref {
            match aot.runtime.ref_set(existing, value) {
                Ok(()) => STATUS_OK,
                Err(error) => aot.fail_runtime(error),
            }
        } else {
            *slot = value;
            STATUS_OK
        }
    })
}

/// Reads a module global, dereferencing alias `Ref` values.
#[no_mangle]
pub extern "C-unwind" fn bsl_global_get(
    rt: *mut Rt,
    module_id: u32,
    global_index: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_global_get");
        }
        let slot = match aot.global_slot(module_id, global_index) {
            Ok(slot) => slot,
            Err(error) => return aot.fail_runtime(error),
        };
        let value = if slot.tag() == ValueTag::Ref {
            match aot.runtime.ref_get(slot) {
                Ok(value) => value,
                Err(error) => return aot.fail_runtime(error),
            }
        } else {
            slot
        };
        write_value(out, value);
        STATUS_OK
    })
}

/// Writes a module global, dereferencing alias `Ref` values.
#[no_mangle]
pub extern "C-unwind" fn bsl_global_set(
    rt: *mut Rt,
    module_id: u32,
    global_index: u32,
    value: *const Value,
) -> Status {
    with_rt_status(rt, |aot| {
        let Some(value) = read_value(value) else {
            return aot.fail_internal("Нулевой указатель значения в bsl_global_set");
        };
        let slot = match aot.global_slot(module_id, global_index) {
            Ok(slot) => slot,
            Err(error) => return aot.fail_runtime(error),
        };
        if slot.tag() == ValueTag::Ref {
            match aot.runtime.ref_set(slot, value) {
                Ok(()) => STATUS_OK,
                Err(error) => aot.fail_runtime(error),
            }
        } else {
            match aot.global_slot_mut(module_id, global_index) {
                Ok(target) => {
                    *target = value;
                    STATUS_OK
                }
                Err(error) => aot.fail_runtime(error),
            }
        }
    })
}

/// Returns an existing local alias or wraps the slot value in a new ref cell.
#[no_mangle]
pub extern "C-unwind" fn bsl_ref_make_local(
    rt: *mut Rt,
    slots_base: *mut Value,
    slot_index: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if slots_base.is_null() || out.is_null() {
            return aot.fail_internal("Нулевой указатель в bsl_ref_make_local");
        }
        let Some(frame) = find_frame(aot, slots_base) else {
            return aot.fail_internal("Слоты не принадлежат активному кадру");
        };
        if slot_index >= frame.slot_count {
            return aot.fail_runtime(RuntimeError::InvalidOperand(format!(
                "Локальный слот {slot_index} не найден"
            )));
        }
        let slot = unsafe { &mut *slots_base.add(slot_index as usize) };
        let existing = *slot;
        if existing.tag() == ValueTag::Ref {
            write_value(out, existing);
            return STATUS_OK;
        }
        let id = aot.runtime.make_ref_cell(existing);
        let reference = Value::ref_value(id);
        *slot = reference;
        write_value(out, reference);
        STATUS_OK
    })
}

/// Returns an existing global alias or wraps the global value in a new cell.
#[no_mangle]
pub extern "C-unwind" fn bsl_ref_make_global(
    rt: *mut Rt,
    module_id: u32,
    global_index: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_ref_make_global");
        }
        let existing = match aot.global_slot(module_id, global_index) {
            Ok(slot) => slot,
            Err(error) => return aot.fail_runtime(error),
        };
        if existing.tag() == ValueTag::Ref {
            write_value(out, existing);
            return STATUS_OK;
        }
        let id = aot.runtime.make_ref_cell(existing);
        let reference = Value::ref_value(id);
        match aot.global_slot_mut(module_id, global_index) {
            Ok(slot) => {
                *slot = reference;
                write_value(out, reference);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Creates a reference value targeting a named member.
#[no_mangle]
pub extern "C-unwind" fn bsl_ref_make_member(
    rt: *mut Rt,
    object: *const Value,
    name_ptr: *const u8,
    name_len: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_ref_make_member");
        }
        let Some(object) = read_value(object) else {
            return aot.fail_internal("Нулевой указатель объекта в bsl_ref_make_member");
        };
        let name = match borrow_utf8(name_ptr, name_len) {
            Ok(name) => name,
            Err(message) => return aot.fail_internal(message),
        };
        let id = aot.runtime.make_ref_member(object, name);
        write_value(out, Value::ref_value(id));
        STATUS_OK
    })
}

/// Creates a reference value targeting an index.
#[no_mangle]
pub extern "C-unwind" fn bsl_ref_make_index(
    rt: *mut Rt,
    object: *const Value,
    index: *const Value,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_ref_make_index");
        }
        let Some(object) = read_value(object) else {
            return aot.fail_internal("Нулевой указатель объекта в bsl_ref_make_index");
        };
        let Some(index) = read_value(index) else {
            return aot.fail_internal("Нулевой указатель индекса в bsl_ref_make_index");
        };
        let id = aot.runtime.make_ref_index(object, index);
        write_value(out, Value::ref_value(id));
        STATUS_OK
    })
}

/// Dereferences a reference value into `out`.
#[no_mangle]
pub extern "C-unwind" fn bsl_ref_get(
    rt: *mut Rt,
    reference: *const Value,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_ref_get");
        }
        let Some(reference) = read_value(reference) else {
            return aot.fail_internal("Нулевой указатель ссылки в bsl_ref_get");
        };
        match aot.runtime.ref_get(reference) {
            Ok(value) => {
                write_value(out, value);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Assigns through a reference value.
#[no_mangle]
pub extern "C-unwind" fn bsl_ref_set(
    rt: *mut Rt,
    reference: *const Value,
    value: *const Value,
) -> Status {
    with_rt_status(rt, |aot| {
        let Some(reference) = read_value(reference) else {
            return aot.fail_internal("Нулевой указатель ссылки в bsl_ref_set");
        };
        let Some(value) = read_value(value) else {
            return aot.fail_internal("Нулевой указатель значения в bsl_ref_set");
        };
        match aot.runtime.ref_set(reference, value) {
            Ok(()) => STATUS_OK,
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Decodes a raw string literal using the shared BSL literal rules.
#[no_mangle]
pub extern "C-unwind" fn bsl_const_string(
    rt: *mut Rt,
    raw_ptr: *const u8,
    raw_len: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_const_string");
        }
        let bytes = match raw_bytes(raw_ptr, raw_len) {
            Ok(bytes) => bytes,
            Err(message) => return aot.fail_internal(message),
        };
        let hash = bytes_hash(bytes);
        let key = (raw_ptr as usize, raw_len);
        if let Some(entry) = aot.const_strings.get(&key) {
            if entry.hash == hash {
                write_value(out, entry.value);
                return STATUS_OK;
            }
        }
        let raw = match std::str::from_utf8(bytes) {
            Ok(raw) => raw,
            Err(error) => return aot.fail_internal(format!("Некорректная UTF-8 строка: {error}")),
        };
        match crate::decode_string_literal(raw) {
            Ok(text) => {
                let value = aot.runtime.alloc_string(&text);
                aot.const_strings
                    .insert(key, ConstCacheEntry { hash, value });
                write_value(out, value);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Decodes a number literal using the shared integer/decimal rules.
#[no_mangle]
pub extern "C-unwind" fn bsl_const_number(
    rt: *mut Rt,
    raw_ptr: *const u8,
    raw_len: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_const_number");
        }
        let bytes = match raw_bytes(raw_ptr, raw_len) {
            Ok(bytes) => bytes,
            Err(message) => return aot.fail_internal(message),
        };
        let hash = bytes_hash(bytes);
        let key = (raw_ptr as usize, raw_len);
        if let Some(entry) = aot.const_decimals.get(&key) {
            if entry.hash == hash {
                write_value(out, entry.value);
                return STATUS_OK;
            }
        }
        let raw = match std::str::from_utf8(bytes) {
            Ok(raw) => raw,
            Err(error) => return aot.fail_internal(format!("Некорректная UTF-8 строка: {error}")),
        };
        match parse_number_literal(raw) {
            Ok(NumberLiteral::Int(value)) => {
                let value = Value::int(value);
                aot.const_decimals
                    .insert(key, ConstCacheEntry { hash, value });
                write_value(out, value);
                STATUS_OK
            }
            Ok(NumberLiteral::Decimal(decimal)) => {
                let value = aot.runtime.alloc_decimal(decimal);
                aot.const_decimals
                    .insert(key, ConstCacheEntry { hash, value });
                write_value(out, value);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Decodes a date literal using the shared date rules.
#[no_mangle]
pub extern "C-unwind" fn bsl_const_date(
    rt: *mut Rt,
    raw_ptr: *const u8,
    raw_len: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_const_date");
        }
        let bytes = match raw_bytes(raw_ptr, raw_len) {
            Ok(bytes) => bytes,
            Err(message) => return aot.fail_internal(message),
        };
        let hash = bytes_hash(bytes);
        let key = (raw_ptr as usize, raw_len);
        if let Some(entry) = aot.const_dates.get(&key) {
            if entry.hash == hash {
                write_value(out, entry.value);
                return STATUS_OK;
            }
        }
        let raw = match std::str::from_utf8(bytes) {
            Ok(raw) => raw,
            Err(error) => return aot.fail_internal(format!("Некорректная UTF-8 строка: {error}")),
        };
        match parse_date_literal(raw) {
            Ok(DateLiteral::Empty) => {
                let value = Value::empty_date();
                aot.const_dates.insert(key, ConstCacheEntry { hash, value });
                write_value(out, value);
                STATUS_OK
            }
            Ok(DateLiteral::Date(seconds)) => {
                let value = Value::date(seconds);
                aot.const_dates.insert(key, ConstCacheEntry { hash, value });
                write_value(out, value);
                STATUS_OK
            }
            Err(message) => aot.fail_bsl_message(message),
        }
    })
}

/// Applies an [`bsl_abi::AotUnaryOp`] discriminator.
#[no_mangle]
pub extern "C-unwind" fn bsl_unary(
    rt: *mut Rt,
    op: u32,
    operand: *const Value,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_unary");
        }
        let Some(operand) = read_value(operand) else {
            return aot.fail_internal("Нулевой указатель операнда в bsl_unary");
        };
        let op = match op {
            0 => UnOp::Plus,
            1 => UnOp::Minus,
            2 => UnOp::Not,
            other => return aot.fail_internal(format!("Неизвестная унарная операция: {other}")),
        };
        match aot.runtime.unary(op, operand) {
            Ok(value) => {
                write_value(out, value);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Applies an [`bsl_abi::AotBinaryOp`] discriminator.
#[no_mangle]
pub extern "C-unwind" fn bsl_binary(
    rt: *mut Rt,
    op: u32,
    left: *const Value,
    right: *const Value,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_binary");
        }
        let Some(left) = read_value(left) else {
            return aot.fail_internal("Нулевой указатель левого операнда в bsl_binary");
        };
        let Some(right) = read_value(right) else {
            return aot.fail_internal("Нулевой указатель правого операнда в bsl_binary");
        };
        let op = match op {
            0 => BinOp::Add,
            1 => BinOp::Sub,
            2 => BinOp::Mul,
            3 => BinOp::Div,
            4 => BinOp::Mod,
            5 => BinOp::Eq,
            6 => BinOp::NotEq,
            7 => BinOp::Lt,
            8 => BinOp::Le,
            9 => BinOp::Gt,
            10 => BinOp::Ge,
            11 => BinOp::And,
            12 => BinOp::Or,
            other => return aot.fail_internal(format!("Неизвестная бинарная операция: {other}")),
        };
        match aot.runtime.binary(op, left, right) {
            Ok(value) => {
                write_value(out, value);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Converts any `Value` to BSL truthiness, writing 0 or 1 to `out_flag`.
#[no_mangle]
pub extern "C-unwind" fn bsl_to_bool(
    rt: *mut Rt,
    value: *const Value,
    out_flag: *mut i32,
) -> Status {
    with_rt_status(rt, |aot| {
        if out_flag.is_null() {
            return aot.fail_internal("Нулевой указатель out_flag в bsl_to_bool");
        }
        let Some(value) = read_value(value) else {
            return aot.fail_internal("Нулевой указатель значения в bsl_to_bool");
        };
        match aot.runtime.to_bool(value) {
            Ok(flag) => {
                unsafe { *out_flag = if flag { 1 } else { 0 } };
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Evaluates any value as a BSL condition, writing 0 or 1 to `out_flag`.
#[no_mangle]
pub extern "C-unwind" fn bsl_condition(
    rt: *mut Rt,
    value: *const Value,
    out_flag: *mut i32,
) -> Status {
    bsl_to_bool(rt, value, out_flag)
}

/// Constructs a runtime type by UTF-8 name with arguments.
#[no_mangle]
pub extern "C-unwind" fn bsl_new(
    rt: *mut Rt,
    type_ptr: *const u8,
    type_len: u32,
    args_ptr: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_new");
        }
        let type_name = match borrow_utf8(type_ptr, type_len) {
            Ok(name) => name,
            Err(message) => return aot.fail_internal(message),
        };
        if matches!(
            crate::ops::lower_name(type_name).as_str(),
            "рефлектор" | "reflector"
        ) {
            return aot
                .fail_internal("Создание объекта типа 'Рефлектор' не поддерживается в AOT-режиме");
        }
        let args = match borrow_values(args_ptr, argc) {
            Ok(args) => args,
            Err(message) => return aot.fail_internal(message),
        };
        match aot.runtime.new_object(type_name, args) {
            Ok(value) => {
                write_value(out, value);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Reads a named member from an object value.
#[no_mangle]
pub extern "C-unwind" fn bsl_member_get(
    rt: *mut Rt,
    object: *const Value,
    name_ptr: *const u8,
    name_len: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_member_get");
        }
        let Some(object) = read_value(object) else {
            return aot.fail_internal("Нулевой указатель объекта в bsl_member_get");
        };
        let name = match borrow_utf8(name_ptr, name_len) {
            Ok(name) => name,
            Err(message) => return aot.fail_internal(message),
        };
        match aot.runtime.member_get(object, name) {
            Ok(value) => {
                write_value(out, value);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Writes a named member on an object value.
#[no_mangle]
pub extern "C-unwind" fn bsl_member_set(
    rt: *mut Rt,
    object: *const Value,
    name_ptr: *const u8,
    name_len: u32,
    value: *const Value,
) -> Status {
    with_rt_status(rt, |aot| {
        let Some(object) = read_value(object) else {
            return aot.fail_internal("Нулевой указатель объекта в bsl_member_set");
        };
        let Some(value) = read_value(value) else {
            return aot.fail_internal("Нулевой указатель значения в bsl_member_set");
        };
        let name = match borrow_utf8(name_ptr, name_len) {
            Ok(name) => name,
            Err(message) => return aot.fail_internal(message),
        };
        match aot.runtime.member_set(object, name, value) {
            Ok(()) => STATUS_OK,
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Reads an indexed element from an object value.
#[no_mangle]
pub extern "C-unwind" fn bsl_index_get(
    rt: *mut Rt,
    object: *const Value,
    index: *const Value,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_index_get");
        }
        let Some(object) = read_value(object) else {
            return aot.fail_internal("Нулевой указатель объекта в bsl_index_get");
        };
        let Some(index) = read_value(index) else {
            return aot.fail_internal("Нулевой указатель индекса в bsl_index_get");
        };
        match aot.runtime.index_get(object, index) {
            Ok(value) => {
                write_value(out, value);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Writes an indexed element on an object value.
#[no_mangle]
pub extern "C-unwind" fn bsl_index_set(
    rt: *mut Rt,
    object: *const Value,
    index: *const Value,
    value: *const Value,
) -> Status {
    with_rt_status(rt, |aot| {
        let Some(object) = read_value(object) else {
            return aot.fail_internal("Нулевой указатель объекта в bsl_index_set");
        };
        let Some(index) = read_value(index) else {
            return aot.fail_internal("Нулевой указатель индекса в bsl_index_set");
        };
        let Some(value) = read_value(value) else {
            return aot.fail_internal("Нулевой указатель значения в bsl_index_set");
        };
        match aot.runtime.index_set(object, index, value) {
            Ok(()) => STATUS_OK,
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Creates an iterator value for a collection.
#[no_mangle]
pub extern "C-unwind" fn bsl_iterator_create(
    rt: *mut Rt,
    collection: *const Value,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_iterator_create");
        }
        let Some(collection) = read_value(collection) else {
            return aot.fail_internal("Нулевой указатель коллекции в bsl_iterator_create");
        };
        match aot.runtime.alloc_iterator(collection) {
            Ok(value) => {
                write_value(out, value);
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Advances an iterator; writes the element and a bool `Value` done flag.
#[no_mangle]
pub extern "C-unwind" fn bsl_iterator_next(
    rt: *mut Rt,
    iterator: *const Value,
    out_value: *mut Value,
    out_done: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out_value.is_null() || out_done.is_null() {
            return aot.fail_internal("Нулевой указатель результата в bsl_iterator_next");
        }
        let Some(iterator) = read_value(iterator) else {
            return aot.fail_internal("Нулевой указатель итератора в bsl_iterator_next");
        };
        match aot.runtime.iterator_next(iterator) {
            Ok((value, done)) => {
                write_value(out_value, value);
                write_value(out_done, Value::bool(done));
                STATUS_OK
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Closes an iterator and releases its resources.
#[no_mangle]
pub extern "C-unwind" fn bsl_iterator_close(rt: *mut Rt, iterator: *const Value) -> Status {
    with_rt_status(rt, |aot| {
        let Some(iterator) = read_value(iterator) else {
            return aot.fail_internal("Нулевой указатель итератора в bsl_iterator_close");
        };
        match aot.runtime.iterator_close(iterator) {
            Ok(()) => STATUS_OK,
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Reads a global runtime property by UTF-8 name.
///
/// A missing property maps to the same `"Свойство не найдено"` BSL error text
/// as the VM's `GlobalProperty` operation.
#[no_mangle]
pub extern "C-unwind" fn bsl_global_property(
    rt: *mut Rt,
    name_ptr: *const u8,
    name_len: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_global_property");
        }
        let name = match borrow_utf8(name_ptr, name_len) {
            Ok(name) => name,
            Err(message) => return aot.fail_internal(message),
        };
        match aot.runtime.global_property(name) {
            Ok(value) => {
                write_value(out, value);
                STATUS_OK
            }
            Err(RuntimeError::UnknownMember(_)) => aot.fail_bsl_message("Свойство не найдено"),
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Invokes a global builtin by UTF-8 name; VM-only builtins return
/// `STATUS_INTERNAL`.
#[no_mangle]
pub extern "C-unwind" fn bsl_call_builtin(
    rt: *mut Rt,
    name_ptr: *const u8,
    name_len: u32,
    args_ptr: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_call_builtin");
        }
        let name = match borrow_utf8(name_ptr, name_len) {
            Ok(name) => name,
            Err(message) => return aot.fail_internal(message),
        };
        let args = match borrow_values(args_ptr, argc) {
            Ok(args) => args,
            Err(message) => return aot.fail_internal(message),
        };
        let name_hash = bytes_hash(name.as_bytes());
        let name_key = (name_ptr as usize, name_len);
        let cached = match aot.builtin_names.get(&name_key) {
            Some(cached) if cached.hash == name_hash => cached.clone(),
            _ => {
                let lower: Rc<str> = crate::ops::lower_name(name).into_owned().into();
                let cached = BuiltinCallInfo {
                    hash: name_hash,
                    id: crate::builtins::lookup_builtin(&lower),
                    lower,
                };
                aot.builtin_names.insert(name_key, cached.clone());
                cached
            }
        };
        match dispatch_builtin_normalized(aot, name, &cached.lower, cached.id, args) {
            Ok(value) => {
                write_value(out, value);
                STATUS_OK
            }
            Err(status) => status,
        }
    })
}

/// Invokes a dynamic callable value; unsupported callables return
/// `STATUS_INTERNAL`.
#[no_mangle]
pub extern "C-unwind" fn bsl_call_dynamic(
    rt: *mut Rt,
    callee: *const Value,
    args_ptr: *const Value,
    argc: u32,
    out: *mut Value,
) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_call_dynamic");
        }
        let Some(callee) = read_value(callee) else {
            return aot.fail_internal("Нулевой указатель callee в bsl_call_dynamic");
        };
        let args = match borrow_values(args_ptr, argc) {
            Ok(args) => args,
            Err(message) => return aot.fail_internal(message),
        };
        if callee.tag() != ValueTag::Obj {
            return aot.fail_bsl_message("Значение не является функцией");
        }
        let Some(id) = callee.as_obj() else {
            return aot.fail_runtime(RuntimeError::InvalidHandle);
        };
        let target = match aot.runtime.heap.get(id) {
            Ok(HeapObject::BoundMethod { receiver, name }) => {
                let receiver = *receiver;
                let name = name.clone();
                if is_script_instance(&aot.runtime, receiver) {
                    DynamicTarget::Unsupported(format!(
                        "Динамический вызов метода '{name}' экземпляра сценария не поддерживается в AOT-режиме"
                    ))
                } else if aot.runtime.is_reflector(receiver) {
                    DynamicTarget::Unsupported(format!(
                        "Динамический вызов метода '{name}' Рефлектора не поддерживается в AOT-режиме"
                    ))
                } else {
                    DynamicTarget::Bound { receiver, name }
                }
            }
            Ok(HeapObject::Callable(CallableValue::Builtin { name, .. })) => {
                DynamicTarget::Builtin { name: name.clone() }
            }
            Ok(HeapObject::Callable(
                CallableValue::ModuleMethod { .. } | CallableValue::ExportMethod { .. },
            )) => DynamicTarget::Unsupported(
                "Динамический вызов методов модулей не поддерживается в AOT-режиме".to_string(),
            ),
            Ok(HeapObject::ScriptInstance { .. }) => DynamicTarget::Unsupported(
                "Динамический вызов экземпляра сценария не поддерживается в AOT-режиме".to_string(),
            ),
            Ok(HeapObject::ModuleRef(_)) => DynamicTarget::Unsupported(
                "Динамический вызов ссылки на модуль не поддерживается в AOT-режиме".to_string(),
            ),
            Ok(_) => DynamicTarget::NotFunction,
            Err(error) => return aot.fail_runtime(error),
        };
        match target {
            DynamicTarget::Bound { receiver, name } => {
                let result = aot.runtime.call_method(receiver, &name, args);
                aot.sync_runtime_output();
                match result {
                    Ok(value) => {
                        write_value(out, value);
                        STATUS_OK
                    }
                    Err(error) => aot.fail_runtime(error),
                }
            }
            DynamicTarget::Builtin { name } => match dispatch_builtin(aot, &name, args) {
                Ok(value) => {
                    write_value(out, value);
                    STATUS_OK
                }
                Err(status) => status,
            },
            DynamicTarget::Unsupported(message) => aot.fail_internal(message),
            DynamicTarget::NotFunction => aot.fail_bsl_message("Значение не является функцией"),
        }
    })
}

/// Raises a value as the current BSL exception and returns `STATUS_BSL`.
#[no_mangle]
pub extern "C-unwind" fn bsl_raise_value(rt: *mut Rt, value: *const Value) -> Status {
    with_rt_status(rt, |aot| {
        let Some(value) = read_value(value) else {
            return aot.fail_internal("Нулевой указатель значения в bsl_raise_value");
        };
        aot.current_exception = Some(value);
        STATUS_BSL
    })
}

/// Raises an explicit BSL value at a source location and returns `STATUS_BSL`.
///
/// Applies the shared explicit-raise semantics: non-ErrorInfo values become a
/// located ErrorInfo, ErrorInfo without a cause is wrapped with the original
/// as cause, and ErrorInfo with a cause is stored as-is.
#[no_mangle]
pub extern "C-unwind" fn bsl_raise_value_at(
    rt: *mut Rt,
    value: *const Value,
    module_ptr: *const u8,
    module_len: u32,
    line: u32,
    source_ptr: *const u8,
    source_len: u32,
) -> Status {
    with_rt_status(rt, |aot| {
        let Some(value) = read_value(value) else {
            return aot.fail_internal("Нулевой указатель значения в bsl_raise_value_at");
        };
        let module = match read_utf8(module_ptr, module_len) {
            Ok(module) => module,
            Err(error) => return aot.fail_internal(error),
        };
        let source_line = match read_utf8(source_ptr, source_len) {
            Ok(source_line) => source_line,
            Err(error) => return aot.fail_internal(error),
        };
        let location = ErrorLocation {
            module,
            line,
            source_line,
        };
        match error_info::prepare_raise(&mut aot.runtime, value, Some(location)) {
            Ok(raised) => {
                aot.current_exception = Some(raised);
                STATUS_BSL
            }
            Err(error) => aot.fail_runtime(error),
        }
    })
}

/// Raises a string exception from UTF-8 text and returns `STATUS_BSL`.
#[no_mangle]
pub extern "C-unwind" fn bsl_raise_message(
    rt: *mut Rt,
    msg_ptr: *const u8,
    msg_len: u32,
) -> Status {
    with_rt_status(rt, |aot| {
        let message = match read_utf8(msg_ptr, msg_len) {
            Ok(message) => message,
            Err(error) => return aot.fail_internal(error),
        };
        let value = aot.runtime.alloc_string(&message);
        aot.current_exception = Some(value);
        STATUS_BSL
    })
}

/// Re-raises the current exception or the top caught exception without
/// popping the caught stack.
#[no_mangle]
pub extern "C-unwind" fn bsl_raise_current(rt: *mut Rt) -> Status {
    with_rt_status(rt, |aot| {
        let mut value = aot.current_exception.take();
        if value.is_none() {
            value = aot
                .frames
                .last()
                .and_then(|frame| frame.caught.last().copied());
        }
        let value = value.unwrap_or(Value::undefined());
        aot.current_exception = Some(value);
        STATUS_BSL
    })
}

/// Pushes the pending/current exception onto the caught stack and returns it.
#[no_mangle]
pub extern "C-unwind" fn bsl_catch_exception(rt: *mut Rt, out: *mut Value) -> Status {
    with_rt_status(rt, |aot| {
        if out.is_null() {
            return aot.fail_internal("Нулевой указатель out в bsl_catch_exception");
        }
        let mut value = aot.current_exception.take();
        if value.is_none() {
            value = aot.frames.last_mut().and_then(|frame| frame.caught.pop());
        }
        let value = value.unwrap_or(Value::undefined());
        if let Some(frame) = aot.frames.last_mut() {
            frame.caught.push(value);
        }
        write_value(out, value);
        STATUS_OK
    })
}

/// Pops one caught-exception scope at normal exit from a handler.
#[no_mangle]
pub extern "C-unwind" fn bsl_end_try(rt: *mut Rt) {
    with_rt_void(rt, |aot| {
        if let Some(frame) = aot.frames.last_mut() {
            frame.caught.pop();
        }
    });
}

/// Writes the top caught exception, else the current exception, to `out`.
#[no_mangle]
pub extern "C-unwind" fn bsl_current_exception_value(rt: *mut Rt, out: *mut Value) {
    with_rt_void(rt, |aot| {
        if out.is_null() {
            return;
        }
        let value = aot.current_exception_value().unwrap_or(Value::undefined());
        write_value(out, value);
    });
}

// ---------------------------------------------------------------------------
// Rust/test-only accessors (not part of the C helper manifest).
// ---------------------------------------------------------------------------

/// Returns the internal-error description for a runtime, if any.
pub fn bsl_rt_internal_error(rt: *mut Rt) -> Option<String> {
    if rt.is_null() {
        return None;
    }
    let aot = unsafe { &*rt.cast::<AotRuntime>() };
    aot.internal_error.clone()
}

/// Returns the captured `Сообщить` output for a runtime.
pub fn bsl_rt_output_capture(rt: *mut Rt) -> String {
    if rt.is_null() {
        return String::new();
    }
    let aot = unsafe { &mut *rt.cast::<AotRuntime>() };
    aot.capture_output()
}
