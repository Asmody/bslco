use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_frontend::ModuleLoader;
use bsl_ir::{encode_module, lower_program, optimize_module};
use bsl_runtime::{type_name, value_to_string, Runtime, Value};
use bsl_semantics::{bind_graph, ContextRegistry, ParamInfo};
use bsl_vm::{Vm, VmError, VmProgram};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn test_registry() -> ContextRegistry {
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    registry.register_type("Структура", &["Structure"], true);
    registry.register_type("Соответствие", &["Map"], true);
    for name in ["ТипЗнч", "Строка", "Число", "СтрДлина"] {
        registry.register_global_function(
            name,
            &[],
            vec![ParamInfo::required("Значение").by_value()],
            true,
        );
    }
    registry
}

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_m2_vm_core_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write_file(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

fn build_vm(files: &[(&str, &str)]) -> Vm {
    let dir = temp_dir("program");
    let mut entry: Option<PathBuf> = None;
    for (name, content) in files {
        let path = write_file(&dir, name, content);
        if *name == "main.os" {
            entry = Some(path);
        }
    }
    let entry = entry.expect("main.os entry file is required");
    let graph = ModuleLoader::new(Vec::new())
        .load(&entry)
        .expect("load modules");
    assert!(
        graph.diagnostics.is_empty(),
        "module diagnostics: {:?}",
        graph.diagnostics
    );
    let linked = bind_graph(&graph, &test_registry());
    assert!(
        linked.diagnostics.is_empty(),
        "bind diagnostics: {:?}",
        linked.diagnostics
    );
    let lowered = lower_program(&linked);
    assert!(
        lowered.diagnostics.is_empty(),
        "lower diagnostics: {:?}",
        lowered.diagnostics
    );
    let mut bytecodes = Vec::with_capacity(lowered.modules.len());
    for module in &lowered.modules {
        let optimized = optimize_module(module);
        let bytecode = encode_module(&optimized).expect("encode module");
        assert_eq!(bytecode.validate(), Ok(()), "{:?}", bytecode.validate());
        bytecodes.push(bytecode);
    }
    let program = VmProgram::from_linked(&linked, bytecodes).expect("build vm program");
    let _ = fs::remove_dir_all(&dir);
    Vm::new(program, Runtime::new(), ContextRegistry::new())
}

fn run_export_vm(
    files: &[(&str, &str)],
    module: &str,
    function: &str,
    args: Vec<Value>,
) -> (Vm, Result<Value, VmError>) {
    let mut vm = build_vm(files);
    let result = vm.call_export(module, function, args);
    (vm, result)
}

fn run_export(
    files: &[(&str, &str)],
    module: &str,
    function: &str,
    args: Vec<Value>,
) -> Result<Value, VmError> {
    run_export_vm(files, module, function, args).1
}

fn run_export_text(
    files: &[(&str, &str)],
    module: &str,
    function: &str,
    args: Vec<Value>,
) -> Result<String, VmError> {
    let (vm, result) = run_export_vm(files, module, function, args);
    let value = result?;
    Ok(value_to_string(&vm.runtime().heap, value).expect("value_to_string"))
}

#[test]
fn arithmetic_if_else_while_and_return_int() {
    let source = "Функция Ф(Знач А) Экспорт\n\
                      Если А > 1 Тогда\n\
                          Возврат А * 2;\n\
                      Иначе\n\
                          Возврат 1;\n\
                      КонецЕсли;\n\
                  КонецФункции\n\
                  Функция Сумма(Знач Н) Экспорт\n\
                      Индекс = 1;\n\
                      Р = 0;\n\
                      Пока Индекс <= Н Цикл\n\
                          Р = Р + Индекс;\n\
                          Индекс = Индекс + 1;\n\
                      КонецЦикла;\n\
                      Возврат Р;\n\
                  КонецФункции";
    let files = [("main.os", source)];

    let doubled = run_export(&files, "main", "Ф", vec![Value::int(3)]).unwrap();
    assert_eq!(doubled.as_int(), Some(6));

    let fallback = run_export(&files, "main", "Ф", vec![Value::int(0)]).unwrap();
    assert_eq!(fallback.as_int(), Some(1));

    let sum = run_export(&files, "main", "Сумма", vec![Value::int(4)]).unwrap();
    assert_eq!(sum.as_int(), Some(10));
}

#[test]
fn module_globals_procedures_and_helpers() {
    let source = "Перем Глобал;\n\
                  Процедура Записать(Знач Значение)\n\
                      Глобал = Значение;\n\
                  КонецПроцедуры\n\
                  Функция Помощник(Знач А)\n\
                      Возврат А * 2;\n\
                  КонецФункции\n\
                  Функция Ф() Экспорт\n\
                      Записать(Помощник(3));\n\
                      Возврат \"готово\";\n\
                  КонецФункции\n\
                  Функция ТекущееЗначение() Экспорт\n\
                      Возврат Глобал;\n\
                  КонецФункции\n\
                  Функция ЧерезСсылку() Экспорт\n\
                      С = Новый Структура;\n\
                      С.Вставить(\"Функция\", Помощник);\n\
                      Возврат С.Функция(3);\n\
                  КонецФункции";
    let files = [("main.os", source)];
    let mut vm = build_vm(&files);

    let text_value = vm.call_export("main", "Ф", vec![]).unwrap();
    let text = value_to_string(&vm.runtime().heap, text_value).expect("value_to_string");
    assert_eq!(text, "готово");

    let global = vm.call_export("main", "ТекущееЗначение", vec![]).unwrap();
    assert_eq!(global.as_int(), Some(6));

    let referenced = vm.call_export("main", "ЧерезСсылку", vec![]).unwrap();
    assert_eq!(referenced.as_int(), Some(6));
}

#[test]
fn cross_module_imports_and_module_reference() {
    let lib = "Перем Г Экспорт;\n\
               Функция Ф(Знач А) Экспорт\n\
                   Возврат А + Г;\n\
               КонецФункции\n\
               Г = 7;";
    let main = "#Использовать lib\n\
                Перем Результат;\n\
                Функция Получить() Экспорт\n\
                    Возврат Результат + lib.Г;\n\
                КонецФункции\n\
                Функция ЧерезМодуль() Экспорт\n\
                    М = lib;\n\
                    Возврат М.Ф(1) + М.Г;\n\
                КонецФункции\n\
                Функция ЧерезСсылку() Экспорт\n\
                    С = Новый Структура;\n\
                    С.Вставить(\"Функция\", lib.Ф);\n\
                    Возврат С.Функция(2);\n\
                КонецФункции\n\
                Результат = lib.Ф(5);";
    let files = [("lib.os", lib), ("main.os", main)];

    let mut vm = build_vm(&files);
    assert_eq!(vm.program().module_by_name("lib"), Some(0));
    assert_eq!(vm.program().module_by_name("main"), Some(1));

    let direct = vm.call_export("main", "Получить", vec![]).unwrap();
    assert_eq!(direct.as_int(), Some(19));

    let via_module = vm.call_export("main", "ЧерезМодуль", vec![]).unwrap();
    assert_eq!(via_module.as_int(), Some(15));

    let via_reference = vm.call_export("main", "ЧерезСсылку", vec![]).unwrap();
    assert_eq!(via_reference.as_int(), Some(9));
}

#[test]
fn new_array_dynamic_method_and_index() {
    let source = "Функция Ф() Экспорт\n\
                      А = Новый Массив;\n\
                      А.Добавить(1);\n\
                      А.Добавить(2);\n\
                      Возврат А[1];\n\
                  КонецФункции";
    let files = [("main.os", source)];

    let value = run_export(&files, "main", "Ф", vec![]).unwrap();
    assert_eq!(value.as_int(), Some(2));
}

#[test]
fn module_entry_initializes_once() {
    let source = "Перем Г;\n\
                  Функция Ф() Экспорт\n\
                      Возврат Г;\n\
                  КонецФункции\n\
                  Если Г = Неопределено Тогда\n\
                      Г = 5;\n\
                  Иначе\n\
                      Г = Г + 100;\n\
                  КонецЕсли;";
    let files = [("main.os", source)];
    let mut vm = build_vm(&files);

    let first = vm.call_export("main", "Ф", vec![]).unwrap();
    assert_eq!(first.as_int(), Some(5));
    let second = vm.call_export("main", "Ф", vec![]).unwrap();
    assert_eq!(second.as_int(), Some(5));
}

#[test]
fn runtime_error_becomes_bsl_exception() {
    let source = "Функция Ф() Экспорт\n\
                      Возврат 1 / 0;\n\
                  КонецФункции";
    let files = [("main.os", source)];

    let error = run_export(&files, "main", "Ф", vec![]).unwrap_err();
    match error {
        VmError::BslException { message, trace } => {
            assert!(!message.is_empty(), "message must not be empty");
            assert!(
                message.contains("Деление на ноль"),
                "unexpected message: {message}"
            );
            assert_eq!(trace.len(), 1, "trace: {trace:?}");
            assert_eq!(trace[0].module, "main");
            assert_eq!(trace[0].function, "Ф");
        }
        other => panic!("expected BslException, got {other:?}"),
    }
}

#[test]
fn builtins_global_calls_and_references() {
    let source = "Функция Ф(Знач Х) Экспорт\n\
                      Возврат Строка(Х);\n\
                  КонецФункции\n\
                  Функция ТипЗначения(Знач Х) Экспорт\n\
                      Возврат ТипЗнч(Х);\n\
                  КонецФункции\n\
                  Функция ДлинаКонстанты() Экспорт\n\
                      Возврат СтрДлина(\"abc\");\n\
                  КонецФункции\n\
                  Функция ЧерезССылку(Знач Х) Экспорт\n\
                      С = Новый Структура;\n\
                      С.Вставить(\"Функция\", Строка);\n\
                      Возврат С.Функция(Х);\n\
                  КонецФункции";
    let files = [("main.os", source)];

    assert_eq!(
        run_export_text(&files, "main", "Ф", vec![Value::int(5)]).unwrap(),
        "5"
    );
    let (vm, type_result) = run_export_vm(&files, "main", "ТипЗначения", vec![Value::int(5)]);
    let type_value = type_result.unwrap();
    assert_eq!(type_name(&vm.runtime().heap, type_value), "Тип");
    assert_eq!(
        value_to_string(&vm.runtime().heap, type_value).unwrap(),
        "Число"
    );
    let length = run_export(&files, "main", "ДлинаКонстанты", vec![]).unwrap();
    assert_eq!(length.as_int(), Some(3));
    assert_eq!(
        run_export_text(&files, "main", "ЧерезССылку", vec![Value::int(5)]).unwrap(),
        "5"
    );
}

#[test]
fn structure_member_and_array_index_mutation() {
    let source = "Функция Ф() Экспорт\n\
                      С = Новый Структура;\n\
                      С.Вставить(\"Поле\", 1);\n\
                      С.Поле = 5;\n\
                      А = Новый Массив;\n\
                      А.Добавить(1);\n\
                      А[0] = 7;\n\
                      Возврат С.Поле + А[0];\n\
                  КонецФункции\n\
                  Функция ДинамическийТип() Экспорт\n\
                      А = Новый (\"Массив\");\n\
                      А.Добавить(4);\n\
                      Возврат А[0];\n\
                  КонецФункции";
    let files = [("main.os", source)];

    let value = run_export(&files, "main", "Ф", vec![]).unwrap();
    assert_eq!(value.as_int(), Some(12));
    let dynamic = run_export(&files, "main", "ДинамическийТип", vec![]).unwrap();
    assert_eq!(dynamic.as_int(), Some(4));
}

#[test]
fn handler_range_catches_runtime_errors_and_raises() {
    let source = "Процедура ВызватьОшибку()\n\
                      ВызватьИсключение \"бум\";\n\
                  КонецПроцедуры\n\
                  Функция Деление() Экспорт\n\
                      Попытка\n\
                          Возврат 1 / 0;\n\
                      Исключение\n\
                          Возврат 42;\n\
                      КонецПопытки;\n\
                  КонецФункции\n\
                  Функция ЧерезВызов() Экспорт\n\
                      Попытка\n\
                          ВызватьОшибку();\n\
                      Исключение\n\
                          Возврат 99;\n\
                      КонецПопытки;\n\
                  КонецФункции";
    let files = [("main.os", source)];

    let division = run_export(&files, "main", "Деление", vec![]).unwrap();
    assert_eq!(division.as_int(), Some(42));
    let raised = run_export(&files, "main", "ЧерезВызов", vec![]).unwrap();
    assert_eq!(raised.as_int(), Some(99));
}

#[test]
fn call_export_arguments_are_rooted_across_module_initialization() {
    let source = "Перем Г;\n\
                  Функция Вернуть(Знач Х) Экспорт\n\
                      Возврат Х;\n\
                  КонецФункции\n\
                  Функция Первый(Знач Х) Экспорт\n\
                      Возврат Х[0];\n\
                  КонецФункции\n\
                  Г = 1;";
    let files = [("main.os", source)];

    // Default safepoint path: a fresh VM collects at the first $entry instruction
    // because instructions_executed == 0, while the call argument lives only in
    // Rust locals.
    let mut vm = build_vm(&files);
    let text = vm.runtime_mut().alloc_string("аргумент");
    let returned = vm.call_export("main", "Вернуть", vec![text]).unwrap();
    assert_eq!(
        value_to_string(&vm.runtime().heap, returned).expect("argument string survives"),
        "аргумент"
    );
    assert!(
        vm.runtime().heap.collections() >= 1,
        "expected at least one collection during module initialization"
    );

    // GC stress path: every instruction boundary collects while initializing
    // and executing; heap objects reachable through the argument must survive.
    let mut stressed = build_vm(&files);
    stressed.runtime_mut().heap.set_gc_stress(true);
    let array = stressed.runtime_mut().alloc_array(vec![Value::int(7)]);
    let first = stressed.call_export("main", "Первый", vec![array]).unwrap();
    assert_eq!(first.as_int(), Some(7));
    assert!(
        stressed.runtime().heap.collections() >= 1,
        "expected GC stress collections"
    );
}

#[test]
fn failed_module_init_is_reported_again_not_as_a_cycle() {
    // Audit item 3.8: a failed module init must not leave the module in
    // `Initializing`; later accesses re-run init and report the real error,
    // not "Циклическая инициализация".
    let source = "Функция Ф() Экспорт\n\
                      Возврат 1;\n\
                  КонецФункции\n\
                  ВызватьИсключение \"сбой инициализации\";";
    let files = [("main.os", source)];
    let mut vm = build_vm(&files);
    let first = vm.call_export("main", "Ф", vec![]).unwrap_err();
    let second = vm.call_export("main", "Ф", vec![]).unwrap_err();
    let message = match &first {
        bsl_vm::VmError::BslException { message, .. } => message.clone(),
        other => panic!("expected BSL exception, got {other:?}"),
    };
    assert!(message.contains("сбой инициализации"), "{message}");
    assert!(
        format!("{second:?}").contains("сбой инициализации"),
        "second access must report the real init failure, got {second:?}"
    );
}

#[test]
fn constant_empty_for_loop_skips_body_and_keeps_counter_init() {
    let source = "Функция Ф() Экспорт\n\
                      З = 0;\n\
                      Для Сч = 1 По 0 Цикл\n\
                          Попытка\n\
                              З = З + 1;\n\
                              Прервать;\n\
                          Исключение\n\
                              З = 100;\n\
                          КонецПопытки;\n\
                      КонецЦикла;\n\
                      Возврат Сч * 100 + З;\n\
                  КонецФункции";
    let files = [("main.os", source)];
    let result = run_export(&files, "main", "Ф", vec![]).unwrap();
    assert_eq!(
        result.as_int(),
        Some(100),
        "counter must be initialized to 1, body and handler must not run"
    );
}

#[test]
fn folded_constant_conditions_match_runtime_truthiness() {
    let source = "Функция Ф() Экспорт\n\
                      Р = 0;\n\
                      Если \"\" Тогда Р = Р + 1; КонецЕсли;\n\
                      Если \"abc\" Тогда Р = Р + 10; КонецЕсли;\n\
                      Если 0.0 Тогда Р = Р + 100; КонецЕсли;\n\
                      Если 0.1 Тогда Р = Р + 1000; КонецЕсли;\n\
                      Если Неопределено Тогда Р = Р + 10000; КонецЕсли;\n\
                      Возврат Р;\n\
                  КонецФункции";
    let files = [("main.os", source)];
    let result = run_export(&files, "main", "Ф", vec![]).unwrap();
    assert_eq!(result.as_int(), Some(1010));
}

#[test]
fn folded_decimal_string_constants_and_unfolded_errors_match_runtime() {
    let source = "Функция Стр() Экспорт\n\
                      Возврат \"a\"\"b\" + \"c\";\n\
                  КонецФункции\n\
                  Функция Число() Экспорт\n\
                      Возврат 1 / 2;\n\
                  КонецФункции\n\
                  Функция Булево() Экспорт\n\
                      Возврат 0.1 + 0.2 = 0.3;\n\
                  КонецФункции\n\
                  Функция Ошибка() Экспорт\n\
                      Возврат 1e38 + 1e38;\n\
                  КонецФункции";
    let files = [("main.os", source)];
    let mut vm = build_vm(&files);

    let text = vm.call_export("main", "Стр", vec![]).unwrap();
    assert_eq!(value_to_string(&vm.runtime().heap, text).unwrap(), "a\"bc");

    let number = vm.call_export("main", "Число", vec![]).unwrap();
    assert_eq!(value_to_string(&vm.runtime().heap, number).unwrap(), "0.5");

    let flag = vm.call_export("main", "Булево", vec![]).unwrap();
    assert_eq!(flag.as_bool(), Some(true));

    let error = vm.call_export("main", "Ошибка", vec![]).unwrap_err();
    let message = match error {
        VmError::BslException { message, .. } => message,
        other => panic!("expected BSL exception, got {other:?}"),
    };
    assert!(
        message.contains("Переполнение"),
        "decimal overflow must survive folding: {message}"
    );
}
