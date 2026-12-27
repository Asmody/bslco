//! End-to-end VM <-> AOT differential tests for the M4a LLVM backend.
//!
//! Each scenario compiles the same BSL source through the VM pipeline and
//! through `build_executable`, runs the VM (normal and GC stress) and the
//! native executable (normal and `BSLC_GC_STRESS=1`), and compares exact
//! stdout bytes, exit codes and error text. Toolchain-dependent tests skip
//! cleanly only when clang/linker discovery fails, but fail loudly when the
//! toolchain is present and the runtime static library is missing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use bsl_conformance::{compile_file, standard_registry};
use bsl_llvm::{
    build_executable, discover_toolchain, find_runtime_staticlib, AotTarget, BuildOptions,
    LinkerKind, LlvmBuildError, LlvmError,
};
use bsl_runtime::{AotRuntime, Runtime};
use bsl_vm::{Vm, VmError};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let mut path = std::env::temp_dir();
        path.push(format!(
            "bslc_aot_e2e_{name}_{}_{}_{}",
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
    command.env_remove("BSLC_GC_STRESS");
    if gc_stress {
        command.env("BSLC_GC_STRESS", "1");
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
        "AOT stdout must be identical with BSLC_GC_STRESS=1 for {}",
        case.name
    );
    assert_eq!(
        stress.exit_code, normal.exit_code,
        "AOT exit code must be identical with BSLC_GC_STRESS=1 for {}",
        case.name
    );
    assert_eq!(
        stress.stderr, normal.stderr,
        "AOT stderr must be identical with BSLC_GC_STRESS=1 for {}",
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
        expected_stdout: "14\n2.5\nабвг\nИстина\nИстина\nИстина\n-3\nИстина\n",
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
        expected_stdout: "15\nбета\nгамма\n6\nпробелы\nИстина\nabc\nef\nbcd\nв-б-в\n3\n123.00\n12,345.678\nа|б|в\nа;б;в;\n",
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
        expected_stdout: "поймано: бум\nинфо: бум\nповтор: вложенная\nделение: Деление на ноль\nиндекс: Индекс вне диапазона: индекс 5 вне диапазона 0..0\n",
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
// Internal (unsupported at runtime) status: exit 2, stdout flushed, internal
// error preferred over an in-flight caught BSL exception.
// ---------------------------------------------------------------------------

#[test]
fn e2e_internal_unsupported_exit_2_and_internal_error_precedence() {
    if !require_build_support() {
        return;
    }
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
    let dir = TempDir::new("internal");
    let main_path = write_script(dir.path(), "main.os", source);
    let exe = build_program(dir.path(), &main_path, "internal");

    for gc_stress in [false, true] {
        let outcome = run_exe(&exe, gc_stress);
        assert_eq!(
            outcome.exit_code, 2,
            "internal status must exit 2 (stderr: {})",
            outcome.stderr
        );
        assert_eq!(
            outcome.stdout, "начало\n",
            "stdout before internal exit must be flushed"
        );
        assert!(
            outcome.stderr.contains("Вычислить"),
            "stderr should describe the internal unsupported builtin: {:?}",
            outcome.stderr
        );
        assert!(
            outcome.stderr.contains("не поддерживается"),
            "stderr should explain unsupported AOT builtin: {:?}",
            outcome.stderr
        );
        assert!(
            !outcome.stderr.contains("внутренняя-ловушка"),
            "internal exit must not print the caught BSL exception: {:?}",
            outcome.stderr
        );
    }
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
    assert!(emit_error.to_string().contains("unsupported AIR"));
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
