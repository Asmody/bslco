# bslco

[![CI](https://github.com/Asmody/bslco/actions/workflows/ci.yml/badge.svg)](https://github.com/Asmody/bslco/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Asmody/bslco)](https://github.com/Asmody/bslco/releases)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#лицензия)

Независимая (clean-room) реализация исполнителя скриптов BSL (1C:Enterprise) и компилятора в нативный код через LLVM на Rust. Совместимость поведения сверяется с внешним корпусом тестов OneScript; код и тесты OneScript не заимствуются и не вендорятся.

- **Исходный код:** [github.com/Asmody/bslco](https://github.com/Asmody/bslco).
- **Версия:** 1.3.0 (2026-12-29). История изменений — [CHANGELOG.md](CHANGELOG.md).
- **Архитектура и границы релизов:** [docs/architecture.md](docs/architecture.md).
- **Версионирование и релизы:** [docs/versioning.md](docs/versioning.md).
- **Политика динамического кода в AOT:** [docs/decisions/2026-12-27-aot-dynamic-code-policy.md](docs/decisions/2026-12-27-aot-dynamic-code-policy.md).
- **Лицензия:** [MIT OR Apache-2.0](#лицензия).

## Возможности

- **Frontend BSL:** препроцессор, лексер, парсер, диагностика с позициями, каталог StdLib, загрузка модулей и импортов (`bsl-frontend`), реестр контекстов, binder/HIR, AIR, оптимизации, регистровый байткод (`bsl-syntax`, `bsl-stdlib`, `bsl-semantics`, `bsl-ir`); opt-in диалект `.tbsl` с литералами массивов/структур, spread и блочными комментариями.
- **VM:** регистровая байткод-машина с инициализацией модулей, кадрами/слотами/ссылками, таблицами обработчиков исключений, трассировкой, динамическими `Выполнить`/`Вычислить`, загрузкой сценариев, `Рефлектор`, моделью сценариев/классов и пользовательскими итераторами (`bsl-vm`).
- **Runtime:** 16-байтовый `Value`, `ObjId`-куча с поколениями, mark-sweep GC с `BSLCO_GC_STRESS=1`; `bsl-runtime` зависит от `std` и path-крейтов `bsl-abi`/`bsl-stdlib`, внешних крейтов в workspace нет.
- **Стандартная библиотека:** коллекции (`Массив`, `Структура`, `Соответствие`, `СписокЗначений`, `ТаблицаЗначений`, `ДеревоЗначений`, `ОписаниеТипов` и квалификаторы), потоковые JSON-объекты (`ЧтениеJSON`/`ЗаписьJSON`, `ПараметрыЗаписиJSON`, даты JSON), потоковые XML-объекты (`ЧтениеXML`/`ЗаписьXML`, параметры и контекст пространств имён), двоичные данные (`ДвоичныеДанные`, `БуферДвоичныхДанных`, `ПотокВПамяти`, `ФайловыйПоток`, `ЧтениеДанных`, `ЗаписьДанных`, `ХешированиеДанных` — MD5/SHA1/SHA256/SHA384/SHA512/CRC32, hex/Base64-преобразования), regex (объект `РегулярноеВыражение` и API 1С 8.3.23+ `СтрПодобнаПоРегулярномуВыражению`/`СтрНайтиПоРегулярномуВыражению`/`СтрНайтиВсеПоРегулярномуВыражению`/`СтрЗаменитьПоРегулярномуВыражению`), текст и кодировки (`ЧтениеТекста`/`ЗаписьТекста`/`ТекстовыйДокумент`, CP866/CP1251/UTF-8/UTF-16/UTF-32, BOM), файловая система, переменные среды и `АргументыКоманднойСтроки`, `Консоль` (базовый вывод/перенаправление/кодировки), процессы (`СоздатьПроцесс`, `Процесс`, `ЗапуститьПриложение`, `ТекущийПроцесс`, `НайтиПроцессыПоИмени`/`ПоИдентификатору`), `СистемнаяИнформация`, `ИнформацияОДиске` и специальные папки, часовые пояса и границы недели, события (`ДобавитьОбработчик`/`УдалитьОбработчик`/`ВызватьСобытие` в VM), HTTP-клиент `http://` (потоковые тела, `ИнтернетПрокси`, автоматическая распаковка gzip), даты/время с тиками `1/10000` и DST, математика, `Формат`, строковые и глобальные функции, `ИнформацияОбОшибке`, `ГенераторСлучайныхЧисел`, `Действие`/`Action`, `СтатусСообщения`, `ЗаполнитьЗначенияСвойств`.
- **LLVM AOT:** детерминированная эмиссия LLVM IR из AIR, сборка автономных исполняемых файлов со статической библиотекой `bsl-runtime` и C ABI `bsl-abi`, shadow-кадры, safepoints и status-based исключения; статический test-хост с `AOT-REPORT`/`AOT-FAIL`.
- **CLI и test-хост:** `bslco check`, `test`, `run`, `build`, `aot-test`, `--version`, `--help`; `bslco run script.os arg1 arg2` передаёт аргументы в `АргументыКоманднойСтроки`, `ЗавершитьРаботу(код)` задаёт код выхода; общий `ЮнитТестирование`/`Ожидаем` для VM и статического AOT.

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
       bslco run <script.os>
       bslco build <script.os> [-o <exe>] [--emit-llvm <dir>]
       bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]
```

- `bslco check <file-or-dir>...` — статическая проверка файлов и каталогов (препроцессор/лексер/парсер/связывание/lowering/валидация байткода, без исполнения); печатает диагностику и итог `N files checked, M errors`. Коды выхода: `0` — ошибок нет, `1` — синтаксические ошибки, `2` — ошибка чтения/использования.
- `bslco test <file-or-dir>...` — запуск test-файлов на VM с общим test-хостом; печатает `<file>: <passed>/<total> passed (<checks> checks)` и `FAIL ...`. Коды выхода: `0` — успех, `1` — провалы/ошибки загрузки, `2` — ошибка использования.
- `bslco run <script.os>` — исполняет тело модуля скрипта на VM без test-хоста; захваченный вывод `Сообщить` пишется в stdout. Коды выхода: `0` — успех; `1` — ошибка компиляции/загрузки, необработанное BSL-исключение (`error: <сообщение>` и трассировка `в <функция> (модуль <имя>, pc <n>)` в stderr) или ошибка запуска; `2` — ошибка использования CLI или внутренняя ошибка. Относительные пути и импорты разрешаются относительно канонического каталога скрипта.
- `bslco build <script.os> [-o <exe>] [--emit-llvm <dir>]` — статическая AOT-сборка нативного исполняемого файла.
- `bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]` — статическая AOT-сборка и запуск test-исполняемого файла.
- `bslco --version`/`-V` — печатает версию (например, `bslco 1.3.1`, из `CARGO_PKG_VERSION`); `--help`/`-h` — общую справку.

## Диалект `.tbsl` (экспериментально)

Файлы с расширением `.tbsl` парсятся в диалекте TypedBSL; `.os` (и любые другие расширения) остаются строгим BSL и не принимают новый синтаксис. Поддержаны ровно четыре расширения:

- литералы массивов: `[1, 2, 3]`, вложенные `[[1, 2]]`, пустой `[]`;
- литералы структур: `{Name: "John", Age: 30}`, пустой `{}`, ключи-идентификаторы или строки в кавычках (`{"Function": 1}`); дубли ключей без spread — ошибка компиляции;
- spread: `[...A, 3]`, `{...Base, Age: 31}`, `{Name: "X", ...Base, Name: "Y"}` (последний ключ выигрывает); spread работает по массивам, фиксированным массивам, структурам, фиксированным структурам, соответствиям и фиксированным соответствиям;
- блочные комментарии `/* ... */` (не вкладываются, закрываются первым `*/`; `#` внутри комментария не считается директивой препроцессора).

Литералы и spread вычисляются слева направо, поддерживаются в VM и статическом LLVM AOT. Команды CLI (`check`, `test`, `run`, `build`, `aot-test`) принимают `.tbsl`; обход каталогов в `check`/`test` включает и `.os`, и `.tbsl`. Пример:

```bash
bslco run script.tbsl
bslco aot-test tests.tbsl -o tests.exe
```

Не входят в диалект: литералы `Соответствие`, `Record`, `Выбор`, объявления типов/аннотации `X: Тип`, `let`, лямбды, generics, кортежи и pattern matching.

## AOT-сборка

Статический AOT собирает автономный исполняемый файл из BSL-скрипта для хост-платформы: Windows x64 MSVC или Linux x64 GNU. Кросс-компиляция не поддерживается.

```bash
cargo build --release --workspace
cargo run --release -p bsl-cli --bin bslco -- build script.os
cargo run --release -p bsl-cli --bin bslco -- build script.os -o output.exe --emit-llvm out_ir
```

- По умолчанию результат — `<stem>.exe` в текущем каталоге на Windows и `<stem>` на Linux; `-o`/`--output` задаёт путь, `--emit-llvm <dir>` сохраняет сгенерированные `.ll`-модули и `main.ll`.
- Коды выхода собранной программы: `0` — успех, `1` — необработанное BSL-исключение, `2` — внутренняя/AOT-неподдерживаемая ошибка. `Сообщить` пишет в буфер runtime, который сбрасывается в stdout при любом завершении.
- **Windows:** LLVM `clang` (проверено на LLVM 21.1.1), `lld-link.exe` (предпочтительно) или MSVC `link.exe`, библиотеки MSVC x64 и Windows SDK 10.
- **Linux:** строго `clang` (fallback на `gcc` отсутствует), системные библиотеки; в CI дополнительно ставится `lld`.
- **Переопределения окружения:** `BSLCO_CLANG`, `BSLCO_LINK`, `BSLCO_MSVC_LIB`, `BSLCO_WINSDK_LIB`, `BSLCO_RUNTIME_STATICLIB` (путь к статической библиотеке `bsl_runtime.lib`/`libbsl_runtime.a`).
- `BSLCO_GC_STRESS=1` включает сборку мусора на каждом safepoint как в VM, так и в AOT-исполняемом файле.
- `BSLCO_MAX_CALL_DEPTH` переопределяет лимит глубины вызовов BSL (по умолчанию 1024; диапазон 32..=1048576; действует и в VM, и в AOT).

Статическая политика: обычная AOT-сборка не содержит встроенной VM, интерпретатора или runtime-компилятора. Статически известные динамические конструкции (`Выполнить`/`Вычислить`, динамическая загрузка сценариев, `Рефлектор`, `Execute`, обработчики событий, ссылки на методы/модули, `New(Dynamic)`) отклоняются на этапе эмиссии с диагностикой `unsupported AIR ... static AOT`; value-зависимые неподдерживаемые пути возвращают `STATUS_INTERNAL` (код выхода `2`). `ЭтотОбъект`/`This` в статическом AOT эмитируется как `Неопределено`, экземпляры сценариев/классов и callable-ссылки на модули не поддерживаются, `ПроверитьКодСОшибкой` в AOT test-хосте даёт детерминированный провал. Подробнее — [docs/architecture.md](docs/architecture.md) и [политика динамического кода](docs/decisions/2026-12-27-aot-dynamic-code-policy.md).

## Ограничения

- **Ресурсные лимиты** (защита от аварийного завершения; превышение даёт диагностику или перехватываемое BSL-исключение): глубина вызовов BSL — 1024 (`BSLCO_MAX_CALL_DEPTH`), вложенность выражений — 256, длина цепочек операторов — 1000, вложенность аннотаций — 100, вложенность записываемого JSON — 256; циклические ссылки в `ЗаписатьJSON` дают BSL-исключение.
- **Циклический `#Использовать`** — ошибка компиляции `mod.import_cycle`.
- **Кодировки исходников:** UTF-8 (BOM допустим); CP1251 и UTF-16 не читаются. Числовые литералы с точкой в конце (`17.`) не поддерживаются. `СтрШаблон` принимает не более 11 аргументов (шаблон + 10 подстановок; OneScript — 9).
- **AOT ABI:** статическая библиотека `bsl_runtime.lib`/`libbsl_runtime.a` должна соответствовать версии bslco (сигнатура `bsl_frame_push` изменилась в 1.3.1); поиск — `BSLCO_RUNTIME_STATICLIB` или рядом с исполняемым файлом.
- **Статический AOT:** только статический срез T0/T1 без встроенной VM/интерпретатора/компилятора; полный профиль (`M4c`/full-profile) явно отложен за пределы v1. Статический AOT-набор — 26 файлов / 297 тестов на Windows (294 на Linux; `formatting.os` — 16/13); VM-набор — 54 эталонных файла / 742 теста на Windows (36 эталонных файлов / 505 тестов замороженного v1.0-набора и 18 файлов / 237 тестов `reference_v11_stdlib`).
- **Динамические эталонные файлы остаются VM-only:** `types.os`, `valuetable.os`, `constructor.os`, `directives.os`, `iterators/test-iterators.os`, `eval.os`, `annotations.os`, `enum.os`, `text-write.os`, `global-funcs.os`.
- **Вне v1.2:** фоновые задания (`ФоновыеЗадания`/`tasks.os`), `ТекущийПоток`/блокировки/очереди, полный `console.os` (перенаправление в фоновых заданиях), фоновый тест `events.os`, `http.os` с `StreamEvent`/`ВебСервером` и полный HTTPS/TLS/реальное прокси-туннелирование (поддерживаются `http://`, объект `ИнтернетПрокси`, gzip и потоковые тела), `zip/*`, `XMLSchema`/XDTO/XSLT, NativeApi/COM/addin/`#Использовать`-пакеты, `Рефлектор` и динамика вне VM, JIT/WASM/JS.
- **Точные ограничения:** `ТекстовыйДокумент.Записать` при нуле строк записывает 0 байт; `УдалитьСтроку`/`ЗаменитьСтроку` при индексе вне диапазона выбрасывают ошибку; `ПрочитатьДатуJSON` для дат с `Z`/смещением возвращает записанные наивные компоненты; конструктор `ИнформацияОбОшибке` не предоставляет `.Параметры`; локальный HTTP-фикстур эталонных тестов последовательный.

## Тестирование

```bash
cargo build -p bsl-runtime
cargo test --workspace
cargo test -p bsl-llvm --test aot_e2e
cargo test -p bsl-cli --test build_cli
```

Внешний корпус OneScript не входит в репозиторий и подключается переменной `BSLCO_REFERENCE_TESTS`; соответствующие тесты помечены `#[ignore]`:

```bash
export BSLCO_REFERENCE_TESTS=/path/to/OneScript/tests
cargo test -p bsl-cli --test parse_all -- --ignored --nocapture
for t in reference_m2 reference_m3 reference_m3b reference_m3b2 reference_m3b3 \
         reference_m3c1 reference_m3c2 reference_m3c3; do
  cargo test -p bsl-conformance --test "$t" -- --ignored --nocapture
done
cargo test -p bsl-llvm --test reference_m4b -- --ignored --nocapture
```

AOT-тесты (`aot_e2e`, `build_cli`, `reference_m4b`) пропускаются только при недоступности локального инструментария (LLVM/clang/линковщик, на Windows также MSVC/Windows SDK). Если инструментарий найден, но статическая библиотека runtime не собрана, тест падает с подсказкой выполнить `cargo build -p bsl-runtime`.

`reference_m3c3` поднимает локальный std-only HTTP-фикстур на `127.0.0.1:0` и не требует доступа в интернет. В CI (`.github/workflows/ci.yml`) на `ubuntu-latest` и `windows-latest` выполняются `cargo build -p bsl-runtime`, `cargo build --release --workspace` и `cargo test --workspace`; внешний эталонный корпус в CI не подключается.

## Бенчмарки

Вычислительный набор `benchmarks/*.os` (`loops`, `decimal`, `strings`, `collections`, `calls`, `io`), 1 прогрев и медиана 5 прогонов, отчёт [docs/benchmarks/2026-12-28-review-fixes-compute-benchmarks.md](docs/benchmarks/2026-12-28-review-fixes-compute-benchmarks.md):

| Движок | Сумма медиан, мс |
|---|---:|
| OneScript | 3752 |
| bslco VM | 1569 |
| bslco AOT | 376 |

AOT/VM = 0.24x, VM/OneScript = 0.42x, AOT/OneScript = 0.10x; bslco быстрее OneScript на всех 6 бенчмарках; суммарная сборка AOT — 1340 мс. Общий бенчмарк по эталонным файлам — [docs/benchmarks/2026-12-28-benchmark.md](docs/benchmarks/2026-12-28-benchmark.md); история — [docs/benchmarks/2026-12-27-benchmark.md](docs/benchmarks/2026-12-27-benchmark.md) и [docs/benchmarks/2026-12-27-compute-benchmarks.md](docs/benchmarks/2026-12-27-compute-benchmarks.md).

```bash
python benchmarks/run_benchmarks.py \
  --oscript /path/to/oscript \
  --bslco target/release/bslco \
  --iters 5 --out docs/benchmarks/report.md
```

## Документация

- [docs/architecture.md](docs/architecture.md) — архитектура v1/v1.1, модель значений/GC, VM, LLVM AOT и ограничения.
- [docs/versioning.md](docs/versioning.md) — SemVer 2.0.0, ведение CHANGELOG и релизный процесс.
- [docs/decisions/](docs/decisions/) — принятые архитектурные решения.
- [docs/benchmarks/](docs/benchmarks/) — отчёты о производительности.
- [CHANGELOG.md](CHANGELOG.md) — история изменений.

## Участие в разработке

См. [CONTRIBUTING.md](CONTRIBUTING.md) и [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). Сообщения об уязвимостях — по правилам [SECURITY.md](SECURITY.md). Проект придерживается clean-room подхода: код и тесты OneScript могут использоваться только как внешний поведенческий оракул, без копирования.

## Лицензия

Лицензирован на условиях **MIT OR Apache-2.0** по выбору пользователя:

- [LICENSE-MIT](LICENSE-MIT)
- [LICENSE-APACHE](LICENSE-APACHE)

## Благодарности

- OneScript и его корпус тестов `tests/*.os` — внешний поведенческий оракул для проверки совместимости.
- 1C:Enterprise — товарный знак ООО «1С»; проект не аффилирован с 1С и не содержит её кода.
