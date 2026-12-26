use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::{compile_file, standard_registry, CompileError};
use bsl_ir::{AirCallTarget, BytecodeInstr};
use bsl_vm::{VmExportKind, VmProgram};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslc_conformance_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write_script(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

fn compile_script(name: &str, content: &str) -> (VmProgram, PathBuf) {
    let dir = temp_dir(name);
    let path = write_script(&dir, "main.os", content);
    let program = compile_file(&path).expect("compile_file should succeed");
    (program, path)
}

fn diagnostics_for(error: CompileError) -> (&'static str, Vec<bsl_syntax::Diagnostic>) {
    match error {
        CompileError::Diagnostics { stage, diagnostics } => (stage, diagnostics),
        other => panic!("expected Diagnostics, got {other:?}"),
    }
}

#[test]
fn compiles_module_with_collection_usage() {
    let script = r#"Перем Г;
Процедура Тест() Экспорт
    А = Новый Массив;
    А.Добавить("ok");
КонецПроцедуры
"#;
    let (program, path) = compile_script("collection", script);
    assert_eq!(program.modules.len(), 1);
    let module = &program.modules[0];
    assert_eq!(module.name, "main");
    let export = module
        .exports
        .iter()
        .find(|export| export.name == "Тест")
        .expect("export Тест should exist");
    assert_eq!(export.kind, VmExportKind::Method);
    assert!(module.bytecode.functions.iter().any(|f| f.name == "Тест"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn standard_registry_declares_types_and_builtins() {
    let registry = standard_registry();

    for (name, alias) in [
        ("Массив", "Array"),
        ("Структура", "Structure"),
        ("Соответствие", "Map"),
    ] {
        let ty = registry
            .find_type(name)
            .unwrap_or_else(|| panic!("type {name} should be registered"));
        assert!(ty.constructible, "type {name} should be constructible");
        assert!(
            ty.aliases.iter().any(|a| a == alias),
            "type {name} should have alias {alias}"
        );
        assert!(registry.find_type(alias).is_some());
    }

    for name in ["ТипЗнч", "Строка", "Число", "СтрДлина"] {
        let function = registry
            .find_global_function(name)
            .unwrap_or_else(|| panic!("global function {name} should be registered"));
        assert!(function.is_function, "global {name} should be a function");
        assert_eq!(function.params.len(), 1, "global {name} arity");
        assert!(
            function.params[0].by_value,
            "global {name} parameter should be by value"
        );
    }
}

#[test]
fn builtin_call_with_variable_argument_targets_global() {
    let script = r#"Функция Тест(Знач Х) Экспорт
    Возврат Строка(Х);
КонецФункции
"#;
    let (program, path) = compile_script("builtin", script);
    let registry = standard_registry();
    let expected = registry
        .find_global_function("Строка")
        .expect("Строка global")
        .id;

    let mut found = false;
    for function in &program.modules[0].bytecode.functions {
        for op in &function.ops {
            if let BytecodeInstr::Call { target, .. } = &op.instr {
                if let AirCallTarget::Global { id, name } = target {
                    if name == "Строка" {
                        assert_eq!(*id, expected, "global function id");
                        found = true;
                    }
                }
            }
        }
    }
    assert!(found, "expected a Global call target for Строка");
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn unknown_type_reports_bind_diagnostics() {
    let dir = temp_dir("unknown_type");
    let path = write_script(
        &dir,
        "main.os",
        "Процедура П()\n    А = Новый НеизвестныйТип;\nКонецПроцедуры\n",
    );
    let error = compile_file(&path).expect_err("unknown type should fail");
    let (stage, diagnostics) = diagnostics_for(error);
    assert_eq!(stage, "bind");
    assert!(
        diagnostics.iter().any(|d| d.code == "sem.unknown_type"),
        "expected sem.unknown_type, got {:?}",
        diagnostics
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_error_reports_module_diagnostics() {
    let dir = temp_dir("parse_error");
    let path = write_script(&dir, "main.os", "Процедура П()\n    А = ;\nКонецПроцедуры\n");
    let error = compile_file(&path).expect_err("parse error should fail");
    let (stage, diagnostics) = diagnostics_for(error);
    assert_eq!(stage, "module");
    assert!(!diagnostics.is_empty());
    assert!(
        diagnostics.iter().all(|d| d.code.starts_with("parse.")),
        "expected parse diagnostics, got {:?}",
        diagnostics
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_import_reports_module_diagnostics() {
    let dir = temp_dir("missing_import");
    let path = write_script(&dir, "main.os", "#Использовать nonexistent\n");
    let error = compile_file(&path).expect_err("missing import should fail");
    let (stage, diagnostics) = diagnostics_for(error);
    assert_eq!(stage, "module");
    assert!(
        diagnostics.iter().any(|d| d.code == "mod.import_not_found"),
        "expected mod.import_not_found, got {:?}",
        diagnostics
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_file_reports_io_error() {
    let dir = temp_dir("missing_file");
    let path = dir.join("does_not_exist.os");
    match compile_file(&path) {
        Err(CompileError::Io(_)) => {}
        other => panic!("expected Io error, got {other:?}"),
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compile_is_deterministic() {
    let script = r#"Функция Тест(Знач Х) Экспорт
    Возврат Строка(Х);
КонецФункции
"#;
    let dir = temp_dir("deterministic");
    let path = write_script(&dir, "main.os", script);
    let first = compile_file(&path).expect("first compile");
    let second = compile_file(&path).expect("second compile");
    assert_eq!(first, second);
    let _ = fs::remove_dir_all(&dir);
}
