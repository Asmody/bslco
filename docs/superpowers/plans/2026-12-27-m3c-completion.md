# M3c Completion: Remaining Reference Waves Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Complete the remaining M3c reference waves on the VM (`date-behavior.os` 20, `math.os` 1, `regex.os` 10, `text-document.os` 16, `global-funcs.os` 75 active tests = **122 tests**) and add the four static-compatible files to the static AOT reference suite, keeping the static-only AOT policy, clean-room rules, GC-stress parity and all existing suites green.

**Architecture:** Add std-only runtime modules for fractional date/time ticks and JSON/XML date helpers, regex (UTF-16 engine + collection objects), text document/Base64/BinaryData/UUID utilities, XML/fill-properties/URL helpers, math/string/symbol globals, error-info/rich-description model with raise source spans, and filesystem/HTTP/start-script/harness support. Implement shared runtime behavior once (`bsl-runtime`/`bsl-vm`/`bsl-conformance` registry) so VM and static AOT inherits builtins/objects via the existing runtime dispatch/ABI; keep VM-only dynamic setup (`ПодключитьСценарий` in `global-funcs.os`) excluded from static AOT under the existing decision policy.

**Tech Stack:** Rust 1.101.0 (edition 2021), std only, existing crates (`bsl-syntax`, `bsl-semantics`, `bsl-ir`, `bsl-abi`, `bsl-runtime`, `bsl-vm`, `bsl-conformance`, `bsl-llvm`, `bsl-cli`), existing external clang/linker toolchain for AOT tests.

**Spec:** [docs/decisions/2026-12-27-aot-dynamic-code-policy.md](../decisions/2026-12-27-aot-dynamic-code-policy.md), [docs/superpowers/specs/2026-12-25-bsl-native-design.md](../specs/2026-12-25-bsl-native-design.md) (T1/T2 scope), and [docs/m1-t2-audit.md](../m1-t2-audit.md); M4b baseline [docs/superpowers/plans/2026-12-27-m4b-static-aot-host.md](2026-12-27-m4b-static-aot-host.md).

## Global Constraints

- Work only in `C:\w\rust\bslco`; `C:/w/onescript/OneScript` and its `tests/*.os` are read-only behavioral oracle. Never copy C#/OneScript implementation code, never modify or vendor reference tests.
- No external Rust crates; `bsl-abi` stays dependency-free; `bsl-runtime` depends only on `bsl-abi` (no `bsl-vm`/`bsl-conformance`/`bsl-llvm`). Use std-only implementations and OS FFI where needed.
- Static-only AOT policy is fixed: normal/AOT-test executables contain no embedded interpreter/VM/compiler; statically known VM-only constructs stay rejected at emit; dynamic-only reference files remain VM-only. `global-funcs.os` stays VM-only because its setup uses `ПодключитьСценарий` and a dynamically loaded class; `date-behavior.os`, `math.os`, `regex.os`, `text-document.os` are static-compatible and must also run in the static AOT reference suite.
- Do not modify this plan, spec documents, reference tests, or the five decisions in the decision document during task implementation; implementers report discrepancies to the controller. Task-scoped README updates are allowed in Task 8 only.
- Implementers must not spawn subagents. Use TDD per task, keep the workspace warning-free, keep existing VM reference suites, `parse_all`, M4b static AOT suite and workspace tests green, and commit each task on the feature branch.
- No binary artifacts; do not touch `obj/` or generated outputs. Do not depend on internet access in tests: the `global-funcs.os` HTTP/HTTPS tests must run against a local std-only HTTP test server via `OS_HTTP_TEST_HOST` with deterministic GET/DELETE responses (`/get` -> 200, `/image` GET -> non-empty bytes, `/image` DELETE -> 405).
- `BSLCO_GC_STRESS=1` remains supported in VM and AOT; new heap objects/states must be GC-traced or leaf-safe, and report parity must be deterministic.

## Review Focus

- **Date ticks and precision:** 1 tick = 0.0001 s (10,000 ticks/sec); Date ± numeric rounds delta half away from zero; Date−Date returns exact numeric seconds (Int if integral, Decimal otherwise); equality/ordering use ticks; display/Строка/Формат/XML/JSON writer/JSON date reader/ПрочитатьДатуJSON truncate fractions; `Дата(1,1,1)` is a real date for JSON/XML (`0001-01-01T00:00:00`) but `ЗначениеЗаполнено` is false for year-1 date and existing Формат empty-date behavior is preserved. Date values use one consistent **naive-local epoch** convention: `Дата(...)` components encode the visible naive timestamp as epoch ticks; `ТекущаяДата` is local wall-clock now (UTC now + local offset at that instant) truncated to whole seconds, `ТекущаяУниверсальнаяДата` is UTC now truncated; file metadata getters (`Файл.ПолучитьВремяСоздания/Изменения`) convert filesystem UTC instants to the same naive-local convention, so `file-object.os` stays consistent; `МестноеВремя` adds the date-aware OS offset and `УниверсальноеВремя` subtracts it (DST-aware, inverse preserving ticks).
- **Timezone/JSON dates:** `МестноеВремя`/`УниверсальноеВремя` are date-aware OS local-time conversions (DST) and inverse; `ТекущаяДата` is local whole seconds, `ТекущаяУниверсальнаяДата` UTC whole seconds; JSON named-date parsing converts `Z`/`±HH:MM` via UTC→local, truncates fractions, and preserves default string behavior when options are absent; JSON property-name matching is case-insensitive like Structure fields.
- **Regex:** all match indices/lengths are absolute 0-based UTF-16 code-unit offsets; capture group order is group 0, unnamed captures in order, then named captures in order; default flags ignore-case=true/multiline=true and mutable properties affect subsequent operations; collections are 0-based/iterable and survive GC stress; `Заменить` expands `$N` globally; malformed patterns/properties return BSL runtime errors, never panic.
- **TextDocument/Base64/UUID:** 1-based document line methods clamp/insert/replace/delete per oracle, multi-line input splits into multiple lines, trailing file newline does not create an extra line on read, `ПолучитьТекст` joins with LF + trailing LF while default write separator is CRLF and explicit separator is honored per line, default encoding handles UTF-8/BOM/ANSI cp1251, `ИспользуемоеИмяФайла` updates on successful read/write; Base64/BinaryData/UUID round-trip and reject malformed input.
- **Global function semantics:** XML allowlist (`Строка`, `Булево`, `Число`, `Дата`, `Null`, `УникальныйИдентификатор`, `ДвоичныеДанные`, enums `ДопустимыйЗнак`/`ДопустимаяДлина`) and rejects Arrays/Structures/Maps/other enums; `ЗаполнитьЗначенияСвойств` copies intersection only (never adds receiver properties), explicit property list wins over exclusions, missing explicit property throws, fixed receiver fails, source invalid keys still validated; math precision (`Pow` integer wide 29-sig-digit decimal per-multiplication rounding vs fractional f64→15-sig-digit path, trig/log 15-sig-digit Decimal), Окр modes and string coercion, Мин/Макс mixed-type error contains `Сравнение на больше/меньше`; error descriptions satisfy rich-location invariants in both VM and AOT (identical caught `ОписаниеОшибки`/detailed strings; short uncaught messages preserved) without breaking short runtime-error strings.
- **Harness/offline/AOT:** `run_test_file` supplies sibling `testrunner.os` start metadata when present; local HTTP fixture isolates env var and server lifecycle; static AOT suite expands to 26 files / 297 Windows / 294 Linux tests while keeping dynamic `global-funcs.os` VM-only.

---

### Task 1: Fractional Date/Time, JSON/XML Dates, `Цел`, and `ПроверитьВхождение`

**Files:**
- Modify: `crates/bsl-abi/src/lib.rs` (tick accessors and docs)
- Create: `crates/bsl-runtime/src/datetime.rs`
- Modify: `crates/bsl-runtime/src/{ops.rs,format.rs,json.rs,runtime.rs,heap.rs,collections.rs,table.rs,test_host.rs,lib.rs}`, `crates/bsl-conformance/src/registry.rs`
- Update tests: `crates/bsl-runtime/tests/{value_heap.rs,aot_abi.rs,runtime_ops.rs,formatting.rs,json_reader.rs,value_table.rs}`, `crates/bsl-vm/tests/vm_features.rs`, `crates/bsl-conformance/tests/compile.rs`, add focused runtime tests.

**Interfaces:**
- `bsl-abi`:
  - `pub const DATE_TICKS_PER_SECOND: i64 = 10_000;`
  - `Value::date_ticks(ticks: i64) -> Value` and `Value::as_date_ticks(self) -> Option<i64>`. Keep `Value::date(seconds)` accepting whole seconds by storing ticks; to avoid i64 overflow, clamp seconds to the representable whole-second range (`i64::MIN / DATE_TICKS_PER_SECOND ..= i64::MAX / DATE_TICKS_PER_SECOND`, using const safe arithmetic/saturating policy documented in ABI docs) before multiplying. `as_date()` returns `ticks.div_euclid(DATE_TICKS_PER_SECOND)` for valid dates so existing whole-date ABI/VM/AOT tests remain compatible; update the existing inline `bsl-abi` min/max date test to the documented bounded contract and add tick roundtrip/extreme tests (no debug panic/overflow). Document payload change.
- `datetime.rs`/`runtime.rs`: date-time components encode naive timestamps in epoch ticks; `ТекущаяДата` = local wall-clock now as naive ticks truncated to whole seconds; `ТекущаяУниверсальнаяДата` = UTC now truncated; file metadata conversion in `filesystem.rs` uses same local-naive conversion so `Файл` times align with `ТекущаяДата`; update `filesystem_text.rs` hard-coded UTC timestamp expectation to compute the local expected value/consistency without assuming UTC (UTC+3 host must pass).
- `bsl_runtime::datetime` (std-only):
  - Tick conversion/component helpers (`TICKS_PER_SECOND = 10_000`), civil/date part conversion preserving year 1..9999, `format_iso_naive(ticks) -> String` (`YYYY-MM-DDTHH:MM:SS`, fraction truncated, 4-digit year, no zone suffix), `parse_iso_date(text) -> Result<ParsedIsoDate, RuntimeError>` (ISO naive, optional fraction truncated, `Z`, `±HH:MM`; naive vs UTC/local conversion metadata), `date_add_seconds_rounded(ticks, decimal_delta)` using decimal arithmetic to ticks rounded half away from zero, `date_diff_seconds(l, r) -> Value` (Int if integral, Decimal with up to 4 fdigits otherwise), local/UTC conversion functions via platform FFI (Windows timezone APIs / Unix libc localtime/mktime with DST; no hardcoded offset), `now_local_seconds_ticks()`, `now_utc_seconds_ticks()`.
- `bsl_runtime::ops`:
  - Update Date+number / Date-number (`Decimal`/`Int` accepted, strings if existing numeric coercion allows), Date−Date, Date comparisons `< <= > >=`, Date equality, formatting `format_date`, `ЗначениеЗаполнено` (false for year-1 date ticks as well as EmptyDate/other existing rules) to use ticks. Preserve existing short display/format behavior and existing whole-date tests.
- Registry/runtime additions (global functions by-value unless noted):
  - `Год`, `Месяц`, `День`, `Час`, `Минута`, `Секунда` (1 arg Date → integer components, fraction truncated);
  - `Цел` (1 numeric arg: Int unchanged, Decimal truncates toward zero; returns Int if fits i64 else Decimal);
  - `ТекущаяДата` (0; local wall-clock now encoded as naive ticks, truncated to whole seconds) and `ТекущаяУниверсальнаяДата` (0; UTC now naive ticks truncated to whole seconds); keep `ТекущаяУниверсальнаяДатаВМиллисекундах` (actual UTC ms epoch); update `filesystem.rs` modified/created time conversion to naive-local ticks and adjust existing tests (`filesystem_text.rs`, any date payload/comparison tests) accordingly;
  - `МестноеВремя` / `УниверсальноеВремя` (1 Date arg; preserve fractional ticks, inverse date-aware conversion);
  - `ЗаписатьJSON` (2 args: writer, value), `ПрочитатьJSON` arity **1 required + 3 optional** (args 2 flag, 3 date-property names Array, 4 `ФорматДатыJSON` value), `ПрочитатьДатуJSON` (1 required + 1 optional; ISO default; 2-arg form `(строка, ФорматДатыJSON.ISO)`), `ФорматДатыJSON` global property enum `ISO` installed in `install_standard_globals`; update registry matrix entries explicitly (`ПрочитатьJSON` 1+3, new functions/types/properties);
  - Type `ЗаписьJSON` constructible 0 args; HeapObject `JsonWriter` with text buffer/closed state; methods `УстановитьСтроку()` 0 args and `Закрыть()` 0 args returning buffered String (unlike JsonReader); serializer supports Structure/FixedStructure/Map/FixedMap/Array/FixedArray/primitives/Null/Undefined/Bool/Number/Date/EmptyDate, dates as JSON strings via `format_iso_naive`, Cyrillic/UTF-8 keys unescaped, `": "` after keys (exact substrings in `date-behavior.os`).
  - JSON reader date option: when property-name array is provided and result key matches case-insensitively, parse the string ISO only for those keys: naive → naive date whole seconds; fraction `.digits` truncated; `Z` → UTC then `МестноеВремя` conversion; `±HH:MM` → convert to UTC then local; no option/undefined/null keeps existing string behavior. `ПрочитатьДатуJSON` parses ISO string, truncates fraction, returns Date.
  - `XMLСтрока` minimal date branch in this task (Date → `format_iso_naive`; full XML conversion extended in Task 4), register `XMLСтрока` 1 arg now.
  - `UnitTestHost`: add `проверитьвхождение` method (2 args value, needle + optional message? implement required 2 and optional comment consistent with `ПроверитьРавенство`/`contains` helper) — increments checks and pushes deterministic failure when needle not contained. Used by `date-behavior.os` lines 240/241/255.
- Update conformance registry matrix tests for all new names/arities; update existing date tests intentionally where tick payload/`as_date` behavior or date formatting expectations change (do not weaken assertions; preserve existing VM/M4b behavior).

**Steps:**
- [ ] **Step 1: Add failing tests** for tick accessors/layout, rounding table from `date-behavior.os` (all ±0.00005..0.00025 cases), Date−Date fractional equality/order, year-1 JSON/XML vs Формат/ЗначениеЗаполнено, JSON writer exact substrings/no fraction/no Z, JSON named-date reader a–e and default 1/2-arg behavior unchanged, `ПрочитатьДатуJSON`, `Цел`, `ПроверитьВхождение`; also run `./target/debug/bslco.exe test C:/w/onescript/OneScript/tests/date-behavior.os` to record RED bind failure.
- [ ] **Step 2: Implement** `bsl-abi` tick accessors, `datetime.rs`, runtime/ops/format/json/heap/registry wiring, timezone FFI, test-host method, and test updates for tick compatibility.
- [ ] **Step 3: Verify** focused runtime/VM/conformance tests, `date-behavior.os` 20/20 (normal and GC-stress via conformance), existing formatting/json/date tests; then `cargo test --workspace` (warning-free). Commit on feature branch:
  `git add crates/bsl-abi crates/bsl-runtime crates/bsl-vm crates/bsl-conformance && git commit -m "feat(runtime): add fractional date/time and JSON date support"`

---

### Task 2: Regex Engine and Regex Object Model

**Files:**
- Create: `crates/bsl-runtime/src/regex.rs`
- Modify: `crates/bsl-runtime/src/{runtime.rs,heap.rs,ops.rs,strings.rs,lib.rs}`, `crates/bsl-conformance/src/registry.rs`
- Add tests `crates/bsl-runtime/tests/regex.rs`, update `crates/bsl-conformance/tests/compile.rs`.

**Interfaces:**
- `bsl_runtime::regex` std-only UTF-16 engine:
  - Pattern parser/compiler supporting tested dialect: literals, escapes (`\d`, `\s`, `\w`, `\W`, `\D`, `\S`, escaped metachars), `.`, anchors `^`/`$` (multiline-aware), groups `(...)`, non-capturing `(?:...)`, named `(?<name>...)`, alternation `|`, greedy quantifiers `* + ? {m,n}`; malformed syntax -> `RuntimeError::Bsl`/`InvalidOperand`, never panic. Support ignore-case (Unicode-aware for ASCII/Cyrillic) and multiline flags; defaults both true, mutable after construction.
  - Match result data with absolute 0-based UTF-16 start/length for whole match and groups; capture numbering: group 0 whole, unnamed groups numbered in appearance order (1..N), named groups numbered after all unnamed in appearance order; each capture stores value units, start, length, name (`"0"`, decimal unnamed, explicit named). `find_all` non-overlapping left-to-right with zero-length progress; `split` returns all segments (no captures inserted); `replace_all(input, replacement)` expands `$N`, `${name}`, `$$` globally.
- Heap objects/runtime dispatch:
  - Variants/states `RegexPattern`, `RegexMatchCollection`, `RegexMatch`, `RegexGroupCollection`, `RegexGroup` (GC leaf-safe; no raw references to freed values; allocate fresh strings/objects on property access).
  - `new_object("регулярноевыражение", 1 string arg)`; properties `ИгнорироватьРегистр`/`Многострочный` Bool get/set default true; methods `Совпадает(Строка)->Bool`, `НайтиСовпадения(Строка)->КоллекцияСовпаденийРегулярногоВыражения`, `Разделить(Строка)->Массив`, `Заменить(Строка, Замена)->Строка`.
  - Exact type names: `РегулярноеВыражение`, `КоллекцияСовпаденийРегулярногоВыражения`, `СовпадениеРегулярногоВыражения`, `КоллекцияГруппРегулярногоВыражения`, `ГруппаРегулярногоВыражения`. Collections: `.Количество()->Int`, 0-based index (out-of-range Standard IndexOutOfBounds via `zero_based_position`), iteration via existing `alloc_iterator`; match properties `.Значение`/`.Длина`/`.Индекс`/`.Группы`; group collection `.Количество()`, `.ПоИмени(Имя)->ГруппаРегулярногоВыражения` (fresh object, case-insensitive lookup), index/iteration; group properties `.Значение`/`.Длина`/`.Индекс`/`.Имя`.
  - Runtime integration must update **every exhaustive dispatch site**: `heap.rs::HeapObject` + `collect_children`, `ops.rs::{type_name,value_to_string,canonical_type_name}`, `runtime.rs::classify_object`/`ObjectKind`, `member_get`/`member_set`, `index_get`/`index_set`, `call_method`, `alloc_iterator` (add match arms for match/group collection iteration as well as single object iteration), `ref_get`/property refs where applicable, and `test_host::canonical_type_label`; add targeted tests for `[0]`, `.Группы[3]`, `.ПоИмени`, `Для Каждого` + `Прервать`, and GC stress. Verify the static AOT path (bsl_iterator_create and runtime helpers) works for regex collections; `regex.os` is part of Task 8's static AOT suite.
  - Registry: global `ВРег` / `НРег` (1 arg), type `РегулярноеВыражение` and result types (aliases optional); implement `ВРег`/`НРег` in strings/runtime as UTF-16-aware case conversion, and dispatch regex builtins through `Runtime::call_builtin`/`call_method` so VM and AOT inherit them.

**Steps:**
- [ ] **Step 1: Add tests first:** regex engine unit tests for all `regex.os` patterns (group ordering/names/absolute UTF-16 indices, flags toggles, split `"4 5"`, replace `"$3$2$1"`, multiline `^S`), malformed patterns/properties/types, iterator + GC stress; conformance compile matrix for `ВРег`.
- [ ] **Step 2: Implement** regex engine/objects/runtime/registry/strings and update registry tests.
- [ ] **Step 3: Verify** unit tests, `./target/debug/bslco.exe test C:/w/onescript/OneScript/tests/regex.os` → 10/10, conformance GC-stress, then `cargo test --workspace`; commit:
  `git add crates/bsl-runtime crates/bsl-conformance && git commit -m "feat(runtime): add regex engine and pattern objects"`

---

### Task 3: TextDocument, Base64/BinaryData, and UUID Parsing

**Files:**
- Create: `crates/bsl-runtime/src/text_document.rs`; add shared Base64/UUID helpers in `crates/bsl-runtime/src/encoding.rs` or appropriate existing module.
- Modify: `crates/bsl-runtime/src/{filesystem.rs,runtime.rs,heap.rs,ops.rs,streams.rs,lib.rs}`, `crates/bsl-conformance/src/registry.rs`.
- Add tests `crates/bsl-runtime/tests/text_document.rs`, `encoding.rs`/existing tests; update `compile.rs`.

**Interfaces:**
- `TextDocument`:
  - `HeapObject::TextDocument(TextDocumentState { lines: Vec<Vec<u16>>, used_file_name: Vec<u16>, separator: Option<String>? })`; `ObjectKind`/`new_object`/`member_get`/`member_set`/`call_method`/`classify_object`/`ops::type_name`/`value_to_string`/GC leaf arm; constructor `ТекстовыйДокумент` 0 args (aliases optional); type label canonical.
  - Methods: `ДобавитьСтроку(Текст)`, `ВставитьСтроку(Индекс, Текст)`, `УдалитьСтроку(Индекс)`, `ЗаменитьСтроку(Индекс, Текст)`, `ПолучитьСтроку(Индекс)->Строка`, `ПолучитьТекст()->Строка`, `КоличествоСтрок()->Число`, `Записать(ИмяФайла[, Кодировка[, РазделительСтрок]])`, `Прочитать(ИмяФайла[, Кодировка[, РазделительСтрок]])`, `УстановитьТекст(Текст)`. Property `ИспользуемоеИмяФайла` read-only string (initial empty; update on successful Записать/Прочитать). Note: methods are runtime-dispatched, not registered in `ContextRegistry`; only the type name and global functions are registered.
  - Semantics per reference: parse input splitting on `\r\n`, `\n`, `\r`; `ДобавитьСтроку("")` adds one empty line; leading/interior empty lines/whitespace preserved; when reading a file/text with a trailing line break do not create an extra empty line (file read empty content -> zero lines; `УстановитьТекст`/line methods parse per document rules); `ВставитьСтроку` 1-based `pos=clamp(index-1,0,len)` (index<=1 beginning, index>len append), multi-line text splices; `ПолучитьСтроку` 1-based invalid/negative/out-of-range returns `""`; `УдалитьСтроку`/`ЗаменитьСтроку` 1-based (validate/document out-of-range); replace multi-line splices at index-1; `ПолучитьТекст` = each line followed by LF (`\n`) including trailing LF (zero lines -> `""`); `Записать` default encoding UTF-8 (BOM acceptable only if existing `ЧтениеТекста` default strips/reads; default separator CRLF), explicit `КодировкаТекста` ANSI/UTF8/UTF8NoBOM respected via existing encoding helpers, explicit separator written after every line; **`Записать` on a zero-line document must still create/truncate an empty file** (global-funcs file-search test depends on file existing); `Прочитать` splits CRLF/CR/LF, respects explicit encoding and optional separator, updates used file name. File IO use sanitized NUL-safe paths from `filesystem`, create/truncate; write helper for raw bytes. Tests cover zero-line write creating file.
- Base64/BinaryData:
  - Std-only standard Base64 encode (padding, uppercase alphabet) and decode (ignore ASCII whitespace/newlines; reject invalid chars/padding); global `Base64Строка(BinaryData)->String`, `Base64Значение(String)->BinaryData`; register aliases `Base64String`/`Base64Value`.
  - `BinaryData` methods: `Размер()->Int` and `Записать(Путь)->Undefined` (string path or File object; writes bytes, overwrite/create) wired in runtime member/call dispatch (currently rejected).
- UUID:
  - Shared `parse_uuid(text) -> Result<[u8;16], RuntimeError>` accepting canonical lowercase/uppercase `8-4-4-4-12` hex and rejecting malformed strings; `format_uuid(bytes)->String` lowercase hyphenated; `Новый УникальныйИдентификатор()` keeps random behavior, `Новый УникальныйИдентификатор(Строка)` parses argument (arity 0..1; invalid/extra/wrong type -> BSL error); `Тип("УникальныйИдентификатор")`/`XML` later reuse helpers.
- Registry: types `ТекстовыйДокумент`/`TextDocument`, `ДвоичныеДанные` already; `Base64Строка`/`Base64Значение` arities; update global function/type matrix.
- Tests: `text-document.os` 16/16 VM normal+GC stress; unit tests for line parse/insert/clamp/remove/empty/multi-line/separator/encodings/ИспользуемоеИмяФайла; Base64 vectors/whitespace/invalid, BinaryData `Размер`/`Записать`/GC; UUID parse/format/random/invalid; existing stream tests green.

**Steps:**
- [ ] **Step 1: Write failing tests** (text-document behaviors, Base64/BinaryData/UUID, conformance CLI `text-document.os` initial failures).
- [ ] **Step 2: Implement** text_document/encoding/UUID/runtime/registry changes and update registry tests.
- [ ] **Step 3: Run focused tests and `./target/debug/bslco.exe test C:/w/onescript/OneScript/tests/text-document.os` → 16/16; then `cargo test --workspace`; commit:
  `git add crates/bsl-runtime crates/bsl-conformance && git commit -m "feat(runtime): add text document and encoding/uuid helpers"`

---

### Task 4: XML Conversion, Fill Properties, Enums/Sort Direction, and URL Encoding

**Files:**
- Create: `crates/bsl-runtime/src/xml.rs` (or extend `encoding.rs`/`runtime.rs` as focused modules).
- Modify: `crates/bsl-runtime/src/{runtime.rs,heap.rs,ops.rs,collections.rs,lib.rs}`, `crates/bsl-conformance/src/registry.rs`.
- Update tests: `crates/bsl-runtime/tests/{collections_reference.rs,...}`, add XML/fill/url tests; update `compile.rs`.

**Interfaces:**
- `XMLСтрока(value)` (arity 1, complete Task 1 date branch):
  - Str unchanged; Bool `"true"`/`"false"`; Int/Decimal canonical decimal text (no trailing zero fraction); Date/EmptyDate ISO (`ДФ` year 1 padded `0001`, fraction truncated); Null/Undefined `""`; Uuid lowercase hyphenated; BinaryData standard Base64; EnumValue only when `enum_name` case-insensitively in `{ДопустимыйЗнак, ДопустимаяДлина}` → `value_name` (`"Неотрицательный"`); all other values/types (Array/FixedArray/Structure/Map/Table/etc and other enums including `НаправлениеСортировки`) → BSL error. (`ЧастиДаты` remains a numeric Structure for existing compatibility/tests and is not part of the tested XML allowlist; do not add it to XML enum conversion unless migrating it and its existing tests.)
  - `XMLЗначение(Тип, Строка)` (arity 2):
  - arg0 must be `HeapObject::Type`; canonical names: `Строка`→String; `Булево`→parse true/false; `Число`→numeric parse; `Дата`→ISO date parse; `Null`/`NULL`→trim text, empty→Null, nonempty (including `"NULL"`)→error; `Неопределено`→blank→Undefined else error; `УникальныйИдентификатор`→UUID parse; `ДвоичныеДанные`→Base64 decode; allowed enums `ДопустимыйЗнак`/`ДопустимаяДлина`→map value presentation (Russian names plus English aliases such as `Fixed`→`Фиксированная`, `Variable`→`Переменная`) to fresh `EnumValue`, unknown→error; any other type (e.g. `НаправлениеСортировки`)→error.
- Enums/global properties in `install_standard_globals` and registry:
  - `ДопустимаяДлина` values `Переменная`, `Фиксированная`; `СпособКодированияСтроки` values `КодировкаURL`, `URLВКодировкеURL`; `ИспользованиеByteOrderMark` values `Использовать`, `НеИспользовать`; add global properties to registry (aliases optional).
  - Change `НаправлениеСортировки` from Structure<Int> to `EnumValue` (`enum_name="НаправлениеСортировки"`, values `Возр` ascending, `Убыв` descending); update `collections::parse_sort_direction` to accept EnumValue names and preserve existing Int/String/Undefined behavior used by old tests. Ensure existing sort tests/API still produce correct sort direction; update tests that assert Structure/numeric values of `НаправлениеСортировки`.
- `ЗаполнитьЗначенияСвойств(Приемник, Источник[, СписокСвойств[, СписокИсключений]])`:
  - Registry arity 2 required + 2 optional. Validate receiver mutable `Структура` or `СтрокаТаблицыЗначений`; source `Структура`/`ФиксированнаяСтруктура`/`СтрокаТаблицыЗначений`; optional argument when provided and not Undefined/Omitted/Null must be String, else BSL error (reject bool for 3rd/4th as tests). Parse comma-separated trimmed names; explicit property list present → ignore exclusion list, require every requested name exists in receiver and source (missing throws), copy requested values; otherwise copy source/receiver intersection excluding 4th names (unknown exclusions ignored; never add new receiver fields; fixed receiver cannot write). **Validate source Structure keys (existing invalid-key errors) even when the receiver has no matching/filtered fields**, preserving existing `collections_reference.rs:1671-1683` error behavior. Support TableRow properties via `TableRowState.owner`/owner table column names and row cells. Return Undefined.
  - Update existing `collections_reference.rs` assertions that expected copying source-only fields into receiver or empty/fixed receiver additions (`:1350-1401`) to oracle intersection semantics.
- URL encoding/decoding:
  - Register `КодироватьСтроку(Строка, СпособКодированияСтроки)` and `РаскодироватьСтроку(Строка|Undefined|Null, Способ)` arities 2; UTF-8 byte percent-encoding uppercase hex. `КодировкаURL` unreserved ASCII alnum + `-_.~`, everything else `%XX` (including `%`→`%25`, `!`→`%21`); `URLВКодировкеURL` leaves ASCII alnum + `-_.~!'()*%` unescaped (notably **`%` and `!` must stay literal**: `%1Script рулит!%` → `%1Script%20%D1%80%D1%83%D0%BB%D0%B8%D1%82!%`), everything else `%XX`. Decoding percent triplets (case-insensitive): decode valid `%XX` bytes to UTF-8 (invalid UTF-8 replaced lossily, no panic); **invalid/incomplete `%` sequences (e.g. `%1S`, trailing `%`) pass through literally unchanged**; Undefined/Null input returns empty string; invalid enum/type → BSL error.
  - Tests exact vectors for both modes/decoding including `%1Script...!%` and malformed percent pass-through.
- Tests: all XML/fill/URL/math? (math in Task5) targeted tests plus VM reference `global-funcs.os` bind stage progress; update registry compile matrix and existing tests; GC-stress for Error? not here.

**Steps:**
- [ ] **Step 1: Add failing tests** covering all XML/XMLЗначение cases from `global-funcs.os` lines 342–510, fill-properties 12 cases including TableRow and error cases, enum/sort tests, URL exact encodings/decoding including Undefined/Null; compile registry matrix failures.
- [ ] **Step 2: Implement** XML module, enum/global install, sort direction migration, fill properties/table-row helpers, URL helpers, registry updates; update existing conflicting tests.
- [ ] **Step 3: Verify** focused tests and existing collections/table/sort tests, then `cargo test --workspace`; commit:
  `git add crates/bsl-runtime crates/bsl-conformance && git commit -m "feat(runtime): add XML values, fill properties, enums and URL encoding"`

---

### Task 5: Math and String/Symbol Global Functions

**Files:**
- Create/extend `crates/bsl-runtime/src/math.rs` (std-only numeric functions).
- Modify: `crates/bsl-runtime/src/{decimal.rs,ops.rs,strings.rs,runtime.rs,collections.rs,lib.rs}`, `crates/bsl-conformance/src/registry.rs`.
- Add tests `crates/bsl-runtime/tests/math_globals.rs` and string cases; update `compile.rs`.

**Interfaces:**
- `math.rs`:
  - Numeric argument parsing accepting Int/Decimal (and numeric strings for `Окр` at least, plus `Pow`/math if existing builtin coercion); f64 conversion helper via Decimal text; 15-significant-digit `Decimal` result conversion helper (e.g. format `{:.14e}`/decimal parse) matching all expected test values.
  - `Log`, `Log10`, `Sin`, `Cos`, `Tan`, `ASin`, `ACos`, `ATan`, `Exp`: 1 numeric arg; return Decimal normalized to 15 significant digits; domain errors BSL.
  - `Окр(number[, digits=0[, mode=1]])`: arguments numeric/numeric strings; mode 0 = exact midpoint toward zero, any nonzero mode = half away from zero; negative digits round to tens/hundreds; return Int if integral result fits i64 else Decimal; all 20 exact vectors from `global-funcs.os:578-599` must pass.
  - `Мин`/`Макс`: variadic min 1 (register arity at least 1 required + 4 optional or extend registry variadic support; binder must accept 1..5 used); all numeric → compare numbers, all strings → compare strings; mixed types including Undefined/Null → BSL error message containing exact substring `Сравнение на больше/меньше`; return original selected value; single arg returns unchanged.
  - `Pow(base, exponent)`: 2 args; integer exponent path (non-negative exponent with decimal/integer base) uses exact decimal exponentiation by squaring with a dedicated wide/schoolbook significand multiply (29-digit × 29-digit product exceeds i128; do not call existing `Decimal::mul` blindly), **rounding the significand to 29 significant digits after every multiplication** (this is required for `Pow(2.001,50) == 1154394986095681.3754617408527` vs final-only rounding `...8526`), results fit Decimal range for tested `2^95`, `5^22`, etc.; fractional exponent path (including negative integer/fractional exponents and f64 powf results) uses f64 `powf` and rounds to 15 significant digits then converts to Decimal; match all 15 assertions in `math.os` including `Pow(2.001,50)` and `Pow(2,95.9999999999999)`. Add explicit unit test for final-vs-per-step rounding case.
- String/symbol global functions:
  - `СтрЧислоВхождений(Строка, Подстрока)` count occurrences (exact test vector `"Ежик"`=3 and absent=0; define non-overlapping search consistent with reference); `СтрЧислоСтрок(Строка)` line count (single-line=1; multiline counts lines; document empty-string behavior); `СтрПолучитьСтроку(Строка, Номер)` 1-based line retrieval without line endings.
  - Fix `КодСимвола(Строка[, Позиция=1])`: out-of-range position (0, negative, >len), empty string → `-1`; valid → UTF-16/unicode code unit value (existing tests).
  - Fix `Символ(Код)`: negative or >0xFFFF (including 65859) → `""`, 1040 → `"А"`, 0 → NUL string; keep valid existing behavior. Update the existing `crates/bsl-runtime/tests/filesystem_text.rs:307` expectation that `Символ(-1)` throws to the oracle `""` result.
  - `СтрНайти`/`Найти`: coerce numeric haystack needle/values to string when numeric (e.g. `СтрНайти(Описание, 405)` matches) while preserving omitted/empty/direction semantics and existing errors; check all current string tests.
- Registry entries with aliases (`Окр`/`Round`, `Мин`/`Min`, `Макс`/`Max`, `СтрЧислоВхождений`, `СтрЧислоСтрок`, `СтрПолучитьСтроку`, math names, etc.), compile matrix test updates.
- Tests: `math.os` 1/1 all 15 Pow assertions; all `Окр`/math/Мин/Макс/string cases from global-funcs; existing bitwise/string/format tests; GC stress.

**Steps:**
- [ ] **Step 1: Add failing tests** for the full math/Окр/Мин-Макс table, Pow 15 vectors, string/symbol edge cases, numeric needle; record `math.os` bind failure.
- [ ] **Step 2: Implement** math module/Decimal helpers, string/symbol fixes, registry changes, tests updates.
- [ ] **Step 3: Verify** `./target/debug/bslco.exe test C:/w/onescript/OneScript/tests/math.os` → 1/1; focused tests; `cargo test --workspace`; commit:
  `git add crates/bsl-runtime crates/bsl-conformance && git commit -m "feat(runtime): add math and string global functions"`

---

### Task 6: ErrorInfo Model, Rich Error Descriptions, Raise Semantics, and `ПрерватьТест`

**Files:**
- Modify: `crates/bsl-abi/src/lib.rs` (add `bsl_raise_value_at` helper, manifest 47)
- Modify: `crates/bsl-ir/src/{air.rs,lower.rs,bytecode.rs,opt.rs,validate.rs}`, `crates/bsl-ir/tests/{air_model.rs,lower.rs}` (raise span)
- Modify: `crates/bsl-llvm/src/{emit.rs,build.rs,lib.rs}`, `crates/bsl-llvm/tests/aot_e2e.rs` (source-aware raises, helper manifest/snapshots)
- Modify: `crates/bsl-runtime/src/{heap.rs,runtime.rs,ops.rs,test_host.rs,lib.rs}`; create `crates/bsl-runtime/src/error_info.rs`
- Modify: `crates/bsl-vm/src/{vm.rs,program.rs,source.rs,dynamic.rs}`, `crates/bsl-conformance/src/{registry.rs,report.rs,compile.rs}` (source texts for location); update `crates/bsl-conformance/tests/compile.rs`
- Update tests: `crates/bsl-runtime/tests/{core_semantics.rs,script_instance.rs,aot_abi.rs}`, `crates/bsl-vm/tests/{vm_task1.rs,vm_eval.rs}`, `crates/bsl-llvm/tests/aot_e2e.rs`.

**Interfaces:**
- `bsl_runtime::error_info`:
  - `ErrorLocation { module: String, line: u32, source_line: String }`; `ErrorInfoState { description: Vec<u16>, cause: Option<Value>, location: Option<ErrorLocation> }`.
  - `HeapObject::ErrorInfo(ErrorInfoState)` (GC trace cause); properties `.Описание` (short description string) and `.Причина` (cause ErrorInfo or Undefined; preserve original cause identity); type name `ИнформацияОбОшибке`; `value_to_string` returns short description; canonical type label; constructible type `ИнформацияОбОшибке` with `Новый ИнформацияОбОшибке(Описание[, Стек[, Причина]])` (0..3 args; validate description string/stack/cause; 3-arg test stores description/cause identity).
  - Shared formatting helpers in `error_info.rs` used by VM and AOT:
    - `short_description(value) -> String` (ErrorInfo description, Structure `.Описание` fallback, else value string);
    - `rich_description(value) -> String` for ErrorInfo with location: starts `{Модуль`, contains `Ошибка в строке: <line>`, contains `<description>}`, and **no source line/snippet** (must not contain `ВызватьИсключение`); without location returns short;
    - `detailed_description(value) -> String`: with location includes same framing plus source line (contains `ВызватьИсключение` for the reference raise); without location short; legacy Structure `.Описание` fallback;
    - `empty_error_info()` helper.
  - `bsl-vm`: `ОписаниеОшибки()` in catch returns `rich_description(caught/current_error)` (or empty outside catch); `ИнформацияОбОшибке()` returns the actual caught ErrorInfo object (same identity) or empty ErrorInfo; `КраткоеПредставлениеОшибки(1)` returns `short_description` for ErrorInfo/legacy; `ПодробноеПредставлениеОшибки(1)` uses `detailed_description` (with legacy fallback). Runtime-generated errors (`ВызватьИсключение` from runtime helpers, division/index/file/type errors) remain short strings or ErrorInfo without location so existing exact messages/`ИнформацияОбОшибке().Описание` checks in existing suites stay intact.
- Raise span/source plumbing:
  - Add `span: Span` to `AirTerminator::Raise { value, unwind, span }`; set from `HirStmt::Raise` span in `lower.rs` (also set deterministic span at synthetic raise sites in lower.rs); update all exhaustive AIR matches in `opt.rs`, `validate.rs`, bytecode encode (`BytecodeOp.span` for raise uses terminator span), tests and `bsl-llvm` emitter. Bytecode `Raise` op carries the raise-statement span.
  - Retain module source texts for error formatting: `VmProgram`/`VmModule` get `source_text: Option<String>` (or equivalent program-level sources) populated by `compile_file`/shared source pipeline (`compile_file_to_air` captures graph source text before discarding; dynamic loads store snippet/source text when available; update `source.rs`, `dynamic.rs`, `program.rs` and test constructors). Add `compile_file_air_with_sources(path) -> Result<(LinkedProgram, Vec<AirModule>, Vec<PathBuf>, ModuleId, Vec<Option<String>>), CompileError>` (or struct) in `bsl-conformance` for AOT source embedding, keeping `compile_file_air_with_paths` compatible.
- VM raise/catch semantics:
  - Explicit `ВызватьИсключение value` with value:
    - non-ErrorInfo value → create ErrorInfo with description = value text (string exact), cause None, current raise location (module/function if available/line/source line);
    - ErrorInfo with `Причина` already set (constructed with cause) → raise object as-is preserving cause/identity;
    - ErrorInfo without `Причина` (re-raised caught error object) → create wrapper ErrorInfo description = original description, cause = original object, current location;
    - bare `ВызватьИсключение` (no value) re-raises/preserves current caught exception identity/description.
  - Caught values for explicit raises are ErrorInfo; `ИнформацияОбОшибке().Причина` cause tests (global-funcs 908–985) pass; `КраткоеПредставлениеОшибки(ИнформацияОбОшибке())` returns `"тест-тест-тест"`; `ИнформацияОбОшибке().Описание` returns short `"тест-тест-тест"`.
- AOT parity (required; do not leave VM rich/AOT short because existing differential/e2e tests compare exact stdout and stderr):
  - Add `bsl-abi` helper `bsl_raise_value_at(*mut Rt rt, *const Value value, *const u8 module_ptr, u32 module_len, u32 line, *const u8 source_ptr, u32 source_len) -> Status` (manifest grows to 47; update ABI layout/signature tests, emitter helper declarations, core snapshots and helper-count assertions). It raises with ErrorInfo location using shared runtime formatting; existing `bsl_raise_value` remains for no-source/handcrafted paths (legacy short behavior) so existing ABI tests remain valid.
  - Emitter: add source-aware public functions `emit_program_core_with_script_path_and_sources(program, modules, target, script_path, sources: &[Option<&str>])` and `emit_test_program_core_with_sources(program, modules, target, entry_module, script_path, sources)`; existing emit functions delegate with empty sources. For explicit `Raise { value: Some(_), span, .. }` when module source available and span valid: compute 1-based line from byte offset `span.start` and extract source line text (without newline), intern module name/line/source constants via StringPool, emit `bsl_raise_value_at` call with status/unwind switch (same behavior as `bsl_raise_value`); otherwise fallback `bsl_raise_value`. `build_executable`/`build_test_executable` use `compile_file_air_with_sources` + source-aware emit so static AOT and VM share rich explicit-raise descriptions. `bsl-rt` AOT error builtins (`ОписаниеОшибки`, `ИнформацияОбОшибке`, `ПодробноеПредставлениеОшибки`, `КраткоеПредставлениеОшибки`) use shared `error_info` formatting on the caught value/current ErrorInfo; AOT exception storage holds ErrorInfo for `_at` raises. Uncaught exception printed to stderr uses short description (matches VM `VmError::BslException.message`).
  - Update `aot_e2e` explicit-raise expected stdout for new rich `ОписаниеОшибки`/detailed output, keeping VM/AOT exact parity; update `emit_*` snapshots/helper-count tests from 46→47 helpers and any Raise IR snapshot/test.
- `UnitTestHost` add `прерватьтест` (message arg): bump `checks` and push failure message (same failure accounting as `тестпровален`), return Undefined; used by global-funcs failure branches. Add registry entry `КраткоеПредставлениеОшибки` (1 arg) and constructible type `ИнформацияОбОшибке`, update compile matrix.
- Update existing tests that assert old short `ОписаниеОшибки`/Structure-shaped `ИнформацияОбОшибке` for explicit raises (`vm_task1`, `vm_eval`, `core_semantics`, `script_instance`, `aot_abi`, `aot_e2e`, ir tests constructing `AirTerminator::Raise`) intentionally; preserve exact runtime-error descriptions (`"бум"` for runtime errors where applicable, `"Деление на ноль"`, `"Индекс вне диапазона..."`, etc.) and existing `ИнформацияОбОшибке().Описание` expectations for runtime errors.

**Steps:**
- [ ] **Step 1: Add failing tests** for ErrorInfo constructor/properties/cause identity/re-raise wrapping, `ОписаниеОшибки`/`Подробное`/`Краткое` invariants, raise span line/source detail (VM and AOT), runtime-error short-message preservation, `ПрерватьТест`; record current VM/AOT test failures/RED.
- [ ] **Step 2: Implement** ErrorInfo module/GC, AIR/bytecode raise span plumbing (+ opt/validate/emitter tests), source retention in VM/compile, ABI helper `bsl_raise_value_at`/manifest/snapshots, source-aware emitter/build, VM/AOT raise/catch/description/global builtins, test-host method, registry updates; update conflicting legacy tests.
- [ ] **Step 3: Verify** focused runtime/VM/IR/LLVM/AOT tests, all 6 error tests in global-funcs (compile/run once dependencies exist), `cargo test --workspace`; commit:
  `git add crates/bsl-abi crates/bsl-ir crates/bsl-llvm crates/bsl-runtime crates/bsl-vm crates/bsl-conformance && git commit -m "feat(vm): add structured errors and rich descriptions"`

---

### Task 7: Filesystem Globals, HTTP Support, Start Script Metadata, and `http.os` Prerequisites

**Files:**
- Create: `crates/bsl-runtime/src/http.rs` (minimal HTTP objects/client/URL file transfer).
- Modify: `crates/bsl-runtime/src/{filesystem.rs,runtime.rs,heap.rs,ops.rs,test_host.rs?,lib.rs}`, `crates/bsl-vm/src/{program.rs,vm.rs}`, `crates/bsl-conformance/src/{registry.rs,report.rs}`.
- Add tests `crates/bsl-runtime/tests/global_files_http.rs`, `crates/bsl-conformance` start-script tests; update `compile.rs`.

**Interfaces:**
- Filesystem globals:
  - `НайтиФайлы` arity 1 required + 2 optional:
    - 1 arg existing file -> array containing File(source) whose source is the **exact sanitized input path** (not canonicalized — `global-funcs.os:1144-1147` compares `.ПолноеИмя` to the input path); existing directory -> files with all-files mask (immediate children, deterministic sorted); nonexistent -> empty Array; 2 args dir+mask -> matching files only, nonexistent -> empty; 3rd arg truthy recursive traversal of subdirectories (mask applied to file names); preserve existing M3c1 search behavior/tests; NUL-safe paths; `..`/relative paths handled.
  - `УдалитьФайлы` arity 1 required + 1 optional: 1 arg delete file or directory recursively, nonexistent no-op; 2 args directory+mask: if dir exists remove matching files (and maybe directories? match reference tests), if nonexistent no-op (never throw for missing directory); preserve temp cleanup.
  - `ПолучитьМаскуВсеФайлы()` 0 args -> `"*.*"` on Windows, `"*"` non-Windows; wildcard matcher treats `*.*` as matching all files (including extensionless).
  - `КопироватьФайл(Источник, Приемник)` 2 args: local relative/absolute paths via process CWD, binary copy overwrite/create, error on missing source; `http(s)://` source uses HTTP GET to destination.
  - `ПереместитьФайл(Источник, Приемник)` 2 args: local move overwrite existing destination (rename/fallback copy+delete); URL source: HTTP GET to destination then HTTP DELETE source URL; if DELETE status non-2xx throw BSL error whose text contains numeric status (e.g. `405`), leaving downloaded destination file in place; on successful move the destination remains and only the source is removed (local/remote).
- HTTP module/objects (std-only):
  - Minimal HTTP/1.1 `http://` client using `TcpStream` (parse URL host/port/path, send GET/DELETE with Host/Connection: close, read status/headers/body respecting Content-Length/EOF, connect/read timeout); for `https://` return deterministic BSL error that TLS is unavailable unless `curl` fallback is deliberately implemented (tests use local `OS_HTTP_TEST_HOST=http://...`); no external crate.
  - HeapObject variants `HttpConnection`, `HttpRequest`, `HttpResponse` with minimal reference-compatible API needed by `http.os` setup and `ВыбратьДоступныйХост`: constructor `HttpСоединение(Адрес[, Порт[, Пользователь[, Пароль[, Прокси[, Таймаут]]]]])` accepting 1..6 args with omitted args, where **arg 2 is port** (`.Порт` returns parsed/explicit port; `http.os:121` `("http://localhost", 8080).Порт == 8080`) and **arg 6 is timeout seconds** (`http.os:579` `(host,,,,,5)`); `.Пользователь`/`.Пароль` properties where needed; `.Получить(HttpЗапрос)` performs GET and returns `HttpОтвет` with `.КодСостояния` Int (and optional body getters); `HttpЗапрос(Путь)` stores path; `HttpОтвет` exposes `.КодСостояния`, `.ПолучитьТелоКакСтроку`, `.ПолучитьТелоКакДвоичныеДанные` as feasible; wire runtime dispatch/type labels; register types/aliases (`HttpСоединение`/`HTTPСоединение`, `HttpЗапрос`/`HTTPЗапрос`, `HttpОтвет`, English aliases) in registry.
- `СтартовыйСценарий` and harness:
  - Registry global `СтартовыйСценарий` 0 args; `VmProgram`/`Vm` start-script path metadata (e.g. `VmProgram.start_script_path: Option<PathBuf>` populated by `compile_file` with entry path and overridable via `Vm::set_start_script_path(Option<PathBuf>)`); `Vm`/AOT builtin handling returns `alloc_current_script(start_path.or(current module path?))`. Conformance `run_test_file` sets start path to sibling `testrunner.os` when it exists (reference tests root), else canonical test path; does not change `ТекущийСценарий`. AOT `dispatch_builtin` handles `СтартовыйСценарий` using entry script path/fallback; keep static policy unchanged.
- `http.os` transitive prerequisites:
  - Register and implement `ПолучитьПеременнуюСреды(1)` (env var String or Undefined/empty), `ПолучитьДвоичныеДанныеИзСтроки(1..3)` (string→BinaryData with optional КодировкаТекста and third BOM arg accepting **both Bool and `ИспользованиеByteOrderMark` enum**; BOM insertion per truthy/Использовать), `ПолучитьСтрокуИзДвоичныхДанных(1..2)` (BinaryData→String with optional encoding), install `ФоновыеЗадания` global property (empty object/Structure suitable for bind) and `ИспользованиеByteOrderMark` enum from Task 4; compile dynamic `C:/w/onescript/OneScript/tests/http.os` via `ПодключитьСценарий`/`compile_file` and require no bind diagnostics. Run the `http.os` setup path (`ВыбратьДоступныйХост` with local env host) in a test. Add any missing registry arities discovered by compiling `http.os` (unresolved `New` HTTP class names allowed only if runtime handles later use; exact runtime messages catchable).
- Tests: filesystem copy/move overwrite/relative/missing/search/delete/mask/recursive; minimal HTTP client against in-process `TcpListener` (GET `/get` 200, GET `/image` bytes, DELETE 405, timeouts/errors, URL copy/move); start/current path distinction with sibling `testrunner.os` fixture and fallback; env/binary conversions; `http.os` dynamic compile/bind test; registry matrix updates.

**Steps:**
- [ ] **Step 1: Add failing tests** for file copy/move/search/delete/mask, HTTP client/objects/URL copy-move with local TcpListener, start/current script metadata, transitive env/binary helpers and `http.os` compile check (currently bind failures recorded).
- [ ] **Step 2: Implement** filesystem/http/start-script/runtime/registry changes and test host if needed; update compile matrix.
- [ ] **Step 3: Verify** focused tests, `http.os` dynamic bind test, start/current test, existing file/stream/script-model tests, `cargo test --workspace`; commit:
  `git add crates/bsl-runtime crates/bsl-vm crates/bsl-conformance && git commit -m "feat(runtime): add file/HTTP globals and start script metadata"`

---

### Task 8: Reference Suites, Static AOT Expansion, Documentation, and Full Verification

**Files:**
- Create: `crates/bsl-conformance/tests/reference_m3c3.rs` (ignored VM reference suite with local HTTP fixture).
- Modify: `crates/bsl-llvm/tests/reference_m4b.rs` (add 4 static targets, update totals).
- Modify: `README.md` (M3c completion status, counts, commands, limitations).
- Fix any gaps exposed by the suites in shared runtime/VM/emitter (no reference edits, no VM embedding/static policy bypass).

**Interfaces/tests:**
- `reference_m3c3.rs`: ignored test gated by `BSLCO_REFERENCE_TESTS`; start std-only `TcpListener` on `127.0.0.1:0` background thread serving `GET /get` → 200 (body small JSON), `GET /image` → 200 non-empty bytes, `DELETE /image` → 405, unknown → 404, connection-close; temporarily set `OS_HTTP_TEST_HOST=http://127.0.0.1:<port>` (RAII restore, serialized); run VM `run_test_file` normal + `run_test_file_with_gc_stress` for:
  - `date-behavior.os` 20, `math.os` 1, `regex.os` 10, `text-document.os` 16, `global-funcs.os` **75 active tests**; assert total/expected, `failed_tests == 0`, `ok()`, checks where non-zero; assert report/counts parity normal vs stress; `global-funcs.os` expected total 75 (unlisted 76th test not in `ПолучитьСписокТестов`).
- `reference_m4b.rs`: add `date-behavior.os` 20, `math.os` 1, `regex.os` 10, `text-document.os` 16 to static target table (total 26 files, 297 Windows / 294 Linux tests; keep `formatting` platform count); ensure each passes VM normal+stress and AOT normal+`BSLCO_GC_STRESS=1` parity; do **not** add `global-funcs.os` (VM-only).
- README: update top status **M3c complete** with 36 VM reference files / 505 Windows tests (expected 383+122=505 Windows, 502 Linux) and static AOT 26 files / 297 Windows / 294 Linux, new commands (`reference_m3c3`, updated `reference_m4b`), registry/API capabilities and remaining limitations; update workspace test count to actual; explicitly note that the five M3c targets are complete while `http.os` full test suite, `timezones.os`, and `json/*` extensions remain outside this wave/deferred; leave decision policy intact.
- Run/record: `cargo build -p bsl-runtime`; `cargo test --workspace` (warning-free); all ignored VM reference suites (`reference_m2`, `reference_m3`, `reference_m3b`, `reference_m3b2`, `reference_m3b3`, `reference_m3c1`, `reference_m3c2`, `reference_m3c3`, `parse_all`); `cargo test -p bsl-llvm --test reference_m4b -- --ignored --nocapture`.

**Steps:**
- [ ] **Step 1: Write** `reference_m3c3.rs` with local HTTP server/fixture and run it; diagnose/fix any remaining VM failures in shared runtime/VM code (do not alter target counts/reference tests).
- [ ] **Step 2: Update `reference_m4b.rs`** table/totals and run ignored static suite; fix any AOT gaps in shared runtime/emitter without embedding VM/compiler or bypassing static policy.
- [ ] **Step 3: Update README** counts/status/commands and verify consistency with actual outputs.
- [ ] **Step 4: Run full verification** above; confirm warning-free + all existing suites green.
- [ ] **Step 5: Commit**:
  `git add crates/bsl-conformance/tests/reference_m3c3.rs crates/bsl-llvm/tests/reference_m4b.rs README.md crates && git commit -m "test(conformance): add M3c remaining reference suites and docs"` (include any source fixes in the same logical task commit(s); report all SHAs).

---

## Final Branch Verification

- Whole-branch review and one fix wave; verify no reference code/tests modified, no external crates, `bsl-runtime` dependency boundary intact, static-only AOT policy unchanged.
- Run `cargo build -p bsl-runtime`, `cargo test --workspace`, all ignored VM reference suites (including new `reference_m3c3`) and updated `reference_m4b`; ensure counts/README accurate.
