use std::fs;
use std::path::PathBuf;

use bsl_vm::compile_file_program;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bslco_vm_dynamic_compile_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn compile_file_program_sets_paths_sources_and_start_script() {
    let dir = temp_dir("program");
    let main = dir.join("main.os");
    fs::write(&main, "#Использовать lib\nПерем А;\nА = lib.Значение;\n").unwrap();
    fs::write(
        dir.join("lib.os"),
        "Перем Значение Экспорт;\nЗначение = 1;\n",
    )
    .unwrap();
    let canonical_main = fs::canonicalize(&main).unwrap();

    let program = compile_file_program(&main).expect("compile_file_program");
    assert_eq!(program.modules.len(), 2);
    assert_eq!(program.modules[1].name, "main");
    assert!(program
        .modules
        .iter()
        .all(|module| module.source_text.is_some()));
    assert_eq!(
        program.start_script_path.as_deref(),
        Some(canonical_main.as_path())
    );
    assert_eq!(program.module_path(1), Some(canonical_main.as_path()));
    let _ = fs::remove_dir_all(dir);
}
