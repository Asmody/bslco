# M4b: Static AOT Test Host, Test Runner and Static Reference Coverage Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add the static-only AOT test harness/runner and run the dynamic-free T0/T1 reference test subset through both VM and compiled AOT executables with parity and GC-stress verification.

**Architecture:** Move the unit-test host objects (`ЮнитТестирование`/`Ожидаем`) from `bsl-conformance` into `bsl-runtime::test_host`, keeping `ПроверитьКодСОшибкой` as an injected callback so the runtime never depends on the VM or compiler. Extend the C ABI with a `NativeExport` table and `bsl_run_test_module`/`bsl_rt_set_script_path` helpers; the runtime installs the test hosts, invokes exported methods directly, records failures and emits a deterministic `AOT-REPORT` summary. Extend `bsl-llvm` with test-mode `main.ll`/export-table generation, static policy rejection of statically known VM-only calls, and native `ТекущийСценарий()` metadata; add `bslco aot-test`. Finish with an ignored static-reference suite comparing VM and AOT reports/results under normal and `BSLCO_GC_STRESS=1` modes, plus README/decision updates.

**Tech Stack:** Rust 1.101.0 (edition 2021, std only, no external crates), existing workspace crates (`bsl-abi`, `bsl-runtime`, `bsl-llvm`, `bsl-conformance`, `bsl-cli`), external LLVM `clang`/linker toolchain already used by M4a.

**Spec:** [docs/decisions/2026-12-27-aot-dynamic-code-policy.md](../decisions/2026-12-27-aot-dynamic-code-policy.md) and [docs/superpowers/specs/2026-12-25-bsl-native-design.md](../specs/2026-12-25-bsl-native-design.md) (M4 milestone), with the M4a implementation context in [docs/superpowers/plans/2026-12-27-m4a-llvm-aot-core.md](2026-12-27-m4a-llvm-aot-core.md).

## Global Constraints

- Work only in `C:\w\rust\bslco`; `C:/w/onescript/OneScript` and its `tests/*.os` are read-only behavioral oracle. Never copy reference implementation code, never modify or vendor reference tests.
- No external Rust crates; `bsl-abi` stays dependency-free; `bsl-runtime` depends only on `bsl-abi` and may not depend on `bsl-vm`, `bsl-conformance`, or `bsl-llvm`.
- Static-only AOT policy is fixed: normal and AOT-test executables contain no embedded interpreter/VM/compiler. Statically known dynamic operations are rejected at emission/build time; value-dependent unsupported cases return `STATUS_INTERNAL` (exit 2), never become catchable BSL exceptions. The VM remains the full reference executor.
- Do not modify this plan, spec documents, reference tests, or decision content during task implementation; implementers report discrepancies to the controller. The only documentation edits allowed are the task-scoped M4b implementation note in the decision document requested by Task 4 (without changing any of the five decisions) and the Task 4 README update.
- Implementers must not spawn subagents. Use TDD for each task, keep the workspace warning-free, keep existing VM reference tests and `parse_all` green, and commit each task on the feature branch.
- No binary artifacts are committed; do not touch `obj/` or generated build outputs.
- `BSLCO_GC_STRESS=1` must remain supported in both VM and AOT, and all AOT test runs must be deterministic and output-comparable.

## Review Focus

- **Relative fixture paths/CWD:** AOT test executables must see the same test-file working directory as `bsl_conformance::run_test_file` (canonical test file parent) without racing/mutating the test process CWD; every failure/exit path must not leave altered CWD or locked files.
- **`ТекущийСценарий()` parity:** static AOT must expose the same `Источник`/`Каталог`/`Имя` fields as VM for the entry script (canonical compiled path), including paths with Cyrillic/backslashes and clean empty fields when path is absent; no dynamic script loading.
- **GC roots for hosts and assertions:** `ЮнитТестирование`/`Ожидаем` values, spawned `Утверждение` hosts, test return values and list arrays must stay rooted across `bsl_safepoint` under `BSLCO_GC_STRESS=1`; a collection between or inside test calls must not invalidate the host table or captured exception.
- **Статическая policy boundaries:** statically known VM-only global calls (`Вычислить`/`Eval`, `Выполнить`/`Execute`, `ЗагрузитьСценарий*`, `ПодключитьСценарий`, `Рефлектор`) and reflector `New` are rejected before IR emission with deterministic `unsupported AIR` diagnostics containing the name and `static AOT`; `ТекущийСценарий` is supported; value-dependent unsupported paths still return `STATUS_INTERNAL` and exit 2, not BSL `Попытка`.
- **Report/status parity:** test list setup failures, per-test assertion failures, uncaught BSL exceptions, empty test lists, temp-file cleanup between tests, `ПроверитьКодСОшибкой` unavailable in AOT, and internal aborts must produce deterministic report lines/exit codes comparable to VM counts/checks.

---

### Task 1: Shared runtime test host and conformance adapter

**Files:**
- Create: `crates/bsl-runtime/src/test_host.rs`
- Modify: `crates/bsl-runtime/src/lib.rs`
- Modify: `crates/bsl-conformance/src/harness.rs`
- Modify: `crates/bsl-conformance/src/report.rs`
- Modify: `crates/bsl-conformance/src/lib.rs` (only if re-export changes are needed; existing public exports must remain compatible)

**Interfaces:**
- Consumes: existing `Heap`, `HostObject`, `RuntimeError`, `Value`, `ValueTag`, `decode_utf16`, `to_bool`, `type_name`, `value_to_string`, `values_equal`, `Decimal`, `PathBuf`, `Rc`, `RefCell`.
- Produces in `bsl_runtime::test_host` (and re-exported by `bsl_runtime` only if needed; `bsl_conformance::harness` must re-export `UnitTestHost`, `UnitTestState`, and `AssertRootHost` for compatibility):
  - `pub type CodeChecker = Rc<dyn Fn(&str, &str) -> Result<(), String>>;`
  - `pub struct UnitTestState { pub checks: usize, pub failures: Vec<String>, pub current_test: Option<String>, pub temp_files: Vec<PathBuf>, pub code_checker: Option<CodeChecker> }` with `impl Default` (code_checker `None`) and `pub fn with_code_checker(checker: CodeChecker) -> Self`. Implement `Debug` manually showing fields except the closure as `code_checker: bool`; keep `Clone` if needed (Rc callback is cloneable).
  - `pub struct UnitTestHost { pub state: Rc<RefCell<UnitTestState>> }`, `pub struct AssertRootHost { pub state: Rc<RefCell<UnitTestState>>, spawned: Option<Box<dyn HostObject>> }`, `pub struct AssertionHost` with `pub fn new` for `AssertRootHost`.
  - `pub fn cleanup_temp_files(state: &Rc<RefCell<UnitTestState>>)`.
  - `pub fn extract_test_names(heap: &Heap, value: Value) -> Result<Vec<String>, String>` returning the exact existing Russian error messages from `report.rs` (`ПолучитьСписокТестов должен вернуть Массив...`, invalid handles/elements/heap errors) so `RunError::InvalidTestList` renders unchanged.
- `ПроверитьКодСОшибкой` continues to validate argument count/string decoding (`require_arg` + `decode_string_value`) before invoking the checker; when `code_checker` is `None`, it increments `checks` and pushes the deterministic failure `"ПроверитьКодСОшибкой не поддерживается в статической AOT-сборке"` without compiling/executing code. Missing/non-string arguments still return the same `RuntimeError` without incrementing `checks`.
- Conformance `harness` re-exports `UnitTestHost`, `UnitTestState`, `AssertRootHost`, and `AssertionHost` so existing public paths (`bsl_conformance::harness::AssertionHost`) remain compatible.
- Conformance `report.rs` builds `UnitTestState::with_code_checker(Rc::new(check_code_error))`, where `check_code_error(code: &str, expected: &str) -> Result<(), String>` preserves the exact current `ПроверитьКодСОшибкой` compile/VM execution logic and exact failure messages from `harness.rs` (using `crate::compile::compile_source`, `Vm`, `Runtime`, `standard_registry`, `stdlib_path`). `run_test_file`, `run_test_file_with_gc_stress`, `run_test_files`, and public `bsl_conformance::{UnitTestHost, UnitTestState}` behavior/API remain unchanged for all existing conformance tests.
- When `UnitTestState::code_checker` is `None` (AOT static host), `ПроверитьКодСОшибкой` still requires argument 0/1 and string values via the same argument validation as conformance, then increments `checks` and pushes the deterministic failure `"ПроверитьКодСОшибкой не поддерживается в статической AOT-сборке"` without compiling or executing code.

**Steps:**
- [ ] **Step 1: Write failing runtime test-host tests** in `crates/bsl-runtime/src/test_host.rs` (unit tests in the new module, or `crates/bsl-runtime/tests/test_host.rs` using public APIs) asserting:
  - `ПроверитьКодСОшибкой("...", "...")` through a `UnitTestHost` with default state increments `checks`, records the AOT-unsupported message, and never executes anything; missing or non-string arguments return the same `RuntimeError` and leave `checks` unchanged (both with `None` checker and with a checker callback).
  - `extract_test_names` accepts an array of string values and reports the exact error for a non-array/non-string element.
  - `cleanup_temp_files` removes a registered temp file and leaves the list empty.
- [ ] **Step 2: Run `cargo test -p bsl-runtime --lib` (and the new test target)** to confirm the tests fail because the module/APIs do not exist yet.
- [ ] **Step 3: Create `test_host.rs`** by moving the host logic from `crates/bsl-conformance/src/harness.rs` without copying C# code, add `CodeChecker`/`with_code_checker`/manual `Debug`, the AOT-unsupported branch with argument validation, and `extract_test_names`. Export the module from `crates/bsl-runtime/src/lib.rs`.
- [ ] **Step 4: Update conformance**:
  - Replace `crates/bsl-conformance/src/harness.rs` with compatibility re-exports (`UnitTestHost`, `UnitTestState`, `AssertRootHost`, `AssertionHost`) plus the conformance-only `check_code_error` closure helper (or put `check_code_error` in `report.rs`). Do not leave duplicate host implementations.
  - Update `report.rs` to install the callback, use `bsl_runtime::test_host::{cleanup_temp_files, extract_test_names}`, and map `extract_test_names` errors to `RunError::InvalidTestList`.
- [ ] **Step 5: Run targeted tests**:
  - `cargo test -p bsl-runtime`
  - `cargo test -p bsl-conformance --tests` (including `harness`, `check_code_error`, `asserts_compat`, `harness_filesystem`)
  Expected: all pass; exact existing `ПроверитьКодСОшибкой`/invalid-list messages unchanged.
- [ ] **Step 6: Run `cargo test --workspace`** and confirm warning-free green state, then commit (include `crates/bsl-runtime/tests` if tests were placed there):
  `git add crates/bsl-runtime crates/bsl-conformance/src/harness.rs crates/bsl-conformance/src/report.rs crates/bsl-conformance/src/lib.rs && git commit -m "refactor(runtime): share unit-test host and adapter"`

---

### Task 2: ABI export table, script path metadata, and AOT test runner

**Files:**
- Modify: `crates/bsl-abi/src/lib.rs`
- Modify: `crates/bsl-runtime/src/aot.rs`
- Modify: `crates/bsl-runtime/src/runtime.rs`
- Modify: `crates/bsl-runtime/src/lib.rs`
- Create: `crates/bsl-runtime/src/aot_test.rs`
- Modify: `crates/bsl-vm/src/vm.rs` (use shared current-script structure helper)
- Add tests: `crates/bsl-runtime/tests/aot_test_runner.rs` (and extend existing `crates/bsl-runtime/tests/aot_abi.rs` / `bsl-abi` tests)

**Interfaces:**
- `bsl_abi`:
  - `#[repr(C)] pub struct NativeExport { pub name_ptr: *const u8, pub name_len: u32, pub reserved: u32, pub function: NativeEntry }` — size 24, align 8, offsets name_ptr=0, name_len=8, reserved=12, function=16 on 64-bit; names are UTF-8 bytes without NUL.
  - `AbiType::PtrConstNativeExport` rendering as `"ptr"` in LLVM declarations.
  - `pub const AOT_VM_ONLY_GLOBALS: &[&str] = &["eval", "выполнить", "вычислить", "загрузитьсценарий", "загрузитьсценарийизстроки", "подключитьсценарий", "рефлектор"];` (lowercase, `текущийсценарий` excluded because it is now natively supported). Runtime and emitter both use this list; remove the local `VM_ONLY_BUILTINS` duplicate in `aot.rs` (or alias it to the ABI constant) and update the module docs at the top of `aot.rs` so there is one policy list.
  - Helpers added to `helpers` / `HELPERS` (total 46, order after `RT_PRINT_EXCEPTION` or pinned consistently; update manifest signature test):
    - `RT_SET_SCRIPT_PATH`: `bsl_rt_set_script_path(*mut Rt rt, *const u8 path_ptr, u32 path_len) -> Status` (params `rt: PtrMutRt, path_ptr: PtrConstU8, path_len: U32`).
    - `RUN_TEST_MODULE`: `bsl_run_test_module(*mut Rt rt, *const NativeExport exports_ptr, u32 exports_len) -> Status` (params `rt: PtrMutRt, exports_ptr: PtrConstNativeExport, exports_len: U32`).
- `bsl_runtime::Runtime`:
  - `pub fn alloc_current_script(&mut self, path: Option<&Path>) -> Value`: builds structure fields `Источник`, `Каталог`, `Имя` exactly as VM `call_current_script` does today using `to_string_lossy`, `parent`, `file_name` (empty strings when absent).
  - `bsl_vm::vm::call_current_script` calls this helper for its module path so VM semantics are unchanged.
- `AotRuntime`:
  - `script_path: Option<PathBuf>`, `pub(crate) test_roots: Vec<Value>` (or equivalent root storage included in `collect_roots`); methods `set_script_path(&mut self, PathBuf)`, `script_path(&self) -> Option<&Path>`, `sync_runtime_output` and an output append method `pub fn append_output(&mut self, text: &str)` that syncs runtime output before appending so ordering with `Сообщить` is preserved.
  - `bsl_rt_set_script_path` sets `script_path = Some(PathBuf::from(path))` after decoding UTF-8 and returns `STATUS_OK`; null `rt` returns `STATUS_INTERNAL` without storing a message; null `path_ptr` with `path_len == 0` stores `Some(PathBuf::new())`; null `path_ptr` with non-zero length or invalid UTF-8 stores deterministic `internal_error` and returns `STATUS_INTERNAL`.
  - `dispatch_builtin` handles `"текущийсценарий"` (case-insensitive) by calling `aot.runtime.alloc_current_script(aot.script_path.as_deref())`; remove it from VM-only fallback. Remaining names in `AOT_VM_ONLY_GLOBALS` still return `STATUS_INTERNAL` with existing `"Глобальная функция '{name}' не поддерживается в AOT-режиме"` message (keep existing runtime tests passing).
  - `bsl_new` (AOT runtime helper) rejects `рефлектор`/`reflector` case-insensitively with `STATUS_INTERNAL` and deterministic `internal_error` before calling `Runtime::new_object`, so ABI/handcrafted/non-canonical calls cannot bypass the static reflector policy; the VM's `Runtime::new_object` behavior is unchanged because VM remains the reference executor.
- `bsl_runtime::aot_test`:
  - `pub(crate) unsafe fn run_test_module(rt: *mut Rt, exports: &[NativeExport]) -> Status` invoked by exported `#[no_mangle] pub extern "C" fn bsl_run_test_module(...)`.
  - The exported wrapper must handle `exports_len == 0` without constructing a slice from a possibly-null pointer (`&[]`), and for `exports_len > 0` validate non-null and 8-byte alignment before `std::slice::from_raw_parts`; null `exports_ptr` with non-zero length or misaligned/name-invalid pointers return `STATUS_INTERNAL` (never UB).
  - Behavior:
    1. Validate `rt`/exports pointer/length/names; invalid input -> internal status/message.
    2. Install fresh `UnitTestHost` and `AssertRootHost` into `aot.runtime`, set named global `Ожидаем` to assert host, root both host values in `test_roots` so GC stress cannot collect `HeapObject::Host`.
    3. Find export named `ПолучитьСписокТестов` case-insensitively; missing -> internal error with deterministic message. Call it with one argument `[unit_test_host]` via `NativeEntry(rt, args_ptr, 1, &mut out)`; never hold `&mut AotRuntime` across the native call. On status 1 -> preserve current exception, cleanup, return `STATUS_BSL`; on status 2 or any other non-zero/non-1 status -> record deterministic internal error if absent, cleanup, return `STATUS_INTERNAL`.
    4. Root the returned list value in `test_roots` immediately after the call returns and keep it rooted while extracting names via `test_host::extract_test_names`; then release it. Invalid list -> internal error. Move setup failures (state failures accumulated during list call) into failures with test `"<setup>"` before test loop (same as conformance).
    5. For each test name: set `current_test`, remember prior failure count, find exported method case-insensitively (missing -> internal error), call with `argc=0`/null args; handle status:
       - `0`: collect new failures from host state as failures for this test.
       - `1`: collect new failures, append exception failure using `current_exception_description().unwrap_or_default()`, clear `current_exception`; mark test failed.
       - `2` or any other non-zero/non-1 status: record deterministic internal error if absent, cleanup temp files/roots/current_test, preserve internal error, return `STATUS_INTERNAL` immediately.
       Then call `cleanup_temp_files`, clear `current_test`, count failed test if any failure/exception occurred for it.
    6. Append each failure line `AOT-FAIL {test}: {message}\n` (replace `\r`/`\n` in `message` with literal `\\r`/`\\n` so one line per failure), in encounter order, then final summary `AOT-REPORT total={total_tests} passed={passed_tests} failed={failed_tests} checks={checks}\n` via `append_output`. `total_tests = names.len()`, `failed_tests` counts tests with per-test failure or exception (setup failures do not increment it), `passed = total - failed`, `checks` from state at end. Return `STATUS_BSL` if `failed_tests > 0 || !failures.is_empty()` with `current_exception = None`, else `STATUS_OK`.
    7. Every exit path (invalid list, missing export, internal abort, panic guard) must restore/clear `test_roots`, `current_test`, and call `cleanup_temp_files` before returning; no safepoint occurs between a return and rooting the list value in step 4, and test return values are ignored after the call. Wrap FFI entry in `catch_unwind`/panic guard recording internal error and returning `STATUS_INTERNAL`, without unwinding across `extern "C"`.
  - Borrow discipline: helper closures should borrow `AotRuntime` only around state reads/writes; calls into generated `NativeEntry` happen while no Rust reference to `AotRuntime` is alive (same pattern as `bsl_ensure_module`).

**Steps:**
- [ ] **Step 1: Add ABI tests first** in `bsl-abi/src/lib.rs` for `NativeExport` layout (`size_of == 24`, `align_of == 8`, `offset_of!` fields), `AOT_VM_ONLY_GLOBALS` lowercase/unique/content (including no `текущийсценарий`), and manifest additions; update pinned helper signature/count tests to 46 (failing until implemented).
- [ ] **Step 2: Create runtime runner tests** in `crates/bsl-runtime/tests/aot_test_runner.rs` with fake `extern "C"` exports that use public `AotRuntime`/`Runtime` APIs to:
  - return a list array (`["Тест1", "Тест2"]`) and success/status-1 test functions; call `bsl_run_test_module` on an `Rt` from `bsl_rt_new(1)`, then inspect captured output/report/status; assert exact summary counts, `AOT-FAIL` line normalization, checks=0.
  - test missing list export, invalid/null arguments (including `(rt, null, 0)`, `(rt, null, 1)`, `(null, ...)`) return `STATUS_INTERNAL` with deterministic messages (status-only for null `rt`).
  - test a test function returning `STATUS_BSL` sets failure, a test function returning `STATUS_INTERNAL` (and an unexpected status code) aborts with exit status 2/internal error and does not convert to a report; setup list exceptions preserve current exception and cleanup.
  - test GC stress: enable `set_gc_stress(true)` on runtime and ensure host/list values survive collections; test script path helper with C-style platform path, Cyrillic/backslash text and null/0 empty path.
  - replace the existing `aot_abi.rs` loop expectation for `"ТекущийСценарий"` (currently expects `STATUS_INTERNAL`) with a successful structure assertion; keep the remaining VM-only names returning `STATUS_INTERNAL`; add a `bsl_new` test that `"Рефлектор"`/`"Reflector"` returns `STATUS_INTERNAL` without creating a reflector object.
- [ ] **Step 3: Run targeted tests** (`cargo test -p bsl-abi`, `cargo test -p bsl-runtime --tests`) and confirm new tests fail before implementation.
- [ ] **Step 4: Implement ABI additions**, `Runtime::alloc_current_script` and VM delegation, `AotRuntime` script path/test roots/output append/helper, `aot_test.rs` and exported `bsl_run_test_module`; update `AOT_VM_ONLY_GLOBALS` use and runtime error paths.
- [ ] **Step 5: Run targeted tests** (`cargo test -p bsl-abi -p bsl-runtime -p bsl-vm`) and ensure all existing AOT ABI tests (except intentional count/signature updates) pass, including all VM script/iterator tests.
- [ ] **Step 6: Run full `cargo test --workspace`** (some tests may still reference old `VM_ONLY_BUILTINS` names; update those tests only where policy list moved) and commit:
  `git add crates/bsl-abi crates/bsl-runtime crates/bsl-vm && git commit -m "feat(aot): add test export runner and script path metadata"`

---

### Task 3: Test-mode LLVM main, test build/CLI, and static policy enforcement

**Files:**
- Modify: `crates/bsl-llvm/src/emit.rs`
- Modify: `crates/bsl-llvm/src/build.rs`
- Modify: `crates/bsl-llvm/src/lib.rs`
- Modify: `crates/bsl-conformance/src/compile.rs` and `crates/bsl-conformance/src/lib.rs`
- Modify: `crates/bsl-cli/src/main.rs`
- Modify: `crates/bsl-llvm/tests/emit_core.rs`, `crates/bsl-llvm/tests/emit_ops.rs`, `crates/bsl-llvm/tests/aot_e2e.rs`
- Modify: `crates/bsl-llvm/tests/snapshots/*.ll` only for the two new helper declarations / new test-mode fixtures
- Modify: `crates/bsl-cli/tests/build_cli.rs`

**Interfaces:**
- `bsl_conformance`:
  - `pub fn compile_file_air_with_paths(path: &Path) -> Result<(LinkedProgram, Vec<AirModule>, Vec<PathBuf>, ModuleId), CompileError>` returning module paths indexed by module id and the actual **entry module id** resolved by matching the canonical entry path (`fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())`) against the loaded `graph.modules[].path`. Do not assume module 0 is the entry: `ModuleLoader` loads imports recursively before pushing the entry module, so imported scripts place the entry last. `compile_file_air` remains `(LinkedProgram, Vec<AirModule>)` and delegates to it. Re-export the new function from `lib.rs`.
- `bsl_llvm::emit`:
  - `pub fn emit_program_core_with_script_path(program: &LinkedProgram, modules: &[AirModule], target: AotTarget, script_path: &str) -> Result<LlvmProgram, LlvmError>` — normal main with `bsl_rt_set_script_path` call before module ensure; empty path emits `ptr null, i32 0`, non-empty emits escaped byte constant and length; helper status non-zero routes to `main.exit.internal` (existing main exit blocks).
  - `pub fn emit_test_program_core(program: &LinkedProgram, modules: &[AirModule], target: AotTarget, entry_module: ModuleId, script_path: &str) -> Result<LlvmProgram, LlvmError>` — test main with path set, normal module registration/ensure, then `bsl_run_test_module`.
  - Existing `emit_program_core` remains source/IR-compatible for no-path normal programs (its `main_ir` remains unchanged except module helper declarations in module IR now include the two new ABI helpers).
  - Test main IR emits `%bsl.NativeExport = type { ptr, i32, i32, ptr }`, byte-escaped constants for `script_path` and every export method name (`[N x i8]` without NUL, `ptr` + `i32 len`, null/0 for empty), and an export table `[K x %bsl.NativeExport]` with explicit `align 8` built from `entry_module`'s `ModuleExports` methods with resolved target symbols in source export order, names pointing at the corresponding `function_symbol(entry_module, func_id)`. An exported method whose target symbol/function cannot be resolved is `LlvmError::InvalidProgram`; duplicate case-insensitive method export names are also `InvalidProgram`. If `K == 0` pass `ptr null, i32 0`. Declare/call `bsl_rt_set_script_path` and `bsl_run_test_module`; status switch on set-path non-zero -> `main.exit.internal`; on run result: 0 -> flush/free/ret 0; 1 -> `print_exception` (no-op for assertion failures, prints list/setup BSL errors), flush/free/ret 1; 2 -> `main.exit.internal` (print_exception, flush, free, ret 2). Register/ensure failures follow existing routing; path is set after registration and before module ensure.
  - Static policy in module scan/emit:
    - Reject `AirCallTarget::Global { name, .. }` when lowercase name is in `bsl_abi::AOT_VM_ONLY_GLOBALS` with `LlvmError::Unsupported(format!("unsupported AIR: global function '{name}' is unavailable in static AOT builds"))`.
    - Reject `AirInstr::New` whose resolved/unresolved type name equals `рефлектор`/`reflector` case-insensitively with `LlvmError::Unsupported(format!("unsupported AIR: type '{name}' is unavailable in static AOT builds"))`.
    - Keep existing rejection of `Execute`, `AddHandler`, `RemoveHandler`, method/global/module/imported refs and `New(Dynamic)`, but make their `Unsupported` diagnostics include `unsupported AIR`, the construct/name, and `is unavailable in static AOT builds` (preserve existing `"unsupported AIR"` prefix required by existing tests; e.g. `Execute` includes `Execute`/`Выполнить`). `ТекущийСценарий` is not rejected.
- `bsl_llvm::build`:
  - Existing `BuildOptions`/`BuildOutput`/`build_executable`/`build_program` signatures unchanged.
  - `pub fn build_test_executable(source: &Path, output: &Path, options: BuildOptions) -> Result<BuildOutput, LlvmBuildError>`: same host-target validation/toolchain/link path; compiles via `compile_file_air_with_paths`, uses the returned `entry_module` and `module_paths[entry_module]` canonical entry path for `emit_test_program_core`, then builds/links via shared `build_program`.
  - `build_executable` uses `compile_file_air_with_paths` + `emit_program_core_with_script_path` with the actual entry module path so normal AOT supports `ТекущийСценарий` correctly for scripts with imports.
  - `lib.rs` re-exports new emit/build functions.
- `bsl-cli`:
  - Add command `bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]`; shared build arg parsing with command-specific usage/error text (`usage: bslco aot-test ...`), calls `build_test_executable`, then resolves the built executable to an absolute/canonical path **before** spawning (relative `-o`/default path must work) and executes it with `current_dir` set to the canonical script parent (no process CWD mutation). Forward child stdout/stderr bytes exactly to the corresponding streams (do not print the built path to stdout), and return the child exit code 0/1/2; build/spawn errors go to stderr with nonzero exit (build error 1, spawn error 2). Existing `bslco test` remains VM runner.

**Steps:**
- [ ] **Step 1: Add/adjust emitter tests**:
  - Update helper declaration/count assertions to 46 and snapshot declarations (`empty_module_windows.ll`, `advanced_ops_windows.ll`; keep CRLF-normalizing assertions).
  - Add structural tests for `emit_test_program_core` asserting `%bsl.NativeExport` layout/align 8, export entries/filter by Method/source order, unresolved/duplicate export rejection, escaped path/name constants and lengths, declarations of `bsl_rt_set_script_path`/`bsl_run_test_module`, null pointer when no exports, status routing labels, path set before ensure, and determinism; test `emit_program_core_with_script_path` emits path helper call (and null/0 for empty path) while `emit_program_core` remains unchanged.
  - Add policy tests using handcrafted AIR (because the `emit_core` test registry does not register all standard globals and aliases canonicalize at binding): for every name in `AOT_VM_ONLY_GLOBALS` (including `Eval` and `Reflector` aliases) assert `AirCallTarget::Global` emits `LlvmError::Unsupported` containing `unsupported AIR`, the input name, and `static AOT`; for `New` unresolved/resolved `"Рефлектор"`, `"Reflector"`, `"рефлектор"` assert same; for `Execute`/AddHandler/RemoveHandler/refs assert messages contain `unsupported AIR` and `static AOT`; assert `ТекущийСценарий()`/handcrafted global `ТекущийСценарий` emits successfully.
- [ ] **Step 2: Add/update e2e and CLI tests**:
  - In `aot_e2e.rs`, update the two existing runtime-internal `Вычислить` tests to the new policy (source-level `compile_file_air`/`build_executable` emit rejection assertions using the standard registry; `Выполнить` also asserts `Execute`/`Выполнить` and `static AOT`); retain internal-status exit-2 coverage using a mutated-AIR `Unreachable` terminator test that verifies stdout flush, internal `stderr` precedence over an active/caught BSL exception, and non-catchability. Add differential `ТекущийСценарий()` tests comparing VM and AOT output (source/catalog/name) for both a standalone script and a script importing a library (verifies entry module path, not module 0); add a test-mode script using `ТекущийСценарий()`.
  - Add test-mode e2e using a small BSL test script built by `build_test_executable`: passing test, failing assertion, uncaught exception, empty list, multi-module script whose entry module imports a helper module (verifies test exports/`ПолучитьСписокТестов` come from the entry module, not module 0), and GC-stress run; assert exact `AOT-REPORT` summary values, `AOT-FAIL` normalization, exit codes 0/1, and stdout/stderr parity between normal and `BSLCO_GC_STRESS=1`.
  - In `build_cli.rs`, add `aot-test` success/failure command tests with `-o` (including a relative `-o` path), report output and exit code propagation (assert stdout contains only child output/report, no extra built-path line); add a cwd fixture test where the script reads a file relative to its own directory while `bslco` is launched from a different cwd.
- [ ] **Step 3: Run targeted tests to confirm failures** (`cargo test -p bsl-llvm --test emit_core emit_ops aot_e2e`, `cargo test -p bsl-cli --test build_cli`), expecting missing APIs/new assertions to fail.
- [ ] **Step 4: Implement** `compile_file_air_with_paths` with entry id resolution, emitter main/test/static policy changes, build functions using entry module/path, CLI `aot-test`, and snapshot updates.
- [ ] **Step 5: Verify** `cargo build -p bsl-runtime && cargo test -p bsl-abi -p bsl-llvm -p bsl-cli --tests`; fix failures; run `cargo test --workspace`.
- [ ] **Step 6: Commit**:
  `git add crates/bsl-conformance crates/bsl-llvm crates/bsl-cli && git commit -m "feat(llvm): add static AOT test runner and CLI mode"`

---

### Task 4: Static reference AOT suite, docs, and final verification

**Files:**
- Create: `crates/bsl-llvm/tests/reference_m4b.rs`
- Modify: `README.md`
- Modify: `docs/decisions/2026-12-27-aot-dynamic-code-policy.md` (implementation note only; decision content unchanged)

**Interfaces:**
- Consumes: `bsl_conformance::{run_test_file, run_test_file_with_gc_stress}`, `bsl_llvm::{build_test_executable, discover_toolchain, find_runtime_staticlib, BuildOptions, AotTarget}`, existing `TempDir`/toolchain-skip pattern from `aot_e2e.rs`.
- Produces: ignored integration test `reference_m4b::static_reference_tests_pass_on_vm_and_aot_with_parity_and_gc_stress` gated by `BSLCO_REFERENCE_TESTS`; README M4b status/usage/verification/limitations; decision implementation note.

**Static reference target table (22 files, exact expected totals; `formatting.os` expected 16 on Windows / 13 on Linux):**

`values-test.os` 1, `example-test.os` 1, `goto.os` 10, `structure.os` 11, `collections.os` 9, `bitwise.os` 6, `global-json.os` 30, `stringoperations.os` 48, `array.os` 4, `fixed-array.os` 4, `fixed-structure.os` 10, `fixed-map.os` 8, `value-list.os` 23, `valuetree.os` 15, `find-in-collections.os` 14, `formatting.os` 16/13, `file-object.os` 16, `temp-files.os` 5, `encodings.os` 1, `null-character-handling.os` 3, `text-read.os` 11, `symbols.os` 4 — **250 tests on Windows / 247 on Linux**.

For each file the ignored test:
1. Runs `run_test_file` and `run_test_file_with_gc_stress` on the reference path (read-only; never changes reference files); asserts expected total, `failed_tests == 0`, `report.ok()`, equal counts/checks between normal and stress, and non-empty checks where VM reports checks > 0.
2. Builds an AOT test executable via `build_test_executable` into a per-file temp directory (toolchain skip only on discovery failure; missing runtime staticlib is a loud panic, same as `aot_e2e`).
3. Runs the executable with `Command::current_dir(canonical test file parent)` (this is the same relative-fixture cwd as VM `run_test_file`), once with `BSLCO_GC_STRESS` removed and once with `=1`; captures stdout/stderr/exit code.
4. Parses the last `AOT-REPORT total=.. passed=.. failed=.. checks=..` line and asserts exit 0, stderr empty, no `AOT-FAIL`, AOT totals/passed/failed/checks equal the VM report, and normal/stress stdout equal.
5. On mismatch, panic with file name, VM report, AOT stdout/stderr, and exit code to make fixes actionable.
Any AOT semantic gap exposed by the suite must be fixed in shared runtime/llvm code without hacks, without modifying reference files, and without enabling VM/compiler embedding in static AOT.

**Docs/verification requirements:**
- README top status becomes **M4b** with the static AOT host/runner/CLI, `ТекущийСценарий`, policy rejection, and the 22-file / 250 Windows (247 Linux) static reference AOT parity result; move M4a details to the "Ранее" narrative. Add `bslco aot-test` usage/output/report format, `ТекущийСценарий` entry-script limitation, `ПроверитьКодСОшибкой` unsupported in static AOT test host, dynamic list staying VM-only, verification commands including `reference_m4b`, and update workspace test count to the actual `cargo test --workspace` total and ignored suite count. Update M4a limitations text that still says `ТекущийСценарий` is runtime-internal or that no reference AOT coverage exists.
- Add a short "Реализация M4b" note to the decision document stating static emit rejection + native `ТекущийСценарий` metadata + static suite coverage; do not alter the five decisions.
- Run and record: `cargo build -p bsl-runtime`; `cargo test --workspace` (warning-free, actual count); all existing ignored VM reference suites (`reference_m2`, `reference_m3`, `reference_m3b`, `reference_m3b2`, `reference_m3b3`, `reference_m3c1`, `reference_m3c2`, `parse_all`) with `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests`; and `cargo test -p bsl-llvm --test reference_m4b -- --ignored --nocapture` with the same env var.

**Steps:**
- [ ] **Step 1: Write `reference_m4b.rs`** with the exact target table, report parser, VM/AOT comparison, cwd handling, and toolchain skip/panic rules above; run once to observe initial AOT failures (expected to reveal any remaining AOT gaps).
- [ ] **Step 2: Run the static reference suite** `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-llvm --test reference_m4b -- --ignored --nocapture`; fix any AOT/runtime/emitter issues in task-scope crates (no reference test edits, no dynamic fallback) and rerun until all 22 files pass with zero failures on both normal and GC-stress runs.
- [ ] **Step 3: Update README and decision implementation note** with commands, exact results/counts, policy limitations, and new workspace test totals; verify no stale M4a statements contradict M4b.
- [ ] **Step 4: Run full verification** commands above, including existing ignored reference suites and `parse_all`, and confirm no warnings.
- [ ] **Step 5: Commit**:
  `git add crates/bsl-llvm/tests/reference_m4b.rs README.md docs/decisions/2026-12-27-aot-dynamic-code-policy.md && git commit -m "test(aot): add static reference parity suite and update docs"`

---

## Final Branch Verification

- Review all task commits; run `cargo build -p bsl-runtime`, `cargo test --workspace`, and the ignored VM/M4b reference suites with `BSLCO_REFERENCE_TESTS`.
- Confirm no reference code/test changes, no external crates, no VM/compiler dependency in static AOT crates, no binary additions, and no regressions in M4a normal AOT behavior.
