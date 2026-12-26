# bslc

Независимая (clean-room) реализация исполнителя скриптов BSL и компилятора в нативный код через LLVM на Rust.

- Статус: **M2 — runtime, VM и harness** (M2: runtime с кучей/GC, операциями, коллекциями, внешними объектами и встроенными функциями; байткод-виртуальная машина с модулями, ссылками, обработчиками исключений, итераторами и трассировкой; `bsl-conformance` с конвейером компиляции и `UnitTestHost`; первые референсные тесты `values-test`, `example-test` и `goto` проходят на VM).
- Дизайн: [docs/superpowers/specs/2026-12-25-bsl-native-design.md](docs/superpowers/specs/2026-12-25-bsl-native-design.md).
- План M0: [docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md](docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md).
- План M1a: [docs/superpowers/plans/2026-12-25-m1a-semantics-hir.md](docs/superpowers/plans/2026-12-25-m1a-semantics-hir.md).
- Референс поведения — существующая C#-реализация OneScript и её корпус тестов `tests/*.os` (только внешний оракул, код не заимствуется).

## Проверка

```bash
cargo test
BSLC_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --nocapture
BSLC_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m2 -- --ignored --nocapture
cargo run -p bsl-cli --bin bslc -- check C:/w/onescript/OneScript/tests
cargo run -p bsl-cli --bin bslc -- test C:/w/onescript/OneScript/tests/example-test.os
```
