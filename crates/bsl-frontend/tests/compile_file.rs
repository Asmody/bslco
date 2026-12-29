use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_frontend::{compile_file_air_with_sources, CompileError};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "bslco_frontend_compile_{name}_{}_{id}",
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
fn compiles_entry_module_after_imports_and_keeps_sources() {
    let dir = temp_dir("sources");
    write(&dir, "lib.os", "Перем Значение Экспорт;\nЗначение = 1;\n");
    let main = write(
        &dir,
        "main.os",
        "#Использовать lib\nПерем З;\nЗ = lib.Значение;\n",
    );
    let (linked, modules, paths, entry_module, sources) =
        compile_file_air_with_sources(&main).expect("compile_file_air_with_sources");
    assert_eq!(modules.len(), linked.modules.len());
    assert_eq!(paths.len(), modules.len());
    assert_eq!(sources.len(), modules.len());
    assert_eq!(entry_module, 1, "imports load before the entry module");
    assert!(sources[0]
        .as_deref()
        .is_some_and(|s| s.contains("Значение Экспорт")));
    assert!(sources[1]
        .as_deref()
        .is_some_and(|s| s.contains("lib.Значение")));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unknown_function_is_reported_at_bind_stage() {
    let dir = temp_dir("bind_error");
    let main = write(
        &dir,
        "main.os",
        "Процедура Тест() Экспорт\n    НеизвестнаяФункция();\nКонецПроцедуры\n",
    );
    match compile_file_air_with_sources(&main) {
        Err(CompileError::Diagnostics { stage, diagnostics }) => {
            assert_eq!(stage, "bind");
            assert!(!diagnostics.is_empty());
        }
        Ok(_) => panic!("unknown function must fail binding"),
        Err(other) => panic!("expected bind diagnostics, got {other:?}"),
    }
    let _ = fs::remove_dir_all(dir);
}
