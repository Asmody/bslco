use std::fs;
use std::path::{Path, PathBuf};

use bsl_frontend::ModuleLoader;
use bsl_semantics::{ModuleGraph, ModuleSymbolKind};
use bsl_syntax::Severity;

fn temp_dir(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_m1a_graph_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, content).unwrap();
    path
}

fn errors(graph: &ModuleGraph) -> Vec<&'static str> {
    graph
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.code)
        .collect()
}

#[test]
fn loads_single_module_without_imports() {
    let dir = temp_dir("single");
    let entry = write(&dir, "main.os", "Перем А;\nА = 1;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 1);
    assert_eq!(graph.order, vec![graph.modules[0].id]);
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules[0].ast.vars.len(), 1);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn loads_imports_before_importer_and_resolves_same_dir_path() {
    let dir = temp_dir("imports");
    let entry = write(
        &dir,
        "main.os",
        "#Использовать lib\nПроцедура П()\nКонецПроцедуры",
    );
    let lib = write(&dir, "lib.os", "Перем Х Экспорт;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules.len(), 2);
    let lib_id = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "lib.os")
        .unwrap()
        .id;
    let main = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "main.os")
        .unwrap();
    assert_eq!(main.imports.len(), 1);
    assert_eq!(main.imports[0].target, Some(lib_id));
    assert_eq!(graph.order, vec![lib_id, main.id]);
    assert!(graph
        .modules
        .iter()
        .any(|m| m.path == lib.canonicalize().unwrap()));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn resolves_search_path_and_package_loader_directory() {
    let dir = temp_dir("search");
    let libs = dir.join("libs");
    let entry = write(&dir, "main.os", "#Использовать mylib");
    write(&libs, "mylib/package-loader.os", "Перем Модуль Экспорт;");
    let graph = ModuleLoader::new(vec![libs.clone()]).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules.len(), 2);
    assert_eq!(
        graph.modules[1].imports[0].target,
        Some(graph.modules[0].id)
    );
    assert!(graph.modules[0]
        .path
        .ends_with(std::path::Path::new("mylib").join("package-loader.os")));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn missing_import_reports_diagnostic_and_keeps_module() {
    let dir = temp_dir("missing");
    let entry = write(&dir, "main.os", "#Использовать nope\nПерем А;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 1);
    assert!(errors(&graph).contains(&"mod.import_not_found"));
    assert!(graph.modules[0].imports[0].target.is_none());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn import_cycle_is_detected_without_infinite_recursion() {
    let dir = temp_dir("cycle");
    let entry = write(&dir, "a.os", "#Использовать b\nПерем А;");
    write(&dir, "b.os", "#Использовать a\nПерем Б;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 2);
    assert!(errors(&graph).contains(&"mod.import_cycle"));
    assert_eq!(graph.order.len(), 2);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn parse_diagnostics_from_imported_modules_are_aggregated_with_source_ids() {
    let dir = temp_dir("parse_error");
    let entry = write(&dir, "main.os", "#Использовать bad");
    write(&dir, "bad.os", "Если А Тогда\n");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 2);
    assert!(graph
        .diagnostics
        .iter()
        .any(|d| d.code == "parse.expected_endif"));
    let source_ids: std::collections::HashSet<_> =
        graph.diagnostics.iter().map(|d| d.span.source).collect();
    assert!(!source_ids.is_empty());
    assert!(graph
        .modules
        .iter()
        .any(|m| m.source.text.contains("Если А Тогда")));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn directory_import_loads_all_os_files_recursively_sorted_and_skips_importer() {
    let dir = temp_dir("dir_import");
    let entry = write(
        &dir,
        "pkg/src/Тесты/Тест.os",
        "#Использовать \"..\"\n\
         Функция Тест() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    );
    write(
        &dir,
        "pkg/src/Модули/Модуль.os",
        "Функция Тест() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    );
    write(
        &dir,
        "pkg/src/Модули/Вложенный/Ещё.os",
        "Функция Ещё() Экспорт\n\
             Возврат 2;\n\
         КонецФункции",
    );
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 3);
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    let importer = graph
        .modules
        .iter()
        .find(|m| m.path == entry.canonicalize().unwrap())
        .unwrap();
    assert_eq!(importer.imports.len(), 1);
    let resolved = &importer.imports[0];
    assert_eq!(resolved.path, "..");
    let mut targets = Vec::new();
    if let Some(target) = resolved.target {
        targets.push(target);
    }
    targets.extend(resolved.extra_targets.iter().copied());
    assert_eq!(targets.len(), 2);
    assert!(!targets.contains(&importer.id));
    let mut expected: Vec<_> = graph
        .modules
        .iter()
        .filter(|m| m.id != importer.id)
        .map(|m| (m.path.clone(), m.id))
        .collect();
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    let expected_ids: Vec<_> = expected.into_iter().map(|(_, id)| id).collect();
    assert_eq!(targets, expected_ids);
    assert_eq!(graph.order.len(), 3);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn directory_import_includes_already_loaded_modules_without_duplicate_diagnostics() {
    let dir = temp_dir("dir_import_loaded");
    let entry = write(
        &dir,
        "pkg/src/Тесты/Тест.os",
        "#Использовать \"../Модули/Модуль\"\n\
         #Использовать \"..\"",
    );
    write(
        &dir,
        "pkg/src/Модули/Модуль.os",
        "Функция Тест() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    );
    write(
        &dir,
        "pkg/src/Модули/Другой.os",
        "Функция Другой() Экспорт\n\
             Возврат 2;\n\
         КонецФункции",
    );
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 3);
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    let importer = graph
        .modules
        .iter()
        .find(|m| m.path == entry.canonicalize().unwrap())
        .unwrap();
    let loaded_by_file = importer.imports[0].target.expect("file import target");
    let resolved = &importer.imports[1];
    let mut targets = Vec::new();
    if let Some(target) = resolved.target {
        targets.push(target);
    }
    targets.extend(resolved.extra_targets.iter().copied());
    assert_eq!(targets.len(), 2);
    assert!(targets.contains(&loaded_by_file), "{targets:?}");
    let unique: std::collections::HashSet<_> = targets.iter().copied().collect();
    assert_eq!(unique.len(), targets.len());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn nested_directory_import_does_not_recurse_or_report_cycle() {
    let dir = temp_dir("dir_import_nested");
    let entry = write(&dir, "pkg/src/Тесты/Тест.os", "#Использовать \"..\"");
    write(
        &dir,
        "pkg/src/Модули/Модуль.os",
        "#Использовать \"..\"\n\
         Функция Тест() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    );
    write(
        &dir,
        "pkg/src/Модули/Другой.os",
        "Функция Другой() Экспорт\n\
             Возврат 2;\n\
         КонецФункции",
    );
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 3);
    assert!(errors(&graph).is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.order.len(), 3);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn nested_directory_import_sees_siblings_loaded_later() {
    let dir = temp_dir("dir_import_deferred");
    let entry = write(&dir, "pkg/src/Тесты/Тест.os", "#Использовать \"..\"");
    write(
        &dir,
        "pkg/src/А/Первый.os",
        "#Использовать \"..\"\n\
         Функция Вызвать() Экспорт\n\
             Возврат Второй.Ответ();\n\
         КонецФункции",
    );
    write(
        &dir,
        "pkg/src/Б/Второй.os",
        "Функция Ответ() Экспорт\n\
             Возврат 3;\n\
         КонецФункции",
    );
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 3);
    assert!(errors(&graph).is_empty(), "{:?}", graph.diagnostics);
    let first = graph
        .modules
        .iter()
        .find(|m| m.path.file_stem().is_some_and(|stem| stem == "Первый"))
        .unwrap();
    let second = graph
        .modules
        .iter()
        .find(|m| m.path.file_stem().is_some_and(|stem| stem == "Второй"))
        .unwrap();
    assert!(
        first.path < second.path,
        "test requires Первый to sort before Второй: {:?} vs {:?}",
        first.path,
        second.path
    );
    assert_eq!(first.imports[0].target, Some(second.id));
    assert!(first.imports[0].extra_targets.is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn package_loader_directory_still_loads_package_loader_file() {
    let dir = temp_dir("pkg_loader");
    let entry = write(&dir, "main.os", "#Использовать mylib");
    write(&dir, "mylib/package-loader.os", "Перем Модуль Экспорт;");
    write(&dir, "mylib/extra.os", "Перем Лишний Экспорт;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules.len(), 2);
    let main = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "main.os")
        .unwrap();
    let loader = graph
        .modules
        .iter()
        .find(|m| {
            m.path
                .ends_with(std::path::Path::new("mylib").join("package-loader.os"))
        })
        .unwrap();
    assert_eq!(main.imports[0].target, Some(loader.id));
    assert!(main.imports[0].extra_targets.is_empty());
    assert!(!graph
        .modules
        .iter()
        .any(|m| m.path.file_name().unwrap() == "extra.os"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn manifest_library_loads_declared_modules_and_classes_with_symbols() {
    let dir = temp_dir("manifest_lib");
    let entry = write(&dir, "main.os", "#Использовать \"lib\"");
    write(
        &dir,
        "lib/lib.config",
        "<?xml version=\"1.0\"?>\n\
         <package-def>\n\
             <!-- comment -->\n\
             <module name=\"МойМодуль\" file=\"src/mod.os\"/>\n\
             <class name=\"МойКласс\" file=\"src/cls.os\"/>\n\
             <class name=\"ВторойКласс\" file=\"src/cls.os\"/>\n\
         </package-def>",
    );
    write(
        &dir,
        "lib/src/mod.os",
        "Функция Ф() Экспорт\n    Возврат 1;\nКонецФункции",
    );
    write(&dir, "lib/src/cls.os", "Перем П Экспорт;");
    write(&dir, "lib/src/ignored.os", "Перем Лишний Экспорт;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules.len(), 3);
    assert!(!graph
        .modules
        .iter()
        .any(|m| m.path.file_name().unwrap() == "ignored.os"));

    let module = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "mod.os")
        .unwrap();
    assert_eq!(module.symbols.len(), 1);
    assert_eq!(module.symbols[0].name, "МойМодуль");
    assert_eq!(module.symbols[0].kind, ModuleSymbolKind::Module);
    assert!(module.library.is_some());

    let class = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "cls.os")
        .unwrap();
    let mut names: Vec<(&str, ModuleSymbolKind)> = class
        .symbols
        .iter()
        .map(|symbol| (symbol.name.as_str(), symbol.kind))
        .collect();
    names.sort_by_key(|(name, _)| *name);
    assert_eq!(
        names,
        vec![
            ("ВторойКласс", ModuleSymbolKind::Class),
            ("МойКласс", ModuleSymbolKind::Class),
        ]
    );
    assert_eq!(class.library, module.library);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn convention_library_dirs_name_classes_and_modules() {
    let dir = temp_dir("convention_lib");
    let entry = write(&dir, "main.os", "#Использовать \"lib\"");
    write(&dir, "lib/Классы/Кл.os", "Перем П Экспорт;");
    write(
        &dir,
        "lib/Модули/Мод.os",
        "Функция Ф() Экспорт\n    Возврат 2;\nКонецФункции",
    );
    write(&dir, "lib/extra.os", "Перем Лишний Экспорт;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);

    let class = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "Кл.os")
        .unwrap();
    assert_eq!(class.symbols.len(), 1);
    assert_eq!(class.symbols[0].name, "Кл");
    assert_eq!(class.symbols[0].kind, ModuleSymbolKind::Class);
    assert!(class.library.is_some());

    let module = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "Мод.os")
        .unwrap();
    assert_eq!(module.symbols.len(), 1);
    assert_eq!(module.symbols[0].name, "Мод");
    assert_eq!(module.symbols[0].kind, ModuleSymbolKind::Module);

    let extra = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "extra.os")
        .unwrap();
    assert!(extra.symbols.is_empty());
    assert!(extra.library.is_none());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn quoted_relative_import_wins_over_search_path_package_loader() {
    let dir = temp_dir("quoted_vs_search");
    let system_lib = dir.join("system_lib");
    fs::create_dir_all(&system_lib).unwrap();
    fs::write(
        system_lib.join("package-loader.os"),
        "Перем Загрузчик Экспорт;",
    )
    .unwrap();
    let package = dir.join("pkg");
    let entry = write(&package, "main.os", "#Использовать \".\"");
    write(
        &package,
        "Модули/Модуль.os",
        "Функция Ф() Экспорт\n    Возврат 5;\nКонецФункции",
    );
    let graph = ModuleLoader::new(vec![system_lib]).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert!(!graph
        .modules
        .iter()
        .any(|m| m.path.file_name().unwrap() == "package-loader.os"));
    let main = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "main.os")
        .unwrap();
    let module = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "Модуль.os")
        .unwrap();
    assert_eq!(main.imports[0].target, Some(module.id));
    assert_eq!(module.symbols.len(), 1);
    assert_eq!(module.symbols[0].name, "Модуль");
    assert_eq!(module.symbols[0].kind, ModuleSymbolKind::Module);
    let _ = fs::remove_dir_all(dir);
}
