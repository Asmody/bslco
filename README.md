# bslco

[![CI](https://github.com/Asmody/bslco/actions/workflows/ci.yml/badge.svg)](https://github.com/Asmody/bslco/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Asmody/bslco)](https://github.com/Asmody/bslco/releases)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#лицензия)

Независимая (clean-room) реализация исполнителя скриптов BSL (1C:Enterprise) и компилятора в нативный код через LLVM на Rust. Совместимость поведения сверяется с внешним корпусом тестов OneScript; код и тесты OneScript не заимствуются и не вендорятся.

- **Исходный код:** [github.com/Asmody/bslco](https://github.com/Asmody/bslco).
- **Версия:** 1.5.0 (2026-12-31). История изменений — [CHANGELOG.md](CHANGELOG.md).
- **Лицензия:** [MIT OR Apache-2.0](#лицензия).

## Сборка

Требования:

- Rust 1.101+ (edition 2021), Cargo.
- Для AOT-компиляции — LLVM/clang и системный линковщик (см. раздел [AOT-сборка](#aot-сборка)).

```bash
git clone https://github.com/Asmody/bslco.git
cd bslco
cargo build --release --workspace
./target/release/bslco --version   # Windows: target\release\bslco.exe --version
```

Для AOT-сборки нужна статическая библиотека runtime (`cargo build -p bsl-runtime`; `cargo build --release --workspace` собирает её вместе со всем workspace).

## CLI

```text
usage: bslco check <file-or-dir>...
       bslco test <file-or-dir>...
       bslco run <script.os> [args...]
       bslco build <script.os> [-o <exe>] [--emit-llvm <dir>]
       bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]
```

- `bslco check <file-or-dir>...` — статическая проверка файлов и каталогов без исполнения; печатает диагностику и итог `N files checked, M errors`. Коды выхода: `0` — ошибок нет, `1` — ошибки проверки, `2` — ошибка чтения/использования.
- `bslco test <file-or-dir>...` — запуск test-файлов на VM; печатает `<file>: <passed>/<total> passed (<checks> checks)` и `FAIL ...`. Коды выхода: `0` — успех, `1` — провалы/ошибки загрузки, `2` — ошибка использования.
- `bslco run <script.os> [args...]` — исполнение тела модуля на VM; вывод `Сообщить` пишется в stdout, аргументы доступны в `АргументыКоманднойСтроки`. Коды выхода: `0` — успех; `1` — ошибка компиляции/загрузки, необработанное BSL-исключение или ошибка запуска; `2` — ошибка использования CLI или внутренняя ошибка.
- `bslco build <script.os> [-o <exe>] [--emit-llvm <dir>]` — статическая AOT-сборка нативного исполняемого файла.
- `bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]` — статическая AOT-сборка и запуск test-исполняемого файла.
- `bslco --version`/`-V` — печатает версию (например, `bslco 1.5.0`); `--help`/`-h` — общую справку.

## AOT-сборка

Статический AOT собирает автономный исполняемый файл из BSL-скрипта для хост-платформы: Windows x64 MSVC или Linux x64 GNU. Кросс-компиляция не поддерживается.

```bash
cargo build --release --workspace
cargo run --release -p bsl-cli --bin bslco -- build script.os
cargo run --release -p bsl-cli --bin bslco -- build script.os -o output.exe --emit-llvm out_ir
```

- По умолчанию результат — `<stem>.exe` в текущем каталоге на Windows и `<stem>` на Linux; `-o`/`--output` задаёт путь, `--emit-llvm <dir>` сохраняет сгенерированные `.ll`-модули и `main.ll`.
- Коды выхода собранной программы: `0` — успех, `1` — необработанное BSL-исключение, `2` — внутренняя/AOT-неподдерживаемая ошибка.
- **Windows:** LLVM `clang`, `lld-link.exe` (предпочтительно) или MSVC `link.exe`, библиотеки MSVC x64 и Windows SDK 10.
- **Linux:** `clang` и системные библиотеки; в CI дополнительно ставится `lld`.
- **Переопределения окружения:** `BSLCO_CLANG`, `BSLCO_LINK`, `BSLCO_MSVC_LIB`, `BSLCO_WINSDK_LIB`, `BSLCO_RUNTIME_STATICLIB` (путь к статической библиотеке `bsl_runtime.lib`/`libbsl_runtime.a`).
- `BSLCO_GC_STRESS=1` включает сборку мусора на каждом safepoint в VM и AOT-исполняемом файле.
- `BSLCO_MAX_CALL_DEPTH` переопределяет лимит глубины вызовов BSL (по умолчанию 1024; диапазон 32..=1048576).

Статическая политика: обычная AOT-сборка не содержит встроенной VM, интерпретатора или runtime-компилятора; динамические конструкции (`Выполнить`/`Вычислить`, загрузка сценариев, `Рефлектор`, обработчики событий и т.п.) отклоняются на этапе эмиссии с диагностикой `unsupported AIR ... static AOT` или возвращают `STATUS_INTERNAL` (код выхода `2`). Подробнее — [docs/architecture.md](docs/architecture.md) и [политика динамического кода в AOT](docs/decisions/2026-12-27-aot-dynamic-code-policy.md).

## Бенчмарки

Вычислительный набор `benchmarks/*.os` (`loops`, `decimal`, `strings`, `collections`, `calls`, `io`), 1 прогрев и медиана 5 прогонов, отчёт [docs/benchmarks/2026-12-31-compute-benchmarks.md](docs/benchmarks/2026-12-31-compute-benchmarks.md):

| Движок | Сумма медиан, мс |
|---|---:|
| OneScript | 3747 |
| bslco VM | 1562 |
| bslco AOT | 367 |

AOT/VM = 0.23x, VM/OneScript = 0.42x, AOT/OneScript = 0.10x; bslco быстрее OneScript на всех 6 бенчмарках; суммарная сборка AOT — 1608 мс. Остальные отчёты — в [docs/benchmarks/](docs/benchmarks/).

```bash
python benchmarks/run_benchmarks.py \
  --oscript /path/to/oscript \
  --bslco target/release/bslco \
  --iters 5 --out docs/benchmarks/report.md
```

## Документация

- [docs/architecture.md](docs/architecture.md) — архитектура, модель значений/GC, VM, LLVM AOT и ограничения.
- [docs/versioning.md](docs/versioning.md) — SemVer 2.0.0, ведение CHANGELOG и релизный процесс.
- [docs/decisions/](docs/decisions/) — принятые архитектурные решения.
- [docs/benchmarks/](docs/benchmarks/) — отчёты о производительности.
- [CHANGELOG.md](CHANGELOG.md) — история изменений.
- [CONTRIBUTING.md](CONTRIBUTING.md), [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md), [SECURITY.md](SECURITY.md) — участие в разработке и безопасность.

## Лицензия

Лицензирован на условиях **MIT OR Apache-2.0** по выбору пользователя:

- [LICENSE-MIT](LICENSE-MIT)
- [LICENSE-APACHE](LICENSE-APACHE)

## Благодарности

- OneScript и его корпус тестов `tests/*.os` — внешний поведенческий оракул для проверки совместимости.
- 1C:Enterprise — товарный знак ООО «1С»; проект не аффилирован с 1С и не содержит её кода.
