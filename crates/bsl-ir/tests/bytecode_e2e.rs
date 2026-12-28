use std::fs;
use std::path::PathBuf;

use bsl_ir::*;
use bsl_semantics::module_graph::ModuleLoader;
use bsl_semantics::{bind_graph, ContextRegistry};

fn temp_dir(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_m1c_e2e_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write(dir: &PathBuf, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

#[test]
fn link_lower_optimize_encode_end_to_end() {
    let dir = temp_dir("pipeline");
    let entry = write(
        &dir,
        "main.os",
        "#Использовать lib\n\
         Процедура П(Знач А = 1)\n\
             Попытка\n\
                 Результат = lib.Один(А);\n\
             Исключение\n\
                 Результат = 0;\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    write(
        &dir,
        "lib.os",
        "Функция Один(Знач Х = 1) Экспорт\n\
             Возврат Х;\n\
         КонецФункции",
    );
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    let program = bind_graph(&graph, &ContextRegistry::new());
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let lowered = lower_program(&program);
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.modules.len(), 2);
    let mut encoded = Vec::new();
    for module in &lowered.modules {
        let optimized = optimize_module(module);
        assert_eq!(optimized.validate(), Ok(()));
        let bytecode = encode_module(&optimized).expect("encode");
        assert_eq!(bytecode.validate(), Ok(()), "{:?}", bytecode.validate());
        encoded.push((optimized.module_id, bytecode));
    }
    // main module id == 1 (lib loaded first)
    let (main_id, main_bc) = encoded
        .iter()
        .find(|(id, m)| *id == Some(1) && m.name == "main")
        .unwrap();
    assert_eq!(*main_id, Some(1));
    let p = main_bc.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(p.ops.iter().any(|op| matches!(
        &op.instr,
        BytecodeInstr::Call { target: BytecodeCallTarget::Imported { name, .. }, .. } if name.as_ref() == "Один"
    )));
    assert!(
        p.params.iter().any(|param| param.default_thunk.is_some()),
        "default param thunk id preserved"
    );
    assert!(!p.handlers.is_empty());
    let disasm = disassemble_module(main_bc);
    assert!(disasm.contains("handler "));
    assert!(disasm.contains("Imported {"));
    let _ = fs::remove_dir_all(dir);
}
