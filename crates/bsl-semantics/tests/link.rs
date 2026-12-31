use std::fs;
use std::path::{Path, PathBuf};

use bsl_frontend::ModuleLoader;
use bsl_semantics::{
    bind_graph, ContextRegistry, ExportKind, HirArgMode, HirCallTarget, HirExpr, HirModule,
    LinkedProgram,
};

fn temp_dir(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("bslco_m1b_link_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn write(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

fn bind_two_with_registry(
    dir: &Path,
    main_src: &str,
    lib_src: &str,
    registry: &ContextRegistry,
) -> LinkedProgram {
    let entry = write(dir, "main.os", main_src);
    write(dir, "lib.os", lib_src);
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    bind_graph(&graph, registry)
}

fn bind_two(dir: &Path, main_src: &str, lib_src: &str) -> LinkedProgram {
    bind_two_with_registry(dir, main_src, lib_src, &ContextRegistry::new())
}

fn error_codes(program: &LinkedProgram) -> Vec<&'static str> {
    program.diagnostics.iter().map(|d| d.code).collect()
}

fn main_module(program: &LinkedProgram) -> &HirModule {
    // The importer is loaded after the dependency in postorder.
    program.modules.last().expect("main module")
}

#[test]
fn import_target_and_exported_vars_and_methods_are_linked() {
    let dir = temp_dir("imports");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             А = lib.Один();\n\
             Б = lib.Значение;\n\
             lib.Скажи(1);\n\
             lib.Скажи(1, 2);\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Функция Один() Экспорт\n\
             Возврат 1;\n\
         КонецФункции\n\
         Процедура Скажи(А, Б = 2) Экспорт\n\
         КонецПроцедуры\n\
         Перем Скрытая;\n\
         Функция Тайна()\n\
             Возврат 2;\n\
         КонецФункции",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main = main_module(&program);
    assert_eq!(main.imports.len(), 1);
    let lib_id = main.imports[0].target.expect("import target linked");
    assert_eq!(program.exports[lib_id as usize].name, "lib");
    assert_eq!(
        program
            .module_exports(lib_id)
            .expect("exports accessor")
            .name,
        "lib"
    );
    assert!(program.module(lib_id).is_some());
    assert!(program.module(99).is_none());
    assert!(program.module_exports(99).is_none());
    let exports: Vec<_> = program.exports[lib_id as usize]
        .exports
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(exports, vec!["Значение", "Один", "Скажи"]);
    for export in &program.exports[lib_id as usize].exports {
        let target_symbol = export.target_symbol.expect("export target symbol");
        let module = program.module(lib_id).unwrap();
        match export.kind {
            ExportKind::Var => assert!(module.vars.iter().any(|v| v.symbol == target_symbol
                && v.name.to_lowercase() == export.name.to_lowercase())),
            ExportKind::Method => assert!(module.methods.iter().any(|m| m.symbol == target_symbol
                && m.name.to_lowercase() == export.name.to_lowercase())),
        }
        assert!(module.symbols.try_get(target_symbol).is_some());
    }

    let body = &main.methods[0].body;
    match &body[0] {
        bsl_semantics::HirStmt::Assign {
            value:
                HirExpr::Call {
                    target:
                        HirCallTarget::ImportedMethod {
                            module,
                            export,
                            name,
                        },
                    ..
                },
            ..
        } => {
            assert_eq!(*module, lib_id);
            assert_eq!(name, "Один");
            assert_eq!(
                program.exports[lib_id as usize]
                    .exports
                    .iter()
                    .find(|e| e.id == *export)
                    .unwrap()
                    .name,
                "Один"
            );
        }
        other => panic!("expected imported call, got {other:?}"),
    }
    assert!(matches!(
        &body[1],
        bsl_semantics::HirStmt::Assign { value: HirExpr::ImportedVar { module, name, .. }, .. }
            if *module == lib_id && name == "Значение"
    ));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn imported_method_arity_and_non_export_members_are_diagnosed() {
    let dir = temp_dir("errors");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             lib.Скажи();\n\
             lib.Скрытая = 1;\n\
             lib.Тайна();\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Процедура Скажи(А, Б = 2) Экспорт\n\
         КонецПроцедуры\n\
         Перем Скрытая;\n\
         Функция Тайна()\n\
             Возврат 2;\n\
         КонецФункции",
    );
    let codes = error_codes(&program);
    assert_eq!(
        codes
            .iter()
            .filter(|c| **c == "sem.wrong_arg_count")
            .count(),
        1,
        "{codes:?}"
    );
    assert_eq!(
        codes
            .iter()
            .filter(|c| **c == "sem.unknown_module_member")
            .count(),
        2,
        "{codes:?}"
    );
    assert_eq!(codes.len(), 3, "{codes:?}");
    assert!(!codes.contains(&"sem.not_callable"), "{codes:?}");
    let main = main_module(&program);
    assert!(matches!(
        &main.methods[0].body[0],
        bsl_semantics::HirStmt::Expr { expr: HirExpr::Call { target: HirCallTarget::ImportedMethod { name, .. }, .. }, .. }
            if name == "Скажи"
    ));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn local_and_module_variables_win_over_import_module_object_name() {
    let dir = temp_dir("shadow");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Перем lib;\n\
         Процедура П()\n\
             Возврат lib;\n\
         КонецПроцедуры",
        "Функция Один() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main = main_module(&program);
    assert!(matches!(
        &main.methods[0].body[0],
        bsl_semantics::HirStmt::Return { value: Some(HirExpr::Var { name, .. }), .. }
            if name == "lib"
    ));
    let _ = fs::remove_dir_all(dir);
}

fn assert_member_on_var(expr: &HirExpr, member: &str) {
    match expr {
        HirExpr::Member { object, name, .. } => {
            assert_eq!(name, member);
            assert!(
                matches!(object.as_ref(), HirExpr::Var { name, .. } if name == "lib"),
                "expected member on variable 'lib', got {object:?}"
            );
        }
        other => panic!("expected member access on variable, got {other:?}"),
    }
}

fn assert_dynamic_member_call(body: &[bsl_semantics::HirStmt], stmt_index: usize, member: &str) {
    match &body[stmt_index] {
        bsl_semantics::HirStmt::Expr {
            expr:
                HirExpr::Call {
                    target: HirCallTarget::Dynamic(callee),
                    args,
                    ..
                },
            ..
        } => {
            assert_eq!(args.len(), 1);
            assert_member_on_var(callee, member);
        }
        other => panic!("expected dynamic member call, got {other:?}"),
    }
}

fn assert_member_assign(body: &[bsl_semantics::HirStmt], stmt_index: usize, member: &str) {
    match &body[stmt_index] {
        bsl_semantics::HirStmt::Assign { value, .. } => assert_member_on_var(value, member),
        other => panic!("expected member assignment, got {other:?}"),
    }
}

#[test]
fn module_var_shadows_import_in_member_and_call_position() {
    let dir = temp_dir("shadow_member");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Перем lib;\n\
         Процедура П()\n\
             lib.Скажи(1);\n\
             А = lib.Значение;\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Процедура Скажи(А, Б = 2) Экспорт\n\
         КонецПроцедуры",
    );
    let codes = error_codes(&program);
    assert!(!codes.contains(&"sem.wrong_arg_count"), "{codes:?}");
    assert!(!codes.contains(&"sem.unknown_module_member"), "{codes:?}");
    assert!(!codes.contains(&"sem.not_callable"), "{codes:?}");
    let main = main_module(&program);
    let body = &main.methods[0].body;
    assert_dynamic_member_call(body, 0, "Скажи");
    assert_member_assign(body, 1, "Значение");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn param_and_local_shadow_import_in_member_and_call_position() {
    let dir = temp_dir("shadow_param_local");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Процедура П(lib)\n\
             lib.Скажи(1);\n\
             А = lib.Значение;\n\
         КонецПроцедуры\n\
         Процедура П2()\n\
             Перем lib;\n\
             lib.Скажи(1);\n\
             А = lib.Значение;\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Процедура Скажи(А, Б = 2) Экспорт\n\
         КонецПроцедуры",
    );
    let codes = error_codes(&program);
    assert!(!codes.contains(&"sem.wrong_arg_count"), "{codes:?}");
    assert!(!codes.contains(&"sem.unknown_module_member"), "{codes:?}");
    assert!(!codes.contains(&"sem.not_callable"), "{codes:?}");
    let main = main_module(&program);
    let param_body = &main.methods[0].body;
    assert_dynamic_member_call(param_body, 0, "Скажи");
    assert_member_assign(param_body, 1, "Значение");
    let local_body = &main.methods[1].body;
    assert!(matches!(
        local_body[0],
        bsl_semantics::HirStmt::VarDecl { .. }
    ));
    assert_dynamic_member_call(local_body, 1, "Скажи");
    assert_member_assign(local_body, 2, "Значение");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn same_name_exported_var_and_method_resolve_by_kind() {
    let dir = temp_dir("same_name");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Перем Событие;\n\
         Процедура П()\n\
             А = lib.Значение;\n\
             Б = lib.Значение();\n\
             ДобавитьОбработчик Событие, lib.Обработчик;\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Функция Значение() Экспорт\n\
             Возврат 1;\n\
         КонецФункции\n\
         Процедура Обработчик() Экспорт\n\
         КонецПроцедуры",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main = main_module(&program);
    let body = &main.methods[0].body;
    assert!(matches!(
        &body[0],
        bsl_semantics::HirStmt::Assign { value: HirExpr::ImportedVar { name, .. }, .. }
            if name == "Значение"
    ));
    match &body[1] {
        bsl_semantics::HirStmt::Assign {
            value:
                HirExpr::Call {
                    target: HirCallTarget::ImportedMethod { name, .. },
                    ..
                },
            ..
        } => assert_eq!(name, "Значение"),
        other => panic!("expected imported method call, got {other:?}"),
    }
    match &body[2] {
        bsl_semantics::HirStmt::AddHandler {
            handler: HirExpr::ImportedMethodRef { name, .. },
            ..
        } => {
            assert_eq!(name, "Обработчик");
        }
        other => panic!("expected imported method handler, got {other:?}"),
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn registry_global_function_does_not_win_over_imported_module() {
    let dir = temp_dir("global_vs_module");
    let mut registry = ContextRegistry::new();
    registry.register_global_function("lib", &[], vec![], true);
    let program = bind_two_with_registry(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             lib.Один();\n\
             lib();\n\
         КонецПроцедуры",
        "Функция Один() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
        &registry,
    );
    let codes = error_codes(&program);
    assert_eq!(codes, vec!["sem.not_callable"], "{codes:?}");
    let main = main_module(&program);
    let body = &main.methods[0].body;
    assert!(matches!(
        &body[0],
        bsl_semantics::HirStmt::Expr {
            expr: HirExpr::Call { target: HirCallTarget::ImportedMethod { name, .. }, .. },
            ..
        } if name == "Один"
    ));
    match &body[1] {
        bsl_semantics::HirStmt::Expr {
            expr:
                HirExpr::Call {
                    target: HirCallTarget::Dynamic(callee),
                    ..
                },
            ..
        } => assert!(matches!(callee.as_ref(), HirExpr::ModuleRef { name, .. } if name == "lib")),
        other => panic!("expected dynamic call on module ref, got {other:?}"),
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn imported_method_arg_modes_follow_param_by_value() {
    let dir = temp_dir("byref_import");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             Перем Х;\n\
             lib.Изменить(Х, 2);\n\
         КонецПроцедуры",
        "Процедура Изменить(А, Знач Б) Экспорт\n\
         КонецПроцедуры",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main = main_module(&program);
    match &main.methods[0].body[1] {
        bsl_semantics::HirStmt::Expr {
            expr:
                HirExpr::Call {
                    target: HirCallTarget::ImportedMethod { name, .. },
                    arg_modes,
                    ..
                },
            ..
        } => {
            assert_eq!(name, "Изменить");
            assert_eq!(arg_modes, &vec![HirArgMode::ByRef, HirArgMode::Value]);
        }
        other => panic!("expected imported method call, got {other:?}"),
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn directory_import_exposes_each_module_stem_to_importer() {
    let dir = temp_dir("directory_objects");
    let entry = dir.join("pkg/src/Тесты/Тест.os");
    fs::create_dir_all(entry.parent().unwrap()).unwrap();
    fs::write(
        &entry,
        "#Использовать \"..\"\n\
         Процедура Проверка()\n\
             Модуль.Тест();\n\
         КонецПроцедуры",
    )
    .unwrap();
    let module_path = dir.join("pkg/src/Модули/Модуль.os");
    fs::create_dir_all(module_path.parent().unwrap()).unwrap();
    fs::write(
        &module_path,
        "Функция Тест() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    )
    .unwrap();
    let other_path = dir.join("pkg/src/Модули/Другой.os");
    fs::write(
        &other_path,
        "Функция Другой() Экспорт\n\
             Возврат 2;\n\
         КонецФункции",
    )
    .unwrap();
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    let program = bind_graph(&graph, &ContextRegistry::new());
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let importer_loaded = graph
        .modules
        .iter()
        .find(|m| m.path == entry.canonicalize().unwrap())
        .unwrap();
    let importer = &program.modules[importer_loaded.id as usize];
    let module_id = graph
        .modules
        .iter()
        .find(|m| m.path.file_stem().is_some_and(|stem| stem == "Модуль"))
        .unwrap()
        .id;
    let other_id = graph
        .modules
        .iter()
        .find(|m| m.path.file_stem().is_some_and(|stem| stem == "Другой"))
        .unwrap()
        .id;
    assert_eq!(importer.module_objects.get("модуль"), Some(&module_id));
    assert_eq!(importer.module_objects.get("другой"), Some(&other_id));
    let method = importer
        .methods
        .iter()
        .find(|m| m.name == "Проверка")
        .expect("method Проверка");
    match &method.body[0] {
        bsl_semantics::HirStmt::Expr {
            expr:
                HirExpr::Call {
                    target: HirCallTarget::ImportedMethod { module, name, .. },
                    ..
                },
            ..
        } => {
            assert_eq!(*module, module_id);
            assert_eq!(name, "Тест");
        }
        other => panic!("expected imported method call, got {other:?}"),
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn nested_directory_import_resolves_later_sibling_module_object() {
    let dir = temp_dir("directory_nested_objects");
    let entry = dir.join("pkg/src/Тесты/Тест.os");
    fs::create_dir_all(entry.parent().unwrap()).unwrap();
    fs::write(&entry, "#Использовать \"..\"").unwrap();
    let first_path = dir.join("pkg/src/А/Первый.os");
    fs::create_dir_all(first_path.parent().unwrap()).unwrap();
    fs::write(
        &first_path,
        "#Использовать \"..\"\n\
         Функция Вызвать() Экспорт\n\
             Возврат Второй.Ответ();\n\
         КонецФункции",
    )
    .unwrap();
    let second_path = dir.join("pkg/src/Б/Второй.os");
    fs::create_dir_all(second_path.parent().unwrap()).unwrap();
    fs::write(
        &second_path,
        "Функция Ответ() Экспорт\n\
             Возврат 3;\n\
         КонецФункции",
    )
    .unwrap();
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    let program = bind_graph(&graph, &ContextRegistry::new());
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let first_loaded = graph
        .modules
        .iter()
        .find(|m| m.path.file_stem().is_some_and(|stem| stem == "Первый"))
        .unwrap();
    let second_loaded = graph
        .modules
        .iter()
        .find(|m| m.path.file_stem().is_some_and(|stem| stem == "Второй"))
        .unwrap();
    assert!(
        first_loaded.path < second_loaded.path,
        "test requires Первый to sort before Второй"
    );
    let first_hir = &program.modules[first_loaded.id as usize];
    assert_eq!(
        first_hir.module_objects.get("второй"),
        Some(&second_loaded.id)
    );
    let method = first_hir
        .methods
        .iter()
        .find(|m| m.name == "Вызвать")
        .expect("method Вызвать");
    match &method.body[0] {
        bsl_semantics::HirStmt::Return {
            value:
                Some(HirExpr::Call {
                    target: HirCallTarget::ImportedMethod { module, name, .. },
                    ..
                }),
            ..
        } => {
            assert_eq!(*module, second_loaded.id);
            assert_eq!(name, "Ответ");
        }
        other => panic!("expected imported method call, got {other:?}"),
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn imported_var_argument_is_by_value() {
    let dir = temp_dir("byref_imported_var");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             Принять(lib.Значение);\n\
         КонецПроцедуры\n\
         Процедура Принять(А)\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Функция Один() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main = main_module(&program);
    match &main.methods[0].body[0] {
        bsl_semantics::HirStmt::Expr {
            expr:
                HirExpr::Call {
                    target: HirCallTarget::Method { name, .. },
                    args,
                    arg_modes,
                    ..
                },
            ..
        } => {
            assert_eq!(name, "Принять");
            assert!(matches!(args[0], HirExpr::ImportedVar { .. }));
            assert_eq!(arg_modes, &vec![HirArgMode::Value]);
        }
        other => panic!("expected local method call, got {other:?}"),
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn assignment_to_imported_module_variable_is_a_member_set_on_module_ref() {
    let dir = temp_dir("import_assign");
    let program = bind_two(
        &dir,
        "#Использовать lib\nlib.Значение = 5;",
        "Перем Значение Экспорт;",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main = main_module(&program);
    match &main.body[0] {
        bsl_semantics::HirStmt::Assign {
            target: HirExpr::Member { object, name, .. },
            ..
        } => {
            assert_eq!(name, "Значение");
            assert!(
                matches!(object.as_ref(), HirExpr::ModuleRef { .. }),
                "expected ModuleRef target, got {object:?}"
            );
        }
        other => panic!("expected member assignment, got {other:?}"),
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn library_manifest_binds_module_objects_and_class_types() {
    let dir = temp_dir("library_manifest_link");
    fs::create_dir_all(dir.join("lib")).unwrap();
    write(
        &dir,
        "lib/lib.config",
        "<package-def>\
         <module name=\"Модуль\" file=\"mod.os\"/>\
         <class name=\"Класс\" file=\"cls.os\"/>\
         </package-def>",
    );
    write(
        &dir,
        "lib/mod.os",
        "Функция Ф() Экспорт\n    Возврат 1;\nКонецФункции",
    );
    write(&dir, "lib/cls.os", "Перем П Экспорт;");
    let entry = write(
        &dir,
        "main.os",
        "#Использовать \"lib\"\n\
         Процедура П()\n\
             А = Модуль.Ф();\n\
         КонецПроцедуры",
    );
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    let program = bind_graph(&graph, &ContextRegistry::new());
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main = main_module(&program);
    assert!(main.module_objects.contains_key("модуль"));
    assert!(!main.module_objects.contains_key("класс"));
    assert!(
        program
            .class_symbols
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("Класс")),
        "class symbol must be registered: {:?}",
        program.class_symbols
    );
    let _ = fs::remove_dir_all(dir);
}
