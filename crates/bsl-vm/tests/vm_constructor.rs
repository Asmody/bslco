use bsl_runtime::Runtime;
use bsl_semantics::standard_registry;
use bsl_vm::{compile_source_module, Vm};

#[test]
fn vm_new_installs_registry_for_dynamic_script_loading() {
    let source = "Процедура Тест() Экспорт\n    \
        Сценарий = ЗагрузитьСценарийИзСтроки(\"Функция Значение() Экспорт Возврат СтрДлина(\"\"abc\"\"); КонецФункции\");\n    \
        Сообщить(Сценарий.Значение());\n\
        КонецПроцедуры\n";
    let compiled = compile_source_module(source, "snippet", &standard_registry())
        .expect("compile outer snippet");
    let program = compiled.into_program();
    let mut runtime = Runtime::new();
    runtime.install_standard_globals();
    let mut vm = Vm::new(program, runtime, standard_registry());
    vm.call_export("snippet", "Тест", Vec::new())
        .expect("call export");
    assert_eq!(vm.runtime().output(), "3\n");
}
