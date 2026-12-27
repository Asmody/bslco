# bslco

Независимая (clean-room) реализация исполнителя скриптов BSL и компилятора в нативный код через LLVM на Rust.

- Статус: **M5 / v1.0.0 — релиз v1** (2026-12-27). Замороженный объём v1: VM — 36 эталонных файлов / 505 тестов на Windows (502 на Linux), статический AOT — 26 файлов / 297 тестов на Windows (294 на Linux; `formatting.os` — 16/13), паритет normal/GC-stress; статическая политика AOT без встроенной VM/интерпретатора/компилятора, M4c/full-profile явно отложен за пределы v1; `bslco --version` печатает `bslco 1.0.0`. Полный `cargo test --workspace` — 855 passed, 10 ignored (122 test-таргета), без предупреждений.
- Архитектура v1: [docs/architecture.md](docs/architecture.md).
- Бенчмарки: [docs/benchmarks/2026-12-27-benchmark.md](docs/benchmarks/2026-12-27-benchmark.md) (эталонные файлы/тесты) и [docs/benchmarks/2026-12-27-compute-benchmarks.md](docs/benchmarks/2026-12-27-compute-benchmarks.md) (вычислительный набор; сумма медиан AOT 10698 мс против VM 12540 мс, AOT/VM 0.85x; VM/OneScript 3.35x, AOT/OneScript 2.86x).
- Политика динамического кода в AOT: [docs/decisions/2026-12-27-aot-dynamic-code-policy.md](docs/decisions/2026-12-27-aot-dynamic-code-policy.md).
- Дизайн: [docs/superpowers/specs/2026-12-25-bsl-native-design.md](docs/superpowers/specs/2026-12-25-bsl-native-design.md).
- План M0: [docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md](docs/superpowers/plans/2026-12-25-m0-frontend-skeleton.md).
- План M1a: [docs/superpowers/plans/2026-12-25-m1a-semantics-hir.md](docs/superpowers/plans/2026-12-25-m1a-semantics-hir.md).
- Референс поведения — существующая C#-реализация OneScript и её корпус тестов `tests/*.os` (только внешний оракул, код не заимствуется).

## CLI: команды и поведение

```text
usage: bslco check <file-or-dir>...
       bslco test <file-or-dir>...
       bslco run <script.os>
       bslco build <script.os> [-o <exe>] [--emit-llvm <dir>]
       bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]
```

- `bslco check <file-or-dir>...` — синтаксическая проверка (препроцессор/лексер/парсер) файлов и каталогов; печатает диагностику и итог `N files checked, M errors`. Код выхода `0` при отсутствии ошибок, `1` при синтаксических ошибках, `2` при ошибке чтения/использования.
- `bslco test <file-or-dir>...` — запуск test-файлов на VM с общим test-хостом (`ЮнитТестирование`/`Ожидаем`); печатает `<file>: <passed>/<total> passed (<checks> checks)` и `FAIL ...`; код `0` при успехе, `1` при провалах/ошибках загрузки, `2` при ошибке использования.
- `bslco run <script.os>` — исполняет тело модуля скрипта на VM без test-хоста. Захваченный вывод `Сообщить` пишется в stdout и сбрасывается до вывода ошибок. Коды выхода: `0` — успех; `1` — ошибка компиляции/загрузки, необработанное BSL-исключение (в stderr `error: <сообщение>` и трассировка `в <функция> (модуль <имя>, pc <n>)`) или ошибка запуска; `2` — ошибка использования CLI (нет аргумента, лишние аргументы, неизвестный флаг) или внутренняя ошибка/ошибка записи stdout. При ошибке компиляции stdout пуст, диагностика в stderr. `bslco run --help`/`-h` печатает `usage: bslco run <script.os>` и завершается с кодом `0`. Относительные пути и импорты разрешаются относительно канонического каталога скрипта, CWD восстанавливается после запуска.
- `bslco build <script.os> [-o <exe>] [--emit-llvm <dir>]` — статическая AOT-сборка нативного исполняемого файла (см. раздел AOT ниже).
- `bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]` — статическая AOT-сборка и запуск test-исполняемого файла (см. раздел AOT test-хоста ниже).
- `bslco --version`/`-V` — печатает `bslco 1.0.0` (версия из `CARGO_PKG_VERSION`); `--help`/`-h` — общую справку.

## Возможности и ограничения v1 (M3c completion)

- **Даты/время и JSON:** тики `1/10000` с округлением half-away-from-zero, компоненты даты (`Год`/`Месяц`/`День`/`Час`/`Минута`/`Секунда`), `Цел`, `ТекущаяДата`/`ТекущаяУниверсальнаяДата`, DST-aware `МестноеВремя`/`УниверсальноеВремя`, `ЗаписьJSON`/`ЗаписатьJSON`, `ПрочитатьJSON` с опциональным разбором дат по именам свойств, `ПрочитатьДатуJSON`, `ФорматДатыJSON`.
- **Regex:** `РегулярноеВыражение` с `Совпадает`/`НайтиСовпадения`/`Разделить`/`Заменить`, коллекции совпадений/групп (0-based, итерируемые), свойства `ИгнорироватьРегистр`/`Многострочный`, UTF-16-индексы и именованные группы; `ВРег`/`НРег`.
- **Текст и кодировки:** `ТекстовыйДокумент` (строки, чтение/запись, кодировки, разделители), `Base64Строка`/`Base64Значение`, `ДвоичныеДанные`, `УникальныйИдентификатор`.
- **XML/свойства/URL:** `XMLСтрока`/`XMLЗначение` с allowlist типов, `ЗаполнитьЗначенияСвойств` по пересечению/явному списку/исключениям, перечисления `ДопустимаяДлина`/`СпособКодированияСтроки`/`ИспользованиеByteOrderMark` и `НаправлениеСортировки`, URL-кодирование/декодирование.
- **Математика/строки:** `Окр`, `Pow` (десятичная точность для целых степеней), `Мин`/`Макс` (числа/строки, ошибка сравнения разнотипных), `Log`/`Log10`/`Sin`/`Cos`/`Tan`/`ASin`/`ACos`/`ATan`/`Exp`, `СтрЧислоВхождений`/`СтрЧислоСтрок`/`СтрПолучитьСтроку`.
- **Ошибки:** `ИнформацияОбОшибке` (`.Описание`, `.Причина`), `ПодробноеПредставлениеОшибки`/`КраткоеПредставлениеОшибки`, богатые описания с модулем/строкой в VM и статическом AOT, `ПрерватьТест`.
- **Файлы/HTTP/скрипты:** `КопироватьФайл`/`ПереместитьФайл` (локально и по HTTP), `НайтиФайлы` (маска/рекурсия), `УдалитьФайлы` (файл/каталог/маска), `ПолучитьМаскуВсеФайлы`, `HTTPСоединение`/`HTTPЗапрос`/`HTTPОтвет` (GET/DELETE и др. по HTTP, chunked, таймауты; HTTPS/TLS недоступен и даёт детерминированную ошибку), `ПолучитьПеременнуюСреды`, `СтартовыйСценарий`/`ТекущийСценарий`.
- **Ограничения:** `global-funcs.os` остаётся VM-only (динамическое `ПодключитьСценарий` и класс в setup); полный набор `http.os`, `timezones.os` и расширения `json/*` вне v1; статический AOT сохраняет политику без встроенной VM/интерпретатора/компилятора, а value-зависимые динамические пути остаются неподдерживаемыми (см. ниже); M4c/full-profile отложен.
- **Точные ограничения M3c completion:** `ТекстовыйДокумент.Записать` при нулевом числе строк записывает 0 байт; `УдалитьСтроку`/`ЗаменитьСтроку` при индексе вне диапазона выбрасывают ошибку (оракул в этом случае — no-op); `ПрочитатьДатуJSON` для входных дат с `Z`/смещением возвращает записанные наивные компоненты, а именованное чтение `ПрочитатьJSON` локализует дату; конструктор `ИнформацияОбОшибке` принимает массив стека и не предоставляет `.Параметры`; HTTP-клиент минимальный: только `http://` (HTTPS/TLS недоступен), без редиректов, прокси и изменения заголовков запроса; локальный HTTP-фикстур `reference_m3c3` последовательный (обрабатывает запросы по одному).

## AOT-сборка (M4a, в v1)

M4a собирает автономный исполняемый файл из BSL-скрипта (хост-платформа, Windows x64 MSVC или Linux x64 GNU):

```bash
cargo build -p bsl-runtime
cargo run -p bsl-cli --bin bslco -- build script.os
cargo run -p bsl-cli --bin bslco -- build script.os -o output.exe --emit-llvm out_ir
```

- Выход по умолчанию: `<stem>.exe` в текущем каталоге на Windows и `<stem>` на Linux (если задан `-o`/`--output`, используется указанный путь).
- `--emit-llvm <dir>` сохраняет все сгенерированные `.ll`-модули и `main.ll`.
- Успешная сборка печатает путь к исполняемому файлу и завершается с кодом 0; ошибки компиляции/эмиссии/инструментария выводятся в stderr и возвращают ненулевой код.
- Коды выхода собранной программы: `0` — успех (stdout сбрасывается), `1` — необработанное BSL-исключение (описание в stderr, stdout сбрасывается), `2` — внутренняя/AOT-неподдерживаемая ошибка (в stderr предпочтительно печатается `internal_error`, stdout сбрасывается).
- `Сообщить` пишет в буфер runtime; буфер выводится в stdout при каждом завершении программы, включая аварийные пути.

### Требования к инструментарию и переопределения

- **Windows**: LLVM `clang` (проверенный локально: 21.1.1 в `C:/Program Files/LLVM/bin/clang.exe`), x64-компоновщик `lld-link.exe` (предпочтительно) или MSVC `link.exe`, библиотеки MSVC x64 (VS Build Tools/MSVC) и Windows SDK 10 (`ucrt/x64` и `um/x64`). Каталоги MSVC и Windows SDK ищутся через `vswhere -all`, стандартные пути Visual Studio/Windows Kits 10 и переменные окружения; clang компилирует `.ll` в объектные файлы, компоновка идёт с явными `/LIBPATH`, `/SUBSYSTEM:CONSOLE`, `/ENTRY:mainCRTStartup`, `/defaultlib:msvcrt` и системными библиотеками (`kernel32`, `ntdll`, `userenv`, `ws2_32`, `dbghelp`, `synchronization`, `advapi32`, `bcrypt`).
- **Linux**: строго `clang` (fallback на `cc`/gcc отсутствует: `.ll` компилируется только clang) и стандартные системные библиотеки; линковка выполняется драйвером clang со статической библиотекой `libbsl_runtime.a` и `-lm -ldl -lpthread -lutil -lgcc_s -lrt`. Linux-сборка AOT проверяется в CI (`ubuntu-latest`: `apt-get install clang lld`, `cargo build -p bsl-runtime`, `cargo build --release --workspace`, `cargo test --workspace`). Локально на Windows-хосте штатный Linux-драйвер clang не запускался: выполнялась кросс-сборка `libbsl_runtime.a` под `x86_64-unknown-linux-gnu`, кросс-компиляция IR в ELF-объекты, линковка ELF через GNU ld в WSL (собственный crt-старт и системные glibc) и запуск под WSL для кодов выхода 0/1/2 и `BSLCO_GC_STRESS=1` (см. отчёт Task 5); это не заменяет полный Linux CI-прогон.
- **Статическая библиотека runtime**: `BSLCO_RUNTIME_STATICLIB` (явный путь к файлу) либо `target/{debug,release}/{bsl_runtime.lib,libbsl_runtime.a}` относительно текущего каталога/исполняемого файла/каталога манифеста. Собрать: `cargo build -p bsl-runtime` (или `cargo build --release --workspace`).
- **Переопределения окружения**: `BSLCO_CLANG` (путь к clang), `BSLCO_LINK` (путь к `lld-link.exe` или `link.exe`), `BSLCO_MSVC_LIB` (каталог `lib/x64` MSVC или его родитель), `BSLCO_WINSDK_LIB` (каталог версии Windows SDK с `ucrt/x64` и `um/x64`, либо корень `Windows Kits/10/Lib`), `BSLCO_RUNTIME_STATICLIB` (путь к статической библиотеке).
- `BSLCO_GC_STRESS=1` включает сборку мусора на каждом safepoint как в VM, так и в AOT-исполняемом файле (используется в дифференциальных тестах).

### Поддерживаемое подмножество и ограничения статического AOT (M4a–M3c)

M4a покрывает ядро T0/T1: значения и арифметику (целые/десятичные/строки/булева логика), ветвления/циклы/`Для Каждого`, рекурсию и параметры по умолчанию, массивы/структуры/итераторы, `Формат` и строковые builtin-функции, параметры по ссылке (включая вложенные и глобальные), импортируемые модули (экспортируемые переменные/вызовы и порядок инициализации), `Попытка`/`ВызватьИсключение`/`Исключение`/повторный выброс/`ОписаниеОшибки`/`ИнформацияОбОшибке`, ловимые runtime-ошибки (деление на ноль, индекс вне диапазона), `Сообщить` и пустые модули/функции без слотов.

Ограничения статического AOT (M4a–M3c): нативный `ТекущийСценарий()` и общий test-хост покрывают статический срез T0/T1; нет динамического VM-fallback и кросс-компиляции (только хост-таргет). В статическом AOT `ЭтотОбъект`/`This` эмитируется как `Неопределено`; создание экземпляров сценариев/классов (`ScriptInstance`/`Новый` пользовательского класса) и callable-ссылки на модули не поддерживаются. Инициализация модулей выполняется эагерно в порядке `0..N` (как VM `run_module_body` и `main.ll`), поэтому ошибка инициализации зависимого модуля возникает до выполнения тела импортирующего модуля и не перехватывается `Попыткой` верхнего уровня. Статически известные неподдерживаемые AIR-операции отклоняются на этапе эмиссии с ошибкой сборки и диагностикой `unsupported AIR ... static AOT`: ссылки на методы/глобальные функции/модули (`MethodRef`/`GlobalFunctionRef`/`ModuleRef`/`ImportedMethodRef`), `Выполнить` (`Execute`), обработчики событий (`AddHandler`/`RemoveHandler`), `New(Dynamic)`, VM-only глобальные функции (`AOT_VM_ONLY_GLOBALS`: `Вычислить`/`Eval`, `Выполнить`/`Execute`, `ЗагрузитьСценарий*`, `ПодключитьСценарий`, `Рефлектор`/`Reflector`) и `New(Рефлектор)`/`New(Reflector)`. На этапе выполнения возвращают внутренний статус (код выхода 2, `internal_error`) значение-зависимые неподдерживаемые пути (экземпляры сценариев/рефлектор/модульные callable-значения и т.п.). `ТекущийСценарий()` поддерживается нативно для входного сценария (метаданные скомпилированного пути); динамическая загрузка сценариев в статическом AOT недоступна. `ПроверитьКодСОшибкой` в статическом AOT test-хосте не компилирует и не исполняет код, а фиксирует детерминированный провал проверки; на VM работает полностью. Эталонные файлы вне статического среза (`types.os`, `valuetable.os`, `constructor.os`, `directives.os`, `iterators`, `eval.os`, `annotations.os`, `enum.os`, `text-write.os`, `global-funcs.os`) остаются VM-only: они используют динамические/VM-only операции (`eval.os` — `Вычислить`/`Выполнить`; `annotations.os`/`enum.os` — `Рефлектор`; `constructor.os`/`directives.os`/`iterators` — загрузку сценариев, экземпляры классов и пользовательские итераторы; `types.os`/`valuetable.os` — загрузку сценариев и более широкие объекты/возможности; `text-write.os` — `ПроверитьКодСОшибкой`; `global-funcs.os` — динамический `ПодключитьСценарий` и класс в setup) либо требуют опционального full-профиля. Даты/время, математика, regex и `ТекстовыйДокумент` входят в статический срез; полный набор `http.os`, `timezones.os` и расширения `json/*` остаются вне этой волны/отложены.

**Политика динамического кода в AOT:** обычная AOT-сборка намеренно не содержит встроенного интерпретатора, VM или runtime-компилятора; `Выполнить()`/`Вычислить()` и динамическая загрузка исходников в ней не исполняются (явная ошибка), а полный VM-fallback остаётся отдельным опциональным профилем на будущее (M4c/full-profile отложен за пределы v1). VM при этом остаётся полным исполнителем и эталоном семантики. Подробнее: [docs/decisions/2026-12-27-aot-dynamic-code-policy.md](docs/decisions/2026-12-27-aot-dynamic-code-policy.md).

## Статический AOT test-хост и `bslco aot-test` (M4b, в v1)

M4b собирает статический AOT-исполняемый файл тестов без встроенной VM/интерпретатора/компилятора и запускает экспортированные методы `ПолучитьСписокТестов`/тестов входного модуля:

```bash
cargo build -p bsl-runtime
cargo run -p bsl-cli --bin bslco -- aot-test test-script.os
cargo run -p bsl-cli --bin bslco -- aot-test test-script.os -o tests.exe --emit-llvm out_ir
```

- `bslco aot-test` компилирует сценарий через `build_test_executable`, запускает собранный exe из канонического каталога сценария (относительные файлы-фикстуры видят тот же cwd, что и VM-раннер `bslco test`), пробрасывает stdout/stderr и код выхода `0/1/2` дочернего процесса (путь сборки в stdout не печатается).
- Хост-объекты `ЮнитТестирование`/`Ожидаем` общие с VM (`bsl_runtime::test_host`); runtime вызывает экспортированные методы по таблице `NativeExport` и печатает детерминированный отчёт:
  - провалы: `AOT-FAIL <тест>: <сообщение>` (переводы строк в сообщении экранируются как `\r`/`\n`), по строке на провал в порядке обнаружения;
  - итог: `AOT-REPORT total=N passed=P failed=F checks=C`;
  - код выхода `0` при `failed=0` и отсутствии провалов, `1` при провалах/непойманных BSL-исключениях, `2` при внутренней/AOT-неподдерживаемой ошибке.
- `ТекущийСценарий()` в статическом AOT возвращает метаданные (`Источник`/`Каталог`/`Имя`) скомпилированного входного сценария; ограничение — только входной сценарий, без динамической загрузки других сценариев.
- `ПроверитьКодСОшибкой` в статическом AOT test-хосте не поддерживается: аргументы проверяются как обычно, проверка учитывается в `checks` и завершается детерминированным провалом `ПроверитьКодСОшибкой не поддерживается в статической AOT-сборке` (код не компилируется и не исполняется). На VM `ПроверитьКодСОшибкой` работает полностью.
- Статическая политика: при эмиссии детерминированно отклоняются с `unsupported AIR ... static AOT` VM-only глобальные функции (`Вычислить`/`Eval`, `Выполнить`/`Execute`, `ЗагрузитьСценарий*`, `ПодключитьСценарий`, `Рефлектор`/`Reflector`), `New(Рефлектор)`/`New(Reflector)`, `Execute`, обработчики событий и ссылки на методы/глобальные функции/модули; value-зависимые неподдерживаемые случаи на этапе выполнения дают `STATUS_INTERNAL` (код выхода 2), а не перехватываемое BSL-исключение.
- Статический эталонный прогон (`crates/bsl-llvm/tests/reference_m4b.rs`, gated by `BSLCO_REFERENCE_TESTS`): 26 файлов / 297 тестов на Windows (294 на Linux; `formatting.os` — 16/13) проходят на VM и в статическом AOT с паритетом `total/passed/failed/checks`, пустым stderr, отсутствием `AOT-FAIL` и идентичным stdout в обычном режиме и при `BSLCO_GC_STRESS=1`: `values-test.os` (1), `example-test.os` (1), `goto.os` (10), `structure.os` (11), `collections.os` (9), `bitwise.os` (6), `global-json.os` (30), `stringoperations.os` (48), `array.os` (4), `fixed-array.os` (4), `fixed-structure.os` (10), `fixed-map.os` (8), `value-list.os` (23), `valuetree.os` (15), `find-in-collections.os` (14), `formatting.os` (16/13), `file-object.os` (16), `temp-files.os` (5), `encodings.os` (1), `null-character-handling.os` (3), `text-read.os` (11), `symbols.os` (4), `date-behavior.os` (20), `math.os` (1), `regex.os` (10), `text-document.os` (16).
- Эталонные файлы вне статического среза (`types.os`, `valuetable.os`, `constructor.os`, `directives.os`, `iterators`, `eval.os`, `annotations.os`, `enum.os`, `text-write.os`, `global-funcs.os`) остаются VM-only: они требуют динамических/VM-only операций (`Вычислить`/`Выполнить`, `Рефлектор`/аннотации, загрузка сценариев и `ПодключитьСценарий`), экземпляров классов и пользовательских итераторов, `ПроверитьКодСОшибкой` либо более широких объектов/возможностей вне статического среза; для них возможен отдельный опциональный full-профиль в будущем. Полный `http.os`, `timezones.os` и расширения `json/*` остаются вне этой волны/отложены.

## Ограничения v1

- **Динамические эталонные файлы — только VM:** `types.os`, `valuetable.os`, `constructor.os`, `directives.os`, `iterators/test-iterators.os`, `eval.os`, `annotations.os`, `enum.os`, `text-write.os`, `global-funcs.os`. Они не входят в статический AOT-срез (динамические операции, классы/экземпляры, пользовательские итераторы, `Рефлектор`, `ПроверитьКодСОшибкой`, `ПодключитьСценарий`).
- **Статический AOT:** без встроенной VM/интерпретатора/компилятора; статически известные неподдерживаемые конструкции отклоняются на эмиссии (`unsupported AIR ... static AOT`), value-зависимые пути дают `STATUS_INTERNAL`/код 2; `ЭтотОбъект`/`This` = `Неопределено`, экземпляры сценариев/классов и callable-ссылки на модули не поддержаны; `ПроверитьКодСОшибкой` в AOT test-хосте даёт детерминированный провал; инициализация модулей эагерна в порядке `0..N`; M4c/full-profile (опциональный VM-fallback/полная совместимость) отложен за пределы v1.
- **Нет кросс-компиляции:** AOT работает только на хост-таргете (Windows x64 MSVC или Linux x64 GNU).
- **Вне v1:** `events.os` и диспетчеризация событий/обработчиков, фоновые задания (`ФоновыеЗадания`), полный `http.os` (минимальный `http://`-клиент без HTTPS/TLS, редиректов, прокси), `timezones.os`, расширения `json/*` (базовый JSON и помощники дат поддержаны), `Рефлектор` и динамические файлы вне VM, NativeApi/COM, полный XML/XDTO/ZIP, JIT/WASM/JS.
- **События и препроцессор:** синтаксис препроцессора и краевые случаи покрыты `parse_all`/edge-тестами, но runtime-диспетчеризация событий (`events.os`) не входит в runtime-срез v1.
- **Прочие ограничения:** см. раздел «Точные ограничения M3c completion» выше (HTTP-клиент минимальный, `ПрочитатьДатуJSON` с `Z`/смещением возвращает наивные компоненты, `ТекстовыйДокумент.Записать` при нуле строк пишет 0 байт, `УдалитьСтроку`/`ЗаменитьСтроку` вне диапазона выбрасывают ошибку, конструктор `ИнформацияОбОшибке` без `.Параметры`).

## Проверка

```bash
cargo build -p bsl-runtime
cargo test --workspace
cargo build --release --workspace
cargo test -p bsl-llvm --test aot_e2e
cargo test -p bsl-cli --test build_cli
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --nocapture
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m2 -- --ignored --nocapture
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3 -- --ignored --nocapture
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b -- --ignored --nocapture
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b2 -- --ignored --nocapture
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3b3 -- --ignored --nocapture
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3c1 -- --ignored --nocapture
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3c2 -- --ignored --nocapture
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m3c3 -- --ignored --nocapture
BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-llvm --test reference_m4b -- --ignored --nocapture
cargo run --release -p bsl-cli --bin bslco -- check C:/w/onescript/OneScript/tests
cargo run --release -p bsl-cli --bin bslco -- test C:/w/onescript/OneScript/tests/example-test.os
cargo run --release -p bsl-cli --bin bslco -- run C:/w/onescript/OneScript/tests/example-test.os
cargo run --release -p bsl-cli --bin bslco -- --version
cargo run --release -p bsl-cli --bin bslco -- build C:/w/onescript/OneScript/tests/example-test.os -o example-test.exe
cargo run --release -p bsl-cli --bin bslco -- aot-test C:/w/onescript/OneScript/tests/example-test.os
python benchmarks/run_benchmarks.py --oscript C:/w/onescript/OneScript/src/oscript/bin/Release/net8.0/oscript.exe --bslco target/release/bslco.exe --iters 5 --out docs/benchmarks/2026-12-27-compute-benchmarks.md
```

`reference_m3c3` поднимает локальный std-only HTTP-фикстур на `127.0.0.1:0` (`GET /get`, `GET /image`, `DELETE /image` → 405; запросы обрабатываются последовательно), временно выставляет `OS_HTTP_TEST_HOST` с RAII-восстановлением и не требует доступа в интернет.

AOT-тесты `aot_e2e`/`build_cli`/`reference_m4b` пропускаются только при недоступности локального инструментария (LLVM/clang/компоновщик, а на Windows также библиотек MSVC/Windows SDK); если инструментарий найден, но статическая библиотека runtime не собрана, тест падает с подсказкой выполнить `cargo build -p bsl-runtime` (тихий пропуск запрещён). На Windows-машине с LLVM/MSVC/Windows SDK тесты реально собирают и запускают исполняемые файлы, в том числе с `BSLCO_GC_STRESS=1`.

## История реализации (M2–M4b)

Ниже сохранены исторические срезы реализации для контекста; актуальное состояние v1 описано в начале документа, `docs/architecture.md` и `CHANGELOG.md`.

- **M3c completion (исторический срез до v1):** дробные тики дат/времени, компоненты даты, `ТекущаяДата`/`ТекущаяУниверсальнаяДата`, `МестноеВремя`/`УниверсальноеВремя` с DST, JSON-даты и `ЗаписьJSON`; std-only UTF-16 regex-движок с `РегулярноеВыражение` и коллекциями совпадений/групп, `ВРег`/`НРег`; `ТекстовыйДокумент`, Base64/`ДвоичныеДанные`, UUID; `XMLСтрока`/`XMLЗначение`, `ЗаполнитьЗначенияСвойств`, перечисления `ДопустимаяДлина`/`СпособКодированияСтроки`/`ИспользованиеByteOrderMark` и enum `НаправлениеСортировки`, URL-кодирование; математические и строковые глобальные функции `Окр`/`Pow`/`Мин`/`Макс`/логарифмы/тригонометрия, `СтрЧислоВхождений`/`СтрЧислоСтрок`/`СтрПолучитьСтроку`; структурированные `ИнформацияОбОшибке` и богатые описания ошибок с позицией в VM и AOT; файловые глобальные функции `КопироватьФайл`/`ПереместитьФайл`/`НайтиФайлы`/`УдалитьФайлы`, std-only HTTP-клиент и объекты `HTTPСоединение`/`HTTPЗапрос`/`HTTPОтвет`, `ПолучитьПеременнуюСреды`, метаданные `СтартовыйСценарий`/`ТекущийСценарий`, бинарные строковые помощники; эталонные файлы `date-behavior.os` (20), `math.os` (1), `regex.os` (10), `text-document.os` (16) и `global-funcs.os` (75 активных тестов) проходили на VM нормально и с `BSLCO_GC_STRESS=1`; четыре статически совместимых файла добавлены в статический AOT-срез; на тот момент — 36 эталонных VM-файлов / 505 тестов на Windows (502 на Linux) и 26 файлов / 297 тестов на Windows (294 на Linux) в статическом AOT с паритетом normal/GC-stress; `global-funcs.os` оставался VM-only из-за динамического `ПодключитьСценарий`; полный `cargo test --workspace` на тот момент — 838 тестов, 10 ignored, без предупреждений.
- **M4b (исторический срез):** статический AOT test-хост/раннер, `bslco aot-test`, нативный `ТекущийСценарий()` и статический эталонный AOT-срез; общий runtime test-хост `bsl_runtime::test_host`; C ABI с helper-функциями, таблицей `NativeExport`, `bsl_run_test_module` и `bsl_rt_set_script_path`; статические AOT test-исполняемые файлы с таблицей экспортов входного модуля и детерминированным `AOT-REPORT`/`AOT-FAIL`; команда `bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]` с запуском из каталога сценария и пробросом stdout/stderr/кода выхода; нативный `ТекущийСценарий()` для входного сценария; статическое отклонение VM-only глобальных функций и `New(Рефлектор)` на эмуляции/эмиссии с диагностикой `unsupported AIR ... static AOT`; `ПроверитьКодСОшибкой` в статическом AOT test-хосте даёт детерминированный провал проверки; на момент M4b — 22 эталонных файла / 250 тестов на Windows (247 на Linux) с паритетом VM↔AOT normal/GC-stress; полный `cargo test --workspace` на момент M4b — 712 тестов, 9 ignored.
- **M4a (исторический срез):** LLVM AOT-ядро: эмиссия LLVM IR, AOT-runtime, сборка исполняемых файлов, `bslco build` и дифференциальные VM↔AOT тесты; общий C ABI `bsl-abi` и AOT-runtime `bsl-runtime` с shadow-кадрами, GC stress/safepoint и обработкой исключений; детерминированный LLVM-эмиттер `bsl-llvm` для core/advanced AIR-операций, member/index/new/итераторов/динамических вызовов и сгенерированного `main.ll`; автономная сборка `.os` → `.ll` → объектные файлы → исполняемый файл с поиском clang/lld-link/MSVC/Windows SDK и статической библиотеки `bsl_runtime`; команда `bslco build <script.os> [-o <exe>] [--emit-llvm <dir>]`; матрица дифференциальных VM↔AOT тестов на точное совпадение stdout/кодов выхода 0/1/2 и stderr, включая `BSLCO_GC_STRESS=1`; на момент M4a полный `cargo test` — 666 тестов, 8 ignored.
- **Ранее (M2–M3c-2, исторические срезы):**
  - M3c-2 — текстовые потоки `ЧтениеТекста`/`ЗаписьТекста` и потоковые примитивы (`ПотокВПамяти`, `ДвоичныеДанные`, `ЗаписьДанных`, `ПозицияВПотоке`, `КодировкаТекста.UTF8`, runtime `ПроверитьКодСОшибкой`, CWD-сериализация эталонных тестов); эталонные файлы `text-read.os` (11) и `text-write.os` (21); сохранены M3c-1 эталонные файлы `formatting.os` (16/13), `file-object.os` (16), `temp-files.os` (5), `encodings.os` (1), `null-character-handling.os` (3), M3b-3 (`eval.os` 20, `annotations.os` 6, `enum.os` 4, `symbols.os` 4), M3b-2 (`value-list.os` 23, `valuetable.os` 59, `valuetree.os` 15, `find-in-collections.os` 14), M3b-1 (`directives.os` 4, `constructor.os` 10, `iterators/test-iterators.os` 3), M3-файлы (`structure`, `collections`, `types`, `bitwise`, `global-json`, `stringoperations`, `array`, `fixed-array`, `fixed-structure`, `fixed-map`) и M2-файлы (`values-test.os`, `example-test.os`, `goto.os`); всего на тот момент 31 эталонный файл / 383 теста на Windows (380 на Linux).
  - M3c-1 — BSL `Формат` и файловые/текстовые/кодировочные/временные/NUL-примитивы (`Файл`, `ЧтениеТекста`/`ЗаписьТекста`, `Дата`, временные файлы/каталоги, `Символ`/`Прав`/`ЗначениеЗаполнено`/`Приостановить`, отсечение NUL в путях, `СистемнаяИнформация`); эталонные файлы `formatting.os` (16/13), `file-object.os` (16), `temp-files.os` (5), `encodings.os` (1), `null-character-handling.os` (3) — 41/38 тестов; всего на тот момент 29 файлов / 351 тест на Windows (348 на Linux).
  - M3b-3 — динамический вычислитель `Вычислить`/`Выполнить`, импорт каталогов, `Рефлектор` с аннотациями и таблицами рефлексии, перечисления (`ДопустимыйЗнак`, `ПростоПеречисление`), `Символы`/`Chars` и файловые/текстовые помощники; эталонные файлы `eval.os` (20), `annotations.os` (6), `enum.os` (4), `symbols.os` (4); всего на тот момент 24 файла / 310 тестов.
  - M3b-2 — коллекции значений (`СписокЗначений`, `ТаблицаЗначений`, `ДеревоЗначений`) и строгий поиск в коллекциях; эталонные файлы `value-list.os` (23), `valuetable.os` (59), `valuetree.os` (15), `find-in-collections.os` (14).
  - M3b-1 — объектная модель сценариев/классов, динамическая загрузка (`ПодключитьСценарий`/`ЗагрузитьСценарий`/`ЗагрузитьСценарийИзСтроки`/`ТекущийСценарий`/`ОбъединитьПути`), разрешение `Новый` по реестру классов, протокол пользовательских итераторов и директива `#Итератор`, `ПроверитьКодСОшибкой`; эталонные файлы `directives.os` (4), `constructor.os` (10), `iterators/test-iterators.os` (3).
  - M3 и M2 — эталонные файлы `structure`, `collections`, `types`, `bitwise`, `global-json`, `stringoperations`, `array`, `fixed-array`, `fixed-structure`, `fixed-map` и `values-test.os`, `example-test.os`, `goto.os`.
