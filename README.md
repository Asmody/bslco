# bslc

Независимая (clean-room) реализация исполнителя скриптов BSL и компилятора в нативный код через LLVM на Rust.

- Статус: **M3 — эталонные тесты runtime, строк и JSON** (M3: 0-базовые массивы и многомерные конструкторы, значения типов/сценариев/UUID, Structure/Fixed-коллекции/Map, `ЗаполнитьЗначенияСвойств`, побитовые и строковые встроенные функции, `ЧтениеJSON`/`ПрочитатьJSON`, именованные глобальные свойства, динамические by-ref/out-параметры, внешние объекты с GC-корнями и порождением хостов; `bsl-conformance` с полным стандартным реестром, внешним объектом `Ожидаем` и добавлениями `UnitTestHost`; эталонные файлы `structure`, `collections`, `types`, `bitwise`, `global-json`, `stringoperations`, `array`, `fixed-array`, `fixed-structure`, `fixed-map` проходят на VM).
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
cargo run -p bsl-cli --bin bslc -- check C:/w/onescript/OneScript/tests
cargo run -p bsl-cli --bin bslc -- test C:/w/onescript/OneScript/tests/example-test.os
```
