# bslc

Независимая (clean-room) реализация исполнителя скриптов BSL и компилятора в нативный код через LLVM на Rust.

- Статус: **M1c — AIR optimizations + register bytecode** (M1 завершён: linking, AIR lowering/optimizations, default thunks, bytecode encode/validate/disasm; M2 runtime/VM — следующий план).
- Дизайн: [docs/superpowers/specs/2026-12-25-bsl-native-design.md](docs/superpowers/specs/2026-12-25-bsl-native-design.md).
- План M0: [docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md](docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md).
- План M1a: [docs/superpowers/plans/2026-12-25-m1a-semantics-hir.md](docs/superpowers/plans/2026-12-25-m1a-semantics-hir.md).
- Референс поведения — существующая C#-реализация OneScript и её корпус тестов `tests/*.os` (только внешний оракул, код не заимствуется).

## Проверка

```bash
cargo test
BSLC_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --nocapture
cargo run -p bsl-cli --bin bslc -- check C:/w/onescript/OneScript/tests
```
