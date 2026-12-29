use std::fs;
use std::path::{Path, PathBuf};

use bsl_frontend::ModuleLoader;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bslco_frontend_loader_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

#[test]
fn loads_imported_module_before_importer() {
    let dir = temp_dir("imports");
    let lib = write(&dir, "lib.os", "Перем Х Экспорт;\n");
    let main = write(&dir, "main.os", "#Использовать lib\nПерем А;\n");
    let graph = ModuleLoader::new(Vec::new()).load(&main).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules.len(), 2);
    assert_eq!(graph.order.len(), 2);

    let lib_path = lib.canonicalize().unwrap();
    let main_path = main.canonicalize().unwrap();
    let lib_module = graph
        .modules
        .iter()
        .find(|module| module.path == lib_path)
        .expect("lib.os must be loaded");
    let main_module = graph
        .modules
        .iter()
        .find(|module| module.path == main_path)
        .expect("main.os must be loaded");

    let lib_module_pos = graph
        .modules
        .iter()
        .position(|module| module.id == lib_module.id)
        .unwrap();
    let main_module_pos = graph
        .modules
        .iter()
        .position(|module| module.id == main_module.id)
        .unwrap();
    assert!(
        lib_module_pos < main_module_pos,
        "imported module must precede importer in graph.modules"
    );

    let lib_order_pos = graph
        .order
        .iter()
        .position(|id| *id == lib_module.id)
        .unwrap();
    let main_order_pos = graph
        .order
        .iter()
        .position(|id| *id == main_module.id)
        .unwrap();
    assert!(
        lib_order_pos < main_order_pos,
        "imported module must precede importer in graph.order"
    );

    assert_eq!(main_module.imports.len(), 1);
    assert_eq!(main_module.imports[0].target, Some(lib_module.id));
    let _ = fs::remove_dir_all(dir);
}
