# M3c-1: BSL `Формат` and File/Text/Encoding Primitives Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the `formatting.os`, `file-object.os`, `temp-files.os`, `encodings.os`, and `null-character-handling.os` reference tests pass on the VM (41 tests on Windows; 38 on Linux because three localized-format tests are preprocessor-gated out), while keeping all 490 workspace tests, all 310 previous reference tests, and parse-all green.

**Architecture:** Add a focused `bsl-runtime` filesystem module with path normalization (including trailing NUL stripping), real `Файл` heap objects and file metadata, text reader/writer objects with encoding handling, directory/temp-file creation/deletion/search helpers, and harness-side temp-file tracking; add a `bsl-runtime` format module implementing the BSL `Формат` mini-language for numbers, dates, and booleans with `ru_RU`/`en_US` locales; wire constructors/builtins/registry entries through existing runtime and VM dispatch; add a conformance `reference_m3c1` suite and README status.

**Tech Stack:** Rust 1.101.0, edition 2021, existing workspace crates only (`bsl-runtime`, `bsl-vm`, `bsl-conformance`, `bsl-cli`). `bsl-runtime` must depend only on `std`.

**Spec:** [docs/superpowers/specs/2026-12-25-bsl-native-design.md](../specs/2026-12-25-bsl-native-design.md)

## Global Constraints

- Clean-room: do not copy code from the C# OneScript project; `C:/w/onescript/OneScript/tests` and its fixtures are read-only behavioral oracle. Never modify or vendor reference tests.
- Work only in `C:\w\rust\bslco`. No external crates; `bsl-runtime` depends only on `std`.
- Do not modify spec/plan documents during implementation; implementers report discrepancies. Do not spawn subagents inside implementer tasks.
- Verify with `cargo test` (0 failures, warning-free). Reference suites are ignored and gated by `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests`.
- Keep prior reference suites green: `reference_m2` (1 file/3 tests), `reference_m3` (136), `reference_m3b` (17), `reference_m3b2` (111), `reference_m3b3` (34), plus `parse_all` (186 files, 2 expected-error fixtures).
- Preserve existing `ЗаписьТекста`, `Файл`, `ТекущийСценарий`, dynamic loader and GC behavior while replacing the minimal placeholder `Файл` Structure with a real File object or equivalent behavior compatible with existing tests.
- Platform portability: reference test counts and paths must work on Windows and Linux; tests cannot hardcode an external OneScript path; use `cfg`/platform helpers where path separator or formatter test count differs.

## Review Focus

1. **NUL-containing paths:** `Символ(0)` appended to file/directory paths must be stripped by truncating at the **first NUL** (preserve prefix) before filesystem APIs in `Файл` constructor/properties, `ЗаписьТекста`, `ЧтениеТекста`, `НайтиФайлы`, `СоздатьКаталог`, `УдалитьФайлы`, `ТекущийКаталог`/`УстановитьТекущийКаталог`, `ОбъединитьПути`, and returned `НайтиФайлы`/`КаталогВременныхФайлов` paths, so existing files are found and no OS error/panic occurs.
2. **`Файл` object path properties and methods:** `Имя`, `ИмяБезРасширения`, `ПолноеИмя`, `Путь`, `Каталог`, `Расширение`, `Источник`, `Существует()`, `Размер()`, `ЭтоФайл()`, `ЭтоКаталог()`, `ПолучитьВремяИзменения()`, `ПолучитьВремяСоздания()` must match reference behavior for files, directories, root paths (`C:\` / `/`), relative single-component paths, trailing separators, empty path, nonexistent paths, and non-cached existence after create/delete. `Файл.Путь` returns parent directory **with trailing separator** (except root paths and empty relative parent `""`, never turning empty into a separator); `КаталогВременныхФайлов()` returns temp directory **with trailing separator**; `ТекущийКаталог()` and `КаталогПрограммы()` return paths **without** trailing separator. Keep `ТекущийСценарий().Каталог` and `Файл.Каталог` compatible with existing behavior (`Каталог` without trailing separator) unless an existing test explicitly requires otherwise. Nonexistent `ЭтоФайл`/`ЭтоКаталог` raise BSL exceptions for `file-object.os`; existing file/dir status is live from filesystem. Explicitly update `crates/bsl-runtime/tests/script_instance.rs` and `crates/bsl-conformance/tests/script_model.rs` assertions where the placeholder File Structure contract changes (type label / `Путь`/`Каталог`), and keep prior reference tests green.
3. **Text/file lifecycle & encodings:** `ЗаписьТекста(Path[, Encoding])` truncates/creates on constructor, accepts existing 3-arg calls by ignoring extra/unknown optional arguments, `Записать` writes raw text, `ЗаписатьСтроку` writes text plus newline, `Открыть(path)` reopens/clears closed state (accepts path argument), `Закрыть` is idempotent; `ЧтениеТекста(Path[, Encoding])` reads UTF-8 stripping a UTF-8 BOM and closing idempotently; `КодировкаТекста` is installed in `Runtime::install_standard_globals` as an object/enum with `ANSI`/`UTF8NoBOM` members (plain enum-like state, not an untraced heap Value if possible); `ЗаписьТекста` writes UTF-8 bytes without BOM consistently. Files must exist after write/close and `Файл.Существует` reflects changes live.
4. **`Формат` grammar and semantics:** parse semicolon-separated directives with optional whitespace and single-quoted values (quoted values may contain `;:,` and doubled quotes); duplicate directives use the last value; support `БИ`/`БЛ`, `ЧЦ`, `ЧДЦ`, `ЧН`, `ЧВН`, `ЧГ`, `ЧРГ`, `ЧРД`, `ЧО`, `ДП`, `ДЛФ`, `ДФ`, `L`/`Л`. Number rules: width saturation to all 9s (not truncation: `ЧЦ=3;ЧДЦ=1` on `123.345` -> `99.9`, `ЧЦ=9;ЧДЦ=9` on `3.123456789` -> `.999999999`); width counts **digits only** (sign/parens/spaces/separators excluded); default fraction if `ЧДЦ` omitted is 0 when `ЧЦ` is explicit (including `0`/empty), otherwise natural scale; width `<=0`/empty unlimited; effective fraction when positive width is `min(ЧДЦ, ЧЦ)`; integer capacity `max(ЧЦ-ЧДЦ,0)`, capacity 0 suppresses leading zero (`.123...`); zero semantics: omitted `ЧН` returns empty when explicit `ЧЦ` present, else `"0"`, explicit `ЧН=`/`"0"` returns `"0"`, explicit quoted text literal preserving spaces; keep existing workspace `Формат(0,"ЧГ=") == "0"` and `Формат(5000,"ЧГ=") == "5000"`; `ЧГ` uses first number as rightmost group and second as repeating group (later ignored; `0`/empty disables; default grouping 3 with locale); apply leading zeros before grouping; `ЧРГ`/`ЧРД` use first character of value with locale fallback (`en_US` `,`/`.`; `ru_RU` NBSP/`,`), `ЧРД=0` literal `0`; `ЧВН` bare flag disables leading zeros while `ЧВН=`, `ЧВН=0`, `ЧВН=9` enable; `ЧО` mapping includes 0 parentheses,1 `-num`,2 `- num`,3 `num-`,4 `num -`, other nonzero/7 -> `-num`, width excludes sign/parens; never use `f64`; operate on Decimal digits/mantissa with arbitrary output width up to 112/fraction 40.
   Date/boolean rules: treat `0001-01-01 00:00:00` (including `'00010101'`) as empty date for `ДП`/empty output; `ДП` replaces output even without `ДФ`; `М`/`м` are case-distinct (month/minute), support uppercase `Ч` hour from reference; `ДЛФ=Д/ДВ/В/ДД/ДДВ` with localized formats, month names, locales; `ДФ` tokens `г`/`гг`/`гггг`, `М`/`ММ`/`МММ`/`ММММ`, `д`/`дд`, `ч`/`чч`, `м`/`мм`, `с`/`сс`, `р` emits digit `0`; `БИ`/`БЛ` values; `ЧГ=0` on bool falls back to stringification; String input returns itself; Undefined/Omitted/Null returns empty. `Число` must accept a trailing decimal point (e.g. `Число("17.")`) by normalizing in `ops::parse_number_text`/`builtin_number` without changing `Decimal::parse`'s existing contract (workspace test asserts `Decimal::parse("1.")` errors).
5. **Harness-temp-file compatibility:** `юТест.ИмяВременногоФайла()`/`УдалитьВременныеФайлы()` must generate unique paths, track created temp files during the test, delete them idempotently, and handle calls when no temp name was requested; runtime `ПолучитьИмяВременногоФайла`/`УдалитьФайлы`/`КаталогВременныхФайлов` must share compatible conventions and not delete unrelated files.

---

### Task 1: Filesystem, text objects, encoding and harness temp-file primitives (`temp-files.os` 5, `encodings.os` 1, `null-character-handling.os` 3)

**Files:**
- Create: `crates/bsl-runtime/src/filesystem.rs` (path helpers, NUL trimming, file metadata, directory/temp/search helpers)
- Modify: `crates/bsl-runtime/src/heap.rs` (new `File`/`TextReader` heap variants and text writer state extension; GC leaf handling)
- Modify: `crates/bsl-runtime/src/runtime.rs` (constructors, member/method dispatch, builtins, globals, exhaustive match arms in `ref_get`/`index_get`/`index_set`/`ref_set`/`classify_object`/`member_get`/`member_set`/`call_method`/`new_object`/`call_builtin`)
- Modify: `crates/bsl-runtime/src/ops.rs` (`type_name`, `value_to_string`, `values_equal`, canonical labels for new objects)
- Modify: `crates/bsl-runtime/src/strings.rs` (`Символ`, `Прав`, plus shared string helpers if appropriate)
- Modify: `crates/bsl-conformance/src/registry.rs` (register `ЧтениеТекста`, `СистемнаяИнформация`, `КодировкаТекста` property, `СоздатьКаталог`, `КаталогВременныхФайлов`, `НайтиФайлы`, `Символ`, `Прав`, `ЗначениеЗаполнено`, `Приостановить`; keep arities consistent with runtime)
- Modify: `crates/bsl-conformance/src/harness.rs` + `crates/bsl-conformance/src/report.rs` (temp-file tracking in `UnitTestState`/`UnitTestHost`: methods `ИмяВременногоФайла` 0..1 args, `УдалитьВременныеФайлы` 0 args; add missing comparison assertions `ПроверитьБольше`, `ПроверитьМеньше`, `ПроверитьБольшеИлиРавно`, `ПроверитьМеньшеИлиРавно` with Date-aware `numeric_cmp` as needed by null-character/file-object tests; share a temp helper with runtime or mirror conventions)
- Modify: `crates/bsl-runtime/tests/script_instance.rs`, `crates/bsl-conformance/tests/script_model.rs` (update placeholder File type label/path assertions for new File object contract where needed)
- Tests: new `crates/bsl-runtime/tests/filesystem_text.rs` (or extend existing runtime tests), `crates/bsl-conformance` host tests; optional `crates/bsl-vm/tests/vm_filesystem.rs` for BSL-level constructor/method lookup
- Reference targets: `C:/w/onescript/OneScript/tests/temp-files.os` (5), `encodings.os` (1), `null-character-handling.os` (3)

**Interfaces:**
- Consumes: existing `HeapObject::{TextWriter, ...}`, `Runtime::{alloc_string, member_get, member_set, call_method, new_object}`, VM `Новый`/call dispatch, existing `ЗаписьТекста` constructor and `Записать`/`Закрыть` methods, harness `UnitTestHost`/`UnitTestState`.
- Produces:
  - `pub(crate) fn sanitize_path(raw: &str) -> String` (truncate at the first `\0`; preserve prefix; used consistently by all filesystem operations, including `ОбъединитьПути` and returned `НайтиФайлы` paths).
  - `HeapObject::File(FileState { source: String })` (or equivalent) with runtime member/method dispatch for a real `Файл` object: properties `Источник`, `ПолноеИмя`, `Путь`, `Каталог`, `Имя`, `ИмяБезРасширения`, `Расширение`; methods `Существует()`, `Размер()`, `ЭтоФайл()`, `ЭтоКаталог()`, `ПолучитьВремяСоздания()`, `ПолучитьВремяИзменения()` (full path semantics finalized in Task 2; Task 1 needs enough for temp/null tests). `ТипЗнч(Файл)` label `"Файл"`; `Новый Файл(Строка)` constructible; invalid arg types raise BSL type errors. `FileState` and `TextReaderState` are GC leaves (no child heap Values) and covered by a GC-stress test.
  - `HeapObject::TextReader(TextReaderState { path: PathBuf, closed: bool })` constructor `ЧтениеТекста(Path[, Encoding])` and methods `Прочитать()` (read whole file as UTF-8 string stripping a UTF-8 BOM, empty if empty), `Закрыть()` (idempotent). `КодировкаТекста` installed in `Runtime::install_standard_globals` as a GC-rooted enum/Structure with `ANSI`/`UTF8NoBOM` members; default/UTF8NoBOM writes UTF-8 without BOM.
  - Extend `TextWriter` constructor to accept optional encoding argument and ignore unknown extra optional args (existing 3-arg calls stay valid); methods `ЗаписатьСтроку` (write text plus newline append), `Открыть` (accept path argument, reopen/clear closed state and create/append appropriately), `Записать`, `Закрыть`. Keep `ЗаписьТекста` reading/writing UTF-8 bytes; constructor creates/truncates file; `Закрыть` closes state idempotently. Store encoding as a plain enum/bool if possible, not an untraced heap Value.
  - Runtime helpers/builtins with registry entries: `ПолучитьИмяВременногоФайла(0..1 ext)` (existing, normalize empty extension; unique path not created), `УдалитьФайлы(1 path)` (existing; sanitize at first NUL, remove file or directory recursively if exists, ignore NotFound), `КаталогВременныхФайлов()` (0 args; `std::env::temp_dir()` string **with trailing separator** per file-object.os), `СоздатьКаталог(1 path)` (create directory; sanitize NUL; error on invalid path), `НайтиФайлы(2 args dir, mask)` (returns `Массив` of `Файл` objects under directory matching mask; NUL-safe; sort deterministic), `Символ(1 code)` (UTF-16 code unit string; code 0 returns NUL string), `Прав(2 value, length)` (rightmost UTF-16 units; length > len -> full; <=0 -> empty), `ЗначениеЗаполнено(1 value)` (false for Undefined/Null/Omitted/empty or whitespace-only string/EmptyDate/zero/empty collections; true for Ложь, non-empty strings, non-zero numbers, dates, filled objects), `Приостановить(ms)` (sleep milliseconds; clamp negative to 0; used by file-object creation-time test). `СистемнаяИнформация` constructible object with `ВерсияОС` containing `Windows`/`Linux`; for M3c1 expose empty `ИменаЛогическихДисков` so file-object's time-creation test returns early deterministically (no `ИнформацияОДиске` runtime requirement in M3c1).
  - Harness `UnitTestState` tracks `Vec<PathBuf>` temp files; `UnitTestHost::call_method` handles lowercase `"имявременногофайла"` (0 or 1 extension arg; generate unique path in `std::env::temp_dir()` using pid+sequence, record in state; do not create file) and `"удалитьвременныефайлы"` (0 args; remove each recorded file/dir if exists, clear list; no-op when empty); `UnitTestState` includes list and `UnitTestHost` methods work through existing dynamic call path; no test failure on missing/close state. Add/verify comparison methods `проверитьбольше`, `проверитьменьше`, `проверитьбольшеилиравно`, `проверитьменьшеилиравно` in harness, comparing numeric/Date values (Date by epoch date seconds) as required by target tests (`null-character-handling.os` calls `ПроверитьБольше`; `file-object.os` calls `ПроверитьМеньше`).
- [ ] **Step 1: Write failing unit/integration tests** in `crates/bsl-runtime/tests/filesystem_text.rs` and/or `crates/bsl-vm/tests/vm_filesystem.rs`:
  - NUL path sanitization for file constructor, write/read, exists, size, delete, directory search; `Символ(0)` and `Прав` behavior.
  - `ЗаписьТекста` constructor/create, `Записать`, `ЗаписатьСтроку`, `Открыть`, `Закрыть`; `ЧтениеТекста::Прочитать` UTF-8/no-BOM; `КодировкаТекста`/`СистемнаяИнформация` globals.
  - `ПолучитьИмяВременногоФайла` empty/no arg/extension; `СоздатьКаталог`; `НайтиФайлы` returns File objects with `Имя`; harness temp methods track/delete paths.
- [ ] **Step 2: Run tests to verify RED** (`cargo test -p bsl-runtime -p bsl-vm --test filesystem_text` etc.); expected compile/test failures for missing objects/builtins.
- [ ] **Step 3: Implement** `filesystem.rs`, heap/runtime/ops/strings changes, registry/harness changes, exhaustives. Ensure NUL sanitization is applied at every boundary and File properties are live (`metadata` on each call, never cached). Keep `ТекущийСценарий` returning its existing structure and dynamic loader path behavior; replace only `new_file_object` return with File object while preserving required properties used by existing tests (`.Путь`, `.Имя`, `.Каталог`, `.Источник`, `.ИмяБезРасширения`, `.Расширение`, `.ПолноеИмя`).
- [ ] **Step 4: Verify focused tests, workspace, and targets:** `cargo test` warning-free; `bslco test`/harness on `temp-files.os` 5/5, `encodings.os` 1/1, `null-character-handling.os` 3/3; prior `reference_m2..m3b3` remain green. Fix until green without modifying reference tests.
- [ ] **Step 5: Commit** `feat(runtime): add filesystem, text stream and temp-file primitives`.

---

### Task 2: Complete `Файл` path semantics and filesystem metadata (`file-object.os` 16)

**Files:**
- Modify: `crates/bsl-runtime/src/filesystem.rs` (path components, root/relative/trailing separator handling, metadata times, current-directory helpers)
- Modify: `crates/bsl-runtime/src/runtime.rs` (File members/methods, globals/builtins `Дата` string/component constructor (1 required + optional args per existing `Дата(...)` calls), `ТекущийКаталог`, `УстановитьТекущийКаталог`, `КаталогПрограммы`, `ПолучитьРазделительПути`, `ЭтоФайл`/`ЭтоКаталог`, time getters; `Приостановить` if not in Task 1; `СистемнаяИнформация` with empty `ИменаЛогическихДисков` so creation-time test returns early deterministically; `ИнформацияОДиске` can remain unknown `Новый` type as long as the never-executed path compiles)
- Modify: `crates/bsl-conformance/src/registry.rs` (new globals/types needed by `file-object.os`: register `Дата` global function (at least 1 required + optional args matching existing usages), `ТекущийКаталог`, `УстановитьТекущийКаталог`, `КаталогПрограммы`, `ПолучитьРазделительПути`, `Приостановить` if not Task 1; existing `Новый ИнформацияОДиске` unresolved class must compile when unreachable or be registered if required)
- Modify: `crates/bsl-runtime/tests/script_instance.rs`, `crates/bsl-conformance/tests/script_model.rs` (update existing placeholder File type/path assertions to new `Файл` object contract; keep prior reference tests green)
- Tests: extend `crates/bsl-runtime/tests/filesystem_text.rs` / new VM test covering `file-object.os` behaviors
- Reference target: `C:/w/onescript/OneScript/tests/file-object.os` (16 tests)

**Interfaces:**
- Consumes Task 1 `File` heap object, `sanitize_path`, `TextWriter`/`TextReader`, harness, filesystem helpers.
- Produces:
  - Exact path semantics from `file-object.os`: `Файл.Путь` returns parent directory with trailing separator on non-root paths (including for a directory path), root path itself (`/` or `C:\`) for roots, empty for relative single-component; `ПолноеИмя` preserves full path string; `Имя` last component (trailing separator ignored); `ИмяБезРасширения` file stem; `Расширение` includes leading dot or empty; `Новый Файл("")` all path properties empty and `Существует()` false. `Файл.Каталог` remains non-trailing parent for compatibility with existing tests.
  - `Файл.Существует()` live existence (file or directory); `Размер()` file length (directories may 0); `ЭтоФайл()`/`ЭтоКаталог()` raise BSL error on nonexistent path and return bool for existing path (directory test expects existing directory `ЭтоКаталог` true; file-object nonexistent test expects both raise); `ПолучитьВремяИзменения()`/`ПолучитьВремяСоздания()` return Date values (or Date/Undefined per reference; directory modification time non-Undefined; update on write/open). For M3c1 `СистемнаяИнформация.ИменаЛогическихДисков` is intentionally empty so the creation-time branch in `file-object.os` returns early deterministically (its `ИнформацияОДиске` loop is not entered); still implement time getters and Date comparisons in harness for correctness/future work.
  - `ТекущийКаталог()` (0 args) returns current dir without trailing separator (except root), `УстановитьТекущийКаталог(path)` changes process current dir (handling relative `".."`, sanitize NUL), `КаталогПрограммы()` returns executable directory without trailing separator, `ПолучитьРазделительПути()` returns `\`/`/` string; `Приостановить(ms)` sleeps; `СоздатьКаталог` creates missing dir and succeeds if exists; `УдалитьФайлы` removes file/dir; `НайтиФайлы` matches directory entries and returns File objects (for null-character test mask exact filename). `КаталогВременныхФайлов()` returns temp dir with trailing separator.
  - Registry/runtime `Дата` global function: register at compile time (at least 1 required + optional args matching usage `Дата(Формат(...))` and component form `Дата(Год, Месяц, День, Час, Минута, Секунда)`), implement parsing string date/time / components consistent with existing date literal/date constructors so `file-object.os` compiles and `Дата(Формат(...))` works. `Новый ИнформацияОДиске` is unreachable in M3c1 due empty disk list and may remain unresolved-class per M3b-1 behavior; if binder requires registration, add minimal stub type. `СистемнаяИнформация.ВерсияОС` returns `Windows`/`Linux`; `ИменаЛогическихДисков` empty Array.
  - Harness comparison methods `ПроверитьБольше`/`ПроверитьМеньше`/`ПроверитьБольшеИлиРавно`/`ПроверитьМеньшеИлиРавно` support numeric and Date values.
  - Update existing workspace tests in `crates/bsl-runtime/tests/script_instance.rs`, `crates/bsl-conformance/tests/script_model.rs` where they asserted placeholder Structure/type or nontrailing `Файл.Путь`; keep `ТекущийСценарий().Каталог` behavior compatible with prior reference tests.
- [ ] **Step 1: Write failing tests** for path components (root/relative/trailing slash/empty), live existence create/delete, directory/file type errors on nonexistent, size, time getters, `ТекущийКаталог`/`УстановитьТекущийКаталог`/`КаталогПрограммы`/`ПолучитьРазделительПути`, `НайтиФайлы` and directory creation.
- [ ] **Step 2: Run RED** (`cargo test -p bsl-runtime --test filesystem_text`, `bslco test file-object.os`); expected failures for missing semantics.
- [ ] **Step 3: Implement** path/file metadata and globals; verify every assertion in `file-object.os`; pay attention to Windows vs Linux separators and root paths; avoid caching metadata; use `std::fs` only. Ensure `Приостановить` doesn't block tests unnecessarily (only 3000ms where creation test runs and guard may skip).
- [ ] **Step 4: Verify** focused tests + `cargo test` warning-free + `file-object.os` 16/16 + Task 1 targets still green + prior reference suites.
- [ ] **Step 5: Commit** `feat(runtime): complete File path, metadata and directory helpers`.

---

### Task 3: BSL `Формат` number/boolean/date formatter (`formatting.os` 16 Windows / 13 Linux)

**Files:**
- Create: `crates/bsl-runtime/src/format.rs` (format directive parser, number/boolean/date formatter, locales/month names)
- Modify: `crates/bsl-runtime/src/lib.rs` (module declaration)
- Modify: `crates/bsl-runtime/src/runtime.rs` (replace placeholder `"формат"` builtin with real formatter; ensure `СтрНачинаетсяС`/existing helpers accessible; maybe `ЗначениеЗаполнено` etc if needed)
- Modify: `crates/bsl-runtime/src/ops.rs` (normalize trailing decimal point in `parse_number_text`/`builtin_number` path for `Число("17.")`, preserving `Decimal::parse` rejection of `"1."` asserted by existing workspace tests; expose `pub(crate)` date helpers if needed)
- Modify: `crates/bsl-conformance/src/registry.rs` (any arity/alias adjustments if needed; `Формат` already registered 1..2)
- Tests: new `crates/bsl-runtime/tests/formatting.rs` reproducing each table-driven case from `formatting.os`
- Reference target: `C:/w/onescript/OneScript/tests/formatting.os` (16 tests on Windows; 13 on Linux because `#Если Не Linux` excludes `ЛокальнаяДатаВремя`, `ДлинныйФорматЛокальнойДаты`, `ЛокальноеВремя`)

**Interfaces:**
- Consumes: `Decimal` public `mantissa()`/`scale()` accessors, existing date conversion (`days_from_civil`/`civil_from_days` in `ops.rs`; make `pub(crate)` helpers as needed), `Value`, `HeapObject`, `Runtime::alloc_string`, locale/date/time.
- Produces:
  - `pub(crate) fn format_value(runtime: &mut Runtime, value: Value, format: &str) -> Result<Value, RuntimeError>` or `format_text` helper called by `Формат`; also `Число` trailing-dot normalization before `Decimal::parse` without relaxing `Decimal::parse` itself.
  - Parser for semicolon-separated directives: trim whitespace; split on unquoted `;`; key/value around first unquoted `=`; values may be single-quoted with `''`/doubled-quote escape and can contain `;,:,`; keys case-insensitive (Russian/English `L`/`Л`); flags without `=` (e.g. `ЧГ`, `ЧВН`) are distinguished from explicit empty (`ЧВН=`); duplicate keys last wins. Recognize `БИ`, `БЛ`, `ЧЦ`, `ЧДЦ`, `ЧН`, `ЧВН`, `ЧГ`, `ЧРГ`, `ЧРД`, `ЧО`, `ДП`, `ДЛФ`, `ДФ`, locale `L`/`Л` (`en_US`, `ru_RU`).
  - Number formatter operating on Decimal sign/digits (no `f64`), exact rules from Review Focus #4: saturation to all 9s when integer width exceeded; width counts digits only; default fraction 0 when `ЧЦ` explicit unless `ЧДЦ` given, otherwise natural scale; effective fraction `min(ЧДЦ,ЧЦ)` when positive width; integer capacity `max(ЧЦ-ЧДЦ,0)` suppressing leading zero when 0; zero semantics omitted `ЧН` -> empty with explicit `ЧЦ` else `"0"`, explicit `ЧН=`/`"0"` -> `"0"`, explicit quoted text literal; keep existing workspace `Формат(0,"ЧГ=") == "0"`/`Формат(5000,"ЧГ=") == "5000"`; `ЧВН` bare flag disables leading zeros, explicit empty/`0`/`9` enables them; apply leading zeros before grouping; `ЧГ` first number rightmost group, second repeating group (ignore later; 0/empty disables; default grouping 3 with locale); `ЧРГ`/`ЧРД` first character only, empty/unquoted-empty locale fallback (`en_US` `,`/`.`; `ru_RU` NBSP/`,`), `ЧРД=0` literal `0`; `ЧО` mapping 0 `(num)`,1 `-num`,2 `- num`,3 `num-`,4 `num -`, other nonzero/7 -> `-num`; huge widths up to 112/fraction 40 pad zeros without numeric overflow.
  - Boolean formatting: `БИ`/`БЛ` return literal quoted values if present else `Истина`/`Ложь`; `ЧГ=0` on bool falls back to stringification (`Формат(Да,"ЧГ=0") == Строка(Да)`).
  - Date formatting: treat both `ValueTag::EmptyDate` and `0001-01-01 00:00:00` (including literal `'00010101'`) as empty date; empty date output is empty by default, `ДП` replaces output even without `ДФ`, `ЧГ=0` on empty date returns empty; localized `ДЛФ`: `Д` `дд.ММ.гггг`, `ДВ` date + space + `ч:мм:сс` (hour unpadded), `В` `ч:мм:сс`, `ДД` `д <full genitive month> гггг г.` (`7 февраля 2014 г.` ru_RU), `ДДВ` `ДД` + space + time; arbitrary `ДФ`: `д`/`дд` day, `М`/`ММ` month numeric, `МММ`/`ММММ` short/full month names per locale, `г`/`гг`/`гггг` year, `ч`/`чч` hour (support uppercase `Ч` from reference), `м`/`мм` minute (case-distinct from `М`), `с`/`сс` second, `р` emits fractional digit `0`; literal chars stripped of quotes; month names ru_RU/en_US.
  - `Формат` on String returns value; on Undefined/Omitted/Null returns empty; malformed formats must not panic; errors as BSL exceptions only where reference expects none.
- [ ] **Step 1: Write failing tests** in `crates/bsl-runtime/tests/formatting.rs` covering representative + edge assertions from `formatting.os` (boolean, locale, size/rounding/truncation, fraction separators, grouping sequences, leading zeros, zero presentation, negative presentation, huge width 112/40, empty date, local date/time/long date, arbitrary date tokens/month names, fractional placeholders).
- [ ] **Step 2: Run RED** (`cargo test -p bsl-runtime --test formatting`), expected failures (placeholder `Формат` returns value string).
- [ ] **Step 3: Implement** `format.rs` + runtime hook; iterate against `bslco test C:/w/onescript/OneScript/tests/formatting.os` until all 16 tests pass on Windows (13 Linux); do not modify tests.
- [ ] **Step 4: Verify** `cargo test` warning-free; formatting target 16/16 (or 13/13 on Linux); prior targets/suites green.
- [ ] **Step 5: Commit** `feat(runtime): implement BSL Формат number, boolean and date formatting`.

---

### Task 4: Conformance `reference_m3c1` suite, README, full verification

**Files:**
- Create: `crates/bsl-conformance/tests/reference_m3c1.rs`
- Modify: `README.md`
- Possibly adjust `crates/bsl-conformance/src/registry.rs` / compile matrix test if Task 1-3 left registry entries uncovered.

**Interfaces:**
- Consumes: `bsl_conformance::run_test_file`; Tasks 1-3.
- Produces: ignored `m3c1_reference_tests_pass_on_vm` reading `BSLCO_REFERENCE_TESTS` and asserting:
  - `formatting.os`: expected tests = 16 on non-Linux, 13 on Linux (`#[cfg(target_os = "linux")]` or runtime `cfg!`); 0 failed, `ok()`, checks > 0
  - `file-object.os`: 16 tests, 0 failed, `ok()`, checks > 0
  - `temp-files.os`: 5 tests, 0 failed, `ok()`, checks > 0
  - `encodings.os`: 1 test, 0 failed, `ok()`, checks > 0
  - `null-character-handling.os`: 3 tests, 0 failed, `ok()`, checks > 0
- [ ] **Step 1: Add `reference_m3c1.rs`** mirroring existing reference test style; compute formatting expected count portably (13 on Linux, 16 otherwise); no external absolute paths in non-ignored workspace tests.
- [ ] **Step 2: Run ignored suite** `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3c1 -- --ignored --nocapture`; expected 5 files green, 41 tests on Windows (38 on Linux), all failed_tests=0.
- [ ] **Step 3: Full verification** from `C:/w/rust/bslco`:
  - `cargo test`
  - `reference_m2`, `reference_m3`, `reference_m3b`, `reference_m3b2`, `reference_m3b3` ignored suites
  - new `reference_m3c1` ignored suite
  - `parse_all` ignored (186 files, 2 expected errors)
  Expected all green, warning-free.
- [ ] **Step 4: Update README** status line with M3c-1 `Формат`, file/text/encoding/temp/NUL primitives; list new reference files/counts (41 Windows / 38 Linux; cumulative 29 reference files / 351 tests Windows (or 348 Linux) — keep wording accurate with previous 24 files/310 tests); add `reference_m3c1` command.
- [ ] **Step 5: Commit** `test(conformance): add M3c-1 formatting and file primitives reference acceptance`.

---

## Execution Notes

- Tasks are sequential; Task 2/3 share `crates/bsl-runtime/src/runtime.rs` exhaustive match/constructors with Task 1, so do not parallelize.
- Plan review must happen before implementation; implementers must not modify spec/plan/reference tests.
- Add tests for every Review Focus item in the task that owns it.
