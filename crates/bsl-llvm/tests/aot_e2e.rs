//! End-to-end VM <-> AOT differential tests for the M4a LLVM backend.
//!
//! Each scenario compiles the same BSL source through the VM pipeline and
//! through `build_executable`, runs the VM (normal and GC stress) and the
//! native executable (normal and `BSLCO_GC_STRESS=1`), and compares exact
//! stdout bytes, exit codes and error text. Toolchain-dependent tests skip
//! cleanly only when clang/linker discovery fails, but fail loudly when the
//! toolchain is present and the runtime static library is missing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use bsl_conformance::{
    compile_file, compile_file_air, compile_file_air_with_paths, standard_registry,
};
use bsl_ir::{encode_module, AirCallTarget, AirInstr, AirTerminator};
use bsl_llvm::{
    build_executable, build_program as build_llvm_program, build_test_executable,
    discover_toolchain, emit_program_core, find_runtime_staticlib, AotTarget, BuildOptions,
    LinkerKind, LlvmBuildError, LlvmError,
};
use bsl_runtime::{AotRuntime, Runtime};
use bsl_vm::{Vm, VmError, VmProgram};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let mut path = std::env::temp_dir();
        path.push(format!(
            "bslco_aot_e2e_{name}_{}_{}_{}",
            std::process::id(),
            id,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

enum BuildSupportError {
    Toolchain(String),
    RuntimeLib(String),
}

static BUILD_SUPPORT: OnceLock<Result<(), BuildSupportError>> = OnceLock::new();

/// Returns `true` when the local toolchain and runtime static library are
/// available; skips only when clang/linker discovery fails.
fn require_build_support() -> bool {
    match BUILD_SUPPORT.get_or_init(|| {
        discover_toolchain()
            .map(|_| ())
            .map_err(|error| BuildSupportError::Toolchain(error.to_string()))?;
        find_runtime_staticlib()
            .map(|_| ())
            .map_err(|error| BuildSupportError::RuntimeLib(error.to_string()))
    }) {
        Ok(()) => true,
        Err(BuildSupportError::Toolchain(message)) => {
            eprintln!("skipping AOT end-to-end test: toolchain unavailable: {message}");
            false
        }
        Err(BuildSupportError::RuntimeLib(message)) => panic!(
            "AOT toolchain is present but the runtime static library is unavailable: {message}. \
             Build it first with `cargo build -p bsl-runtime`."
        ),
    }
}

fn write_script(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create script dir");
    }
    fs::write(&path, content).expect("write script");
    path
}

fn stdlib_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("bsl-conformance")
        .join("stdlib")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VmOutcome {
    stdout: String,
    exit_code: i32,
    error: String,
}

fn run_vm(main_path: &Path, gc_stress: bool) -> VmOutcome {
    let program = compile_file(main_path).expect("compile_file should succeed");
    let mut runtime = Runtime::new();
    if gc_stress {
        runtime.heap.set_gc_stress(true);
    }
    runtime.install_standard_globals();
    let mut vm = Vm::new(program, runtime);
    vm.set_registry(standard_registry());
    vm.set_search_paths(vec![stdlib_dir()]);
    let result = vm.run_module_body();
    let stdout = vm.runtime().output().to_string();
    match result {
        Ok(_) => VmOutcome {
            stdout,
            exit_code: 0,
            error: String::new(),
        },
        Err(VmError::BslException { message, .. }) => VmOutcome {
            stdout,
            exit_code: 1,
            error: message,
        },
        Err(VmError::Internal(message)) => VmOutcome {
            stdout,
            exit_code: 2,
            error: message,
        },
        Err(other) => VmOutcome {
            stdout,
            exit_code: 2,
            error: other.to_string(),
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AotOutcome {
    stdout: String,
    stderr: String,
    exit_code: i32,
}

fn run_exe(exe: &Path, gc_stress: bool) -> AotOutcome {
    let mut command = Command::new(exe);
    command.env_remove("BSLCO_GC_STRESS");
    if gc_stress {
        command.env("BSLCO_GC_STRESS", "1");
    }
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("failed to run {}: {error}", exe.display()));
    AotOutcome {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        exit_code: output.status.code().expect("process exit code"),
    }
}

fn build_program(dir: &Path, main_path: &Path, name: &str) -> PathBuf {
    let exe = dir.join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    });
    let output = build_executable(
        main_path,
        &exe,
        BuildOptions {
            target: AotTarget::host(),
            emit_llvm_dir: None,
            optimize: true,
        },
    )
    .unwrap_or_else(|error| panic!("build_executable failed for {name}: {error}"));
    assert_eq!(output.executable, exe);
    assert!(
        exe.is_file(),
        "executable was not created: {}",
        exe.display()
    );
    exe
}

fn build_test_program(dir: &Path, main_path: &Path, name: &str) -> PathBuf {
    let exe = dir.join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    });
    let output = build_test_executable(
        main_path,
        &exe,
        BuildOptions {
            target: AotTarget::host(),
            emit_llvm_dir: None,
            optimize: true,
        },
    )
    .unwrap_or_else(|error| panic!("build_test_executable failed for {name}: {error}"));
    assert_eq!(output.executable, exe);
    assert!(
        exe.is_file(),
        "test executable was not created: {}",
        exe.display()
    );
    assert!(
        output.program.main_ir.contains("@bsl_run_test_module"),
        "test main.ll must call the runner:\n{}",
        output.program.main_ir
    );
    exe
}

fn run_test_mode_case(
    name: &str,
    files: &[(&str, &str)],
    main: &str,
    expected_stdout: &str,
    expected_exit: i32,
    expected_stderr: &str,
) {
    if !require_build_support() {
        return;
    }
    let dir = TempDir::new(name);
    for (file_name, content) in files {
        write_script(dir.path(), file_name, content);
    }
    let main_path = dir.path().join(main);
    let exe = build_test_program(dir.path(), &main_path, name);
    let mut outcomes = Vec::new();
    for gc_stress in [false, true] {
        let outcome = run_exe(&exe, gc_stress);
        assert_eq!(
            outcome.exit_code, expected_exit,
            "AOT test exit code mismatch for {name} (gc_stress={gc_stress}, stderr: {:?})",
            outcome.stderr
        );
        assert_eq!(
            outcome.stdout, expected_stdout,
            "AOT test stdout mismatch for {name} (gc_stress={gc_stress})"
        );
        assert_eq!(
            outcome.stderr, expected_stderr,
            "AOT test stderr mismatch for {name} (gc_stress={gc_stress})"
        );
        outcomes.push(outcome);
    }
    assert_eq!(
        outcomes[0], outcomes[1],
        "AOT test outcome must be deterministic under BSLCO_GC_STRESS=1 for {name}"
    );
}

fn canonical_script_fields(main_path: &Path) -> String {
    let canonical = fs::canonicalize(main_path).expect("canonical script path");
    let catalog = canonical
        .parent()
        .map(|parent| parent.display().to_string())
        .unwrap_or_default();
    let file_name = canonical
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{}\n{}\n{}\n", canonical.display(), catalog, file_name)
}

fn assert_current_script_differential(
    name: &str,
    files: &[(&str, &str)],
    main: &str,
    extra_output: &str,
) {
    if !require_build_support() {
        return;
    }
    let dir = TempDir::new(name);
    for (file_name, content) in files {
        write_script(dir.path(), file_name, content);
    }
    let main_path = dir.path().join(main);
    let expected = format!(
        "{}{}",
        canonical_script_fields(&main_path),
        extra_output
    );
    let vm_normal = run_vm(&main_path, false);
    let vm_stress = run_vm(&main_path, true);
    assert_eq!(vm_normal, vm_stress, "VM must be stable under GC stress");
    assert_eq!(vm_normal.exit_code, 0, "VM error: {}", vm_normal.error);
    assert_eq!(vm_normal.stdout, expected, "VM ТекущийСценарий mismatch");

    let exe = build_program(dir.path(), &main_path, name);
    let normal = run_exe(&exe, false);
    let stress = run_exe(&exe, true);
    assert_eq!(normal.exit_code, 0, "AOT stderr: {}", normal.stderr);
    assert_eq!(
        normal.stdout, expected,
        "AOT ТекущийСценарий mismatch (VM stdout: {:?}, stderr: {:?})",
        vm_normal.stdout, normal.stderr
    );
    assert_eq!(normal.stderr, "");
    assert_eq!(stress, normal, "AOT must be stable under GC stress");
}

struct DifferentialCase<'a> {
    name: &'a str,
    files: &'a [(&'a str, &'a str)],
    main: &'a str,
    expected_stdout: &'a str,
    expected_exit: i32,
    expected_error: Option<&'a str>,
}

fn run_differential(case: DifferentialCase<'_>) {
    if !require_build_support() {
        return;
    }
    let dir = TempDir::new(case.name);
    for (name, content) in case.files {
        write_script(dir.path(), name, content);
    }
    let main_path = dir.path().join(case.main);

    let vm_normal = run_vm(&main_path, false);
    let vm_stress = run_vm(&main_path, true);
    assert_eq!(
        vm_normal, vm_stress,
        "VM outcome must be stable under GC stress for {}",
        case.name
    );
    assert_eq!(
        vm_normal.stdout, case.expected_stdout,
        "VM direct expected stdout mismatch for {}",
        case.name
    );
    assert_eq!(
        vm_normal.exit_code, case.expected_exit,
        "VM exit code mismatch for {} (error: {})",
        case.name, vm_normal.error
    );
    if let Some(needle) = case.expected_error {
        assert!(
            vm_normal.error.contains(needle),
            "VM error {:?} should contain {needle:?} for {}",
            vm_normal.error,
            case.name
        );
    }

    let exe = build_program(dir.path(), &main_path, case.name);
    let normal = run_exe(&exe, false);
    let stress = run_exe(&exe, true);

    assert_eq!(
        normal.stdout, case.expected_stdout,
        "AOT stdout mismatch for {} (stderr: {})",
        case.name, normal.stderr
    );
    assert_eq!(
        normal.exit_code, case.expected_exit,
        "AOT exit code mismatch for {} (stderr: {})",
        case.name, normal.stderr
    );
    assert_eq!(
        stress.stdout, normal.stdout,
        "AOT stdout must be identical with BSLCO_GC_STRESS=1 for {}",
        case.name
    );
    assert_eq!(
        stress.exit_code, normal.exit_code,
        "AOT exit code must be identical with BSLCO_GC_STRESS=1 for {}",
        case.name
    );
    assert_eq!(
        stress.stderr, normal.stderr,
        "AOT stderr must be identical with BSLCO_GC_STRESS=1 for {}",
        case.name
    );

    if normal.exit_code == 0 {
        assert!(
            normal.stderr.is_empty(),
            "successful exe should not write stderr for {}: {:?}",
            case.name,
            normal.stderr
        );
    } else {
        if let Some(needle) = case.expected_error {
            assert!(
                normal.stderr.contains(needle),
                "AOT stderr {:?} should contain {needle:?} for {}",
                normal.stderr,
                case.name
            );
        }
        if normal.exit_code == 1 {
            assert_eq!(
                normal.stderr,
                format!("{}\n", vm_normal.error),
                "AOT stderr should print the VM exception description for {}",
                case.name
            );
        }
    }
    assert_eq!(
        (normal.stdout.as_str(), normal.exit_code),
        (vm_normal.stdout.as_str(), vm_normal.exit_code),
        "AOT/VM mismatch for {} (VM error: {})",
        case.name,
        vm_normal.error
    );
}

// ---------------------------------------------------------------------------
// 1. Arithmetic, integers, decimals, strings and logic.
// ---------------------------------------------------------------------------

#[test]
fn e2e_arithmetic_int_decimal_string_logic() {
    let source = r#"
Сообщить(2 + 3 * 4);
Сообщить(10 / 4);
Сообщить("аб" + "вг");
Сообщить(Истина И Не Ложь);
Сообщить(5 > 3);
Сообщить(5 = 5);
Сообщить(7 - 10);
Сообщить(Не (1 > 2));
"#;
    run_differential(DifferentialCase {
        name: "arithmetic",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "14\n2.5\nабвг\nДа\nДа\nДа\n-3\nДа\n",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// 2. Loops, foreach over arrays, recursion and default arguments.
// ---------------------------------------------------------------------------

#[test]
fn e2e_loops_foreach_recursion_defaults() {
    let source = r#"
Перем С, М, Т, Сч, Э;

Функция Факт(Н)
    Если Н <= 1 Тогда
        Возврат 1;
    КонецЕсли;
    Возврат Н * Факт(Н - 1);
КонецФункции

Функция Сумма(Знач А = 2, Б = 3)
    Возврат А + Б;
КонецФункции

С = 0;
Для Сч = 1 По 5 Цикл
    С = С + Сч;
КонецЦикла;
Сообщить(С);
Пока С > 10 Цикл
    С = С - 7;
КонецЦикла;
Сообщить(С);
М = Новый Массив;
М.Добавить(4);
М.Добавить(5);
М.Добавить(6);
Т = 0;
Для Каждого Э Из М Цикл
    Т = Т + Э;
КонецЦикла;
Сообщить(Т);
Сообщить(Факт(5));
Сообщить(Сумма());
Сообщить(Сумма(, 4));
"#;
    run_differential(DifferentialCase {
        name: "loops",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "15\n8\n15\n120\n5\n6\n",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// 3. Arrays, structures, iterators, Format and string builtins.
// ---------------------------------------------------------------------------

#[test]
fn e2e_arrays_structures_iterators_format_strings() {
    let source = r#"
Перем М, С, Части, Часть, Итог;

М = Новый Массив;
М.Добавить("альфа");
М.Добавить("бета");
С = Новый Структура;
С.Вставить("Поле", 10);
С.Поле = С.Поле + 5;
Сообщить(С.Поле);
Сообщить(М[1]);
М[0] = "гамма";
Сообщить(М[0]);
Сообщить(СтрДлина("строка"));
Сообщить(СокрЛП("  пробелы  "));
Сообщить(СтрНачинаетсяС("префикс", "пре"));
Сообщить(Лев("abcdef", 3));
Сообщить(Прав("abcdef", 2));
Сообщить(Сред("abcdef", 2, 3));
Сообщить(СтрЗаменить("а-б-а", "а", "в"));
Сообщить(СтрНайти("abcdef", "cd"));
Сообщить(Формат(123, "ЧЦ=5; ЧДЦ=2; L=en_US"));
Сообщить(Формат(12345.678, "L=en_US"));
Сообщить(СтрШаблон("шаблон %1 и %2", "А", 42));
Части = СтрРазделить("а,б,в", ",");
Сообщить(СтрСоединить(Части, "|"));
Итог = "";
Для Каждого Часть Из Части Цикл
    Итог = Итог + Часть + ";";
КонецЦикла;
Сообщить(Итог);
"#;
    run_differential(DifferentialCase {
        name: "strings",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "15\nбета\nгамма\n6\nпробелы\nДа\nabc\nef\nbcd\nв-б-в\n3\n123.00\n12,345.678\nшаблон А и 42\nа|б|в\nа;б;в;\n",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// 4. By-reference parameters, nested by-ref and global by-ref.
// ---------------------------------------------------------------------------

#[test]
fn e2e_byref_nested_global_byref() {
    let source = r#"
Перем Г, А;

Процедура Увеличить(Счетчик)
    Счетчик = Счетчик + 1;
КонецПроцедуры

Процедура Обертка(Значение)
    Увеличить(Значение);
КонецПроцедуры

Процедура ПоЗначению(Знач Х)
    Х = 99;
КонецПроцедуры

А = 1;
Увеличить(А);
Сообщить(А);
Обертка(А);
Сообщить(А);
ПоЗначению(А);
Сообщить(А);
Г = 10;
Увеличить(Г);
Сообщить(Г);
"#;
    run_differential(DifferentialCase {
        name: "byref",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "2\n3\n3\n11\n",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// 5. Imported modules: exported vars/calls and module body output order.
// ---------------------------------------------------------------------------

#[test]
fn e2e_imported_modules_vars_calls_and_output_order() {
    let lib = r#"
Перем Значение Экспорт;

Процедура Установить(Знач А) Экспорт
    Значение = А;
КонецПроцедуры

Функция ПлюсОдин(А) Экспорт
    Возврат А + 1;
КонецФункции

Сообщить("lib init");
Значение = 10;
"#;
    let main = r#"
#Использовать lib
Сообщить("main init");
lib.Установить(40);
Сообщить(lib.Значение);
Сообщить(lib.ПлюсОдин(lib.Значение));
"#;
    run_differential(DifferentialCase {
        name: "imports",
        files: &[("lib.os", lib), ("main.os", main)],
        main: "main.os",
        expected_stdout: "lib init\nmain init\n40\n41\n",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// 6. Try/Raise/Catch/rethrow/error descriptions and catchable runtime errors.
// ---------------------------------------------------------------------------

#[test]
fn e2e_try_raise_catch_rethrow_and_runtime_errors() {
    let source = r#"
Перем Х, М;

Попытка
    ВызватьИсключение "бум";
Исключение
    Сообщить("поймано: " + ОписаниеОшибки());
    Сообщить("инфо: " + ПодробноеПредставлениеОшибки(ИнформацияОбОшибке()));
КонецПопытки;

Попытка
    Попытка
        ВызватьИсключение "вложенная";
    Исключение
        ВызватьИсключение;
    КонецПопытки;
Исключение
    Сообщить("повтор: " + ОписаниеОшибки());
КонецПопытки;

Попытка
    Х = 1 / 0;
Исключение
    Сообщить("деление: " + ОписаниеОшибки());
КонецПопытки;

Попытка
    М = Новый Массив;
    М.Добавить(1);
    Х = М[5];
Исключение
    Сообщить("индекс: " + ОписаниеОшибки());
КонецПопытки;
"#;
    run_differential(DifferentialCase {
        name: "exceptions",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "поймано: {Модуль main, Ошибка в строке: 5, бум}\nинфо: {Модуль main, Ошибка в строке: 5\n    ВызватьИсключение \"бум\";\nбум}\nповтор: {Модуль main, Ошибка в строке: 13, вложенная}\nделение: Деление на ноль\nиндекс: Индекс вне диапазона: индекс 5 вне диапазона 0..0\n",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// 7. Uncaught exception exits 1 and keeps/flushes previously produced stdout.
// ---------------------------------------------------------------------------

#[test]
fn e2e_uncaught_exception_exit_1_and_stdout() {
    let source = r#"
Сообщить("до ошибки");
ВызватьИсключение "сломалось";
Сообщить("после ошибки");
"#;
    run_differential(DifferentialCase {
        name: "uncaught",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "до ошибки\n",
        expected_exit: 1,
        expected_error: Some("сломалось"),
    });
}

// ---------------------------------------------------------------------------
// 8. Empty module and zero-slot function.
// ---------------------------------------------------------------------------

#[test]
fn e2e_empty_module_and_zero_slot_function() {
    run_differential(DifferentialCase {
        name: "empty",
        files: &[("main.os", "")],
        main: "main.os",
        expected_stdout: "",
        expected_exit: 0,
        expected_error: None,
    });
    let zero_slot = r#"
Процедура Пусто()
КонецПроцедуры
Пусто();
"#;
    run_differential(DifferentialCase {
        name: "zero_slot",
        files: &[("main.os", zero_slot)],
        main: "main.os",
        expected_stdout: "",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// 9. Сообщить ordering.
// ---------------------------------------------------------------------------

#[test]
fn e2e_report_output_ordering() {
    let source = r#"
Сообщить("первая");
Сообщить("вторая");
Сообщить("третья");
"#;
    run_differential(DifferentialCase {
        name: "ordering",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "первая\nвторая\nтретья\n",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// By-reference alias mutation inside Try/Catch (Review Focus #2).
// ---------------------------------------------------------------------------

#[test]
fn e2e_try_byref_alias_mutation() {
    let source = r#"
Перем Х;

Процедура Увеличить(Значение)
    Значение = Значение + 1;
КонецПроцедуры

Функция ЛокальнаяПопытка()
    Л = 5;
    Попытка
        Увеличить(Л);
        ВызватьИсключение "сбой";
    Исключение
        Увеличить(Л);
    КонецПопытки;
    Возврат Л;
КонецФункции

Х = 1;
Попытка
    Увеличить(Х);
Исключение
КонецПопытки;
Сообщить(Х);
Попытка
    Увеличить(Х);
    ВызватьИсключение "сбой";
Исключение
    Увеличить(Х);
КонецПопытки;
Сообщить(Х);
Сообщить(ЛокальнаяПопытка());
"#;
    run_differential(DifferentialCase {
        name: "try_byref",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "2\n4\n7\n",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// Exception inside Для Каждого exercises iterator cleanup/unwind
// (Review Focus #3).
// ---------------------------------------------------------------------------

#[test]
fn e2e_foreach_iterator_exception_cleanup() {
    let source = r#"
Перем М, Э;

М = Новый Массив;
М.Добавить(1);
М.Добавить(2);
М.Добавить(3);
Попытка
    Для Каждого Э Из М Цикл
        Сообщить(Э);
        Если Э = 2 Тогда
            ВызватьИсключение "стоп";
        КонецЕсли;
    КонецЦикла;
    Сообщить("не достигнуто");
Исключение
    Сообщить("поймано: " + ОписаниеОшибки());
КонецПопытки;
Сообщить("после");
"#;
    run_differential(DifferentialCase {
        name: "foreach_cleanup",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "1\n2\nпоймано: {Модуль main, Ошибка в строке: 12, стоп}\nпосле\n",
        expected_exit: 0,
        expected_error: None,
    });
}

// ---------------------------------------------------------------------------
// Arity error (callee prologue BSL error) caught by caller handler.
//
// The binder rejects statically known wrong-arity calls in BSL source, so the
// differential test compiles a valid source and mutates the two AIR Call args
// (fewer and extra arguments) before encoding/running VM bytecode and emitting
// AOT code. This directly exercises the callee prologue -> STATUS_BSL ->
// caller handler path on both backends.
// ---------------------------------------------------------------------------

#[test]
fn e2e_arity_error_caught_by_caller() {
    if !require_build_support() {
        return;
    }
    let source = r#"
Перем Х;

Функция Сумма(А, Б)
    Возврат А + Б;
КонецФункции

Попытка
    Х = Сумма(1, 2);
Исключение
    Сообщить("мало: " + ОписаниеОшибки());
КонецПопытки;
Попытка
    Х = Сумма(1, 2);
Исключение
    Сообщить("много: " + ОписаниеОшибки());
КонецПопытки;
Сообщить("готово");
"#;
    let dir = TempDir::new("arity_try");
    let main_path = write_script(dir.path(), "main.os", source);
    let (linked, mut modules) =
        compile_file_air(&main_path).expect("compile_file_air for arity fixture");
    let mut calls = 0usize;
    for module in &mut modules {
        for function in &mut module.functions {
            for block in &mut function.blocks {
                for op in &mut block.ops {
                    if let AirInstr::Call {
                        target: AirCallTarget::Method { name, .. },
                        args,
                        ..
                    } = &mut op.instr
                    {
                        if name.eq_ignore_ascii_case("Сумма") {
                            match calls {
                                0 => args.truncate(1),
                                1 => {
                                    let extra = *args.last().expect("call args");
                                    args.push(extra);
                                }
                                _ => {}
                            }
                            calls += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(calls, 2, "expected two mutated calls to Сумма");
    for module in &modules {
        module.validate().expect("mutated AIR must validate");
    }

    let expected = "мало: Недостаточно фактических параметров\n\
                    много: Слишком много фактических параметров\n\
                    готово\n";
    let bytecodes: Vec<_> = modules
        .iter()
        .map(|module| encode_module(module).expect("encode mutated AIR"))
        .collect();
    for gc_stress in [false, true] {
        let program =
            VmProgram::from_linked(&linked, bytecodes.clone()).expect("VmProgram::from_linked");
        let mut runtime = Runtime::new();
        if gc_stress {
            runtime.heap.set_gc_stress(true);
        }
        runtime.install_standard_globals();
        let mut vm = Vm::new(program, runtime);
        vm.set_registry(standard_registry());
        let result = vm.run_module_body();
        let stdout = vm.runtime().output().to_string();
        match result {
            Ok(_) => {}
            Err(VmError::BslException { message, .. }) => {
                panic!("unexpected VM BSL exception: {message}")
            }
            Err(other) => panic!("unexpected VM error: {other}"),
        }
        assert_eq!(stdout, expected, "VM stdout (gc_stress={gc_stress})");
    }

    let emitted =
        emit_program_core(&linked, &modules, AotTarget::host()).expect("emit mutated AIR for AOT");
    let exe = dir.path().join(if cfg!(windows) {
        "arity_try.exe"
    } else {
        "arity_try"
    });
    let built = build_llvm_program(
        &emitted,
        &exe,
        BuildOptions {
            target: AotTarget::host(),
            emit_llvm_dir: None,
            optimize: true,
        },
    )
    .expect("build_program for arity fixture");
    assert!(built.executable.is_file());
    for gc_stress in [false, true] {
        let outcome = run_exe(&exe, gc_stress);
        assert_eq!(outcome.exit_code, 0, "stderr: {}", outcome.stderr);
        assert_eq!(outcome.stdout, expected);
        assert!(outcome.stderr.is_empty(), "stderr: {}", outcome.stderr);
    }
}

// ---------------------------------------------------------------------------
// Imported module initialization error: VM `run_module_body` and AOT main
// eagerly ensure modules 0..N before running the main module body, so a
// dependency initialization failure is uncaught (not catchable from main's
// module body) and preserves lib-before-main stdout order.
// ---------------------------------------------------------------------------

#[test]
fn e2e_imported_module_init_error() {
    let lib = r#"
Перем Значение Экспорт;
Сообщить("lib init start");
ВызватьИсключение "сбой инициализации";
"#;
    let main = r#"
#Использовать lib
Перем Итог;
Попытка
    Итог = lib.Значение;
    Сообщить("main body");
Исключение
    Сообщить("поймано в main");
КонецПопытки;
"#;
    run_differential(DifferentialCase {
        name: "import_init_error",
        files: &[("lib.os", lib), ("main.os", main)],
        main: "main.os",
        expected_stdout: "lib init start\n",
        expected_exit: 1,
        expected_error: Some("сбой инициализации"),
    });
}

// ---------------------------------------------------------------------------
// Static policy: statically known VM-only builtins are rejected at emission
// and build time using the standard registry.
// ---------------------------------------------------------------------------

#[test]
fn e2e_static_policy_rejects_vm_only_builtins_at_emit_time() {
    let source = r#"
Перем Х;

Сообщить("начало");
Попытка
    ВызватьИсключение "внутренняя-ловушка";
Исключение
    Х = Вычислить("1 + 1");
КонецПопытки;
Сообщить("после");
"#;
    let dir = TempDir::new("internal_policy");
    let main_path = write_script(dir.path(), "main.os", source);

    let (linked, modules) =
        compile_file_air(&main_path).expect("source must bind with the standard registry");
    let error = emit_program_core(&linked, &modules, AotTarget::host())
        .expect_err("Вычислить must be rejected at emission time");
    match error {
        LlvmError::Unsupported(message) => {
            assert!(message.contains("unsupported AIR"), "{message}");
            assert!(message.contains("Вычислить"), "{message}");
            assert!(message.contains("static AOT"), "{message}");
            assert!(
                message.contains("is unavailable in static AOT builds"),
                "{message}"
            );
        }
        other => panic!("expected Unsupported for Вычислить, got {other:?}"),
    }

    let exe = dir.path().join(if cfg!(windows) {
        "internal_policy.exe"
    } else {
        "internal_policy"
    });
    let options = || BuildOptions {
        target: AotTarget::host(),
        emit_llvm_dir: None,
        optimize: true,
    };
    let build_error = build_executable(&main_path, &exe, options())
        .expect_err("build_executable must reject Вычислить at emit time");
    assert!(
        matches!(build_error, LlvmBuildError::Emit(LlvmError::Unsupported(_))),
        "unexpected error: {build_error:?}"
    );
    let text = build_error.to_string();
    assert!(text.contains("unsupported AIR"), "{text}");
    assert!(text.contains("Вычислить"), "{text}");
    assert!(text.contains("static AOT"), "{text}");
    assert!(!exe.exists());

    let execute_source = write_script(dir.path(), "execute.os", "Выполнить \"1\";\n");
    let execute_error = build_executable(&execute_source, &exe, options())
        .expect_err("Execute must be rejected at emit time");
    let text = execute_error.to_string();
    assert!(text.contains("unsupported AIR"), "{text}");
    assert!(
        text.contains("Execute") && text.contains("Выполнить"),
        "diagnostic must name Execute/Выполнить: {text}"
    );
    assert!(text.contains("static AOT"), "{text}");
    assert!(!exe.exists());
}

// ---------------------------------------------------------------------------
// The source-level static policy rejects VM-only builtins inside a Try body
// at emission time before codegen. Runtime STATUS_INTERNAL non-catchability is
// covered by the mutated-AIR test below.
// ---------------------------------------------------------------------------

#[test]
fn e2e_static_policy_rejects_vm_only_builtin_inside_try_body_at_emit_time() {
    let source = r#"
Перем Х;

Сообщить("до");
Попытка
    Х = Вычислить("1 + 1");
    Сообщить("внутри");
Исключение
    Сообщить("поймано");
КонецПопытки;
Сообщить("после");
"#;
    let dir = TempDir::new("internal_try_body_policy");
    let main_path = write_script(dir.path(), "main.os", source);
    let (linked, modules) =
        compile_file_air(&main_path).expect("source must bind with the standard registry");
    let first = emit_program_core(&linked, &modules, AotTarget::host())
        .expect_err("Вычислить inside Try must be rejected at emission time");
    let second = emit_program_core(&linked, &modules, AotTarget::host())
        .expect_err("rejection must be deterministic");
    assert_eq!(first, second);
    match &first {
        LlvmError::Unsupported(message) => {
            assert!(message.contains("unsupported AIR"), "{message}");
            assert!(message.contains("Вычислить"), "{message}");
            assert!(message.contains("static AOT"), "{message}");
            assert!(
                message.contains("is unavailable in static AOT builds"),
                "{message}"
            );
        }
        other => panic!("expected Unsupported, got {other:?}"),
    }
    let exe = dir.path().join(if cfg!(windows) {
        "internal_try_body_policy.exe"
    } else {
        "internal_try_body_policy"
    });
    let build_error = build_executable(
        &main_path,
        &exe,
        BuildOptions {
            target: AotTarget::host(),
            emit_llvm_dir: None,
            optimize: true,
        },
    )
    .expect_err("build_executable must reject Вычислить inside Try");
    assert!(
        matches!(build_error, LlvmBuildError::Emit(LlvmError::Unsupported(_))),
        "unexpected error: {build_error:?}"
    );
    let text = build_error.to_string();
    assert!(text.contains("unsupported AIR"), "{text}");
    assert!(text.contains("Вычислить"), "{text}");
    assert!(text.contains("static AOT"), "{text}");
    assert!(!exe.exists());
}

// ---------------------------------------------------------------------------
// Internal status coverage via mutated AIR: an Unreachable terminator inside
// an active catch handler exits 2, flushes stdout, prefers the internal
// diagnostic over the caught BSL exception, and cannot be caught by an
// enclosing Try handler.
// ---------------------------------------------------------------------------

#[test]
fn e2e_mutated_air_unreachable_exits_internal_and_is_not_catchable() {
    if !require_build_support() {
        return;
    }
    let source = r#"
Перем Х;

Сообщить("начало");
Попытка
    Попытка
        ВызватьИсключение "внутренняя-ловушка";
    Исключение
        Сообщить("внутренний");
        Х = 1;
    КонецПопытки;
Исключение
    Сообщить("внешний");
КонецПопытки;
Сообщить("после");
"#;
    let dir = TempDir::new("mutated_unreachable");
    let main_path = write_script(dir.path(), "main.os", source);
    let (linked, mut modules) =
        compile_file_air(&main_path).expect("compile unreachable fixture");
    let entry_function = modules[0]
        .functions
        .iter()
        .find(|function| function.name == "$entry")
        .expect("entry function");
    let inner_catch_id = entry_function
        .blocks
        .iter()
        .find_map(|block| match block.terminator {
            AirTerminator::Raise {
                value: Some(_),
                unwind: Some(target),
                ..
            } => entry_function.blocks.iter().find(|handler| {
                handler.id == target
                    && handler.handler
                    && handler
                        .ops
                        .iter()
                        .any(|op| matches!(op.instr, AirInstr::CatchException { .. }))
            }),
            _ => None,
        })
        .map(|handler| handler.id)
        .expect("inner catch block targeted by raised value");

    let entry_function = modules[0]
        .functions
        .iter_mut()
        .find(|function| function.name == "$entry")
        .expect("entry function");
    let catch_block = entry_function
        .blocks
        .iter_mut()
        .find(|block| block.id == inner_catch_id)
        .expect("inner catch block");
    assert!(matches!(
        catch_block.ops.first().map(|op| &op.instr),
        Some(AirInstr::CatchException { .. })
    ));
    catch_block.ops.truncate(1);
    catch_block.terminator = AirTerminator::Unreachable;
    for module in &modules {
        module.validate().expect("mutated AIR must validate");
    }

    let emitted =
        emit_program_core(&linked, &modules, AotTarget::host()).expect("emit mutated AIR");
    let exe = dir.path().join(if cfg!(windows) {
        "unreachable.exe"
    } else {
        "unreachable"
    });
    build_llvm_program(
        &emitted,
        &exe,
        BuildOptions {
            target: AotTarget::host(),
            emit_llvm_dir: None,
            optimize: true,
        },
    )
    .expect("build mutated AIR");

    for gc_stress in [false, true] {
        let outcome = run_exe(&exe, gc_stress);
        assert_eq!(
            outcome.exit_code, 2,
            "mutated Unreachable must exit 2 (stderr: {})",
            outcome.stderr
        );
        assert_eq!(
            outcome.stdout, "начало\n",
            "stdout before internal exit must be flushed"
        );
        assert!(
            outcome.stderr.contains("Достигнута недостижимая инструкция"),
            "stderr should contain the internal diagnostic: {:?}",
            outcome.stderr
        );
        assert!(
            !outcome.stderr.contains("внутренняя-ловушка"),
            "internal diagnostic must take precedence over the caught BSL exception: {:?}",
            outcome.stderr
        );
        assert!(
            !outcome.stdout.contains("внутренний")
                && !outcome.stdout.contains("внешний")
                && !outcome.stdout.contains("после"),
            "handler bodies after the internal failure must not run: {:?}",
            outcome.stdout
        );
    }
}

// ---------------------------------------------------------------------------
// ТекущийСценарий() and entry module/path resolution.
// ---------------------------------------------------------------------------

#[test]
fn compile_file_air_with_paths_resolves_entry_module_after_imports() {
    let dir = TempDir::new("air_paths");
    let main_path = write_script(
        dir.path(),
        "main.os",
        "#Использовать lib\n\
         Перем С;\n\
         С = ТекущийСценарий();\n\
         Сообщить(С.Имя);\n",
    );
    let lib_path = write_script(
        dir.path(),
        "lib.os",
        "Перем Значение Экспорт;\n\
         Значение = 1;\n",
    );
    let canonical_main = fs::canonicalize(&main_path).expect("canonical main");
    let canonical_lib = fs::canonicalize(&lib_path).expect("canonical lib");
    let (linked, air_modules, module_paths, entry_module) =
        compile_file_air_with_paths(&main_path).expect("compile_file_air_with_paths");
    assert_eq!(linked.modules.len(), 2);
    assert_eq!(air_modules.len(), 2);
    assert_eq!(module_paths.len(), 2);
    assert_eq!(entry_module, 1, "imports load before the entry module");
    assert_eq!(module_paths[entry_module as usize], canonical_main);
    assert_eq!(module_paths[0], canonical_lib);
    assert_ne!(module_paths[0], module_paths[1]);

    let (plain_linked, plain_air) = compile_file_air(&main_path).expect("compile_file_air");
    assert_eq!(plain_linked.modules.len(), linked.modules.len());
    assert_eq!(plain_air.len(), air_modules.len());
}

#[test]
fn e2e_current_script_path_matches_vm_for_standalone_and_imported_scripts() {
    let standalone = r#"
Перем С;
С = ТекущийСценарий();
Сообщить(С.Источник);
Сообщить(С.Каталог);
Сообщить(С.Имя);
"#;
    assert_current_script_differential(
        "current_script_standalone",
        &[("main.os", standalone)],
        "main.os",
        "",
    );

    let library = r#"
Перем Значение Экспорт;
Функция Помощь() Экспорт
    Возврат 41;
КонецФункции
"#;
    let imported = r#"
#Использовать lib
Перем С;
С = ТекущийСценарий();
Сообщить(С.Источник);
Сообщить(С.Каталог);
Сообщить(С.Имя);
Сообщить(lib.Помощь());
"#;
    assert_current_script_differential(
        "current_script_imported",
        &[("lib.os", library), ("main.os", imported)],
        "main.os",
        "41\n",
    );
}

// ---------------------------------------------------------------------------
// Static AOT test mode (`build_test_executable`).
// ---------------------------------------------------------------------------

#[test]
fn e2e_aot_test_mode_passing_with_current_script() {
    let script = r#"
Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестТекущийСценарий");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестТекущийСценарий() Экспорт
    С = ТекущийСценарий();
    юТест.ПроверитьРавенство(С.Имя, "main.os");
КонецПроцедуры
"#;
    run_test_mode_case(
        "test_mode_passing",
        &[("main.os", script)],
        "main.os",
        "AOT-REPORT total=1 passed=1 failed=0 checks=1\n",
        0,
        "",
    );
}

#[test]
fn e2e_aot_test_mode_failing_assertion() {
    let script = r#"
Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПровал");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестПровал() Экспорт
    юТест.ПроверитьРавенство(1, 2, "сообщение");
КонецПроцедуры
"#;
    run_test_mode_case(
        "test_mode_assertion",
        &[("main.os", script)],
        "main.os",
        "AOT-FAIL ТестПровал: сообщение: ожидалось '1', получено '2'\n\
         AOT-REPORT total=1 passed=0 failed=1 checks=1\n",
        1,
        "",
    );
}

#[test]
fn e2e_aot_test_mode_uncaught_exception_normalizes_multiline_report() {
    let script = r#"
Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестИсключение");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестИсключение() Экспорт
    ВызватьИсключение "строка1" + Символ(13) + Символ(10) + "строка2";
КонецПроцедуры
"#;
    run_test_mode_case(
        "test_mode_exception",
        &[("main.os", script)],
        "main.os",
        "AOT-FAIL ТестИсключение: строка1\\r\\nстрока2\n\
         AOT-REPORT total=1 passed=0 failed=1 checks=0\n",
        1,
        "",
    );
}

#[test]
fn e2e_aot_test_mode_empty_test_list() {
    let script = r#"
Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    Возврат Новый Массив;
КонецФункции
"#;
    run_test_mode_case(
        "test_mode_empty",
        &[("main.os", script)],
        "main.os",
        "AOT-REPORT total=0 passed=0 failed=0 checks=0\n",
        0,
        "",
    );
}

#[test]
fn e2e_aot_test_mode_exports_come_from_entry_module_not_module_zero() {
    let library = r#"
Перем Значение Экспорт;
Функция Помощь() Экспорт
    Возврат 41;
КонецФункции
Процедура ТестИзБиблиотеки() Экспорт
    ВызватьИсключение "метод библиотеки не должен запускаться";
КонецПроцедуры
"#;
    let script = r#"
#Использовать lib
Перем юТест;

Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестСПомощью");
    Возврат ВсеТесты;
КонецФункции

Процедура ТестСПомощью() Экспорт
    юТест.ПроверитьРавенство(lib.Помощь() + 1, 42);
КонецПроцедуры
"#;
    if require_build_support() {
        let dir = TempDir::new("test_mode_imports");
        write_script(dir.path(), "lib.os", library);
        let main_path = write_script(dir.path(), "main.os", script);
        let output = build_test_executable(
            &main_path,
            &dir.path().join(if cfg!(windows) {
                "test_mode_imports.exe"
            } else {
                "test_mode_imports"
            }),
            BuildOptions {
                target: AotTarget::host(),
                emit_llvm_dir: None,
                optimize: true,
            },
        )
        .expect("build multi-module test executable");
        let table_lines: Vec<&str> = output
            .program
            .main_ir
            .lines()
            .filter(|line| line.contains("%bsl.NativeExport {"))
            .collect();
        assert_eq!(
            table_lines.len(),
            2,
            "entry module should export list + test:\n{}",
            output.program.main_ir
        );
        assert!(
            table_lines
                .iter()
                .all(|line| line.contains("@bsl_fn_m1_")),
            "export table must reference entry module functions:\n{}",
            output.program.main_ir
        );
        assert!(
            table_lines
                .iter()
                .all(|line| !line.contains("@bsl_fn_m0_")),
            "module 0 functions leaked into export table:\n{}",
            output.program.main_ir
        );
    }
    run_test_mode_case(
        "test_mode_imports",
        &[("lib.os", library), ("main.os", script)],
        "main.os",
        "AOT-REPORT total=1 passed=1 failed=0 checks=1\n",
        0,
        "",
    );
}

// ---------------------------------------------------------------------------
// Build pipeline: emitted IR directory, build error reporting, GC collections.
// ---------------------------------------------------------------------------

#[test]
fn build_executable_emits_llvm_ir_and_runs_program() {
    if !require_build_support() {
        return;
    }
    let dir = TempDir::new("emit");
    let main_path = write_script(dir.path(), "main.os", "Сообщить(\"эмиссия\");\n");
    let exe = dir
        .path()
        .join(if cfg!(windows) { "emit.exe" } else { "emit" });
    let llvm_dir = dir.path().join("llvm");
    let output = build_executable(
        &main_path,
        &exe,
        BuildOptions {
            target: AotTarget::host(),
            emit_llvm_dir: Some(llvm_dir.clone()),
            optimize: true,
        },
    )
    .expect("build_executable with emit dir");

    assert_eq!(output.executable, exe);
    assert_eq!(output.program.modules.len(), 1);
    let module_file = llvm_dir.join(&output.program.modules[0].file);
    let main_file = llvm_dir.join("main.ll");
    assert!(module_file.is_file(), "missing {}", module_file.display());
    assert!(main_file.is_file(), "missing {}", main_file.display());
    assert_eq!(
        fs::read_to_string(&module_file).expect("read module IR"),
        output.program.modules[0].ir
    );
    assert_eq!(
        fs::read_to_string(&main_file).expect("read main IR"),
        output.program.main_ir
    );
    assert!(output.program.modules[0].ir.contains("@bsl_safepoint"));
    assert!(output.program.main_ir.contains("@bsl_rt_flush_output"));
    assert_eq!(output.emitted_files.len(), 2);

    let outcome = run_exe(&exe, false);
    assert_eq!(outcome.exit_code, 0, "stderr: {}", outcome.stderr);
    assert_eq!(outcome.stdout, "эмиссия\n");
    assert_eq!(outcome.stderr, "");
}

#[test]
fn build_executable_reports_compile_and_emit_errors() {
    let dir = TempDir::new("errors");
    let missing = dir.path().join("missing.os");
    let exe = dir
        .path()
        .join(if cfg!(windows) { "out.exe" } else { "out" });
    let options = || BuildOptions {
        target: AotTarget::host(),
        emit_llvm_dir: None,
        optimize: true,
    };

    let compile_error = build_executable(&missing, &exe, options())
        .expect_err("missing source must fail compilation");
    assert!(
        matches!(compile_error, LlvmBuildError::Compile(_)),
        "unexpected error: {compile_error:?}"
    );

    let unsupported_source = write_script(dir.path(), "unsupported.os", "Выполнить \"1\";\n");
    let emit_error = build_executable(&unsupported_source, &exe, options())
        .expect_err("Execute instruction must be rejected at emit time");
    assert!(
        matches!(emit_error, LlvmBuildError::Emit(LlvmError::Unsupported(_))),
        "unexpected error: {emit_error:?}"
    );
    let text = emit_error.to_string();
    assert!(text.contains("unsupported AIR"), "{text}");
    assert!(
        text.contains("Execute") && text.contains("Выполнить"),
        "{text}"
    );
    assert!(text.contains("static AOT"), "{text}");
    assert!(!exe.exists());
}

#[test]
fn aot_runtime_gc_stress_collects_on_safepoints() {
    let mut runtime = AotRuntime::new(1);
    assert_eq!(runtime.collections(), 0);
    runtime.set_gc_stress(true);
    assert!(runtime.gc_stress());
    runtime.safepoint();
    assert!(runtime.collections() >= 1);
    assert!(runtime.runtime.heap.collections() >= 1);
}

#[test]
fn discovered_toolchain_is_complete_for_host_target() {
    let Ok(toolchain) = discover_toolchain() else {
        eprintln!("skipping toolchain discovery test: no local toolchain available");
        return;
    };
    assert!(
        toolchain.clang.is_file(),
        "clang: {}",
        toolchain.clang.display()
    );
    assert_eq!(toolchain.target, AotTarget::host());
    match &toolchain.linker {
        LinkerKind::LldLink(path) | LinkerKind::MsvcLink(path) => {
            assert!(path.is_file(), "linker: {}", path.display());
        }
        LinkerKind::ClangDriver(path) => {
            assert!(path.is_file(), "clang driver: {}", path.display());
        }
    }
    for libpath in &toolchain.libpaths {
        assert!(libpath.is_dir(), "libpath missing: {}", libpath.display());
    }
    if cfg!(windows) {
        assert!(
            toolchain
                .libpaths
                .iter()
                .any(|path| path.join("msvcrt.lib").is_file()),
            "MSVC lib dir missing: {:?}",
            toolchain.libpaths
        );
        assert!(
            toolchain
                .libpaths
                .iter()
                .any(|path| path.join("libucrt.lib").is_file()),
            "Windows SDK ucrt x64 dir missing: {:?}",
            toolchain.libpaths
        );
        assert!(
            toolchain
                .libpaths
                .iter()
                .any(|path| path.join("kernel32.lib").is_file()),
            "Windows SDK um x64 dir missing: {:?}",
            toolchain.libpaths
        );
        for lib in [
            "kernel32.lib",
            "advapi32.lib",
            "bcrypt.lib",
            "userenv.lib",
            "ws2_32.lib",
            "ntdll.lib",
        ] {
            assert!(
                toolchain.system_libs.iter().any(|item| item == lib),
                "missing system lib {lib} in {:?}",
                toolchain.system_libs
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Structured error info: cause identity, re-raise wrapping and short runtime
// errors stay identical between VM and AOT.
// ---------------------------------------------------------------------------

#[test]
fn e2e_error_info_cause_rerase_and_short_runtime_errors() {
    let source = r#"Перем Х, Оригинал, Новая, Объект;
Попытка
    ВызватьИсключение "тест-тест-тест";
Исключение
    Оригинал = ИнформацияОбОшибке();
КонецПопытки;
Попытка
    ВызватьИсключение Оригинал;
Исключение
    Новая = ИнформацияОбОшибке();
    Если Новая.Причина = Оригинал И ТипЗнч(Новая.Причина) = Тип("ИнформацияОбОшибке") Тогда
        Сообщить("причина:" + Новая.Причина.Описание);
    Иначе
        Сообщить("нет причины");
    КонецЕсли;
КонецПопытки;
Объект = Новый ИнформацияОбОшибке("новая ошибка", Новый Массив, Оригинал);
Попытка
    ВызватьИсключение Объект;
Исключение
    Если ИнформацияОбОшибке() = Объект И ИнформацияОбОшибке().Причина = Оригинал Тогда
        Сообщить("конструктор:" + ИнформацияОбОшибке().Описание);
    Иначе
        Сообщить("конструктор сломан");
    КонецЕсли;
КонецПопытки;
Попытка
    Х = 1 / 0;
Исключение
    Сообщить("деление:" + ОписаниеОшибки() + "|" + ИнформацияОбОшибке().Описание);
КонецПопытки;
Сообщить("кратко:" + КраткоеПредставлениеОшибки(Оригинал));
"#;
    run_differential(DifferentialCase {
        name: "error_info_cause",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "причина:тест-тест-тест\nконструктор:новая ошибка\nделение:Деление на ноль|Деление на ноль\nкратко:тест-тест-тест\n",
        expected_exit: 0,
        expected_error: None,
    });
}

#[test]
fn e2e_one_c_regex_global_api_matches_vm() {
    let source = r#"
Процедура Запустить()
    Результат = СтрНайтиПоРегулярномуВыражению("abc 123", "(\d+)");
    Сообщить("start=" + Строка(Результат.НачальнаяПозиция));
    Сообщить("len=" + Строка(Результат.Длина));
    Сообщить("value=" + Результат.Значение);
    Группы = Результат.ПолучитьГруппы();
    Сообщить("groups=" + Строка(Группы.Количество()));
    Сообщить("g1=" + Группы[1].Значение);
    Последнее = СтрНайтиПоРегулярномуВыражению(
        "abc abc", "abc", НаправлениеПоиска.СКонца);
    Сообщить("last=" + Строка(Последнее.НачальнаяПозиция));
    Сообщить("replace=" + СтрЗаменитьПоРегулярномуВыражению("a1 b2", "([a-z])(\d)", "$2$1"));
КонецПроцедуры
Запустить();
"#;
    run_differential(DifferentialCase {
        name: "regex_1c_api",
        files: &[("main.os", source)],
        main: "main.os",
        expected_stdout: "start=5\nlen=3\nvalue=123\ngroups=2\ng1=123\nlast=5\nreplace=1a 2b\n",
        expected_exit: 0,
        expected_error: None,
    });
}

#[test]
fn e2e_tbsl_literals_and_spreads() {
    let source = r#"
Перем A, B, S, T;
A = [1, 2];
B = [...A, 3];
S = {Имя: "Иван", Возраст: 30};
T = {...S, Возраст: 31};
Сообщить(B.Количество());
Сообщить(B[2]);
Сообщить(T.Имя);
Сообщить(T.Возраст);
"#;
    run_differential(DifferentialCase {
        name: "tbsl_literals",
        files: &[("main.tbsl", source)],
        main: "main.tbsl",
        expected_stdout: "3
3
Иван
31
",
        expected_exit: 0,
        expected_error: None,
    });
}
