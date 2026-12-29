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
    write(&dir, "lib.os", "Перем Х Экспорт;\n");
    let main = write(&dir, "main.os", "#Использовать lib\nПерем А;\n");
    let graph = ModuleLoader::new(Vec::new()).load(&main).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules.len(), 2);
    assert_eq!(graph.order.len(), 2);
    let _ = fs::remove_dir_all(dir);
}
