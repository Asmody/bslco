use std::fs;
use std::path::PathBuf;

use bsl_frontend::ModuleLoader;
use bsl_ir::{lower_program, AirCallTarget, AirInstr};
use bsl_semantics::{bind_graph, ContextRegistry, LinkedProgram};
use bsl_syntax::SourceId;

fn temp_dir(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!(
        "bslco_m1b_link_lower_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn write(dir: &PathBuf, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

fn link(dir: &PathBuf, main_src: &str, lib_src: &str) -> LinkedProgram {
    let entry = write(dir, "main.os", main_src);
    write(dir, "lib.os", lib_src);
    let graph = ModuleLoader::new(Vec::new())
        .load(&entry)
        .expect("load modules");
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    bind_graph(&graph, &ContextRegistry::new())
}

fn module_id_by_name(program: &LinkedProgram, name: &str) -> u32 {
    (0..program.modules.len() as u32)
        .find(|id| {
            program
                .module_exports(*id)
                .map(|exports| exports.name == name)
                .unwrap_or(false)
        })
        .expect("module id")
}

#[test]
fn lower_program_indexes_modules_and_imports() {
    let dir = temp_dir("program");
    let program = link(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             А = lib.Значение;\n\
             lib.Скажи(1);\n\
             lib.Один();\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Функция Один() Экспорт\n\
             Возврат 1;\n\
         КонецФункции\n\
         Процедура Скажи(Знач А) Экспорт\n\
         КонецПроцедуры",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let lib_id = module_id_by_name(&program, "lib");
    let main_id = module_id_by_name(&program, "main");

    let lowered = lower_program(&program);
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.modules.len(), program.modules.len());
    for (index, module) in lowered.modules.iter().enumerate() {
        assert_eq!(module.module_id, Some(index as u32));
        assert_eq!(module.validate(), Ok(()), "{:?}", module.validate());
    }
    assert_eq!(lowered.modules[lib_id as usize].name, "lib");
    assert_eq!(lowered.modules[main_id as usize].name, "main");

    let main_air = &lowered.modules[main_id as usize];
    let proc = main_air
        .functions
        .iter()
        .find(|f| f.name == "П")
        .expect("main procedure");
    let ops: Vec<_> = proc
        .blocks
        .iter()
        .flat_map(|b| b.ops.iter().map(|o| &o.instr))
        .collect();
    assert!(ops.iter().any(|instr| matches!(
        instr,
        AirInstr::ImportedVar { module, name, .. }
            if *module == lib_id && name == "Значение"
    )));
    assert!(ops.iter().any(|instr| matches!(
        instr,
        AirInstr::Call { target: AirCallTarget::Imported { module, name, .. }, .. }
            if *module == lib_id && name == "Скажи"
    )));
    assert!(ops.iter().any(|instr| matches!(
        instr,
        AirInstr::Call { target: AirCallTarget::Imported { module, name, .. }, .. }
            if *module == lib_id && name == "Один"
    )));

    let second = lower_program(&program);
    assert_eq!(lowered.modules, second.modules);
    assert_eq!(lowered.diagnostics, second.diagnostics);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn lower_program_same_name_exports_and_case_insensitive_members() {
    let dir = temp_dir("same_name");
    let program = link(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             А = lib.значение;\n\
             Б = lib.ЗНАЧЕНИЕ();\n\
             В = Lib.зНаЧеНие;\n\
             Г = lib.только;\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Функция Значение() Экспорт\n\
             Возврат 1;\n\
         КонецФункции\n\
         Функция Только() Экспорт\n\
             Возврат 2;\n\
         КонецФункции",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let lib_id = module_id_by_name(&program, "lib");
    let main_id = module_id_by_name(&program, "main");
    let lowered = lower_program(&program);
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    for module in &lowered.modules {
        assert_eq!(module.validate(), Ok(()), "{:?}", module.validate());
    }
    let main_air = &lowered.modules[main_id as usize];
    let proc = main_air
        .functions
        .iter()
        .find(|f| f.name == "П")
        .expect("main procedure");
    let ops: Vec<_> = proc
        .blocks
        .iter()
        .flat_map(|b| b.ops.iter().map(|o| &o.instr))
        .collect();
    assert_eq!(
        ops.iter()
            .filter(
                |instr| matches!(instr, AirInstr::ImportedVar { module, .. } if *module == lib_id)
            )
            .count(),
        2,
        "{ops:?}"
    );
    assert!(ops.iter().any(|instr| matches!(
        instr,
        AirInstr::Call { target: AirCallTarget::Imported { module, name, .. }, .. }
            if *module == lib_id && name.to_lowercase() == "значение"
    )));
    assert!(ops.iter().any(|instr| matches!(
        instr,
        AirInstr::ImportedMethodRef { module, name, .. }
            if *module == lib_id && name.to_lowercase() == "только"
    )));
    assert!(!ops.iter().any(|instr| matches!(
        instr,
        AirInstr::Call {
            target: AirCallTarget::Dynamic(_),
            ..
        }
    )));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn lower_program_variable_shadowing_import_is_dynamic_member_call() {
    let dir = temp_dir("shadow");
    let program = link(
        &dir,
        "#Использовать lib\n\
         Перем lib;\n\
         Процедура П()\n\
             lib.Скажи(1);\n\
         КонецПроцедуры",
        "Процедура Скажи(Знач А) Экспорт\n\
         КонецПроцедуры",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main_id = module_id_by_name(&program, "main");
    let lowered = lower_program(&program);
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    for module in &lowered.modules {
        assert_eq!(module.validate(), Ok(()), "{:?}", module.validate());
    }
    let main_air = &lowered.modules[main_id as usize];
    let proc = main_air
        .functions
        .iter()
        .find(|f| f.name == "П")
        .expect("main procedure");
    let ops: Vec<_> = proc
        .blocks
        .iter()
        .flat_map(|b| b.ops.iter().map(|o| &o.instr))
        .collect();
    assert!(ops.iter().any(|instr| matches!(
        instr,
        AirInstr::MemberGet { name, .. } if name == "Скажи"
    )));
    assert!(ops.iter().any(|instr| matches!(
        instr,
        AirInstr::Call {
            target: AirCallTarget::Dynamic(_),
            ..
        }
    )));
    assert!(!ops.iter().any(|instr| matches!(
        instr,
        AirInstr::Call {
            target: AirCallTarget::Imported { .. },
            ..
        } | AirInstr::ImportedVar { .. }
            | AirInstr::ImportedMethodRef { .. }
    )));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn lower_program_keeps_source_ids_distinct() {
    let dir = temp_dir("spans");
    let program = link(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             lib.Один();\n\
         КонецПроцедуры",
        "Функция Один() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    );
    let lowered = lower_program(&program);
    let source_ids: Vec<SourceId> = lowered
        .modules
        .iter()
        .flat_map(|module| {
            module.functions.iter().flat_map(|f| {
                f.blocks
                    .iter()
                    .flat_map(|b| b.ops.iter().map(|o| o.span.source))
            })
        })
        .collect();
    assert!(
        source_ids.iter().any(|id| *id == SourceId(0))
            && source_ids.iter().any(|id| *id == SourceId(1)),
        "{source_ids:?}"
    );
    let _ = fs::remove_dir_all(dir);
}
