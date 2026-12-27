# M3b-3: Dynamic `Вычислить`/`Выполнить`, Reflection/Annotations, and Enums Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the `eval.os` (20), `annotations.os` (6), `enum.os` (4), and `symbols.os` (4) reference suites pass on the bsl-vm VM, while keeping all prior reference suites and workspace tests green.

**Architecture:** Add directory imports and expose imported module objects in linked/VM metadata; implement `Вычислить`/`Выполнить` as an AST evaluator inside `bsl-vm` that reads/writes the current VM frame locals, module globals (including per-instance `ScriptInstance` fields), imported module objects, and by-reference arguments; add the small string/character/file runtime helpers needed by the tests; add enum values/types and a VM-level `Рефлектор` that builds `ТаблицаЗначений` metadata tables from bytecode annotations/module metadata.

**Tech Stack:** Rust 1.101.0, edition 2021, existing workspace crates (`bsl-syntax`, `bsl-semantics`, `bsl-ir`, `bsl-runtime`, `bsl-vm`, `bsl-conformance`, `bsl-cli`). No external crates; `bsl-runtime` depends only on `std`.

**Spec:** [docs/superpowers/specs/2026-12-25-bsl-native-design.md](../specs/2026-12-25-bsl-native-design.md)

## Global Constraints

- Clean-room: do not copy code from the C# OneScript project; `C:/w/onescript/OneScript` and its `tests/*.os` corpus are read-only behavioral reference/oracle. Do not modify or vendor reference tests.
- Work only in `C:\w\rust\bslco`. Do not add external crates; `bsl-runtime` must depend only on `std` (existing workspace path dependencies are allowed).
- Do not modify spec or plan documents during implementation; implementers report discrepancies instead.
- Verify with `cargo test` from `C:/w/rust/bslco` (0 failures, no new warnings).
- Reference tests are ignored and gated by `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests`.
- Keep prior reference tests green: `reference_m2` (3), `reference_m3` (136), `reference_m3b` (17), `reference_m3b2` (111), plus `parse_all` (186 files, 2 expected-error fixtures).
- Runtime errors/BSL exceptions that reach BSL code must be catchable as BSL exceptions; existing VM handler behavior must remain intact.
- GC correctness: values held only in Rust locals across a VM call/safepoint must be rooted via the VM transient root stack.

## Review Focus

1. **Eval locals/scope isolation and sharing:** nested `Выполнить`/`Вычислить` inside one snippet share that snippet's local cells; a call into a module method creates an isolated frame scope; new names in a snippet fall back to current frame locals/params, then current module globals, then create snippet-local cells; assignment order is never "walk caller stack frames".
2. **By-ref argument aliasing from eval:** a callee parameter without `Знач` must receive a reference when an eval call argument is an assignable lvalue (`Рез`, `Лок`, member/index), so `ЗаменаПараметра(Рез)` and `Третья(Лок)` mutate the exact caller/snippet cell; literals and expressions pass by value.
3. **Directory imports and dynamic module-id remapping:** `#Использовать ".."` must load all `.os` under the directory recursively (sorted, excluding the importing file and currently-visiting paths but including already-loaded files in the exposed target list), expose every loaded module by file stem to the importer, preserve package-loader precedence for directories containing `package-loader.os`, and remap `module_objects` ids when a dynamic unit is appended.
4. **Eval exception/control flow parity:** `Попытка` in a snippet catches BSL errors from evaluated operations and called VM methods; `Возврат` at snippet top level raises the exact message `Оператор "Возврат" может использоваться только внутри метода`; `Вычислить`/`Выполнить` parse errors become BSL exceptions; per-frame `this` is honored by eval global/member/method access.
5. **Reflector/annotation fidelity:** `ПолучитьТаблицуМетодов`/`ПолучитьТаблицуСвойств` read annotations from bytecode metadata (module vars, methods, params), skip internal `$entry`/`$default_*` functions, filter non-export properties unless second arg is truthy, represent annotation parameter lists with unnamed params (`Имя = Неопределено`), preserve annotation order and nested annotation rows (`СтрокаТаблицыЗначений`), and return 2 enum properties for `ДопустимыйЗнак`.

---

### Task 1: Directory imports and module-object metadata threading

**Files:**
- Modify: `crates/bsl-semantics/src/module_graph.rs`
- Modify: `crates/bsl-semantics/src/hir.rs`
- Modify: `crates/bsl-semantics/src/binder.rs`
- Modify: `crates/bsl-semantics/src/link.rs`
- Modify: `crates/bsl-ir/tests/lower.rs` (add `module_objects` to the existing `HirModule` struct literal)
- Modify: `crates/bsl-vm/src/program.rs`
- Modify: `crates/bsl-vm/src/dynamic.rs`
- Modify: `crates/bsl-vm/src/vm.rs` (remap `VmModule.module_objects` ids)
- Modify: `crates/bsl-vm/tests/common/mod.rs` (shared VM test setup installs standard globals/registry)
- Tests: `crates/bsl-semantics/tests/module_graph.rs`, `crates/bsl-semantics/tests/link.rs`, `crates/bsl-vm/tests/` (focused dynamic directory-import test)

**Interfaces:**
- Consumes: existing `ModuleLoader::load`, `ResolvedImport { path, target, span }`, `BindContext { imports, module_objects, exports }`.
- Produces:
  - `ResolvedImport { path: String, target: Option<ModuleId>, extra_targets: Vec<ModuleId>, span: Span }`; for a directory import `target` is the first loaded module (if any) and `extra_targets` contains the remaining modules in sorted path order. Keep existing `target` field semantics for file imports (`extra_targets` empty). Already-loaded `.os` files discovered in the directory must still appear in the target list (without reloading or duplicate diagnostics); only the importing file itself and files currently being loaded/visiting are excluded.
  - `HirModule.module_objects: HashMap<String, ModuleId>` (lowercase module stem -> module id) cloned from binder context.
  - `VmModule.module_objects: HashMap<String, ModuleId>` copied from `LinkedProgram` modules in `VmProgram::from_linked`; `compile_source_unit` sets it empty; dynamic append remaps all values by `base`.

- [ ] **Step 1: Write failing tests** in `crates/bsl-semantics/tests/module_graph.rs` and `link.rs`:
  - `directory_import_loads_all_os_files_recursively_sorted_and_skips_importer`: temp dir with `pkg/src/Тесты/Тест.os` importing `".."`, `pkg/src/Модули/Модуль.os`, and another `.os`; assert graph has all three modules, no diagnostics, importer `imports[0].target` + `extra_targets` cover the two loaded modules, and importer is not in its own target list.
  - `directory_import_exposes_each_module_stem_to_importer`: `bind_graph` on a temp tree; importer source using `Модуль.Тест()` resolves without diagnostics to `HirCallTarget::ImportedMethod` for the module whose stem is `Модуль`; assert `HirModule.module_objects["модуль"] == module_id`.
  - `package_loader_directory_still_loads_package_loader_file`: existing test remains green (directory with `package-loader.os` still resolves to that file, not recursive scan).
  - `dynamic_remap_shifts_module_objects_ids`: unit test (or `bsl-vm` test) that remapping a `VmModule` with `module_objects` shifts values by base.

- [ ] **Step 2: Run the tests to verify they fail**
  Run: `cargo test -p bsl-semantics --test module_graph --test link` from `C:/w/rust/bslco`.
  Expected: compile/test failures for missing `extra_targets`/`module_objects` or not-loaded directory modules.

- [ ] **Step 3: Implement directory import resolution**
  In `module_graph.rs`:
  - Add `extra_targets: Vec<ModuleId>` to `ResolvedImport`, initialize empty for file/missing imports.
  - Refactor import resolution to explicitly distinguish file, directory-with-`package-loader.os`, and directory-library cases. Preserve current file/package-loader precedence and diagnostics. For directory-library imports, recursively collect all `.os` files under the directory (sorted paths), skip the importing file's canonical path and paths currently in `visiting`, include already-loaded files' existing ids in `target`/`extra_targets`, load not-yet-loaded files via existing `load_text`, and track active directories so nested directory imports do not recurse infinitely or emit false cycle diagnostics. Never load `package-loader.os` directly as a directory member when it is the package loader.
  In `hir.rs`/`binder.rs`/`link.rs`:
  - Add `pub module_objects: HashMap<String, ModuleId>` to `HirModule`; update the struct literal in `crates/bsl-ir/tests/lower.rs`; `Binder::bind` sets it from `self.context.module_objects.clone()`.
  - In `bind_graph`, for each resolved import expose every module id in `[target] + extra_targets` to `import_objects` under `module_exports[module_id].name.to_lowercase()`, skipping `package-loader`; keep existing single-file behavior identical.
  In `vm/program.rs`/`dynamic.rs`/`vm.rs`:
  - Add `module_objects` to `VmModule`; fill in `VmProgram::from_linked` from `LinkedProgram.modules[index].module_objects`; initialize empty in `compile_source_unit`.
  - In `append_compiled_unit`, after shifting bytecode module ids by `base`, also add `base` to every `module.module_objects` value before pushing the dynamic module (add a regression test that a dynamic unit with directory import has shifted module-object ids).

- [ ] **Step 4: Run the tests and full workspace**
  Run: `cargo test` (workspace) and `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b2 -- --ignored` from `C:/w/rust/bslco`.
  Expected: all green; no warnings.

- [ ] **Step 5: Commit**
  ```bash
  git add crates/bsl-semantics crates/bsl-vm
  git commit -m "feat(semantics): support directory imports and expose module objects"
  ```

---

### Task 2: Dynamic `Вычислить`/`Выполнить` evaluator and eval builtins (`eval.os` 20 tests)

**Files:**
- Modify: `crates/bsl-runtime/src/strings.rs` (add `СтрЗаменить`, `Лев`/`Left`)
- Modify: `crates/bsl-runtime/src/runtime.rs` (global property `Символы`/`Chars`, `Сообщить`)
- Modify: `crates/bsl-conformance/src/registry.rs` (register `Вычислить`, `Лев`/`Left`, `СтрЗаменить`, `Сообщить`, `Символы`/`Chars` global property)
- Create: `crates/bsl-vm/src/eval.rs`
- Modify: `crates/bsl-vm/src/lib.rs` (module declaration)
- Modify: `crates/bsl-vm/src/vm.rs` (factor reusable eval helpers, intercept `BytecodeInstr::Execute`, handle `Вычислить` in `call_global`, expose narrow `pub(crate)` VM accessors/helpers needed by `eval.rs` and `reflector.rs`; make `StepError`, `Throw` and required types `pub(crate)`)
- Modify: `crates/bsl-vm/tests/common/mod.rs` (install standard globals and registry in shared VM test setup)
- Modify: `crates/bsl-vm/tests/vm_features.rs` (remove `ТестВыполнить` from the unsupported-feature test; `Выполнить` is now implemented)
- Tests: `crates/bsl-vm/tests/vm_eval.rs` (new), plus update existing runtime tests if builtin coverage belongs there
- Reference target: `C:/w/onescript/OneScript/tests/eval.os` (20 tests)

**Interfaces:**
- Consumes: Task 1 `VmModule.module_objects`, existing VM helpers `call_function_with_this`, `call_global`, `read_local_slot`/`write_local_slot`, `read_global_slot_for_frame`/`write_global_slot_for_frame`, `ref_make_local_slot`, `ref_make_global_slot_for_frame`, `construct_new_object`, `script_instance_member_get/set`, `parse_expression`, `parse_code_batch`, `decode_string_literal`, `decode_number_const`, `decode_date_const`.
- Produces:
  - `pub(crate) fn eval_expression_text(&mut self, frame_index: usize, source: &str) -> Result<Value, StepError>`
  - `pub(crate) fn execute_code_text(&mut self, frame_index: usize, source: &str) -> Result<(), StepError>`
  - reusable `pub(crate) fn invoke_dynamic_callee(&mut self, frame_index: usize, callee: Value, args: &[Value]) -> Result<Value, StepError>` and `pub(crate) fn get_member_value(&mut self, frame_index: usize, object: Value, name: &str) -> Result<Value, StepError>` used by both bytecode and eval.
  - Runtime builtin functions `Лев`/`Left` (string, count -> left UTF-16 substring; count <= 0 -> empty; missing/undefined/null -> empty; 1-based count semantics matching `Сред`), `СтрЗаменить` (string, search, replace; replace **all** non-overlapping occurrences left-to-right in UTF-16 units; empty search returns original; empty source returns empty), `Сообщить` (1..2 args, no-op); named global `Символы`/`Chars` is a Structure with case-insensitive members `ПС`/`LF` = `\n`, `ВК`/`CR` = `\r`, `Таб`/`Tab` = `\t` (both names accessible via named globals aliases).

- [ ] **Step 1: Write failing unit tests** in `crates/bsl-vm/tests/vm_eval.rs` (compile tiny BSL modules through existing helper pattern in `crates/bsl-vm/tests/common/mod.rs` or inline `VmProgram` setup):
  - `eval_expression_reads_and_updates_caller_locals_and_params`: module procedure with local and param, `A = Вычислить("Лок + Парам")`, `Выполнить "Лок = Лок + 1"`, assert result and mutation.
  - `eval_expression_resolves_module_globals_and_instance_fields`: script with exported var `Значение`, method `ПолучитьЧерезВычислить()` returning `Вычислить("Значение")`; load two instances (`ЗагрузитьСценарий` or construct through class) set different values, assert each returns own field.
  - `eval_nested_execute_shares_snippet_locals`: snippet `Лок = 1; Выполнить("Лок = Лок + 1");` updates outer snippet local, not a new variable.
  - `eval_byref_argument_aliases_caller_local`: module function `Проц(Пар) Пар = Пар + 1;` and eval `Проц(Лок)` mutates caller local.
  - `eval_returns_exact_return_error`: `Выполнить "Возврат 1;"` raises BSL error containing `Оператор "Возврат" может использоваться только внутри метода`.
  - `eval_foreach_and_try_catch_update_locals`: loop over array and division-by-zero catch in `Попытка/Исключение` update caller locals; also assert `Для й=1 По 3 ...` leaves `й = 4` after normal exit and `Прервать` leaves the current counter value.
  - `eval_concat_alias_builtins`: `Вычислить("Лев(""фыв"",1)+Left(""fgh"",1)")` returns `"фf"`; `СтрЗаменить("a""b""c", """", """""")` replaces all quotes; `Символы.ПС`/`Chars.LF` equal `\n`.
  - `eval_gc_stress_roots_intermediate_values`: with `heap.set_gc_stress(true)`, eval an expression whose first call returns a heap string/object and second call allocates (e.g. `Ф(Первый(), Второй())` with BSL methods) and assert result is correct and no invalid-handle panic; also stress a loop and by-ref mutation.
  - `directory_import_eval_loaded_module_object` (**mandatory**, not optional): compile `C:/w/onescript/OneScript/tests/eval-in-libraries/src/Тесты/Тест.os` (read-only fixture) through the dynamic pipeline (or equivalent temp tree), load as `ПодключитьСценарий` alias, instantiate, call `Тест()` and assert it returns `1`; this covers `#Использовать ".."`, `Модуль.Тест()` bytecode call, and `Вычислить("Модуль").Тест()` through directory metadata/remapping.

- [ ] **Step 2: Run tests to verify they fail**
  Run: `cargo test -p bsl-vm --test vm_eval`.
  Expected: failures for `Выполнить` unsupported / missing `Вычислить` / missing builtins.

- [ ] **Step 3: Implement runtime/registry helpers**
  - In `strings.rs`: `лев`/`left` with UTF-16 unit slicing (1-based string length passed as int; count <= 0 -> empty; missing/undefined/null -> empty; type mismatch BSL message consistent with existing `Сред`); `стрзаменить` using UTF-16 units with replace-all non-overlapping left-to-right semantics; add to `call_builtin`.
  - In `runtime.rs`: `"сообщить"` in `call_builtin` accepts 1..2 args, returns `Value::undefined()`; in `install_standard_globals` allocate `Символы` Structure with both Russian/English keys and insert named globals `"символы"` and `"chars"` pointing to it. Make `global_property` also resolve through lowercase named globals (already does).
  - In `registry.rs`: register global functions `"Вычислить"` with alias `"Eval"` (1 required), `"Лев"` alias `"Left"` (2 required), `"СтрЗаменить"` (3 required), `"Сообщить"` (1 required, 1 optional); register global property `"Символы"` with alias `"Chars"`. Keep existing registry matrix test updated if it enumerates global functions/properties.

- [ ] **Step 4: Implement evaluator core**
  In `crates/bsl-vm/src/eval.rs`, implement an AST interpreter with an `EvalContext` holding:
  - `locals: HashMap<String, ObjId>` (each value is a heap ref cell `runtime.make_ref_cell(...)`, so snippet locals support by-ref and mutation);
  - `caught: Vec<Value>` for `ИнформацияОбОшибке`/`ОписаниеОшибки` inside snippet `Исключение`.
  Parsing:
  - `parse_expression` on `SourceText::new(SourceId(0), "eval", source)`; if `None` or diagnostics contain errors, raise BSL error with formatted diagnostic messages (code + message; location optional).
  - `parse_code_batch` for statements; same parse-error conversion.
  - Decode literals using existing VM decode helpers or `decode_string_literal`/`Decimal::parse`; number literals with no `.`/`e` fitting i64 become Int, else Decimal. Date literals parsed like bytecode `parse_date_literal`.
  Scope rules:
  - Lookup order for variable read: `EvalContext.locals` -> current frame local/param slot by lowercase name (only named slots; ignore `$...` temp slots) reading via `read_local_slot` -> current module global by lowercase name (`bytecode.globals`, `read_global_slot_for_frame` with current frame `this`) -> imported module object (`VmModule.module_objects`, return `runtime.alloc_module_ref(id)`) -> global property (`runtime.global_property(name)`; also alias handling), else BSL error `"Неизвестный идентификатор: ..."` (or comparable).
  - Assignment target `Var`: if eval-local cell exists, `runtime.ref_set`; else if frame local slot name exists, write via `write_local_slot`; else if module global name exists, write via `write_global_slot_for_frame`; else create new eval-local cell with value. For `Expr::Member`/`Expr::Index` targets use `runtime.member_set`/`runtime.index_set` after eval of object/index (handle ScriptInstance member set via existing VM `script_instance_member_set`); for by-ref member/index refs use `script_instance_ref_member`/`runtime.make_ref_member/make_ref_index`.
  - Call target resolution for bare identifier: module method (current module functions with matching name, excluding `$...`) first; then if eval/local/frame/global variable value is callable/bound method invoke it; then global function builtin/special via VM path; if name is imported module object -> error not callable. For `Member` callee: evaluate receiver and call `get_member_value` then `invoke_dynamic_callee`; module refs and script instances must work (`Сценарий.ПолучитьИдентификатор()`, `Модуль.Тест()`, `Символы.ПС` member expression). For `New` use `construct_new_object` with resolved/dynamic type handling same as bytecode (`AirNewType` not available in AST; evaluate type name expression string or ident? In eval snippets no `Новый` tests except maybe none; support `Expr::New` by evaluating type expr as string/ident and calling `construct_new_object`; if unsupported return BSL error).
  - Assignability/byref: for statically resolved module method callee, look up its `BytecodeFunction.params`; for each arg index where param exists and `!param.by_value` and AST arg is assignable lvalue (`Var`, `Member`, `Index`) and not Omitted: build ref (`eval_ref_lvalue`) and pass `Value::ref_value`; otherwise eval value. For dynamic callee, pass values (or byref dynamic only if known). `eval_ref_lvalue` creates/reuses: eval-local cell -> `Value::ref_value(cell)`; frame local slot -> `self.ref_make_local_slot(frame_index, slot)`; module global slot -> `self.ref_make_global_slot_for_frame(frame_index, module, slot)`; member/index -> make ref or script_instance_ref_member.
  - Method invocation with current `this`: `call_function_with_this(module, func_id, args, self.frames[frame_index].this)` for module methods; builtins through `call_global`. Method/lookup details:
    * Variable **read** lookup order: eval-local cells -> current frame named local/param slot -> current module global (instance-aware via `read_global_slot_for_frame`) -> imported module object (`VmModule.module_objects`, allocate `ModuleRef`) -> global property (`runtime.global_property`, with lowercase/alias resolution) -> BSL unknown-identifier error.
    * Call-position **bare identifier** resolution order: current module method (non-`$` function name) first (wins over local variable of same name, as in BSL binder), then eval/local/global variable value if callable/bound method, then `Вычислить`/global builtin/special through VM, else error. `Member` callee evaluates receiver, gets member via shared `get_member_value` (`ModuleRef` exports, `ScriptInstance` export-only methods/vars, runtime objects), and invokes via shared `invoke_dynamic_callee`.
    * `Expr::This`/`ЭтотОбъект` returns `self.frames[frame_index].this.unwrap_or(Value::undefined())`.
    * Assignment evaluates RHS first, then target lvalue/reference, then stores (critical for `СИсключением` tests); target `Var` precedence: existing eval cell -> frame slot -> module global (instance-aware) -> create new eval cell; `Member`/`Index` use runtime/script-instance setters.
    * `Stmt::Var` creates snippet-local eval cells initialized to Undefined for declared names (do not overwrite existing local cells unless declaration semantics demand it); `Expr::Omitted` preserves `Value::omitted()`; `Expr::Bool`/`Null`/`Undefined`/`Date`/`Number`/`String` literals decoded using existing VM literal decoders; `Expr::Ternary` evaluates condition then only chosen branch; `Unary`/`Binary` use runtime operations and preserve script-presentation add behavior; `Expr::Index` runtime index_get; `Expr::New` resolves type from AST/string and calls `construct_new_object`; unsupported `Goto`/`Label`/`AddHandler`/`RemoveHandler` raise BSL unsupported error.
    * Statements: implement `Var`, `Assign`, `Expr`, `If`, `While`, `For`, `ForEach`, `Try`, `Raise`, `Return`, `Break`, `Continue`, `Execute`. `For` semantics matching lowering: evaluate `from`/`to` once; initialize counter to `from`; while `counter <= to`: run body (or `Continue`), increment counter by 1; normal exit leaves counter = `to + 1`; `Break` exits immediately without incrementing. `ForEach` iterates arrays/lists/tables/tree rows or script-instance iterator protocol; loop var assignment uses normal variable assignment. `Try` catches `StepError::Bsl` only (never `StepError::Internal`), pushes caught value into `EvalContext.caught`, runs except body, pops caught; errors in except body propagate. `Raise { value: Some }` evaluates and throws BSL value; `Raise { value: None }` rethrows top caught value if present, else raises an empty/undefined BSL exception. `Return` at snippet top level raises BSL error with exact text `Оператор "Возврат" может использоваться только внутри метода`. `Break`/`Continue` outside loops propagate as unsupported/loop-control BSL error after top-level execution.
  - Special globals inside eval: `"вычислить"` evaluates string expression in the **same** `EvalContext` (nested expression shares locals); `"выполнить"` statement executes code string in same `EvalContext`; `"описаниеошибки"`/`"информацияобошибке"` use `EvalContext.caught.last()` if non-empty else delegate to VM current exception description. Any `RuntimeError` from runtime operations converts via `runtime_step_error` to BSL exception; keep `StepError::Bsl` value/trace propagation from called VM methods; parse errors become BSL errors with formatted diagnostics.
  - GC rooting (concrete): each evaluator context records `root_base = self.transient_roots.len()` at entry; push every eval-local cell (`Value::ref_value(cell)`), every evaluated/loaded temporary value, every argument vector element, every lvalue ref, every caught value, and every loop iterator/collection onto `self.transient_roots`, keeping them until the **outermost** context execution returns (including error paths); nested `Выполнить`/`Вычислить` sharing the same `EvalContext` must not truncate outer roots; a nested evaluator for called module frames has its own context/root_base and truncates only its additions. Add the GC-stress test from Step 1 to prove intermediate values survive across calls.
  - VM integration: `BytecodeInstr::Execute { code }` reads string register (deref), calls `execute_code_text(frame_index, &source)` (new EvalContext) and advances; `call_global` handles lowercase `"вычислить"` by checking 1 arg string and calling `eval_expression_text` with new EvalContext; factor `get_member_value`/`invoke_dynamic_callee` out of `BytecodeInstr::MemberGet`/`Call` and use them in eval so behavior matches normal bytecode (module refs, script instance exports, bound methods, sorting presentations if applicable).
  - VM visibility/crate layout: make `StepError`, `Throw` (with fields), `Frame`, `SlotStorage` and the specific `Vm` accessors/helpers used by `eval.rs`/`reflector.rs` `pub(crate)` without expanding the public API: e.g. `call_function_with_this`, `call_global`, `read_local_slot`, `write_local_slot`, `read_global_slot_for_frame`, `write_global_slot_for_frame`, `ref_make_local_slot`, `ref_make_global_slot_for_frame`, `script_instance_member_get/set`, `script_instance_ref_member`, `runtime_step_error`, `bsl_message_error`, `construct_new_object`, literal decoders, `find_module_function`, `is_script_instance`, `script_instance_parts`, plus narrow frame/slot-name/global-name/module-metadata/root-stack helpers. Clone metadata (param/slot/function names) before calls to avoid `&mut self` borrow conflicts.
  - Error handling: any `RuntimeError` from runtime operations converts via `runtime_step_error` to BSL exception; keep `StepError::Bsl` value/trace propagation. For quoted multiline `|` strings, rely on `decode_string_literal` already handling continuation.

- [ ] **Step 5: Run unit tests and reference `eval.os`**
  Run: `cargo test -p bsl-vm --test vm_eval`.
  Then add a temporary or permanent conformance test; compile and run `eval.os` with `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests` (or `cargo run -p bsl-cli --bin bslco -- test C:/w/onescript/OneScript/tests/eval.os`). Expected: 20/20 tests pass, 0 failures. If not, inspect failures and fix; do not modify reference test or spec.

- [ ] **Step 6: Commit**
  ```bash
  git add crates/bsl-runtime crates/bsl-vm crates/bsl-conformance
  git commit -m "feat(vm): implement dynamic eval/execute evaluator and builtins"
  ```

---

### Task 3: Enums, Reflector, annotations, and file helpers (`annotations.os` 6 + `enum.os` 4)

**Files:**
- Modify: `crates/bsl-runtime/src/heap.rs` (new variants/state for `EnumType`, `EnumValue`, `Reflector`, `TextWriter`; GC trace/leaf handling; keep derives valid)
- Modify: `crates/bsl-runtime/src/runtime.rs` (member/call/new/type/global property support for new objects; text writer methods; temp file/delete functions; `ПодключитьВнешнююКомпоненту` stub; exhaustive match arms in `ref_get`/`index_get`/`index_set`/`ref_set`)
- Modify: `crates/bsl-runtime/src/ops.rs` (type names, string conversion, values_equal for enum values and new objects)
- Modify: `crates/bsl-runtime/src/collections.rs` (number qualifiers `ДопустимыйЗнак` property returns enum value; constructor accepts enum sign values; `new_type_description` defaults unchanged)
- Modify: `crates/bsl-runtime/src/table.rs` (untyped column default: store/lazily produce an empty `ОписаниеТипов` instead of `Undefined` so `Колонки[0].ТипЗначения.КвалификаторыЧисла` works)
- Modify: `crates/bsl-runtime/tests/value_table.rs` (update the existing untyped-column test that expects `ТипЗначения == Undefined`)
- Modify: `crates/bsl-conformance/src/registry.rs` (register `Рефлектор`, `ЗаписьТекста`, `ПростоПеречисление`/`ДопустимыйЗнак` global properties, `ПолучитьИмяВременногоФайла`, `УдалитьФайлы`, `ПодключитьВнешнююКомпоненту` stub)
- Create: `crates/bsl-vm/src/reflector.rs`
- Modify: `crates/bsl-vm/src/lib.rs`, `crates/bsl-vm/src/vm.rs` (intercept reflector method calls; install enum globals; expose needed metadata/annotation helpers)
- Modify: `crates/bsl-vm/tests/common/mod.rs` (standard globals/registry setup for VM reflection tests)
- Tests: new `crates/bsl-runtime/tests/reflection_enums.rs` or extend existing runtime tests; `crates/bsl-vm/tests/vm_reflection.rs`
- Reference targets: `C:/w/onescript/OneScript/tests/annotations.os` (6 tests), `C:/w/onescript/OneScript/tests/enum.os` (4 tests)

**Interfaces:**
- Consumes: `Runtime` heap allocation/member/call APIs; `VmProgram`/`VmModule.bytecode` `BytecodeFunction { name, annotations, params, symbol }`, `AirParam { name, annotations }`, `AirGlobal { name, annotations, export }`; `bsl_syntax::{Annotation, AnnotationParam, AnnotationValue, Expr}`; `Runtime::new_object("ТаблицаЗначений", &[])`, `runtime.member_get`, `runtime.call_method`, `runtime.member_set` (table columns/rows).
- Produces:
  - Runtime heap object `HeapObject::EnumType { name: String, values: Vec<String> }` with member get returning `HeapObject::EnumValue { enum_name, value_name }`; `EnumValue` `to_string` returns `value_name`, `type_name` returns enum_name, `values_equal` compares enum_name + value_name case-insensitively; `Ops::canonical_type_name` preserves/labels enum type names as given.
  - Runtime `HeapObject::Reflector`; `new_object("рефлектор" | "reflector")` returns it; `Runtime::member_get` returns bound methods for `получитьтаблицуметодов`/`получитьтаблицусвойств`; `runtime.is_reflector(value)` helper.
  - Runtime `HeapObject::TextWriter(TextWriterState)` where `TextWriterState { path: PathBuf, closed: bool }` (Clone/PartialEq-safe: no `std::fs::File` stored in the heap object). `new_object("записьтекста" | "textwriter", args)` accepts >=1 args (path string; ignore extra optional args), creates/truncates the file immediately; methods `записать`/`write` (open in append mode per call and write UTF-8 bytes after stringification; reject if closed), `закрыть`/`close` (mark closed; idempotent); member_set rejected; GC leaf.
  - Runtime builtins `ПолучитьИмяВременногоФайла` (registry 0 required + 1 optional; runtime 0..1 args; optional extension normalized with leading `.`; unique path under `std::env::temp_dir()`, using process id + atomic counter; does not need to create file), `УдалитьФайлы` (registry 1 required + 0 optional; runtime requires exactly 1 path string; removes file or directory, returns Undefined), `ПодключитьВнешнююКомпоненту` (registry 1 required + 0 optional; runtime requires exactly 1 arg, no-op returning Undefined). `ПодключитьВнешнююКомпоненту` is an explicit prerequisite so compiling `enum.os` with `#Использовать "component"` (its `component/package-loader.os` declares a procedure whose body calls it) succeeds; that loader procedure is not invoked at runtime.
  - VM `reflector::call_reflector_method(&mut Vm, frame_index, name, args) -> Result<Value, StepError>`: **first dereference all arguments** via `runtime.deref_args(args)` (dynamic member-call binding passes by-ref `Value::Ref` for local variables such as `Сценарий`, and the second property argument must be dereferenced before `to_bool`). Then:
    - `ПолучитьТаблицуМетодов(target)` (1 arg): target must be ScriptInstance or ModuleRef; build `ТаблицаЗначений` with columns `Имя`, `Аннотации`, `Параметры` (at least); for each function in module bytecode with `symbol.is_some()` and `!name.starts_with('$')`, add row `Имя=name`, `Аннотации=annotation_table(function.annotations)`, `Параметры=params_table(function.params)` where params table columns `Имя`, `Аннотации` and rows per param (`Имя=param.name`, `Аннотации=annotation_table(param.annotations)`).
    - `ПолучитьТаблицуСвойств(target[, include_all])` (1..2 args): if target is EnumType -> table columns `Имя`, one row per enum value (2 for `ДопустимыйЗнак`: `Любой`, `Неотрицательный`; also `ПростоПеречисление` values `Элемент1`, `Элемент2`); if ScriptInstance/ModuleRef -> table columns `Имя`, `Аннотации`, rows over module `bytecode.globals` (if include_all false, only `export == true`; if second arg truthy via `runtime.to_bool`, include all), row `Имя=global.name`, `Аннотации=annotation_table(&global.annotations)`; otherwise BSL error.
    - Annotation table builder: `ТаблицаЗначений` columns `Имя`, `Параметры`; one row per `Annotation` in original order with `Имя=annotation.name.name` and `Параметры=annotation_params_table`; params table columns `Имя`, `Значение`; row per `AnnotationParam`: `Имя=Some(name)->string` else `Undefined`; `Значение` = evaluate `AnnotationValue` literal (`Expr::Number` int/Decimal, `Expr::String` decode literal, `Expr::Date`, `Expr::Bool`, `Expr::Undefined`, `Expr::Null`, unary +/-; unknown expr -> Undefined or BSL error) or nested `AnnotationValue::Annotation(inner)` -> build annotation table for one annotation and place its **row** (`TableRow` value) as the cell. Ensure `Параметры` table always exists even when empty; nested annotation row `.Параметры` accessible.
    - In VM dynamic-call/member-call pathways (`invoke_dynamic_callee` and any direct `runtime.call_method` path for BoundMethod receiver), detect reflector receiver before `runtime.call_method` and dispatch to `reflector::call_reflector_method`.
  - Enum setup in `Runtime::install_standard_globals` (and ensure `run_test_file` calls it): allocate EnumType `ДопустимыйЗнак` values `["Любой","Неотрицательный"]`, `ПростоПеречисление` values `["Элемент1","Элемент2"]`; set named globals lowercase `допустимыйзнак`, `простоперечисление`. Update `NumberQualifiersState.sign` mapping: 0 -> "Любой", 1 -> "Неотрицательный"; `new_number_qualifiers` third arg accepts Int (0/1) or EnumValue of type `ДопустимыйЗнак` (`Любой`/`Неотрицательный`), mapping to 0/1; keep `allow_negative = state.sign != 1` behavior and default sign 0. `number_qualifiers_get_property("допустимыйзнак")` returns fresh `EnumValue` for current sign.
  - Registry: register types `"Рефлектор"` (constructible true, alias `"Reflector"`), `"ЗаписьТекста"` (constructible true, alias `"TextWriter"`); global properties `"ДопустимыйЗнак"`, `"ПростоПеречисление"`; global functions `"ПолучитьИмяВременногоФайла"` (0 required, 1 optional), `"УдалитьФайлы"` (1 required, 0 optional), `"ПодключитьВнешнююКомпоненту"` (1 required, 0 optional). Arity in registry and runtime must match as stated above. Ensure registry compile matrix test updated.

- [ ] **Step 1: Write failing runtime/VM unit tests**
  In `crates/bsl-runtime/tests/reflection_enums.rs` (or appropriate existing test file):
  - enum values compare equal across separately allocated `EnumValue`s, stringify to element name, `ТипЗнч`/type_name returns enum type name; `КвалификаторыЧисла.ДопустимыйЗнак` returns `Любой`/`Неотрицательный` and constructor accepts enum arg; a fresh `ТаблицаЗначений` column added without type descriptor has `Колонки[0].ТипЗначения.КвалификаторыЧисла.ДопустимыйЗнак == ДопустимыйЗнак.Любой` (the enum.os chain).
  - `ПолучитьИмяВременногоФайла(".os")` produces unique .os path; `ЗаписьТекста` writes and closes file; `УдалитьФайлы` deletes it.
  - `Символы`/`Chars` aliases and characters.
  In `crates/bsl-vm/tests/vm_reflection.rs`:
  - module with annotated vars/methods/params (including unnamed annotation params, nested annotation values) compiled through pipeline; call Reflector tables and assert rows/columns/annotation names/params/order, nested `TableRow` value, export filtering (`ПолучитьТаблицуСвойств(script, Истина)` vs default), no `$entry`/`$default_*` rows, `ПолучитьТаблицуСвойств(ДопустимыйЗнак).Количество() == 2`.
  - `ЗагрузитьСценарийИзСтроки` with annotations reflected same way; GC stress run with `heap.set_gc_stress(true)`.

- [ ] **Step 2: Run tests to verify failure**
  Run: `cargo test -p bsl-runtime -p bsl-vm`.
  Expected: failures for missing objects/methods/registry entries.

- [ ] **Step 3: Implement runtime enum/file/Reflector objects**
  - Extend `heap.rs` `HeapObject` and `collect_children` (new variants are leaves unless they contain `Value`s; no children needed; use `TextWriterState { path, closed }` so derived `Clone`/`PartialEq` stay valid; ensure exhaustive matches in `runtime.rs` `ref_get`/`index_get`/`index_set`/`ref_set`/`classify_object`/`member_get`/`member_set`/`call_method`/`new_object`/`call_builtin`, `ops.rs` `type_name`/`value_to_string`/`values_equal`, and GC sweep/children). In `table.rs`, make untyped column `ТипЗначения` return a default empty `ОписаниеТипов` (allocate lazily on property read or store at add-column time; update the existing workspace `value_table.rs` assertion accordingly) with default `КвалификаторыЧисла`/`КвалификаторыСтроки`/`КвалификаторыДаты` objects so the enum chain works.
  - Implement `TextWriter` state open/write/close and error mapping; temp file counter with `AtomicU64`; delete files helper; `ПодключитьВнешнююКомпоненту` no-op.
  - Install enum globals and character aliases in `install_standard_globals`; update number qualifiers constructor/property; add enum handling to ops.

- [ ] **Step 4: Implement VM Reflector**
  - Create `crates/bsl-vm/src/reflector.rs` as `impl Vm` methods; use runtime table operations through `runtime.new_object("ТаблицаЗначений", &[])`, `runtime.member_get(table, "Колонки")`, `runtime.call_method(columns, "Добавить", &[name])`, `runtime.call_method(table, "Добавить", &[])` (verify `Добавить()` returns row; if not, add minimal runtime helper/use `Получить` row after add) and `runtime.member_set(row, col, value)`. For nested annotation row, create a one-row annotation table and take its row value as cell.
  - Add `render_annotations`/`render_annotation_params` helpers using `bsl_syntax::Annotation`; evaluate literal annotation expr values with existing VM literal decode helpers or simple raw decoders (`decode_string_literal`, `Decimal::parse`/int).
  - Wire reflector dispatch in VM: in `invoke_dynamic_callee` (or wherever `DynamicCall::BoundMethod` is processed), if `runtime.is_reflector(receiver)` call `self.call_reflector_method(frame_index, &name, &args)` (which derefs arguments first); do not route to `runtime.call_method` (which returns UnknownMethod). Ensure member_get on Reflector returns BoundMethod (runtime). Also handle Reflector methods invoked directly from the eval path through the same shared `invoke_dynamic_callee`.
  - Ensure dynamic/string-loaded script annotations are available: `compile_source_unit` builds `VmModule` from `bound.module`/`lowered`; `BytecodeFunction` already carries annotations from AIR. If `HirModule.module` metadata for globals/functions is complete, verify with test `ЗагрузитьСценарийИзСтроки`; if annotations are lost anywhere (e.g., lower/encode/optimize), fix at the earliest correct layer with a focused test rather than bypassing bytecode metadata.

- [ ] **Step 5: Run unit tests and reference `annotations.os`/`enum.os`**
  Run: `cargo test -p bsl-runtime -p bsl-vm`.
  Run:
  `cargo run --quiet -p bsl-cli --bin bslco -- test C:/w/onescript/OneScript/tests/annotations.os`
  `cargo run --quiet -p bsl-cli --bin bslco -- test C:/w/onescript/OneScript/tests/enum.os`
  Expected: annotations 6/6 and enum 4/4, 0 failures. Fix failures; do not modify reference tests.

- [ ] **Step 6: Commit**
  ```bash
  git add crates/bsl-runtime crates/bsl-vm crates/bsl-conformance
  git commit -m "feat(runtime): add Reflector metadata tables, annotations and enum support"
  ```

---

### Task 4: Conformance reference test target, README status, full verification

**Files:**
- Create: `crates/bsl-conformance/tests/reference_m3b3.rs`
- Modify: `README.md`
- Possibly modify `crates/bsl-conformance/src/registry.rs` / compile matrix test if Task 2/3 left registry entries not covered.

**Interfaces:**
- Consumes: `bsl_conformance::run_test_file`; Task 1–3 implementations.
- Produces: ignored integration test `m3b3_reference_tests_pass_on_vm` reading `BSLCO_REFERENCE_TESTS` and asserting:
  - `eval.os`: 20 tests, 0 failed, `ok()`, `checks > 0`
  - `annotations.os`: 6 tests, 0 failed, `ok()`, `checks > 0`
  - `enum.os`: 4 tests, 0 failed, `ok()`, `checks > 0`
  - `symbols.os`: 4 tests, 0 failed, `ok()` only (this file reports `checks == 0` on success because it asserts only via exception-catch; do **not** require `checks > 0` for `symbols.os`)

- [ ] **Step 1: Add reference test file** mirroring `reference_m3b2.rs` style with targets and counts above. Keep `#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at OneScript tests directory"]`.

- [ ] **Step 2: Run the ignored suite**
  Run: `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b3 -- --ignored --nocapture`.
  Expected: 4/4 files pass, 34 tests, all `failed_tests == 0`, `ok()`; `checks > 0` required for `eval.os`, `annotations.os`, `enum.os`.

- [ ] **Step 3: Run full verification**
  From `C:/w/rust/bslco`:
  - `cargo test`
  - `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m2 -- --ignored`
  - `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3 -- --ignored`
  - `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b -- --ignored`
  - `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b2 -- --ignored`
  - `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b3 -- --ignored`
  - `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --nocapture`
  Expected: workspace all pass with 0 failures; all reference suites pass; parse-all 186 files with 2 expected parse-error fixtures green.

- [ ] **Step 4: Update `README.md`**
  Update status line: M3b-3 dynamic `Вычислить`/`Выполнить` evaluator, directory imports, `Рефлектор` annotations/reflection tables, enums (`ДопустимыйЗнак`, `ПростоПеречисление`), `Символы`/`Chars`, file/text helpers; list new reference files and counts (`eval.os` 20, `annotations.os` 6, `enum.os` 4, `symbols.os` 4 = 34; cumulative 24 reference files / 310 tests) and command for `reference_m3b3`.

- [ ] **Step 5: Commit**
  ```bash
  git add README.md crates/bsl-conformance/tests/reference_m3b3.rs
  git commit -m "test(conformance): add M3b-3 eval, reflection and enum reference acceptance"
  ```

---

## Execution Notes

- Plan review first; implementer tasks start only after plan review issues are folded into this plan.
- Task order is sequential because Task 2/3 touch `bsl-vm/src/vm.rs` and `bsl-runtime` exhaustive matches. After each task, run that task's tests and a workspace `cargo test` before marking complete.
- Keep `git status` clean except intended commits; do not touch reference tests or spec/plan files after plan review.
- Report any contradiction or hard blocker to the coordinator instead of weakening tests.
