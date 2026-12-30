#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_frontend::ModuleLoader;
use bsl_ir::{encode_module, lower_program, optimize_module};
use bsl_runtime::{value_to_string, Runtime, Value};
use bsl_semantics::{bind_graph, ContextRegistry, ParamInfo};
use bsl_vm::{Vm, VmError, VmProgram};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

pub fn test_registry() -> ContextRegistry {
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    registry.register_type("Структура", &["Structure"], true);
    registry.register_type("Соответствие", &["Map"], true);
    registry.register_type("УникальныйИдентификатор", &[], true);
    registry.register_type("Файл", &[], true);
    registry.register_type("ТаблицаЗначений", &[], true);
    registry.register_type("ДеревоЗначений", &[], true);
    registry.register_type("Рефлектор", &["Reflector"], true);
    registry.register_type("ЗаписьТекста", &["TextWriter"], true);
    registry.register_type("ЧтениеТекста", &["TextReader"], true);
    registry.register_type("СистемнаяИнформация", &["SystemInfo"], true);
    registry.register_type("ПотокВПамяти", &["MemoryStream"], true);
    registry.register_type("ДвоичныеДанные", &["BinaryData"], true);
    registry.register_type("ЗаписьДанных", &["DataWriter"], true);
    registry.register_type("ИнформацияОбОшибке", &[], true);
    registry.register_type(
        "HTTPСоединение",
        &["HttpСоединение", "HTTPConnection"],
        true,
    );
    registry.register_type("HTTPЗапрос", &["HttpЗапрос", "HTTPRequest"], true);
    registry.register_type("HTTPОтвет", &["HttpОтвет", "HTTPResponse"], true);
    for name in [
        "КраткоеПредставлениеОшибки",
        "ТипЗнч",
        "Тип",
        "Строка",
        "Число",
        "СтрДлина",
        "ПустаяСтрока",
        "ЗагрузитьСценарийИзСтроки",
        "ЗагрузитьСценарий",
        "ПодробноеПредставлениеОшибки",
    ] {
        registry.register_global_function(
            name,
            &[],
            vec![ParamInfo::required("Значение").by_value()],
            true,
        );
    }
    registry.register_global_function(
        "Вычислить",
        &["Eval"],
        vec![ParamInfo::required("Выражение").by_value()],
        true,
    );
    registry.register_global_function(
        "Лев",
        &["Left"],
        vec![
            ParamInfo::required("Строка").by_value(),
            ParamInfo::required("Длина").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "СтрЗаменить",
        &[],
        vec![
            ParamInfo::required("Строка").by_value(),
            ParamInfo::required("Найти").by_value(),
            ParamInfo::required("Заменить").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "Сообщить",
        &[],
        vec![
            ParamInfo::required("Значение").by_value(),
            ParamInfo::optional("Статус").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "Сред",
        &[],
        vec![
            ParamInfo::required("Строка").by_value(),
            ParamInfo::required("Начало").by_value(),
            ParamInfo::required("Длина").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "Найти",
        &[],
        vec![
            ParamInfo::required("Строка").by_value(),
            ParamInfo::required("Найти").by_value(),
            ParamInfo::optional("Направление").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "НСтр",
        &[],
        vec![
            ParamInfo::required("Строка").by_value(),
            ParamInfo::optional("Язык").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "ПодключитьСценарий",
        &[],
        vec![
            ParamInfo::required("Путь").by_value(),
            ParamInfo::required("Имя").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "ОбъединитьПути",
        &[],
        vec![
            ParamInfo::required("Путь1").by_value(),
            ParamInfo::required("Путь2").by_value(),
            ParamInfo::optional("Путь3").by_value(),
            ParamInfo::optional("Путь4").by_value(),
        ],
        true,
    );
    for name in ["ОписаниеОшибки", "ИнформацияОбОшибке", "ТекущийСценарий"]
    {
        registry.register_global_function(name, &[], Vec::new(), true);
    }
    registry.register_global_property("Курс", &[]);
    registry.register_global_property("НаправлениеПоиска", &[]);
    registry.register_global_property("Символы", &["Chars"]);
    registry.register_global_property("ДопустимыйЗнак", &[]);
    registry.register_global_property("ПростоПеречисление", &[]);
    registry.register_global_property("КодировкаТекста", &[]);
    registry.register_global_property("ПозицияВПотоке", &[]);
    registry.register_global_property("ИспользованиеByteOrderMark", &[]);
    registry.register_global_property("ФоновыеЗадания", &["BackgroundJobs"]);
    registry.register_global_function(
        "ПолучитьИмяВременногоФайла",
        &[],
        vec![ParamInfo::optional("Расширение").by_value()],
        true,
    );
    registry.register_global_function(
        "УдалитьФайлы",
        &["DeleteFiles"],
        vec![
            ParamInfo::required("Путь").by_value(),
            ParamInfo::optional("Маска").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "ПодключитьВнешнююКомпоненту",
        &[],
        vec![ParamInfo::required("Аргумент").by_value()],
        true,
    );
    registry.register_global_function("КаталогВременныхФайлов", &[], Vec::new(), true);
    registry.register_global_function("ПолучитьМаскуВсеФайлы", &[], Vec::new(), true);
    registry.register_global_function("СтартовыйСценарий", &[], Vec::new(), true);
    registry.register_global_function(
        "КопироватьФайл",
        &[],
        vec![
            ParamInfo::required("Источник").by_value(),
            ParamInfo::required("Приемник").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "ПереместитьФайл",
        &[],
        vec![
            ParamInfo::required("Источник").by_value(),
            ParamInfo::required("Приемник").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "ПолучитьПеременнуюСреды",
        &[],
        vec![ParamInfo::required("Имя").by_value()],
        true,
    );
    registry.register_global_function(
        "ПолучитьДвоичныеДанныеИзСтроки",
        &[],
        vec![
            ParamInfo::required("Строка").by_value(),
            ParamInfo::optional("Кодировка").by_value(),
            ParamInfo::optional("BOM").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "ПолучитьСтрокуИзДвоичныхДанных",
        &[],
        vec![
            ParamInfo::required("Данные").by_value(),
            ParamInfo::optional("Кодировка").by_value(),
        ],
        true,
    );
    for name in [
        "СоздатьКаталог",
        "Символ",
        "ЗначениеЗаполнено",
        "Приостановить",
    ] {
        registry.register_global_function(
            name,
            &[],
            vec![ParamInfo::required("Аргумент1").by_value()],
            true,
        );
    }
    registry.register_global_function(
        "НайтиФайлы",
        &["FindFiles"],
        vec![
            ParamInfo::required("Путь").by_value(),
            ParamInfo::optional("Маска").by_value(),
            ParamInfo::optional("Рекурсивно").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "Прав",
        &["Right"],
        vec![
            ParamInfo::required("Аргумент1").by_value(),
            ParamInfo::required("Аргумент2").by_value(),
        ],
        true,
    );
    for name in [
        "ТекущийКаталог",
        "КаталогПрограммы",
        "ПолучитьРазделительПути",
    ] {
        registry.register_global_function(name, &[], Vec::new(), true);
    }
    for name in ["УстановитьТекущийКаталог", "ЭтоФайл", "ЭтоКаталог"]
    {
        registry.register_global_function(
            name,
            &[],
            vec![ParamInfo::required("Аргумент1").by_value()],
            true,
        );
    }
    registry.register_global_function(
        "Дата",
        &[],
        vec![
            ParamInfo::required("Аргумент1").by_value(),
            ParamInfo::optional("Аргумент2").by_value(),
            ParamInfo::optional("Аргумент3").by_value(),
            ParamInfo::optional("Аргумент4").by_value(),
            ParamInfo::optional("Аргумент5").by_value(),
            ParamInfo::optional("Аргумент6").by_value(),
        ],
        true,
    );
    registry.register_global_function(
        "Формат",
        &[],
        vec![
            ParamInfo::required("Аргумент1").by_value(),
            ParamInfo::optional("Аргумент2").by_value(),
        ],
        true,
    );
    registry
}

pub fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_m2_vm_features_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

pub fn write_file(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, content).unwrap();
    path
}

fn build_vm_internal(files: &[(&str, &str)], keep_dir: bool) -> (Vm, PathBuf) {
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
    let registry = test_registry();
    let linked = bind_graph(&graph, &registry);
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
    let mut program = VmProgram::from_linked(&linked, bytecodes).expect("build vm program");
    for module in &graph.modules {
        program.set_module_path(module.id, module.path.clone());
        program.set_module_source(module.id, module.source.text.clone());
    }
    let mut runtime = Runtime::new();
    runtime.install_standard_globals();
    let vm = Vm::new(program, runtime, registry);
    if !keep_dir {
        let _ = fs::remove_dir_all(&dir);
    }
    (vm, dir)
}

pub fn build_vm(files: &[(&str, &str)]) -> Vm {
    let (vm, dir) = build_vm_internal(files, false);
    let _ = fs::remove_dir_all(&dir);
    vm
}

/// Builds a VM and keeps its source directory alive for dynamic script loading.
pub fn build_vm_keep(files: &[(&str, &str)]) -> (Vm, PathBuf) {
    build_vm_internal(files, true)
}

pub fn run_export_vm(
    files: &[(&str, &str)],
    module: &str,
    function: &str,
    args: Vec<Value>,
) -> (Vm, Result<Value, VmError>) {
    let mut vm = build_vm(files);
    let result = vm.call_export(module, function, args);
    (vm, result)
}

pub fn run_export(
    files: &[(&str, &str)],
    module: &str,
    function: &str,
    args: Vec<Value>,
) -> Result<Value, VmError> {
    run_export_vm(files, module, function, args).1
}

pub fn run_export_text(
    files: &[(&str, &str)],
    module: &str,
    function: &str,
    args: Vec<Value>,
) -> Result<String, VmError> {
    let (vm, result) = run_export_vm(files, module, function, args);
    let value = result?;
    Ok(value_to_string(&vm.runtime().heap, value).expect("value_to_string"))
}
