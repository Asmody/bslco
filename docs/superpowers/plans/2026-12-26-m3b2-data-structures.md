# bslco M3b-2 — ValueList, ValueTable, ValueTree and Collection Search Reference Wave

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task.

**Goal:** Pass four unmodified reference test files on VM: `value-list.os` (23 tests), `valuetable.os` (59), `valuetree.os` (15), `find-in-collections.os` (14) — 111 reference tests total — while keeping all prior 386 workspace tests and 16 reference files (165 tests) + parse-all green.

**Architecture:** Extend `bsl-runtime` with heap variants for `ValueList`/`ListItem`, `TypeDescription`/qualifiers, `ValueTable`/columns/rows/indices, `ValueTree`/tree nodes, plus needed methods/constructors/type coercion/sorting/filtering; extend `bsl-conformance` standard registry with all types/global properties/needed builtins (`НаправлениеСортировки`, `ЗаписатьXML`/`ЗаписьXML` stub, `Формат` minimal, clock helper, etc.); add `reference_m3b2` acceptance test and README update.

**Tech:** Rust 1.101 edition 2021; zero external crates; existing crates only. Reference tests in `C:/w/onescript/OneScript/tests` are read-only oracle; never copy/modify them.

**Spec:** `docs/superpowers/specs/2026-12-25-bsl-native-design.md` §2/§7.2 T1; repo state on `main` at `e9b787f`.

## Global Constraints

- Repo `C:\w\rust\bslco`; clean-room; no external crates; `bsl-runtime` only `std`; work only in repo; implementers do not modify spec/plan docs; commit on feature branch.
- Use unmodified reference tests as exact behavioral oracle for every method/property/error message/edge case; implementer must read the target reference file entirely before implementing and iterate with `bslco test` until the target file is green. Test files are never modified or copied into repo.
- `ТипЗнч`/`Тип("Имя")` canonical type labels for new objects: `СписокЗначений`, `ЭлементСпискаЗначений`, `ОписаниеТипов`, `КвалификаторыЧисла`, `КвалификаторыСтроки`, `КвалификаторыДаты`, `ТаблицаЗначений`, `СтрокаТаблицыЗначений`, `КолонкаТаблицыЗначений`, `КолонкиТаблицыЗначений`, `ДеревоЗначений`, `СтрокаДереваЗначений`, `КолонкиДереваЗначений`, `СтрокиДереваЗначений`, `ЗаписьXML` (minimal stub object); new heap variants traced as needed in GC (values/children), exhaustive ops type_name/value_to_string/values_equal; values_equal identity for object instances.
- `RuntimeError::Bsl(String)` verbatim messages for exact reference strings (`"Индексированное значение доступно только для чтения"`, `"Значение индекса выходит за пределы диапазона"`, `"Элемент не принадлежит списку значений"`, `"Неверный тип аргумента"`, `"Неверное значение аргумента номер N"`, etc. as asserted in tests); no panics on valid inputs or invalid calls.
- Collection item/row/column identity semantics: elements/rows/columns are heap objects with stable identity; list/table/tree methods accept objects by reference or numeric/string selectors per reference tests; copies produce independent collections; mutating collection after index/column changes must behave per tests.
- Registry ownership: each task registers its new types/globals in `bsl-conformance/src/registry.rs` and `runtime.new_object`/`call_builtin`/global properties so its target reference file can be run directly via `bslco test`. Do not break existing registry entries/arities.
- Sorting/type coercion/formatting/clock helpers only as needed by target tests; add shared helpers to avoid later duplication. `НаправлениеСортировки` global property initialized in `Runtime::install_standard_globals` with fields `Возр`/`Убыв`; tests read them via `HirExpr::GlobalProperty`.
- Existing 386 tests + parse-all + reference_m2/m3/m3b must stay green; warning-free; TDD per task; report unresolved failures honestly rather than weakening tests.

## Review Focus

1. **ValueList/type descriptors** — element identity/ID, presentations/undefined representation, insert/delete/move/index errors, sort by value/presentation incl mixed types, find by value strict equality, type coercion + `ДоступныеЗначения`, `ТипЗначения`, `Строка(list/element)`, `ЗаписьXML` stub/type labels.
2. **ValueTable** — column collection (add/insert/delete/move/find/index/by-name/property/width/type descriptor), row collection (add/insert/delete/move/index/by-name/owner), getting/setting cells by row/column name/index/object, copy variants, load/unload columns, find/find rows with Structure filters and column subsets, sort syntax incl multiple cols/directions/whitespace/errors, collapse/group with totals/type coercion, totals by column, indices and index search correctness + performance (indexed path materially faster than linear), class instances from `ЗагрузитьСценарийИзСтроки` sorting by properties, exact errors/no NRE.
3. **ValueTree** — column model shared with table, hierarchical nodes (`Строки.Добавить` at root/node, parent/children, level/index/owner/built-in properties, delete/move/copy, recursive find/find rows, load/unload/sort/totals/width/type coercion), snapshot/copy independence, error semantics.
4. **Collection search/find-in-collections** — `Массив`/`ФиксированныйМассив`/`СписокЗначений`/`ТаблицаЗначений`/`ДеревоЗначений` find semantics for strict typed equality (Bool vs Int not equal, etc), `НайтиСтроки` Structure filters on table/tree rows, counts/values exact.
5. **Acceptance** — workspace tests, parse-all, reference_m2/m3/m3b, new `reference_m3b2` (value-list 23, valuetable 59, valuetree 15, find-in-collections 14) all green; README M3b-2; no external crates/clean-room; prior reference tests unaffected.

---

### Task 1: `СписокЗначений`, `ЭлементСпискаЗначений`, type descriptors/qualifiers and helpers (`value-list.os`)

**Files:** modify `crates/bsl-runtime/src/{heap,ops,runtime,collections,error,lib}.rs`; `crates/bsl-conformance/src/{registry.rs,compile.rs?}` (new types/globals); create `crates/bsl-runtime/tests/value_list.rs`; conformance/reference test integration. Read `C:/w/onescript/OneScript/tests/value-list.os` fully as oracle.

**Produced:**
- Heap variants and runtime object support for `СписокЗначений` (ordered list of item objects, `type_desc`, `available_values`) and `ЭлементСпискаЗначений` (value, presentation, mark, picture, stable sequential id; properties None/Undefined defaults per reference); member get/set on list/element; index get/set; `Строка(list)` and `Строка(element)`/value_to_string behavior (element uses explicit presentation if provided else value string; Undefined/Null default `<Пустое значение>`; list joins element strings with `"; "`).
- Methods/semantics per `value-list.os`: `Добавить`/`Вставить` (index range/error text), `Удалить` (by index / element / string-typed index coercion; exact errors including wrong element ownership/type), `Сдвинуть` (by index/element, string numeric coercion, bounds/errors), `СортироватьПоЗначению` / `СортироватьПоПредставлению` (optional `НаправлениеСортировки.Возр/Убыв`, mixed-type ordering per test incl Undefined/Null/String/objects/Type values, stable/expected order, no panic on unorderable), `НайтиПоЗначению` (strict semantic equality per values_equal/type-aware), `Индекс` (-1 if not found/foreign), `Получить(index)` + index read 0-based; index_set/list set read-only exact `"Индексированное значение доступно только для чтения"`; `Количество`, `Очистить` if used; `ВыгрузитьЗначения`, `ЗагрузитьЗначения` (replace list; type coercion), element `ПолучитьИдентификатор`; properties `ТипЗначения`, `ДоступныеЗначения`.
- Type descriptors: `ОписаниеТипов` (type string comma-separated, optional qualifier args; properties `КвалификаторыЧисла`, `КвалификаторыСтроки`, etc. as referenced), `КвалификаторыЧисла` (digits/fraction/sign/`ДопустимыйЗнак` property for enum test compatibility), `КвалификаторыСтроки` (length), minimal `КвалификаторыДаты`/others if referenced; coercion of numbers/strings to descriptor types per tests (digits overflow saturation, non-numeric string -> 0, `ДоступныеЗначения` filtering -> Undefined when not allowed/coerced not member).
- Stub `ЗаписьXML` constructible type (`Новый ЗаписьXML`) producing heap object with type name `ЗаписьXML` (used in mixed sort test); add to standard registry; also `ЧтениеJSON` already exists.
- Shared helper `global property НаправлениеСортировки` installed in `Runtime::install_standard_globals` (`Возр`/`Убыв` fields; values interpreted by sorts); register in standard registry; update registry types/globals with by_value params as needed.
- Tests: direct runtime `tests/value_list.rs` covering all 23 reference scenarios; verify `bslco test C:/w/onescript/OneScript/tests/value-list.os` 23/23 green; keep workspace green.

**Steps:** [ ] read `value-list.os`; [ ] write RED tests; [ ] implement runtime/types/registry; [ ] run focused + workspace + `bslco test value-list.os`; commit `feat(runtime): add ValueList, type descriptors and list sorting/coercion`.

---

### Task 2: `ТаблицаЗначений` (columns/rows/copy/load/find/sort/collapse/indices/totals) (`valuetable.os`)

**Files:** modify `crates/bsl-runtime/src/{heap,ops,runtime,collections,error,lib}.rs` (new `table.rs` if helpful); `crates/bsl-conformance/src/registry.rs`; create `crates/bsl-runtime/tests/value_table.rs`; conformance tests. Read `C:/w/onescript/OneScript/tests/valuetable.os` fully.

**Produced:**
- New heap/runtime types `ТаблицаЗначений`, `КолонкиТаблицыЗначений`, `КолонкаТаблицыЗначений`, `СтрокаТаблицыЗначений`, indices collection (`Индексы`); GC traces rows/columns/indices values; canonical type labels; `ТипЗнч` correct.
- Columns collection: `Добавить(name[, type_desc])` returns column object; `Вставить(index, name[, type_desc])`; `Удалить(column|name|index)`; `Сдвинуть(column, offset)`; `Найти(name)` -> column/Undefined; `Индекс(column|name)` with exact errors for invalid primitive/object arg; `Получить(index)` range error; `Количество`; `Очистить`; access column by name property (`Колонки.Ключ`) and index; column `.Имя`, `.ТипЗначения`, `.Ширина` (and other tested properties); name validation rules/errors (invalid names, commas in names handling in find/collapse/copy etc per tests).
- Table rows: `Добавить([row])` returns row; `Вставить(index, row)` / errors outside size; `Удалить(row|index?)`, `Сдвинуть(row, offset)` with bounds/errors; `Количество`, `Очистить`, `Получить(index)`, index read/write by row index (0-based) and column name/index; row object fields/properties by column name (get/set), `[columnName]`/`[columnIndex]`, `.Владелец()` maybe per tests; independent new rows owned by table; row access after reordering/deletion per tests.
- Table operations per `valuetable.os`: `Скопировать(...)` variants (full, by row array, by column list, by filter Structure; errors incl empty column list); `ВыгрузитьКолонку(column|name|index)` -> Array; `ЗагрузитьКолонку(array, column|name|index)` (length/type errors, coercion); `Найти(value, columnsSpec)` (strict typed equality, column subset, returns row/Undefined, uses indices if present); `НайтиСтроки(filterStructure[, columns])` (exact structure matching, missing column/wrong type errors, empty column list behavior); index collection `Индексы.Добавить(columnsSpec)`/remove if used; `Сортировать(columnsSpec)` (asc/desc keywords `Возр`/`Убыв`, comma/space syntax, invalid param errors, mixed types order incl Type values/objects, stable expected, class instances from `ЗагрузитьСценарийИзСтроки` sorted by property); `Свернуть(keysSpec, sumSpec)` (group rows, sum numeric columns, type coercion rules for mixed types and column type descriptors, empty column lists behavior); `ЗаполнитьЗначения(value, columnsSpec)`; `Итог(column)` (numeric sum/0 rules, type descriptor number/string/date/no-columns cases per tests).
- Type coercion for column `ОписаниеТипов` when assigning values/loading/collapsing (digits/string length/date), type errors; `ЗаписьXML`/`ЧтениеJSON`/`Цифры`? use existing/new Type values.
- Needed globals/builtins for valuetable tests: minimal `Формат(value, "ЧГ=")` (number-to-string; tests use keys generated with same call, implement enough), `ТекущаяУниверсальнаяДатаВМиллисекундах()` (monotonic elapsed ms Int; for performance test indexed search must be far faster than linear), `ЗагрузитьСценарийИзСтроки` class object sorting already available (ensure sorted class rows work); register these with registry by_value arities; existing `ЗагрузитьСценарийИзСтроки`/`Формат` etc.
- Exact error strings asserted in tests via `ИнформацияОбОшибке().Описание`; no `NullReferenceException` leaks; no panics; index search optimization ensuring performance test passes reliably (large table index lookup O(1)/map vs linear; ensure not flaky by making indexed path much faster).
- Tests: direct runtime `tests/value_table.rs` plus `bslco test valuetable.os` 59/59 green; existing tests green.

**Steps:** [ ] read `valuetable.os`; [ ] write RED tests for table core/features; [ ] implement runtime table/indices/helpers/registry; [ ] run focused + workspace + `bslco test valuetable.os`; fix until 59/59; commit `feat(runtime): add ValueTable columns, rows, find/sort/collapse and indices`.

---

### Task 3: `ДеревоЗначений` and `find-in-collections` integration (`valuetree.os`, `find-in-collections.os`)

**Files:** modify `crates/bsl-runtime/src/{heap,ops,runtime,collections,table.rs,lib.rs}`; `crates/bsl-conformance/src/registry.rs`; tests `crates/bsl-runtime/tests/value_tree.rs`, `collection_search.rs`; conformance tests. Read `C:/w/onescript/OneScript/tests/{valuetree,find-in-collections}.os` fully.

**Produced:**
- ValueTree runtime types `ДеревоЗначений`, `КолонкиДереваЗначений`, `СтрокаДереваЗначений`, `СтрокиДереваЗначений`; shared column model with table semantics (add/insert/delete/move/find/index/get/count/clear/by name, type descriptors). Tree root collection `Строки` supports `Добавить()`/`Вставить`/`Удалить`/`Сдвинуть`/`Индекс`/`Количество`/`Очистить`/`Получить`, nested node `.Строки` child collection; node `.Родитель`, `.Уровень`, `.Индекс`, built-in properties per tests; columns `.Ширина` etc; `Скопировать`; `ВыгрузитьКолонку`/`ЗагрузитьКолонку` recursive row hierarchy; `Найти(value[, column[, recursive]])` / `НайтиСтроки(Structure[, recursive])` per tests; `Сортировать(columnsSpec[, recursive])`; `Итог(column[, includeChildren])` per tests; type coercion / errors / load-unload; property/access by column name/index; edge cases around adding/deleting columns and accessing nodes.
- Ensure table/tree/list `Найти`/`НайтиСтроки` strict typed equality for `find-in-collections.os`: Bool not equal Int 0/1, etc; all 14 tests pass (Array/FixedArray/List/Table/Tree rows/find rows).
- Tests: `value_tree.rs`/`collection_search.rs` direct + `bslco test valuetree.os` 15/15 and `bslco test find-in-collections.os` 14/14; all prior green.

**Steps:** [ ] read tests; [ ] write RED tests; [ ] implement tree/registry/search fixes; [ ] focused + workspace + both reference files green; commit `feat(runtime): add ValueTree hierarchy/search and strict collection find semantics`.

---

### Task 4: M3b-2 acceptance test, README and integration

**Files:** create `crates/bsl-conformance/tests/reference_m3b2.rs`; modify `README.md`; fix any remaining integration gaps.

**Produced:**
- `reference_m3b2.rs` ignored requiring `BSLCO_REFERENCE_TESTS`, targets/counts: `value-list.os` 23, `valuetable.os` 59, `valuetree.os` 15, `find-in-collections.os` 14; assertions total_tests/failed_tests==0/ok/checks>0 with debug context.
- README status M3b-2 with targeted files passing and verification command; preserve existing commands.
- Full verification: workspace tests, parse-all 186, reference_m2 (3), reference_m3 (136), reference_m3b (17), reference_m3b2 (111) all green warning-free; `bslco test` on four target files green; commit `test(conformance): add M3b-2 data-structure reference acceptance and README`.

---

## M3b-2 Acceptance Checklist
- [ ] `value-list.os` 23/23, `valuetable.os` 59/59, `valuetree.os` 15/15, `find-in-collections.os` 14/14 green via `bslco test`/harness; 111 new reference tests total.
- [ ] Runtime/type descriptions/qualifiers/stubs/registry entries complete and consistent; canonical type labels; GC/ops exhaustive; no panics; exact error strings.
- [ ] Workspace 386+ tests, parse-all 186, reference_m2 1/1, reference_m3 136/136, reference_m3b 17/17, reference_m3b2 111/111 green; warning-free; README M3b-2; no external crates/clean-room.
