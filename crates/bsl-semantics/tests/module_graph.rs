use std::fs;
use std::path::PathBuf;

use bsl_semantics::{ModuleGraph, ModuleLoader};
use bsl_syntax::Severity;

fn temp_dir(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("bslc_m1a_graph_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write(dir: &PathBuf, name: &str, content: &str) -> PathBuf {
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
    let entry = write(&dir, "main.os", "#Использовать lib\nПроцедура П()\nКонецПроцедуры");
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
    assert!(graph.modules.iter().any(|m| m.path == lib.canonicalize().unwrap()));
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
    assert_eq!(graph.modules[1].imports[0].target, Some(graph.modules[0].id));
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
    assert!(graph.diagnostics.iter().any(|d| d.code == "parse.expected_endif"));
    let source_ids: std::collections::HashSet<_> = graph
        .diagnostics
        .iter()
        .map(|d| d.span.source)
        .collect();
    assert!(!source_ids.is_empty());
    assert!(graph.modules.iter().any(|m| m.source.text.contains("Если А Тогда")));
    let _ = fs::remove_dir_all(dir);
}
