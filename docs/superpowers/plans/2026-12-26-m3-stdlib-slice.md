# bslco M3 — Reference Test Wave: Core Semantics, Collections, Strings, JSON, Bitwise and Assert Harness

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task.

**Goal:** Pass these unmodified reference test files on our VM while keeping M0–M2 green: `structure.os` (11 tests), `collections.os` (9), `types.os` (6), `bitwise.os` (6), `global-json.os` (30), `stringoperations.os` (48), `array.os` (4), `fixed-array.os` (4), `fixed-structure.os` (10), `fixed-map.os` (8) — 136 reference tests total.

**Architecture:** Extend `bsl-runtime` (reference-accurate arrays/types/structures/fixed collections, string & bitwise builtins, JSON reader, named globals, error descriptions); adjust `bsl-semantics`/`bsl-vm` for dynamic-call by-ref/out params, named global properties, error info and host root/spawn hooks; extend `bsl-conformance` standard registry (all types/globals/properties), UnitTestHost, `asserts` module stub + `Ожидаем` fluent host, and add `reference_m3` ignored test.

**Tech:** Rust 1.101 edition 2021; zero external crates; existing M2 crates (main at `80a6c50`).

**Spec:** `docs/superpowers/specs/2026-12-25-bsl-native-design.md` §2, §7.2 T0/T1, §8.1 M3. Reference tests in `C:/w/onescript/OneScript/tests` are read-only behavioral oracle; never copy/vendor/modify them.

## Global Constraints

- Repo `C:\w\rust\bslco`; clean-room; no external crates; `bsl-runtime` depends only on `std`; work only in repo; implementers do not modify spec/plan docs; commit on feature branch.
- **Array indexing is 0-based** (`Массив[0]` first, `.ВГраница() == len-1`, empty `-1`, `.Найти` 0-based); update all M2 tests affected. **String indexing/positions remain 1-based** (`Сред`, `СтрНайти`, `Найти`, string index). Use separate helpers.
- `RuntimeError::Bsl(String)` displays payload verbatim; use it for exact/contains messages: fixed array/map `index_set` = `"Индексированное значение доступно только для чтения"`; fixed map missing-key read = `"Значение, соответствующее ключу, не задано"`; invalid multidim dimension contains `"Неверное значение аргумента номер N"` (1-based arg index); empty-search string errors contain `"Недопустимое значение параметра"`. Other existing `RuntimeError` variants keep M2 Display.
- **Dynamic calls:** binder marks only raw assignable `Var`/`Member`/`Index` args of `HirCallTarget::Dynamic` as `HirArgMode::ByRef` (not `Omitted`/`This`/imported); static calls keep M1b rules. Runtime collection methods deref value/key args with `ref_get`; `Структура.Свойство`/`ФиксированнаяСтруктура.Свойство` accept 1/2 args, return Bool, and for 2 args inspect raw second arg as `Value::Ref`, write field value or Undefined via `ref_set`; Host methods and `Runtime::call_builtin` deref all ref args before dispatch; VM `call_function` derefs `Value::Ref` args when `param.by_value == true` and aliases refs only for non-by-value params. `ref_get/ref_set` support Cell/Member (Structure/FixedStructure) and Index (Array/FixedArray/Structure/Map/FixedMap).
- **Named globals:** `Runtime.named_globals: HashMap<String, Value>` (case-insensitive keys), `set_named_global`, `named_global_roots()`, `global_property(name)`; VM roots named globals and `GlobalProperty` reads them. Initialize `НаправлениеПоиска` (Structure with fields `СНачала`/`СКонца` = Int 0/1; `СтрНайти` interprets these) and `Ожидаем` (conformance) before module execution.
- **Mixed `BinOp::Add`:** if either operand is `Str`, convert other via `value_to_string` and concatenate UTF-16 (`"Значение1" + 1` works).
- **HostObject hooks:** add default methods `fn roots(&self, _out: &mut Vec<Value>) {}` and `fn take_spawned_host(&mut self) -> Option<Box<dyn HostObject>> { None }`. Runtime `host_roots()` included in VM GC roots. `Runtime::call_method` for a Host: deref args; call host method; after borrow ends, if `take_spawned_host()` returns `Some(new_host)`, push to `hosts`, allocate `HeapObject::Host {id,type_name}` and return that new `Value::obj` instead of raw return (host method returns Undefined when spawning).
- **Types:** `HeapObject::Type { name: String }`, `Script { source: String }`, `Uuid { bytes: [u8;16] }`; canonical labels `"Тип"`, `"Сценарий"`, `"УникальныйИдентификатор"`, `"Булево"`, `"Число"`, `"Строка"`, `"Дата"`, `"Неопределено"`, `"Null"`, `"Массив"`, `"Структура"`, `"Соответствие"`, `"ФиксированныйМассив"`, `"ФиксированнаяСтруктура"`, `"ФиксированноеСоответствие"`, `"ЧтениеJSON"`, `"Объект"`, `"Ссылка"`. `Тип(name)`/`ТипЗнч(v)` return Type values; aliases `String→Строка`, `Number→Число`, `Boolean→Булево`, `Date→Дата`, `Undefined→Неопределено`; Type equality by canonical name; `Строка(Type)` returns canonical name; `ТипЗнч` no longer returns plain string (update M2 tests; keep `value_to_string` canonical strings for existing text tests).
- **Error info:** VM `Call` Global for `ОписаниеОшибки()` returns string of current frame's last `caught_stack.last()`/`pending_exception` (empty string if none); `ИнформацияОбОшибке()` returns Structure with field `Описание` = same text (optional `Код`/`Строка`/`Стек`). Register both in Task5.
- **`asserts`:** add `crates/bsl-conformance/stdlib/asserts.os` stub (ours) and include its dir in `compile_file` ModuleLoader search paths (`PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib")`). Task5 owns all registry entries but runtime Tasks 1–4 may use direct runtime APIs/tests.
- Existing 240 tests must be updated only for intentional semantic corrections (0-based arrays, `ТипЗнч` Type return, dynamic byref, Structure.Свойство, new_object array size); preserve all prior behaviors; workspace warning-free; parse-all/reference_m2 stay green.

## Review Focus

1. Core corrections: 0-based arrays/multidim distinct slices/`ВГраница`; Type/aliases/Script; UUID; dynamic byref/deref/out-param; ref_get/ref_set fixed/member/index; named globals/GC roots; mixed string+number `+`; `RuntimeError::Bsl` exact messages; error info.
2. Collections: explicit `FixedArray(Vec<Value>)`, `FixedStructure(Vec<(String,Value)>)`, `FixedMap(Vec<(Value,Value)>)` variants exhaustive in GC/type_name/values_equal/dispatch; Structure/Fixed constructors, key validation, keyword keys, `Свойство` Bool+out, snapshot copies, immutability errors, Map arbitrary keys, `ЗаполнитьЗначенияСвойств`, multidim arrays.
3. Builtins: bitwise exact semantics/shift validation; string operations UTF-16 (`СтрНачинаетсяС/StrStartsWith`, `СтрЗаканчиваетсяНа/StrEndsWith`, `СтрРазделить/StrSplit`, `СтрШаблон`, `СтрСоединить`, `СтрНайти`, `Найти`, `Сред`, `НСтр`) with pinned edge rules and error messages.
4. JSON: `ЧтениеJSON` `УстановитьСтроку`/`Закрыть`, `ПрочитатьJSON(reader[, вСоответствие])` with comments, trailing commas, continued top-level reads, escapes, null→Undefined, errors for empty elements/unclosed/missing value/invalid Structure key, Map mode.
5. Harness/acceptance: UnitTestHost additions (`ТестПройден`, `ТестПровален`, `ПодробныеОписанияОшибок`, `ПроверитьТип`), `Ожидаем` fluent host spawning `AssertionHost` with `roots` (GC-safe), full standard registry matrix, exact reference test counts 11/9/6/6/30/48/4/4/10/8, `reference_m3` ignored test green, README M3.

---

### Task 1: Core semantics corrections (`bsl-runtime`, `bsl-semantics`, `bsl-vm`)

**Files:** modify `crates/bsl-runtime/src/{value,heap,runtime,ops,collections,error,lib}.rs`; `crates/bsl-semantics/src/binder.rs`; `crates/bsl-vm/src/vm.rs`; tests in `crates/bsl-runtime/tests/*`, `crates/bsl-semantics/tests/*`, `crates/bsl-vm/tests/*`.

**Produced:**
- `RuntimeError::Bsl(String)` verbatim Display.
- 0-based Array semantics: `index_get/set` 0..len-1; `Вставить(index,value)` 0..=len; `Удалить(index)` 0..len-1 returns removed; `Найти` 0-based or Undefined; `ВГраница` = `len-1` (empty `-1`); `Количество`, `Очистить`, `Скопировать`, `Добавить`; `Новый Массив(dim1,dim2,...)` creates distinct nested arrays recursively (each leaf slice a distinct heap object), null? Int/Decimal integral; invalid dimension -> `RuntimeError::Bsl` containing `"Неверное значение аргумента номер N"` (1-based arg index); `Новый Массив(Array/FixedArray)` snapshot copy; single Int dimension creates `n` Undefined elements (update old M2 test).
- `HeapObject::Type { name }`, `Script { source }`, `Uuid { bytes: [u8;16] }`; `Runtime::new_type(name)` canonicalizes aliases; `Runtime::type_of(value)->Value`; `Runtime::new_uuid()` unique (atomic/seed counter); `new_object` supports `УникальныйИдентификатор`; `value_to_string`/`values_equal`/`type_name` exhaustive; `ТипЗнч` returns Type object; update M2 tests asserting string tags (keep `value_to_string` canonical).
- `Runtime.named_globals: HashMap<String, Value>` case-insensitive, `set_named_global`, `named_global_roots`, `global_property`; `Runtime::install_standard_globals()` creates `НаправлениеПоиска` Structure `{СНачала: Int(0), СКОНЦА: Int(1)}` (exact field name `СКонца`); VM `GlobalProperty` reads named global and roots named globals.
- Dynamic byref/deref contract as Global Constraints; HostObject `roots`/`take_spawned_host` defaults; Runtime Host call spawn support; Runtime `host_roots()`; VM GC roots include `runtime.host_roots()`/`named_global_roots()`.
- Mixed string+number `Add` in runtime binary.
- Error info: VM `Call` Global special cases `ОписаниеОшибки`/`ИнформацияОбОшибке` using current frame `caught_stack.last().or(pending_exception)`; empty if none; `ИнформацияОбОшибке` returns Structure with `Описание` field; register in Task5.
- `Runtime::call_builtin` supports `Тип`, `ТипЗнч` (Type return), `ЗагрузитьСценарийИзСтроки` (Script object), plus existing builtins; Task5 registers all.

**Steps:** [ ] write RED tests for 0-based arrays/multidim distinct/copy, Type/aliases/Script, UUID, named globals/global property, dynamic byref+deref (host/collection/builtin/VM by-value), HostObject hooks/roots, mixed add, error info exact; [ ] implement; [ ] update M2 tests intentionally; [ ] focused + workspace; commit `fix(runtime): reference array indexing, type values, dynamic refs and error info`.

---

### Task 2: Structure/Fixed collections, Map and array constructors

**Files:** modify `crates/bsl-runtime/src/{heap,runtime,ops,collections,error,lib}.rs`; tests `tests/collections_reference.rs`; update runtime tests.

**Produced:**
- Heap variants `FixedArray(Vec<Value>)`, `FixedStructure(Vec<(String,Value)>)`, `FixedMap(Vec<(Value,Value)>)`; update GC traces (`heap.rs`), `ops.rs` type_name/value_to_string/values_equal, `runtime.rs` dispatch, `collections.rs`, `ref_get/ref_set`, `new_object`, tests exhaustively.
- `Структура`: 0 args empty; first arg String comma keys (split `,`, trim, skip empty; map rest args sequentially; omitted/missing -> Undefined; extra values ignored) OR `FixedStructure` snapshot copy; reject `Structure`/Int/Undefined/other with BSL error; invalid key leading digit/invalid identifier char -> error; accept Unicode letters and keyword names via `.Вставить`. Methods `Количество`, `Вставить` add/replace, `Удалить` silent if missing, `Очистить`, `Свойство` Bool + 2-arg out; member field get case-insensitive (field priority over method names), missing -> UnknownMember; member_set update/add.
- `ФиксированнаяСтруктура`: accept String keys+values or `Structure` snapshot copy; reject `FixedStructure`, Int, Undefined, others; immutable field set error; `Количество`, `Свойство` 1/2-arg Bool+out; absent/error `Вставить`/`Удалить`/`Очистить`; field reads work.
- `ФиксированныйМассив`: accept Array/FixedArray snapshot copy; 0-based reads; index_set exact `RuntimeError::Bsl("Индексированное значение доступно только для чтения")`; `Количество`, `ВГраница`; mutation methods absent/error; independent snapshot.
- `ФиксированноеСоответствие`: accept Map/FixedMap snapshot copy; `Количество`; `Получить` missing -> Undefined; index_get missing exact `RuntimeError::Bsl("Значение, соответствующее ключу, не задано")`; index_set exact immutable message; mutation methods absent/error.
- `Соответствие`: empty or copy Map/FixedMap; `Вставить`/`Удалить`/`Количество`/`Очистить`/`Получить`; missing index_get -> Undefined; semantic keys all value types.
- `ЗаполнитьЗначенияСвойств(receiver, source)` runtime builtin: copy fields from Structure/FixedStructure source to mutable Structure receiver case-insensitively (add/replace); reject non-structures.
- `Массив` constructors/methods per Task1 (multidim distinct, copy, dimension error).

**Steps:** [ ] write `collections_reference.rs` RED tests (constructor validation/copy, methods, out params, immutability exact messages, key types, multidim distinct, `ЗаполнитьЗначенияСвойств`); [ ] implement; [ ] update M2 tests (array 0-based, Structure.Свойство, new_object array); [ ] focused + workspace; commit `feat(runtime): reference Structure/fixed collections, arrays and map behavior`.

---

### Task 3: Bitwise and string builtins

**Files:** create `crates/bsl-runtime/src/{strings.rs,bitwise.rs}`; modify `runtime.rs`, `lib.rs`; tests `tests/bitwise.rs`, `tests/stdlib_builtins.rs`.

**Produced builtins (exact set; registry owned by Task5):**
- Bitwise: `ПобитовоеИ`, `ПобитовоеИНе` (`a & !b` masked 32-bit, `(7,5)=2`), `ПобитовоеИли`, `ПобитовоеИсключительноеИли`, `ПобитовыйСдвигВлево`, `ПобитовыйСдвигВправо` (shift int 0..31 else BSL error), `УстановитьБит(number,bit,value)` (bit 0..31, truthy), `ПроверитьБит`, `ПроверитьПоБитовойМаске` (`(n&m)==m`). Use u32 wrapping; invalid bit/shift/non-int -> BSL error.
- Strings (UTF-16; implementer reads `stringoperations.os` as oracle):
  - `СтрНачинаетсяС`/`StrStartsWith`, `СтрЗаканчиваетсяНа`/`StrEndsWith`: Undefined/Null first arg -> false; empty search -> `RuntimeError::Bsl` message containing `"Недопустимое значение параметра"`.
  - `СтрРазделить`/`StrSplit(str, sep[, includeEmpty=Истина])`: Undefined args treated as empty string; empty sep returns `[source]`; default includeEmpty true; explicit false skips empties; returns Array.
  - `СтрШаблон(template, ...)`: `%1..%10`, `%(n)` 1..10, `%%`→`%`; invalid `%`, `%0`, `%11`, `%(11)` -> error; missing/omitted/Undefined param -> `""`; extra args only error when supplied non-omitted non-Undefined argument beyond highest referenced placeholder; `СтрШаблон(,)` -> `""`, `СтрШаблон(,1)` -> error; verify all test cases.
  - `СтрСоединить(array[, sep])`: elements via value_to_string; Undefined/omitted -> empty; default sep empty.
  - `СтрНайти(str, sub[, direction[, startPos[, occurrence]]])` and `Найти(str, sub)`: 1-based positions, 0 not found; defaults direction `СНачала` (Int 0), start 1, occurrence 1; `СтрНайти(,)` -> 1; empty haystack -> 0; empty needle -> 1; `СКонца` direction Int 1 searches backward; second occurrence/start per tests; start > len+1 -> error; occurrence 0 -> error; negative occurrence -> 0.
  - `Сред(str, pos, len)`: 1-based UTF-16 pos, clamp length, invalid pos -> error.
  - `НСтр(str[, lang])`: parse `lang = 'value';...` entries; return value for requested lang; missing lang -> `""`; default first entry.
- Runtime `call_builtin` dispatch names case-insensitive; no registry changes in this task.

**Steps:** [ ] write runtime tests for every edge case above RED; [ ] implement; [ ] focused + workspace; commit `feat(runtime): bitwise and string builtins`.

---

### Task 4: JSON reader (`ЧтениеJSON`, `ПрочитатьJSON`)

**Files:** create `crates/bsl-runtime/src/json.rs`; modify `heap.rs` (`HeapObject::JsonReader { source: Vec<u16>, pos: usize, closed: bool }`), `runtime.rs`, `lib.rs`; tests `tests/json_reader.rs`.

**Produced:**
- `ЧтениеJSON` `new_object` creates reader; methods `УстановитьСтроку(str)` (String/Undefined; resets source/pos), `Закрыть()`; type_name `"ЧтениеJSON"`.
- `ПрочитатьJSON(reader[, вСоответствие=false])`: parse one value from current pos, skipping whitespace + `//...\n` and `/*...*/` comments; supports arrays, objects, strings (escapes `\" \\ \/ \b \f \n \r \t \uXXXX` including surrogate pairs), numbers (Int if fits integer/no exponent else Decimal; numeric equality), `true/false`, `null`→Undefined; trailing commas allowed for arrays/objects; empty elements (`[123,,456]`, `[123,456,,]`) error; missing property value (`{"a":}`) error; unclosed array/object/comment error; `undefined` error; object default Structure with key validation (invalid leading digit key -> error), map mode `вСоответствие=true` creates Map accepting arbitrary keys; repeated reads continue after parsed value (ignoring separators/whitespace/comments until next token); reader closed/empty source read error; all errors BSL exceptions via `RuntimeError::Bsl`/InvalidOperand no panics.
- `Runtime::call_builtin`/`new_object` dispatch for reader/JSON functions; registry Task5.

**Steps:** [ ] write `json_reader.rs` tests mirroring all global-json cases via Runtime/reader (RED); [ ] implement parser; [ ] focused + workspace; commit `feat(runtime): add JSON reader and parser`.

---

### Task 5: Conformance registry, asserts compatibility, harness, reference_m3 and README

**Files:** modify `crates/bsl-conformance/src/{registry.rs,harness.rs,report.rs,lib.rs,compile.rs}`; `crates/bsl-runtime` only if a Task1–4 hook needs wiring; create `crates/bsl-conformance/stdlib/asserts.os` (stub), `tests/asserts_compat.rs`, `tests/reference_m3.rs`; modify `README.md`.

**Single concrete HostObject spawn design (no trait signature changes):**
- HostObject default methods (from Task1): `fn roots(&self, _out: &mut Vec<Value>) {}`, `fn take_spawned_host(&mut self) -> Option<Box<dyn HostObject>> { None }`.
- `Runtime::call_method` Host branch: deref args; call host.call_method; copy `spawned = host.take_spawned_host()` after borrow ends; if `Some(h)`, capture `type_name`, push to `self.hosts`, allocate `HeapObject::Host{id,type_name}` and return `Value::obj`; else return raw result. `Runtime::host_roots()` (Task1) calls every host's `roots`.
- `Ожидаем` root host (`AssertRootHost`) is set as runtime named global `"Ожидаем"` in `run_test_file` before module execution; on `Что(value[,msg])` it stores `AssertionHost { state: Rc<RefCell<UnitTestState>>, value, message }` in `self.spawned` and returns Undefined; Runtime returns spawned host value. `AssertionHost` implements `roots` pushing `value`, and methods `Равно`, `Содержит` (string substring / array contains), `ЭтоИстина` (Bool true), `ЭтоЛожь` (Bool false), `ИмеетДлину`, `БольшеИлиРавно`, `Существует`; each increments shared checks and pushes formatted failure into shared `UnitTestState.failures` on failure.
- UnitTestHost additions: `ТестПройден()` (no-op success), `ТестПровален(msg)` (push failure with msg), `ПодробныеОписанияОшибок(arg)` (accept 1 arg, no-op), `ПроверитьТип(Значение, Тип)` (compare `type_of(value)` with Type value/string using canonical name); preserve existing methods and case-insensitive Unicode dispatch.

**Standard registry matrix (single owner; all params `by_value`, aliases as listed):**
- Constructible types (`register_type(..., true)`): `Массив`/`Array`, `Структура`/`Structure`, `Соответствие`/`Map`, `ФиксированныйМассив`, `ФиксированнаяСтруктура`, `ФиксированноеСоответствие`, `УникальныйИдентификатор`, `ЧтениеJSON`.
- Global properties: `НаправлениеПоиска`, `Ожидаем`.
- Global functions (arity: required `+` optional; all `by_value`, `is_function=true`):
  - existing: `ТипЗнч(1)`, `Строка(1)`, `Число(1)`, `СтрДлина(1)`;
  - `Тип(1)`, `ЗагрузитьСценарийИзСтроки(1)`, `ЗаполнитьЗначенияСвойств(2)`;
  - `ОписаниеОшибки(0)`, `ИнформацияОбОшибке(0)`;
  - bitwise: `ПобитовоеИ(2)`, `ПобитовоеИНе(2)`, `ПобитовоеИли(2)`, `ПобитовоеИсключительноеИли(2)`, `ПобитовыйСдвигВлево(2)`, `ПобитовыйСдвигВправо(2)`, `УстановитьБит(3)`, `ПроверитьБит(2)`, `ПроверитьПоБитовойМаске(2)`;
  - strings: `СтрНачинаетсяС(2)`/`StrStartsWith(2)`, `СтрЗаканчиваетсяНа(2)`/`StrEndsWith(2)`, `СтрРазделить(2+1)`/`StrSplit(2+1)`, `СтрШаблон(1 required + 10 optional)` (binder max arity allows template+10), `СтрСоединить(1 required + 1 optional)`, `СтрНайти(2 required + 3 optional)`, `Найти(2 required + 1 optional)` (or exact tests; support `Найти(строка, подстрока)` and optional start? tests use 2 args), `Сред(3)`, `НСтр(1 required + 1 optional)`;
  - JSON: `ПрочитатьJSON(1 required + 1 optional)`;
  - existing `ТипЗнч` etc above.
- Ensure arity checker allows omitted optional args (`СтрНайти(,)`, `СтрШаблон(,)`, `СтрРазделить(, )`) exactly as tests need: optional args count in `params.len()`; parser passes Omitted placeholders; binding check_arity uses args.len(); register enough optional params. For `СтрШаблон` register 1+10 optional.

**`asserts` module:** create `crates/bsl-conformance/stdlib/asserts.os` with comment/empty module; `compile_file` uses `ModuleLoader::new(vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib")])` so `#Использовать asserts` resolves; `run_test_file` creates `AssertRootHost` + `UnitTestHost` sharing state, calls `runtime.install_standard_globals()` and sets named global `Ожидаем` before VM execution; VM roots named globals/hosts (Task1). `asserts_compat` tests `#Использовать asserts` script with `Ожидаем.Что(...).Равно(...)` pass/fail and GC stress.

**Reference acceptance test `reference_m3.rs`:** `#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at OneScript tests directory"]`; files expected counts exactly:
`values-test.os` not needed here (reference_m2 covers); M3 target table:
`structure.os` 11, `collections.os` 9, `types.os` 6, `bitwise.os` 6, `global-json.os` 30, `stringoperations.os` 48, `array.os` 4, `fixed-array.os` 4, `fixed-structure.os` 10, `fixed-map.os` 8. For each assert `total_tests == expected`, `failed_tests == 0`, `ok()`, `checks > 0`; report failures with file/report debug on panic.

**README:** update status to M3 (runtime/stdlib wave + harness asserts; listed reference tests pass); add verification commands:
`BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3 -- --ignored --nocapture`
plus reference_m2/parse-all and `bslco test <file>` example (not whole corpus).

**Intentional M2 test updates (from Task1/2):** `crates/bsl-runtime/tests/runtime_ops.rs` (0-based array/`Найти`/`Вставить`/`Удалить`, `new_object("массив",&[int(1)])` size, Structure.Свойство, index refs); `crates/bsl-vm/tests/vm_core.rs` (`new_array_dynamic_method_and_index`, `structure_member_and_array_index_mutation`, `call_export_arguments_are_rooted_across_module_initialization`); `vm_features.rs` (`BY_REF_INDEX_SOURCE`, `GC_STRESS_SOURCE`, loop indexes); VM test helpers registry as needed. Add dedicated tests for dynamic-byref/out-param/fixed lvalue refs.

**Steps:** [ ] write `asserts.os` stub, registry matrix, AssertRootHost/AssertionHost/UnitTestHost additions, `reference_m3`, asserts tests (RED); [ ] implement; [ ] update intentional M2 tests (Task1/2/5 overlap); [ ] run all target reference files via `bslco test` and fix failures until green; [ ] `cargo test --workspace`, parse-all ignored, reference_m2 and reference_m3 ignored green; [ ] commit `feat(conformance): reference assertions, M3 stdlib registry and acceptance tests`.

---

## M3 Acceptance Checklist
- [ ] 0-based arrays/multidim distinct/copy; Type values+aliases+Script; UUID; named globals/`НаправлениеПоиска`; dynamic lvalue ByRef + deref/out params; mixed string+number add; exact `RuntimeError::Bsl` messages; `ОписаниеОшибки`/`ИнформацияОбОшибке`.
- [ ] Structure/FixedStructure/FixedArray/FixedMap/Map constructors, methods, key validation, snapshots, immutability, out params, `ЗаполнитьЗначенияСвойств`.
- [ ] Bitwise builtins; string builtins exact edge/error semantics; registry matrix complete (all types, globals, properties, arities/aliases/by_value).
- [ ] ЧтениеJSON/ПрочитатьJSON comments/trailing commas/multiple values/escapes/null/errors/map mode.
- [ ] `asserts` module resolves; `Ожидаем` fluent host GC-rooted; UnitTestHost additions; `reference_m3` passes 11/9/6/6/30/48/4/4/10/8 files.
- [ ] Existing 240 tests (updated intentionally) + parse-all + reference_m2 + reference_m3 green; warning-free; no external crates; clean-room; README M3.
