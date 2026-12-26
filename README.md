# bslc

Независимая (clean-room) реализация исполнителя скриптов BSL и компилятора в нативный код через LLVM на Rust.

- Статус: **M3b-3 — динамический вычислитель `Вычислить`/`Выполнить`, импорт каталогов, `Рефлектор` с аннотациями и таблицами рефлексии, перечисления (`ДопустимыйЗнак`, `ПростоПеречисление`), `Символы`/`Chars` и файловые/текстовые помощники** (M3b-3: динамическое `Вычислить`/`Выполнить` с разрешением идентификаторов и параметров по ссылке, импорт каталогов и объекты модулей, `Рефлектор` — `ПолучитьТаблицуМетодов`/`ПолучитьТаблицуСвойств` с аннотациями и вложенными параметрами, перечисления `ДопустимыйЗнак`/`ПростоПеречисление` и `КвалификаторыЧисла.ДопустимыйЗнак`, `Символы`/`Chars`, `ПолучитьИмяВременногоФайла`/`УдалитьФайлы`/`ЗаписьТекста`; эталонные файлы `eval.os` (20), `annotations.os` (6), `enum.os` (4), `symbols.os` (4) — 34 теста — проходят на VM; сохранены M3b-2 эталонные файлы `value-list.os` (23), `valuetable.os` (59), `valuetree.os` (15), `find-in-collections.os` (14), M3b-1 эталонные файлы `directives.os` (4), `constructor.os` (10), `iterators/test-iterators.os` (3) и M3-эталонные файлы `structure`, `collections`, `types`, `bitwise`, `global-json`, `stringoperations`, `array`, `fixed-array`, `fixed-structure`, `fixed-map`; всего 24 эталонных файла / 310 тестов). Ранее: **M3b-2 — коллекции значений (`СписокЗначений`, `ТаблицаЗначений`, `ДеревоЗначений`) и строгий поиск в коллекциях** (M3b-2: `СписокЗначений`/`ЭлементСпискаЗначений` с `ОписаниеТипов`/квалификаторами и сортировкой/приведением типов, `ТаблицаЗначений` с колонками/строками/копированием/загрузкой/поиском/сортировкой/сверткой/итогами/индексами, `ДеревоЗначений` с иерархией/поиском/сортировкой/итогами; эталонные файлы `value-list.os` (23), `valuetable.os` (59), `valuetree.os` (15), `find-in-collections.os` (14) проходят на VM; сохранены M3b-1 эталонные файлы `directives.os` (4), `constructor.os` (10), `iterators/test-iterators.os` (3) и M3-эталонные файлы `structure`, `collections`, `types`, `bitwise`, `global-json`, `stringoperations`, `array`, `fixed-array`, `fixed-structure`, `fixed-map`). Ранее: **M3b-1 — объектная модель сценариев/классов, динамическая загрузка и пользовательские итераторы** (M3b-1: модель объектов сценариев/классов — `ЭтотОбъект`/`This`, поля экземпляров, конструкторы с необязательными параметрами и сообщениями об арности, магическое представление, динамическая загрузка `ПодключитьСценарий`/`ЗагрузитьСценарий`/`ЗагрузитьСценарийИзСтроки`/`ТекущийСценарий`/`ОбъединитьПути`, разрешение `Новый` по реестру классов, протокол пользовательских итераторов и директива `#Итератор`, `ПроверитьКодСОшибкой`; эталонные файлы `directives.os` (4), `constructor.os` (10), `iterators/test-iterators.os` (3) проходят на VM; сохранены M3-эталонные файлы `structure`, `collections`, `types`, `bitwise`, `global-json`, `stringoperations`, `array`, `fixed-array`, `fixed-structure`, `fixed-map`).
- Дизайн: [docs/superpowers/specs/2026-12-25-bsl-native-design.md](docs/superpowers/specs/2026-12-25-bsl-native-design.md).
- План M0: [docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md](docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md).
- План M1a: [docs/superpowers/plans/2026-12-25-m1a-semantics-hir.md](docs/superpowers/plans/2026-12-25-m1a-semantics-hir.md).
- Референс поведения — существующая C#-реализация OneScript и её корпус тестов `tests/*.os` (только внешний оракул, код не заимствуется).

## Проверка

```bash
cargo test
BSLC_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --nocapture
BSLC_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m2 -- --ignored --nocapture
BSLC_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3 -- --ignored --nocapture
BSLC_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b -- --ignored --nocapture
BSLC_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b2 -- --ignored --nocapture
BSLC_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b3 -- --ignored --nocapture
cargo run -p bsl-cli --bin bslc -- check C:/w/onescript/OneScript/tests
cargo run -p bsl-cli --bin bslc -- test C:/w/onescript/OneScript/tests/example-test.os
```
