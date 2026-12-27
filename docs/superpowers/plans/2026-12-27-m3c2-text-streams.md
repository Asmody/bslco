# M3c-2: Text Streams (`ЧтениеТекста` / `ЗаписьТекста`) and Stream Primitives Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the unmodified `text-read.os` (11 tests) and `text-write.os` (21 tests) reference suites pass on the VM (32 new tests), while keeping all 521 workspace tests, all 351 previous reference tests (29 files), and parse-all green.

**Architecture:** Extend `bsl-runtime` with minimal stream/memory/binary primitives needed by the reference tests (`ПотокВПамяти`, `ДвоичныеДанные`, `ЗаписьДанных`, `ПозицияВПотоке`) plus a runtime-level open-file lock registry for `Монопольно`; replace the simple `TextReader`/`TextWriter` file-only behavior with full text-stream state supporting files and memory streams, encodings (UTF-8/no-BOM/BOM, windows-1251), configurable line/section separators, reopen between file/stream, and exact reference error messages. Update the conformance harness/VM bridge so `ПроверитьКодСОшибкой` compiles invalid snippets AND executes valid snippets to verify expected runtime exceptions.

**Tech Stack:** Rust 1.101.0, edition 2021, existing workspace crates only (`bsl-runtime`, `bsl-vm`, `bsl-conformance`, `bsl-cli`); `bsl-runtime` std-only.

**Spec:** [docs/superpowers/specs/2026-12-25-bsl-native-design.md](../specs/2026-12-25-bsl-native-design.md)

## Global Constraints

- Clean-room: do not copy code from the C# OneScript project; `C:/w/onescript/OneScript/tests` and fixtures are read-only behavioral oracle. Never modify or vendor reference tests.
- Work only in `C:\w\rust\bslco`. No external crates; `bsl-runtime` depends only on `std`.
- Do not modify spec/plan documents during implementation; implementers report discrepancies. No subagents inside implementers.
- Verify with `cargo test` (warning-free). Reference suites are ignored and gated by `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests`.
- Keep prior reference suites green: `reference_m2` (3), `reference_m3` (136), `reference_m3b` (17), `reference_m3b2` (111), `reference_m3b3` (34), `reference_m3c1` (41 Windows/38 Linux), plus `parse_all` (186 files, 2 expected-error fixtures).
- All filesystem paths go through the existing first-NUL truncation/sanitization; no hardcoded external paths in non-ignored tests; reference test counts/assertions must stay exact (text-read 11, text-write 21).

## Review Focus

1. **`ПроверитьКодСОшибкой` semantics:** Invalid snippets must still report compile/bind/lower diagnostics with existing `CompileError::Display` text (existing test asserts `"Ошибки на этапе 'parse'"`); valid snippets must execute their module body in a fresh runtime/VM with standard registry/globals and catch a BSL error whose description is matched as a substring (`"Ошибка обращения к закрытому потоку"`, `"Попытка записи в поток не поддерживающий запись"` in `text-write.os`). Increment exactly one check per call; a valid snippet that succeeds must still produce a failure message containing the expected substring (existing harness expectation); preserve argument validation; do not execute snippets that fail compile; add tests for compile-error, runtime-BSL-error, success-without-error and non-string arguments. Requires a public `Vm::run_module_body`/`run_main`-style API and in-memory source compilation producing `VmProgram` while keeping stage-labeled compile errors (`crates/bsl-vm/src/vm.rs` must be modified).
2. **Memory/binary stream primitives:** concrete single-threaded shared state design: `MemoryStreamState` holds `Rc<RefCell<MemoryStreamInner>>` shared by the stream object and its read-only view (and no untraced `Value` children; GC/exhaustive matches in `heap.rs`/`ops.rs`/`runtime.rs` updated; GC-relevant test/GC stress covers stream view + text objects). `ПотокВПамяти` minimal APIs used by the 32 tests: `Новый ПотокВПамяти()` (0 args; cut optional buffer/capacity extras for this wave), `Перейти(offset, position_kind)` with `ПозицияВПотоке` enum member order `Начало=0`, `Конец=1`, `Текущая=2` (member values are enum/structure objects, not raw ints), `Размер() -> i64`, `Закрыть()` idempotent, `ПолучитьПотокТолькоДляЧтения()` returns read-only view sharing data/position and closed state; reads use the shared stream's **current position at read time** (not a snapshot at `ЧтениеТекста` construction—tests call `Перейти(0, Начало)` after constructing reader). Shared closed state: read/write after close raises exact `"Ошибка обращения к закрытому потоку"`; write via read-only view raises exact `"Попытка записи в поток не поддерживающий запись"`. `ЗаписьТекста.Закрыть()` must **not** close the underlying memory stream. `ДвоичныеДанные(path)` reads path bytes (sanitized path) for `templateslib/TemplateData.txt`; `ЗаписьДанных(stream[, "UTF-8"])` + `Записать(ДвоичныеДанные)` writes raw bytes at current position without adding BOM and without closing the stream. No other binary/stream methods (`ЗакрытьИПолучитьДвоичныеДанные`, buffer/capacity constructors, etc.) in this wave.
3. **`ЧтениеТекста` exact constructor/Open contract (11 `text-read.os` tests):** constructor overloads `Новый ЧтениеТекста()` (unopened; methods fail appropriately, `Открыть(...)` works), `Новый ЧтениеТекста(source[, encoding[, line_delimiter[, eol_delimiter[, exclusive]]]])` with omitted positions; `Открыть` accepts same forms. Source is file path or memory stream (stream read position read at read time). Exact arg model: arg3 = `lineDelimiter` (default LF) used by `ПрочитатьСтроку` to split returned text; arg4 = `eolDelimiter` (default CRLF) recognized/converted to LF by `Прочитать`/`ПрочитатьСтроку`; `AnalyzeDefaultLineFeed` defaults `true` and is turned off **only when the constructor explicitly receives arg3** (not by `Открыть`); when true, CR and CRLF are converted to LF before delimiter matching; when false, CRLF is preserved inside returned strings. `ПрочитатьСтроку()` returns `""` for an empty line and `Неопределено` only at EOF; `Прочитать()` returns `Неопределено` at EOF including an initially empty file; `Прочитать(limit)` counts UTF-16 characters after EOL conversion and returns up to limit chars (`Неопределено` at EOF). Encoding accepts default UTF-8/no-BOM, `"UTF-8"`, `КодировкаТекста.UTF8NoBOM`/`UTF8`/`ANSI`, BOM stripping. Exclusive/`Монопольно`: default (omitted/Неопределено) denies opening while a writer holds file open; explicit `Ложь` allows; explicit `Истина` denies; after writer closes all succeed. `Открыть` on the same reader without prior `Закрыть` must release any prior lock before acquiring the new one; failed opens must not leave stale locks; release on `Закрыть`.
4. **`ЗаписьТекста` exact constructor/Open contract (21 `text-write.os` tests):** overloads with file path or memory stream; optional positions used by tests. File arg model: arg4 = `append` bool; arg5 = file EOL replacement string (default hardcoded `"\r\n"` on all platforms); default file encoding is UTF-8 **with BOM**; `КодировкаТекста.UTF8`/`"UTF-8"` adds BOM except when `append = true` (the special case making `(Путь,"UTF-8",,Истина)` 12 bytes for `"Привет"`); `КодировкаТекста.ANSI`/`"windows-1251"` writes cp1251 bytes; default file writer of `"---"` produces 6 bytes (BOM+3). Stream arg model: arg4 = EOL replacement string (default CRLF), arg5 = `writeBom` bool (default false); `(Поток,,,,Истина)` produces 15 bytes for `"Привет"` (UTF-8 BOM+12). `Записать` replaces only `\n` with EOL replacement (not `\r`); `ЗаписатьСтроку` appends `lineDelimiter` (default LF) through `Записать`; writes are immediate/unbuffered (file `Размер()` observes 6 bytes right after `Записать("---")`). No-arg constructor yields unopened writer whose `Записать`/`ЗаписатьСтроку` raise exact `"Файл не открыт"`; closed stream constructor succeeds but first write raises `"Ошибка обращения к закрытому потоку"`; read-only view write raises `"Попытка записи в поток не поддерживающий запись"`. `Открыть` can switch target file↔stream (releases old file lock before switching; tests expect previous target retains earlier content, new target receives subsequent content), resets closed/unopened state, and closes/reopens appropriately. `Закрыть` idempotent, releases file locks, does not close underlying memory stream.
5. **Encoding, CWD and existing-test compatibility:** implement UTF-8 with/without BOM and windows-1251 encode/decode sufficient for Cyrillic (`"Привет"` round-trip; 12 UTF-8 bytes, 6 cp1251 bytes); add `КодировкаТекста.UTF8` alongside `ANSI`/`UTF8NoBOM` in `Runtime::install_standard_globals`; reader strips BOM; default file writer is UTF-8-with-BOM/CRLF per reference (update M3c1 workspace tests in `crates/bsl-runtime/tests/filesystem_text.rs` and `crates/bsl-runtime/tests/reflection_enums.rs` that expected LF/no-BOM/old constructor failures/empty-file read `""`; preserve `encodings.os`, `temp-files`, `file-object`, `null-character` and all prior reference suites). Reference `text-read.os` uses relative fixture paths `testdata/ObjectModule.txt` and `./templateslib/TemplateData.txt`; serialize `run_test_file` with a process-global mutex and set process CWD to the test file's parent directory for the duration with RAII restore (canonicalize test path before chdir) so reference tests run from the tests root consistently on Windows/Linux; `text-write.os` uses `КаталогИсходников()` from `ТекущийСценарий` and must keep working with the restored/active CWD.

---

### Task 1: Stream/memory/binary primitives and `ПроверитьКодСОшибкой` runtime execution

**Files:**
- Create: `crates/bsl-runtime/src/streams.rs` (memory stream, binary data, data writer, stream APIs)
- Modify: `crates/bsl-runtime/src/heap.rs` (new `MemoryStream`/`BinaryData`/`DataWriter` heap variants/states; GC leaf handling; no untraced heap Values inside shared stream state)
- Modify: `crates/bsl-runtime/src/runtime.rs` (constructors/members/methods/new_object/builtins/globals/exhaustive matches; install `ПозицияВПотоке` and `КодировкаТекста.UTF8`)
- Modify: `crates/bsl-runtime/src/ops.rs` (`type_name`, `value_to_string`, `values_equal`, canonical labels for new types)
- Modify: `crates/bsl-runtime/src/filesystem.rs` (encoding helpers/placeholder updates as needed; file-open tracking registry added in Task 2)
- Modify: `crates/bsl-vm/src/vm.rs`, `crates/bsl-vm/src/lib.rs` (public `run_module_body`/`run_main`-style entry for executing a compiled snippet module body; keep existing call/export APIs unchanged)
- Modify: `crates/bsl-conformance/src/harness.rs`, `crates/bsl-conformance/src/compile.rs`, `crates/bsl-conformance/src/report.rs` (runtime `ПроверитьКодСОшибкой`: validate source preserving `CompileError::Display` stage labels; on valid source compile to a fresh `VmProgram` and run module body via new VM entry with standard globals/registry; catch BSL error description and check substring; one check per call; valid-no-error failure message contains expected; serialize `run_test_file` CWD against a global mutex and set CWD to test file parent with RAII restore)
- Modify: `crates/bsl-conformance/src/registry.rs` (register `ПотокВПамяти`, `ДвоичныеДанные`, `ЗаписьДанных`, `ПозицияВПотоке` global property with exact arities/aliases; add `КодировкаТекста.UTF8`)
- Modify: `crates/bsl-conformance/tests/compile.rs` (update registry matrix with new types/global property/`UTF8` member)
- Modify: `crates/bsl-runtime/tests/filesystem_text.rs`, `crates/bsl-runtime/tests/reflection_enums.rs` (update old placeholder assertions for no-arg constructors, default writer BOM/CRLF, cp1251/UTF-8 encoding, empty-file read semantics per reference contract; add stream tests)
- Tests: new `crates/bsl-runtime/tests/streams.rs`, `crates/bsl-conformance/tests/check_code_error.rs` or extend harness tests; VM test for stream operations
- Reference/behavior coverage: foundation for `text-read.os`/`text-write.os`; preserves existing `engine-behaviors`/iterator/directives compile-error checks.

**Interfaces:**
- Consumes: existing `HeapObject`, `Runtime` allocation/dispatch, `bsl-conformance::compile`, `bsl-conformance::harness::UnitTestHost/UnitTestState`, `bsl-vm::Vm`/`VmProgram`/standard registry, existing filesystem path/encoding helpers.
- Produces:
  - Concrete single-threaded memory stream state: `MemoryStreamInner { data: Vec<u8>, pos: usize, closed: bool }` held in `Rc<RefCell<MemoryStreamInner>>`; `HeapObject::MemoryStream(MemoryStreamState { inner: Rc<RefCell<...>>, writable: bool })`; `ПолучитьПотокТолькоДляЧтения()` returns another `MemoryStream` heap object sharing the same `Rc` with `writable=false` (shared data/position/closed). `HeapObject` derive `Clone`/`PartialEq` compatibility via pointer-identity wrapper or custom PartialEq as needed; update all exhaustive matches (`heap.rs`, `ops.rs`, `runtime.rs` including ref/index paths, `classify_object`, `member_get/member_set/call_method/new_object/call_builtin`). GC: heap objects remain leaves; shared state contains no heap `Value`s, so no child tracing; add GC-stress/manual collect test that stream/view/text objects remain alive via VM roots.
  - `ПотокВПамяти` minimal APIs: `Новый ПотокВПамяти()` (0 required args), `Перейти(offset, position_kind)` accepting `ПозицияВПотоке` enum values in order `Начало=0`, `Конец=1`, `Текущая=2`; `Размер() -> i64`; `Закрыть()` idempotent; `ПолучитьПотокТолькоДляЧтения()`; closed read/write raises exact BSL `"Ошибка обращения к закрытому потоку"`; write on read-only view raises exact `"Попытка записи в поток не поддерживающий запись"`. No buffer/capacity constructors, no `ЗакрытьИПолучитьДвоичныеДанные`, no extra position modes in this wave.
  - `ДвоичныеДанные(path)` reads file bytes (path sanitized at first NUL; used by `templateslib/TemplateData.txt`); `ЗаписьДанных(stream[, "UTF-8"])` + `Записать(ДвоичныеДанные)` writes raw bytes at current stream position without adding BOM and without closing the stream. `ПозицияВПотоке` installed as enum/Structure global property (not raw ints) and registered.
  - `ПроверитьКодСОшибкой` runtime path: preserve existing compile error formatting exactly (`CompileError::Display`, including `"Ошибки на этапе 'parse'"`); if `validate_source`/compile reports errors, compare expected substring without execution; else compile source to fresh `VmProgram`/`Runtime`/`Vm` with standard globals+registry, run module body (`Vm::run_module_body`-style public method), on BSL error compare `value_to_string` description substring, on success push failure message containing expected substring; increment one check; retain argument type errors; added tests for compile error, runtime error, success-without-error, non-string args. Existing `harness.rs`/engine tests must stay green.
  - `run_test_file_inner` CWD setup: canonicalize test path first, acquire global mutex, set current dir to test file parent for test duration, restore previous dir via RAII even on errors/panics; ensures relative fixture paths in `text-read.os` resolve on Windows/Linux. `bslco test` and GC-stress runner use same entry.
  - Registry compile matrix updated deterministically (types `ПотокВПамяти`, `ДвоичныеДанные`, `ЗаписьДанных`, global property `ПозицияВПотоке`, `КодировкаТекста` enum values including `UTF8`; aliases/arities consistent with runtime).
- [ ] **Step 1: Write failing tests** (`streams.rs`, harness/VM tests) covering stream/view/position/closed/read-only errors, binary data path bytes, data writer raw bytes, harness `ПроверитьКодСОшибкой` compile/runtime/success/non-string, CWD fixture resolution with relative path; run RED.
- [ ] **Step 2: Implement** streams/binary primitives, runtime dispatch, globals/registry, VM module-body entry, compile/run harness path, report CWD guard; keep existing `engine-behaviors` compile-error checks green.
- [ ] **Step 3: Verify** focused tests, `cargo test` warning-free, existing `reference_m3c1` and prior reference suites green.
- [ ] **Step 4: Commit** `feat(runtime): add memory/binary stream primitives and runtime ПроверитьКодСОшибкой`.

---

### Task 2: Full `ЧтениеТекста` semantics (`text-read.os` 11 tests)

**Files:**
- Modify: `crates/bsl-runtime/src/filesystem.rs`, `runtime.rs`, `heap.rs`, `ops.rs` (TextReader state, constructors/Open/methods, file lock/exclusive registry, exact separator/encoding logic, open-file tracking)
- Modify: `crates/bsl-runtime/src/filesystem.rs`/`runtime.rs` for the minimal `ЗаписьТекста` argument plumbing needed by `text-read.os` fixtures (writer separator constructor arg; full writer behavior completed in Task 3)
- Modify: `crates/bsl-conformance/src/registry.rs` if constructor/arity metadata needs adjusting
- Modify/update tests: `crates/bsl-runtime/tests/filesystem_text.rs`, `crates/bsl-runtime/tests/reflection_enums.rs` old assertions where reference semantics differ; new `crates/bsl-runtime/tests/text_reader.rs`; VM test
- Reference target: `C:/w/onescript/OneScript/tests/text-read.os` (11 tests)

**Interfaces:**
- Consumes Task 1 `MemoryStream`, `BinaryData`, `ЗаписьДанных`, `ПроверитьКодСОшибкой`, existing `ЗаписьТекста`; Task 2 adds minimal writer separator plumbing needed for its fixtures (Task 3 completes writer).
- Produces:
  - Full `ЧтениеТекста` object supporting file path or memory stream source. Constructor/Open exact argument model from Review Focus #3: positional args `(source, encoding, lineDelimiter, eolDelimiter, exclusive)`; `Новый ЧтениеТекста()` unopened; `Открыть` accepts same forms and can be called repeatedly on an existing object (reopening from start); `Закрыть` idempotent. `lineDelimiter` (arg3, default LF) splits text returned by `ПрочитатьСтроку`; `eolDelimiter` (arg4, default CRLF) is recognized/converted to LF by `Прочитать`/`ПрочитатьСтроку`; `AnalyzeDefaultLineFeed` defaults true, becomes false **only when constructor explicitly receives arg3** (not via `Открыть`); true converts CR/CRLF to LF before matching, false preserves CRLF inside returned strings. This exact model must reproduce all constructor/Open custom-separator tests in `text-read.os`.
  - Reading semantics: `ПрочитатьСтроку()` returns next line (empty line -> `""`, EOF -> `Неопределено`, repeated EOF -> `Неопределено`); `Прочитать()` returns remaining text or `Неопределено` at EOF **including initially empty file**; `Прочитать(limit)` returns up to limit UTF-16 characters after EOL conversion (`Неопределено` at EOF). Stream reads use shared stream current position at read time (not snapshot at open); tests construct reader then `Перейти(0, Начало)`. Encoding accepts default UTF-8 (strip BOM on read), `"UTF-8"`, `КодировкаТекста.UTF8NoBOM`/`UTF8`/`ANSI`, and BOM stripping; implement cp1251 decode needed for tests.
  - Lock/exclusive semantics with Runtime open-file registry: writer holding file open blocks exclusive reader open (explicit true or omitted/default `Неопределено` -> BSL exception caught by caller), explicit `Ложь` allows opening; after writer closes all forms succeed. `Открыть` on same reader without prior `Закрыть` releases prior lock before acquiring new; failed opens must not leave stale locks; `Закрыть` releases; reader/writer switching targets releases old file lock. `Эксклюзив` behavior tested via `УдалосьОткрытьИПрочитать` with default/explicit/omitted.
  - Update existing workspace tests that contradict reference semantics: `filesystem_text.rs` no-arg constructors now succeed (unopened), empty-file `Прочитать()` -> `Неопределено`; writer default/encoding expectations updated in Task 3/this task as needed. Keep `encodings.os`, `text` fixtures and prior reference suites green.
  - `text-read.os` 11/11 via `bslco test`; prior refs green.
- [ ] **Step 1: Write failing tests** covering exact default/custom separator matrix, AnalyzeDefaultLineFeed constructor-vs-Open behavior, empty/EOF/limit reads, stream current-position reads, encoding/BOM/cp1251, lock exclusivity/release/reopen; run RED.
- [ ] **Step 2: Implement** reader state/methods, minimal writer fixture arg support, encoding decode, and file locks; iterate against `text-read.os` until 11/11; never modify reference test.
- [ ] **Step 3: Verify** `cargo test` warning-free + text-read 11/11 + prior reference suites + existing `filesystem_text`/`temp-files`/`encodings`/`null-character` targets green.
- [ ] **Step 4: Commit** `feat(runtime): implement full ЧтениеТекста stream, separator and exclusivity semantics`.

---

### Task 3: Full `ЗаписьТекста` semantics (`text-write.os` 21 tests)

**Files:**
- Modify: `crates/bsl-runtime/src/filesystem.rs`, `runtime.rs`, `heap.rs`, `ops.rs` (TextWriter state with target file/stream, encoding/BOM/EOL/append options, closed/unopened flags; encoding helpers cp1251/UTF-8 BOM; stream write errors; lock integration)
- Modify: `crates/bsl-runtime/src/heap.rs` (`КодировкаТекста` enum includes `UTF8`, `TextEncoding` distinguishes UTF8 with BOM vs no BOM vs cp1251)
- Modify: `crates/bsl-runtime/tests/filesystem_text.rs`, `crates/bsl-runtime/tests/reflection_enums.rs` (update old writer output/BOM/encoding/empty-file assertions to reference contract)
- Modify: `crates/bsl-conformance/src/registry.rs` if needed
- Tests: extend `text_writer.rs` / `filesystem_text.rs`; VM test
- Reference target: `C:/w/onescript/OneScript/tests/text-write.os` (21 tests)

**Interfaces:**
- Consumes Task 1 streams/binary, Task 2 `ЧтениеТекста`/locks/minimal writer arg support, `ПроверитьКодСОшибкой` runtime execution.
- Produces:
  - Full `ЗаписьТекста` constructor/Open overloads per Review Focus #4. File target arg model: arg4 = `append` bool, arg5 = file EOL replacement string default hardcoded `"\r\n"`; default file encoding UTF-8 with BOM; `КодировкаТекста.UTF8`/`"UTF-8"` adds BOM except when `append = true` (special case making `(Путь,"UTF-8",,Истина)` 12 bytes for `"Привет"`); `ANSI`/`"windows-1251"` writes cp1251; `ЗаписьТекста(Путь)` default with `"---"` yields size 6 (BOM+3). Stream target arg model: arg4 = EOL replacement string default CRLF, arg5 = `writeBom` bool default false; `(Поток,,,,Истина)` writes 15 bytes for `"Привет"` (BOM+12); stream encoding supports `"windows-1251"` giving 6 bytes for `"Привет"`. Omitted optional args in any position accepted.
  - `Записать` replaces only `\n` with EOL replacement (not `\r`); `ЗаписатьСтроку` appends `lineDelimiter` (default LF) via `Записать`; writes immediate/unbuffered (file `Размер()` after `Записать("---")` is 6). `Закрыть` idempotent, releases file lock, must NOT close underlying memory stream. Constructor on closed memory stream succeeds; first write/read on closed stream raises exact `"Ошибка обращения к закрытому потоку"`; write to read-only view raises exact `"Попытка записи в поток не поддерживающий запись"`; no-arg writer unopened methods raise exact `"Файл не открыт"`.
  - `Открыть` accepts same forms, switches target file↔stream (release old file lock; previous target retains earlier bytes, new target receives subsequent writes; opening file truncates/creates unless append flag), resets unopened/closed state; reopening same reader/writer handled per lock rules. Reopen tests expect file has `"Привет1"` and stream has `"Привет2"` in both directions without cross-contamination.
  - Encoding helpers UTF-8 with/without BOM and windows-1251 encode/decode for Cyrillic; `КодировкаТекста` runtime enum includes `ANSI`, `UTF8NoBOM`, `UTF8`; default file writer is UTF-8-with-BOM/CRLF; reader strips BOM; `encodings.os` UTF8NoBOM behavior remains green.
  - Update workspace tests that expected old M3c1 behavior (default writer no-BOM/LF, ANSI read UTF-8 bytes, no-arg constructor errors, old sizes); update `filesystem_text.rs`/`reflection_enums.rs`.
  - `text-write.os` 21/21 via `bslco test`; all prior targets/suites green.
- [ ] **Step 1: Write failing tests** for exact file/stream arg models, default BOM/CRLF and append exception, immediate writes/file sizes, cp1251/UTF-8 byte counts, stream BOM/read-only/closed errors, reopen file↔stream, separator translation/round-trip (`ПС`, `ВК+ПС`, `ВК`), unopened errors; run RED.
- [ ] **Step 2: Implement** writer full semantics + encoding/separators/locks; iterate against `text-write.os` until 21/21.
- [ ] **Step 3: Verify** `cargo test` warning-free + text-write 21/21 + text-read 11/11 + prior targets/suites green.
- [ ] **Step 4: Commit** `feat(runtime): implement full ЗаписьТекста encoding, stream and separator semantics`.

---

### Task 4: Conformance `reference_m3c2` suite, README, full verification

**Files:**
- Create: `crates/bsl-conformance/tests/reference_m3c2.rs`
- Modify: `README.md`
- Modify: `crates/bsl-conformance/tests/compile.rs` registry matrix (definite; entries added in Task 2/3).

**Interfaces:**
- Consumes `bsl_conformance::run_test_file`; Tasks 1-3.
- Produces: ignored `m3c2_reference_tests_pass_on_vm` reading `BSLCO_REFERENCE_TESTS`, asserting:
  - `text-read.os`: 11 tests, 0 failed, `ok()`, checks > 0
  - `text-write.os`: 21 tests, 0 failed, `ok()`, checks > 0
- [ ] **Step 1: Add reference_m3c2.rs** mirroring existing reference tests; exact file/count assertions.
- [ ] **Step 2: Run ignored suite** expected 2 files / 32 tests green.
- [ ] **Step 3: Full verification** from `C:/w/rust/bslco`: `cargo test`; ignored reference suites `reference_m2`, `reference_m3`, `reference_m3b`, `reference_m3b2`, `reference_m3b3`, `reference_m3c1`, `reference_m3c2`; `parse_all` (186 files, 2 expected errors). All green, warning-free.
- [ ] **Step 4: Update README** status line with M3c-2 text streams/stream primitives; new counts (32 tests; cumulative 31 reference files / 383 tests Windows, 380 Linux vs previous 29/351/348); add `reference_m3c2` command.
- [ ] **Step 5: Commit** `test(conformance): add M3c-2 text stream reference acceptance`.

---

## Execution Notes

- Tasks are sequential (shared `runtime.rs`/`filesystem.rs`/heap variants and locks); do not parallelize.
- Plan review must happen before implementation; implementers must not modify spec/plan/reference tests.
- Every Review Focus item must have a covering test in the task that owns it; run full `cargo test` and prior reference suites after each task.
