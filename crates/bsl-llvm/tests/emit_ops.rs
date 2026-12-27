use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use bsl_ir::{
    lower_module, lower_program, AirBlock, AirCallTarget, AirConst, AirFunction, AirGlobal,
    AirInstr, AirModule, AirNewType, AirOp, AirTerminator, AirType,
};
use bsl_llvm::{
    emit_program_core, emit_program_core_with_script_path, find_clang, AotTarget, LlvmError,
    LlvmProgram,
};
use bsl_semantics::{
    bind_graph, bind_module, ContextRegistry, ExportId, GlobalPropertyId, LinkedProgram,
    ModuleExports, ModuleLoader, ParamInfo, TypeId,
};
use bsl_syntax::{parse_module, SourceId, SourceText, Span};

fn test_registry() -> ContextRegistry {
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    let mut register = |name: &str, required: usize, optional: usize| {
        let mut params = Vec::with_capacity(required + optional);
        for index in 0..required {
            params.push(ParamInfo::required(&format!("Аргумент{}", index + 1)).by_value());
        }
        for index in 0..optional {
            params
                .push(ParamInfo::optional(&format!("Аргумент{}", required + index + 1)).by_value());
        }
        registry.register_global_function(name, &[], params, true);
    };
    register("Сообщить", 1, 1);
    register("СтрДлина", 1, 0);
    register("ОписаниеОшибки", 0, 0);
    register("ИнформацияОбОшибке", 0, 0);
    registry.register_global_property("СтатусСообщения", &["MessageStatus"]);
    registry
}

fn compile_single(source: &str) -> (LinkedProgram, Vec<AirModule>) {
    let text = SourceText::new(SourceId(0), "main.os", source);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &test_registry());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "main");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(
        lowered.module.validate(),
        Ok(()),
        "{:?}",
        lowered.module.validate()
    );
    let program = LinkedProgram {
        modules: vec![bound.module],
        exports: vec![ModuleExports {
            module: 0,
            name: "main".to_string(),
            exports: Vec::new(),
        }],
        diagnostics: Vec::new(),
    };
    (program, vec![lowered.module])
}

fn linked_program_only(source: &str) -> LinkedProgram {
    compile_single(source).0
}

fn compile_two_modules(
    name: &str,
    main_source: &str,
    lib_source: &str,
) -> (LinkedProgram, Vec<AirModule>) {
    let mut dir = std::env::temp_dir();
    dir.push(format!("bslc_m4a_task4_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let entry = dir.join("main.os");
    fs::write(&entry, main_source).unwrap();
    fs::write(dir.join("lib.os"), lib_source).unwrap();
    let graph = ModuleLoader::new(Vec::new())
        .load(&entry)
        .expect("load modules");
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    let program = bind_graph(&graph, &test_registry());
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let lowered = lower_program(&program);
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.modules.len(), program.modules.len());
    for module in &lowered.modules {
        assert_eq!(module.validate(), Ok(()), "{:?}", module.validate());
    }
    let _ = fs::remove_dir_all(&dir);
    (program, lowered.modules)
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

fn extract_function(ir: &str, symbol: &str) -> String {
    let marker = format!("define dso_local i32 @{symbol}(");
    let start = ir
        .find(&marker)
        .unwrap_or_else(|| panic!("function {symbol} not found in:\n{ir}"));
    let rest = &ir[start..];
    let end = rest
        .find("\n}\n")
        .map(|index| index + 3)
        .unwrap_or(rest.len());
    rest[..end].to_string()
}

fn extract_main_function(ir: &str) -> String {
    let marker = "define i32 @main() {";
    let start = ir.find(marker).expect("main definition");
    let rest = &ir[start..];
    let end = rest
        .find("\n}\n")
        .map(|index| index + 3)
        .unwrap_or(rest.len());
    rest[..end].to_string()
}

fn block_lines<'a>(ir: &'a str, label: &str) -> Vec<&'a str> {
    let marker = format!("{label}:");
    let mut lines = ir.lines();
    let mut found = false;
    for line in lines.by_ref() {
        if line == marker {
            found = true;
            break;
        }
    }
    assert!(found, "label {label} not found in:\n{ir}");
    let mut out = Vec::new();
    for line in lines {
        if line == "}" || (!line.starts_with(' ') && line.ends_with(':')) {
            break;
        }
        out.push(line);
    }
    out
}

fn llvm_escape(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &byte in bytes {
        match byte {
            b'"' | b'\\' => {
                out.push('\\');
                out.push_str(&format!("{byte:02X}"));
            }
            0x20..=0x7e => out.push(byte as char),
            _ => out.push_str(&format!("\\{byte:02X}")),
        }
    }
    out
}

fn global_symbol_for(ir: &str, text: &str) -> String {
    let needle = format!("c\"{}\\00\"", llvm_escape(text.as_bytes()));
    let line = ir
        .lines()
        .find(|line| line.starts_with('@') && line.contains(&needle))
        .unwrap_or_else(|| panic!("missing string global for {text:?} in:\n{ir}"));
    let end = line.find(" = ").expect("constant line has assignment");
    line[..end].to_string()
}

fn require_helper_line<'a>(ir: &'a str, helper: &str) -> &'a str {
    ir.lines()
        .find(|line| line.contains(&format!("@{helper}(")))
        .unwrap_or_else(|| panic!("missing helper {helper} in:\n{ir}"))
}

fn call_ptr_args(line: &str, helper: &str) -> Vec<String> {
    let marker = format!("@{helper}(");
    let start = line.find(&marker).expect("helper call") + marker.len();
    let end = line[start..].find(')').expect("call close") + start;
    line[start..end]
        .split(',')
        .map(|arg| {
            arg.trim()
                .strip_prefix("ptr ")
                .unwrap_or(arg.trim())
                .to_string()
        })
        .collect()
}

fn slot_gep_indices(function_ir: &str) -> HashMap<String, u64> {
    let prefix = " = getelementptr inbounds %bsl.Value, ptr %slots, i64 ";
    let mut map = HashMap::new();
    for line in function_ir.lines() {
        if let Some(pos) = line.find(prefix) {
            let name = line[..pos].trim_start().to_string();
            let index: u64 = line[pos + prefix.len()..].trim().parse().unwrap();
            map.insert(name, index);
        }
    }
    map
}

fn assert_status_helper(ir: &str, helper: &str, unwind_target: &str) {
    let lines: Vec<&str> = ir.lines().collect();
    let marker = format!("@{helper}(");
    let mut found = false;
    for (index, line) in lines.iter().enumerate() {
        if !line.contains(&marker) {
            continue;
        }
        found = true;
        let next = lines.get(index + 1).copied().unwrap_or("");
        assert!(
            next.trim_start().starts_with("switch i32 "),
            "expected status switch after @{helper}, got {next:?}"
        );
        assert!(
            next.contains(&format!("i32 1, label %{unwind_target}")),
            "expected status 1 to {unwind_target} after @{helper}, got {next}"
        );
        assert!(
            next.contains("label %bsl.exit.internal"),
            "expected internal default after @{helper}, got {next}"
        );
        assert!(
            !next.contains("i32 2, label %"),
            "status 2 must not branch after @{helper}, got {next}"
        );
        if let Some(pos) = next.find("i32 0, label %air.cont.") {
            let suffix = &next[pos + "i32 0, label %".len()..];
            let cont_name = suffix.split_whitespace().next().unwrap();
            assert_eq!(
                lines.get(index + 2).copied(),
                Some(format!("{cont_name}:").as_str()),
                "expected continuation label after @{helper}"
            );
            assert!(
                lines
                    .get(index + 3)
                    .copied()
                    .unwrap_or("")
                    .contains("call void @bsl_safepoint(ptr %rt)"),
                "continuation after @{helper} must start with a safepoint"
            );
        }
    }
    assert!(found, "missing helper @{helper} in:\n{ir}");
}

fn simple_function(id: u32, name: &str) -> AirFunction {
    AirFunction {
        id,
        name: name.to_string(),
        symbol: None,
        annotations: Vec::new(),
        params: Vec::new(),
        slots: Vec::new(),
        value_count: 0,
        entry: 0,
        blocks: vec![AirBlock {
            id: 0,
            handler: false,
            ops: Vec::new(),
            terminator: AirTerminator::Return { value: None },
            span: Span::default(),
        }],
        span: Span::default(),
    }
}

fn advanced_module() -> AirModule {
    let ops = vec![
        AirInstr::This { dest: 0 },
        AirInstr::Const {
            dest: 1,
            value: AirConst::Number("1".to_string()),
        },
        AirInstr::MemberGet {
            dest: 2,
            object: 0,
            name: "Поле".to_string(),
        },
        AirInstr::MemberSet {
            object: 0,
            name: "Поле".to_string(),
            value: 1,
        },
        AirInstr::IndexGet {
            dest: 3,
            object: 0,
            index: 1,
        },
        AirInstr::IndexSet {
            object: 0,
            index: 1,
            value: 3,
        },
        AirInstr::GlobalProperty {
            dest: 4,
            id: GlobalPropertyId(0),
            name: "Свойство".to_string(),
        },
        AirInstr::New {
            dest: 5,
            type_ref: AirNewType::Resolved {
                id: TypeId(0),
                name: "Массив".to_string(),
            },
            args: vec![0, 1],
        },
        AirInstr::New {
            dest: 6,
            type_ref: AirNewType::Unresolved {
                name: "Структура".to_string(),
            },
            args: Vec::new(),
        },
        AirInstr::IteratorCreate {
            dest: 7,
            collection: 5,
        },
        AirInstr::IteratorNext {
            value_dest: 8,
            done_dest: 9,
            iterator: 7,
        },
        AirInstr::IteratorClose { iterator: 7 },
        AirInstr::Call {
            dest: Some(10),
            target: AirCallTarget::Dynamic(0),
            args: vec![1, 3],
        },
        AirInstr::Call {
            dest: None,
            target: AirCallTarget::Dynamic(1),
            args: Vec::new(),
        },
    ];
    AirModule {
        name: "main".to_string(),
        module_id: Some(0),
        span: Span::default(),
        globals: vec![AirGlobal {
            name: "Г".to_string(),
            symbol: 0,
            annotations: Vec::new(),
            ty: AirType::Any,
            export: false,
            span: Span::default(),
        }],
        functions: vec![AirFunction {
            id: 0,
            name: "Ф".to_string(),
            symbol: None,
            annotations: Vec::new(),
            params: Vec::new(),
            slots: Vec::new(),
            value_count: 11,
            entry: 0,
            blocks: vec![AirBlock {
                id: 0,
                handler: false,
                ops: ops
                    .into_iter()
                    .map(|instr| AirOp {
                        instr,
                        unwind: None,
                        span: Span::default(),
                    })
                    .collect(),
                terminator: AirTerminator::Return { value: Some(10) },
                span: Span::default(),
            }],
            span: Span::default(),
        }],
    }
}

fn emit_handcrafted(module: AirModule, target: AotTarget) -> Result<LlvmProgram, LlvmError> {
    let program = linked_program_only("Перем Значение;");
    emit_program_core(&program, &[module], target)
}

// ---------------------------------------------------------------------------
// Advanced operation snapshots and structural checks
// ---------------------------------------------------------------------------

#[test]
fn snapshot_advanced_ops_windows() {
    let emitted =
        emit_handcrafted(advanced_module(), AotTarget::WindowsX64Msvc).expect("emit advanced ops");
    assert_eq!(emitted.modules.len(), 1);
    assert_eq!(emitted.modules[0].module_id, 0);
    assert_eq!(emitted.modules[0].file, "module_0_main.ll");
    assert_eq!(
        emitted.modules[0].ir,
        include_str!("snapshots/advanced_ops_windows.ll").replace("\r\n", "\n")
    );
}

#[test]
fn advanced_ops_emit_expected_helpers_strings_and_status_routing() {
    let emitted =
        emit_handcrafted(advanced_module(), AotTarget::WindowsX64Msvc).expect("emit advanced ops");
    let module_ir = &emitted.modules[0].ir;
    let function = extract_function(module_ir, "bsl_fn_m0_f0");

    let field = global_symbol_for(module_ir, "Поле");
    let property = global_symbol_for(module_ir, "Свойство");
    let array_type = global_symbol_for(module_ir, "Массив");
    let structure_type = global_symbol_for(module_ir, "Структура");

    let member_get = require_helper_line(&function, "bsl_member_get");
    assert!(member_get.contains("(ptr %rt, ptr "), "{member_get}");
    assert!(
        member_get.contains(&format!("ptr {field}, i32 8, ptr ")),
        "{member_get}"
    );
    let member_set = require_helper_line(&function, "bsl_member_set");
    assert!(member_set.contains("(ptr %rt, ptr "), "{member_set}");
    assert!(
        member_set.contains(&format!("ptr {field}, i32 8, ptr ")),
        "{member_set}"
    );
    let index_get = require_helper_line(&function, "bsl_index_get");
    assert!(
        index_get.contains("(ptr %rt, ptr ") && index_get.matches(", ptr ").count() >= 3,
        "{index_get}"
    );
    let index_set = require_helper_line(&function, "bsl_index_set");
    assert!(
        index_set.contains("(ptr %rt, ptr ") && index_set.matches(", ptr ").count() >= 3,
        "{index_set}"
    );
    let global_property = require_helper_line(&function, "bsl_global_property");
    assert!(
        global_property.contains(&format!(
            "(ptr %rt, ptr {property}, i32 {}, ptr ",
            "Свойство".len()
        )),
        "{global_property}"
    );

    let new_lines: Vec<&str> = function
        .lines()
        .filter(|line| line.contains("@bsl_new("))
        .collect();
    assert_eq!(new_lines.len(), 2, "{new_lines:?}");
    let array_new = new_lines
        .iter()
        .find(|line| line.contains(&array_type))
        .expect("resolved New line");
    assert!(
        array_new.contains(&format!(
            "(ptr %rt, ptr {array_type}, i32 {}, ptr %bsl.args.0, i32 2, ptr ",
            "Массив".len()
        )),
        "{array_new}"
    );
    let structure_new = new_lines
        .iter()
        .find(|line| line.contains(&structure_type))
        .expect("unresolved New line");
    assert!(
        structure_new.contains(&format!(
            "(ptr %rt, ptr {structure_type}, i32 {}, ptr null, i32 0, ptr ",
            "Структура".len()
        )),
        "{structure_new}"
    );
    assert!(
        function.contains("%bsl.args.0 = alloca [2 x %bsl.Value], align 8"),
        "{function}"
    );
    assert!(
        function.contains("%bsl.args.1 = alloca [2 x %bsl.Value], align 8"),
        "{function}"
    );
    assert!(
        function.contains("%bsl.scratch = alloca %bsl.Value, align 8"),
        "{function}"
    );

    let iterator_create = require_helper_line(&function, "bsl_iterator_create");
    assert_eq!(
        call_ptr_args(iterator_create, "bsl_iterator_create").len(),
        3,
        "{iterator_create}"
    );
    let iterator_next = require_helper_line(&function, "bsl_iterator_next");
    let next_args = call_ptr_args(iterator_next, "bsl_iterator_next");
    assert_eq!(next_args.len(), 4, "{iterator_next}");
    assert_ne!(next_args[2], next_args[3], "value/done destinations differ");
    let iterator_close = require_helper_line(&function, "bsl_iterator_close");
    assert_eq!(
        call_ptr_args(iterator_close, "bsl_iterator_close").len(),
        2,
        "{iterator_close}"
    );

    let dynamic_lines: Vec<&str> = function
        .lines()
        .filter(|line| line.contains("@bsl_call_dynamic("))
        .collect();
    assert_eq!(dynamic_lines.len(), 2, "{dynamic_lines:?}");
    let with_args = dynamic_lines
        .iter()
        .find(|line| line.contains("ptr %bsl.args.1"))
        .expect("dynamic call with args");
    assert!(
        with_args.contains(&format!("call i32 @bsl_call_dynamic(ptr %rt, ptr %slotp"),)
            && with_args.contains(", i32 2, ptr %slotp"),
        "{with_args}"
    );
    let without_args = dynamic_lines
        .iter()
        .find(|line| line.contains("ptr null, i32 0, ptr %bsl.scratch"))
        .expect("dynamic call with scratch destination");
    assert!(without_args.contains("@bsl_call_dynamic(ptr %rt, ptr "));

    // This is emitted as an Undefined constant stored into its SSA slot.
    let body = &function[function.find("air.b0:").expect("body label")..];
    let first_gep = body
        .lines()
        .find(|line| line.contains("getelementptr inbounds %bsl.Value, ptr %slots"))
        .expect("this slot gep");
    assert!(first_gep.contains("i64 0"), "{first_gep}");
    assert!(
        body.contains("store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp"),
        "{body}"
    );

    for helper in [
        "bsl_member_get",
        "bsl_member_set",
        "bsl_index_get",
        "bsl_index_set",
        "bsl_global_property",
        "bsl_new",
        "bsl_iterator_create",
        "bsl_iterator_next",
        "bsl_iterator_close",
        "bsl_call_dynamic",
    ] {
        assert_status_helper(&function, helper, "bsl.exit.bsl");
    }
}

#[test]
fn advanced_helpers_route_only_status_bsl_to_unwind_handler() {
    let mut module = advanced_module();
    for op in &mut module.functions[0].blocks[0].ops {
        op.unwind = Some(1);
    }
    module.functions[0].blocks.push(AirBlock {
        id: 1,
        handler: true,
        ops: vec![AirOp {
            instr: AirInstr::CatchException { dest: 0 },
            unwind: None,
            span: Span::default(),
        }],
        terminator: AirTerminator::Return { value: Some(0) },
        span: Span::default(),
    });
    let emitted =
        emit_handcrafted(module, AotTarget::WindowsX64Msvc).expect("emit with unwind handler");
    let function = extract_function(&emitted.modules[0].ir, "bsl_fn_m0_f0");
    for helper in [
        "bsl_member_get",
        "bsl_member_set",
        "bsl_index_get",
        "bsl_index_set",
        "bsl_global_property",
        "bsl_new",
        "bsl_iterator_create",
        "bsl_iterator_next",
        "bsl_iterator_close",
        "bsl_call_dynamic",
    ] {
        assert_status_helper(&function, helper, "air.b1");
    }
    assert!(function.contains("call i32 @bsl_catch_exception(ptr %rt, ptr "));
    assert!(function.contains("air.b1:"));
}

#[test]
fn iterator_next_done_value_drives_branch_condition() {
    let (program, modules) = compile_single(
        "Функция Ф()\n\
             М = Новый Массив(1, 2);\n\
             С = 0;\n\
             Для Каждого Эл Из М Цикл\n\
                 С = С + Эл;\n\
             КонецЦикла;\n\
             Возврат С;\n\
         КонецФункции",
    );
    let emitted = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let function = extract_function(&emitted.modules[0].ir, "bsl_fn_m0_f1");
    let next_line = require_helper_line(&function, "bsl_iterator_next");
    let next_args = call_ptr_args(next_line, "bsl_iterator_next");
    assert_eq!(next_args.len(), 4, "{next_line}");

    let next_pos = function.find(next_line).unwrap();
    let condition_line = function[next_pos..]
        .lines()
        .find(|line| line.contains("@bsl_condition("))
        .expect("iterator branch condition");
    let condition_args = call_ptr_args(condition_line, "bsl_condition");
    assert_eq!(condition_args.len(), 3, "{condition_line}");

    let geps = slot_gep_indices(&function);
    let value_index = geps[&next_args[2]];
    let done_index = geps[&next_args[3]];
    let condition_index = geps[&condition_args[1]];
    assert_ne!(value_index, done_index, "{function}");
    assert_eq!(
        done_index, condition_index,
        "branch must read the done slot written by bsl_iterator_next\n{function}"
    );
    assert!(function.contains("br i1 "));
    assert!(function.contains("call i32 @bsl_iterator_close(ptr %rt, ptr "));
}

#[test]
fn real_advanced_source_uses_member_index_new_iterator_property_and_dynamic_calls() {
    let (program, modules) = compile_single(
        "Процедура П(О)\n\
             М = Новый Массив(1, 2);\n\
             А = М[0];\n\
             М[1] = А;\n\
             Б = О.Поле;\n\
             О.Поле = Б;\n\
             В = М.Метод(1);\n\
             Для Каждого Эл Из М Цикл\n\
                 А = А + Эл;\n\
             КонецЦикла;\n\
             Г = СтатусСообщения;\n\
         КонецПроцедуры",
    );
    let emitted = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let module_ir = &emitted.modules[0].ir;
    let function = extract_function(module_ir, "bsl_fn_m0_f1");
    assert!(function.contains("@bsl_new("));
    assert!(function.contains("@bsl_index_get("));
    assert!(function.contains("@bsl_index_set("));
    assert!(function.contains("@bsl_member_get("));
    assert!(function.contains("@bsl_member_set("));
    assert!(function.contains("@bsl_call_dynamic("));
    assert!(function.contains("@bsl_iterator_create("));
    assert!(function.contains("@bsl_iterator_next("));
    assert!(function.contains("@bsl_iterator_close("));
    assert!(function.contains("@bsl_global_property("));

    let array_type = global_symbol_for(module_ir, "Массив");
    assert!(function.contains(&format!(
        "@bsl_new(ptr %rt, ptr {array_type}, i32 {}, ",
        "Массив".len()
    )));
    let property = global_symbol_for(module_ir, "СтатусСообщения");
    assert!(function.contains(&format!(
        "@bsl_global_property(ptr %rt, ptr {property}, i32 {}, ptr ",
        "СтатусСообщения".len()
    )));
}

#[test]
fn dynamic_new_is_rejected_deterministically_at_emit_time() {
    let mut module = advanced_module();
    module.functions[0].blocks[0].ops.truncate(1);
    module.functions[0].blocks[0].ops[0] = AirOp {
        instr: AirInstr::New {
            dest: 1,
            type_ref: AirNewType::Dynamic(0),
            args: Vec::new(),
        },
        unwind: None,
        span: Span::default(),
    };
    module.functions[0].blocks[0].terminator = AirTerminator::Return { value: None };
    module.functions[0].value_count = 2;
    let first = emit_handcrafted(module.clone(), AotTarget::WindowsX64Msvc);
    match first {
        Err(LlvmError::Unsupported(message)) => {
            assert!(message.contains("unsupported AIR"), "{message}");
            assert!(message.contains("New"), "{message}");
            assert!(message.contains("main"), "{message}");
            assert!(message.contains("Ф"), "{message}");
            assert!(message.contains("block 0 op 0"), "{message}");
            assert!(message.contains("static AOT"), "{message}");
            assert!(
                message.contains("is unavailable in static AOT builds"),
                "{message}"
            );
            assert!(message.contains("unsupported AIR"), "{message}");
            assert_eq!(
                Err(LlvmError::Unsupported(message)),
                emit_handcrafted(module, AotTarget::WindowsX64Msvc),
                "dynamic New rejection must be deterministic"
            );
        }
        other => panic!("expected Unsupported for dynamic New, got {other:?}"),
    }
}

#[test]
fn script_path_main_preserves_module_ir_and_symbols() {
    let (program, modules) = compile_single(
        "Функция Ф()\n\
             Возврат 1;\n\
         КонецФункции",
    );
    let baseline = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let with_path = emit_program_core_with_script_path(
        &program,
        &modules,
        AotTarget::WindowsX64Msvc,
        "/opt/scripts/main.os",
    )
    .unwrap();
    assert_eq!(baseline.modules, with_path.modules);
    assert_eq!(baseline.symbols, with_path.symbols);
    assert_ne!(baseline.main_ir, with_path.main_ir);
    assert!(with_path
        .main_ir
        .contains("@bsl_rt_set_script_path"));
    assert!(!baseline.main_ir.contains("@bsl_rt_set_script_path"));

    let second = emit_program_core_with_script_path(
        &program,
        &modules,
        AotTarget::WindowsX64Msvc,
        "/opt/scripts/main.os",
    )
    .unwrap();
    assert_eq!(with_path, second);
}

// ---------------------------------------------------------------------------
// main.ll lifecycle, status paths and determinism
// ---------------------------------------------------------------------------

#[test]
fn main_ir_snapshot_and_status_paths() {
    let (program, modules) = compile_two_modules(
        "main_snapshot",
        "#Использовать lib\n\
         Функция Основная()\n\
             Возврат lib.Сложить(1, 2);\n\
         КонецФункции",
        "Функция Сложить(А, Б) Экспорт\n\
             Возврат А + Б;\n\
         КонецФункции",
    );
    let emitted = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    assert_eq!(
        emitted.main_ir,
        include_str!("snapshots/main_two_modules_windows.ll").replace("\r\n", "\n")
    );

    let main_ir = &emitted.main_ir;
    let main_function = extract_main_function(main_ir);
    assert!(main_function.starts_with("define i32 @main() {"));
    assert!(main_function.contains("%rt = call ptr @bsl_rt_new(i32 2)"));
    assert!(main_ir.contains("target triple = \"x86_64-pc-windows-msvc\""));
    assert!(!main_ir.contains("main.os"));
    assert!(!main_ir.contains("C:\\"));
    assert!(!main_ir.contains("C:/"));

    let module_count = modules.len();
    assert_eq!(module_count, 2);
    let mut register_positions = Vec::new();
    let mut ensure_positions = Vec::new();
    for module_index in 0..module_count {
        let module_id = module_index as u32;
        let air = &modules[module_index];
        let entry = air
            .functions
            .iter()
            .find(|function| function.name == "$entry")
            .expect("AIR entry function");
        let entry_symbol = format!("bsl_fn_m{module_id}_f{}", entry.id);
        assert_eq!(
            emitted.modules[module_index].entry_symbol.as_deref(),
            Some(entry_symbol.as_str())
        );
        let register = format!(
            "call i32 @bsl_rt_register_module(ptr %rt, i32 {module_id}, i32 {}, ptr @{entry_symbol})",
            air.globals.len()
        );
        let pos = main_ir
            .find(&register)
            .unwrap_or_else(|| panic!("missing register call {register}\n{main_ir}"));
        register_positions.push(pos);
        let ensure = format!("call i32 @bsl_ensure_module(ptr %rt, i32 {module_id})");
        let pos = main_ir
            .find(&ensure)
            .unwrap_or_else(|| panic!("missing ensure call {ensure}\n{main_ir}"));
        ensure_positions.push(pos);
        assert!(
            main_ir.contains(&format!("declare i32 @{entry_symbol}(ptr, ptr, i32, ptr)")),
            "missing entry declaration {entry_symbol}\n{main_ir}"
        );
    }
    assert!(register_positions.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(ensure_positions.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(register_positions
        .iter()
        .all(|&pos| pos < ensure_positions[0]));

    let success = block_lines(main_ir, "main.success");
    assert_eq!(
        success,
        vec![
            "  call void @bsl_rt_flush_output(ptr %rt)",
            "  call void @bsl_rt_free(ptr %rt)",
            "  ret i32 0",
        ]
    );
    let bsl_exit = block_lines(main_ir, "main.exit.bsl");
    assert_eq!(
        bsl_exit,
        vec![
            "  call void @bsl_rt_print_exception(ptr %rt)",
            "  call void @bsl_rt_flush_output(ptr %rt)",
            "  call void @bsl_rt_free(ptr %rt)",
            "  ret i32 1",
        ]
    );
    let internal_exit = block_lines(main_ir, "main.exit.internal");
    assert_eq!(
        internal_exit,
        vec![
            "  call void @bsl_rt_print_exception(ptr %rt)",
            "  call void @bsl_rt_flush_output(ptr %rt)",
            "  call void @bsl_rt_free(ptr %rt)",
            "  ret i32 2",
        ]
    );
    let no_rt = block_lines(main_ir, "main.no_rt");
    assert_eq!(no_rt, vec!["  ret i32 2"]);

    // Status routing: ensure status 1 is BSL-exit, everything else internal;
    // registration and rt-new failures never reach the BSL-exit path.
    let ensure_switch_count = main_function
        .lines()
        .filter(|line| line.contains("switch i32 %st.ensure."))
        .count();
    assert_eq!(ensure_switch_count, module_count);
    for line in main_function
        .lines()
        .filter(|line| line.contains("switch i32 %st.ensure."))
    {
        assert!(
            line.contains("label %main.exit.internal [")
                && line.contains("i32 1, label %main.exit.bsl")
                && line.contains("i32 0, label %main."),
            "{line}"
        );
        assert!(!line.contains("i32 2, label %"), "{line}");
    }
    for line in main_function
        .lines()
        .filter(|line| line.contains("switch i32 %st.reg."))
    {
        assert!(
            line.contains("label %main.exit.internal [") && line.contains("i32 0, label %main."),
            "{line}"
        );
        assert!(!line.contains("main.exit.bsl"), "{line}");
        assert!(!line.contains("i32 1, label"), "{line}");
    }

    // No libc headers/imports: every referenced global symbol is main, a
    // runtime helper, or a module entry function.
    for line in main_ir.lines() {
        let mut rest = line;
        while let Some(pos) = rest.find('@') {
            let name: String = rest[pos + 1..]
                .chars()
                .take_while(|ch| {
                    ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '.' || *ch == '$'
                })
                .collect();
            assert!(
                name == "main" || name.starts_with("bsl_"),
                "unexpected external symbol @{name} in main.ll line: {line}"
            );
            rest = &rest[pos + 1..];
        }
    }
    for forbidden in [
        "#include", "printf", "puts", "malloc", "stdout", "stderr", "libc", "__cxa",
    ] {
        assert!(!main_ir.contains(forbidden), "main.ll contains {forbidden}");
    }
}

#[test]
fn main_ir_is_deterministic_and_target_aware() {
    let (program, modules) = compile_single(
        "Перем Значение;\n\
         Функция Ф()\n\
             Возврат 1;\n\
         КонецФункции",
    );
    let first = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let second = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.main_ir, second.main_ir);
    assert!(first.main_ir.contains("x86_64-pc-windows-msvc"));
    assert!(!first.main_ir.contains("x86_64-unknown-linux-gnu"));

    let linux = emit_program_core(&program, &modules, AotTarget::LinuxX64Gnu).unwrap();
    assert!(linux.main_ir.contains("x86_64-unknown-linux-gnu"));
    assert!(!linux.main_ir.contains("x86_64-pc-windows-msvc"));
    assert_ne!(first.main_ir, linux.main_ir);
    assert_ne!(first.modules[0].ir, linux.modules[0].ir);
}

#[test]
fn main_ir_registers_entry_function_named_dollar_entry() {
    let module = AirModule {
        name: "main".to_string(),
        module_id: Some(0),
        span: Span::default(),
        globals: Vec::new(),
        functions: vec![simple_function(0, "Другая"), simple_function(1, "$entry")],
    };
    let emitted = emit_handcrafted(module, AotTarget::WindowsX64Msvc).expect("emit entry test");
    assert_eq!(
        emitted.modules[0].entry_symbol.as_deref(),
        Some("bsl_fn_m0_f1")
    );
    let register = "call i32 @bsl_rt_register_module(ptr %rt, i32 0, i32 0, ptr @bsl_fn_m0_f1)";
    assert!(emitted.main_ir.contains(register), "{}", emitted.main_ir);
    assert!(!emitted.main_ir.contains("@bsl_fn_m0_f0"));
    assert!(emitted
        .main_ir
        .contains("declare i32 @bsl_fn_m0_f1(ptr, ptr, i32, ptr)"));
}

#[test]
fn main_ir_rejects_multi_function_module_without_entry() {
    let module = AirModule {
        name: "main".to_string(),
        module_id: Some(0),
        span: Span::default(),
        globals: Vec::new(),
        functions: vec![simple_function(0, "Первая"), simple_function(1, "Вторая")],
    };
    let error = emit_handcrafted(module, AotTarget::WindowsX64Msvc)
        .expect_err("multi-function module without $entry must be rejected");
    assert!(
        matches!(&error, LlvmError::InvalidProgram(message)
            if message.contains("$entry") && message.contains("main")),
        "{error:?}"
    );

    // Single-function handcrafted modules retain the sole-function fallback.
    let single = AirModule {
        name: "main".to_string(),
        module_id: Some(0),
        span: Span::default(),
        globals: Vec::new(),
        functions: vec![simple_function(0, "Одна")],
    };
    let emitted = emit_handcrafted(single, AotTarget::WindowsX64Msvc)
        .expect("single-function module fallback");
    assert_eq!(emitted.modules[0].entry_symbol, None);
    assert!(emitted
        .main_ir
        .contains("call i32 @bsl_rt_register_module(ptr %rt, i32 0, i32 0, ptr @bsl_fn_m0_f0)"));
}

#[test]
fn main_ir_handles_empty_program() {
    let program = LinkedProgram {
        modules: Vec::new(),
        exports: Vec::new(),
        diagnostics: Vec::new(),
    };
    let emitted = emit_program_core(&program, &[], AotTarget::WindowsX64Msvc)
        .expect("emit empty program main");
    assert!(emitted
        .main_ir
        .contains("%rt = call ptr @bsl_rt_new(i32 0)"));
    assert!(!emitted
        .main_ir
        .contains("call i32 @bsl_rt_register_module("));
    assert!(!emitted.main_ir.contains("call i32 @bsl_ensure_module("));
    assert!(emitted
        .main_ir
        .contains("call void @bsl_rt_flush_output(ptr %rt)"));
}

// ---------------------------------------------------------------------------
// Strict export resolution (Task 3 minor fix)
// ---------------------------------------------------------------------------

#[test]
fn bogus_export_ids_are_rejected_without_name_fallback() {
    let (program, modules) = compile_two_modules(
        "strict_exports",
        "#Использовать lib\n\
         Функция Основная()\n\
             А = lib.Значение;\n\
             Б = lib.Сложить(1, 2);\n\
             Возврат А;\n\
         КонецФункции",
        "Перем Значение Экспорт;\n\
         Перем Скрытое;\n\
         Функция Сложить(А, Б) Экспорт\n\
             Возврат А + Б;\n\
         КонецФункции\n\
         Функция Скрытая()\n\
             Возврат 1;\n\
         КонецФункции",
    );
    let main_id = module_id_by_name(&program, "main") as usize;

    let mutate = |modules: &[AirModule], edit: &dyn Fn(&mut AirInstr) -> bool| {
        let mut mutated = modules.to_vec();
        let mut edited = false;
        for function in &mut mutated[main_id].functions {
            for block in &mut function.blocks {
                for op in &mut block.ops {
                    if edit(&mut op.instr) {
                        edited = true;
                    }
                }
            }
        }
        assert!(edited, "expected instruction to mutate");
        mutated
    };

    // Imported call with a bogus export id must fail even when the name
    // matches an exported function (and also when it names a non-exported one).
    for name in ["Сложить", "Скрытая"] {
        let mutated = mutate(&modules, &|instr| match instr {
            AirInstr::Call {
                target:
                    AirCallTarget::Imported {
                        export,
                        name: target_name,
                        ..
                    },
                ..
            } => {
                *export = ExportId(999);
                *target_name = name.to_string();
                true
            }
            _ => false,
        });
        let error = emit_program_core(&program, &mutated, AotTarget::WindowsX64Msvc).unwrap_err();
        match &error {
            LlvmError::InvalidProgram(message) => {
                assert!(message.contains("export"), "{message}");
                assert!(message.contains("999"), "{message}");
                assert!(message.contains(name), "{message}");
            }
            other => panic!("expected InvalidProgram, got {other:?}"),
        }
        assert_eq!(
            error,
            emit_program_core(&program, &mutated, AotTarget::WindowsX64Msvc).unwrap_err()
        );
    }

    // Imported var with a bogus export id must fail even though the name
    // matches an exported global.
    let mutated = mutate(&modules, &|instr| match instr {
        AirInstr::ImportedVar { export, name, .. } => {
            *export = ExportId(999);
            *name = "Значение".to_string();
            true
        }
        _ => false,
    });
    let error = emit_program_core(&program, &mutated, AotTarget::WindowsX64Msvc).unwrap_err();
    assert!(
        matches!(&error, LlvmError::InvalidProgram(message)
            if message.contains("export") && message.contains("999") && message.contains("Значение")),
        "{error:?}"
    );

    // The unmodified program still resolves and emits.
    let emitted = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    assert!(emitted.modules[main_id]
        .ir
        .contains("@bsl_ensure_module(ptr %rt, i32"));
}

// ---------------------------------------------------------------------------
// Clang syntax/object compilation
// ---------------------------------------------------------------------------

#[test]
fn clang_compiles_advanced_ops_main_and_real_programs() {
    let Some(clang) = find_clang() else {
        eprintln!("skipping clang syntax test: clang not found");
        return;
    };

    let host = AotTarget::host();
    let mut cases: Vec<(&str, LlvmProgram)> = Vec::new();

    // Handcrafted module covering every advanced helper plus generated main.
    cases.push((
        "handcrafted_advanced",
        emit_handcrafted(advanced_module(), host).expect("emit advanced"),
    ));

    // Real BSL source: by-value params, New, member/index get/set, dynamic
    // call, foreach iterator and global property.
    let (program, modules) = compile_single(
        "Процедура П(О, Знач П = 1)\n\
             М = Новый Массив(1, 2);\n\
             А = М[0];\n\
             М[1] = А;\n\
             Б = О.Поле;\n\
             О.Поле = Б;\n\
             В = М.Метод(1);\n\
             Для Каждого Эл Из М Цикл\n\
                 А = А + Эл;\n\
             КонецЦикла;\n\
             Г = СтатусСообщения;\n\
         КонецПроцедуры\n\
         Функция Ф(Знач Значение = 2)\n\
             Возврат Значение + 1;\n\
         КонецФункции",
    );
    let advanced_real = emit_program_core(&program, &modules, host).unwrap();
    let ir = &advanced_real.modules[0].ir;
    assert!(ir.contains("bsl.bind.0.refget"));
    assert!(ir.contains("bsl.bind.1.refget"));
    cases.push(("advanced_real", advanced_real));

    // Try/Raise/Catch/rethrow and Option defaults.
    let (program, modules) = compile_single(
        "Функция Ф(Знач А = 1)\n\
             Попытка\n\
                 Если А > 0 Тогда\n\
                     ВызватьИсключение \"бум\";\n\
                 КонецЕсли;\n\
             Исключение\n\
                 Б = ОписаниеОшибки();\n\
                 ВызватьИсключение;\n\
             КонецПопытки;\n\
             Возврат А;\n\
         КонецФункции",
    );
    cases.push((
        "exceptions",
        emit_program_core(&program, &modules, host).unwrap(),
    ));

    // Multi-module imports with main.ll entry registration.
    let (program, modules) = compile_two_modules(
        "clang_imports_main",
        "#Использовать lib\n\
         Функция Основная()\n\
             А = lib.Значение;\n\
             Б = lib.Сложить(1, 2);\n\
             Возврат А + Б;\n\
         КонецФункции",
        "Перем Значение Экспорт;\n\
         Функция Сложить(А, Б) Экспорт\n\
             Возврат А + Б;\n\
         КонецФункции",
    );
    cases.push((
        "imports_main",
        emit_program_core(&program, &modules, host).unwrap(),
    ));

    // Empty program main.ll compiles standalone.
    let program = LinkedProgram {
        modules: Vec::new(),
        exports: Vec::new(),
        diagnostics: Vec::new(),
    };
    cases.push((
        "empty_main",
        emit_program_core(&program, &[], host).unwrap(),
    ));

    let mut dir: PathBuf = std::env::temp_dir();
    dir.push(format!("bslc_m4a_task4_clang_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut failures = Vec::new();
    for (case, program) in &cases {
        let mut files: Vec<(String, &str)> = Vec::new();
        for module in &program.modules {
            files.push((module.file.clone(), module.ir.as_str()));
        }
        files.push(("main.ll".to_string(), program.main_ir.as_str()));
        for (file_name, text) in files {
            let ll = dir.join(format!("{case}_{file_name}"));
            let obj = ll.with_extension("o");
            fs::write(&ll, text).unwrap();
            let output = Command::new(&clang)
                .arg("-c")
                .arg(&ll)
                .arg("-o")
                .arg(&obj)
                .output()
                .unwrap_or_else(|error| panic!("failed to run clang: {error}"));
            if !output.status.success() {
                failures.push(format!(
                    "case {case} file {} failed:\nstdout: {}\nstderr: {}\n--- IR ---\n{}",
                    ll.display(),
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr),
                    text
                ));
            }
        }
    }
    if failures.is_empty() {
        let _ = fs::remove_dir_all(&dir);
    } else {
        panic!(
            "clang rejected emitted IR (artifacts kept in {}):\n{}",
            dir.display(),
            failures.join("\n\n")
        );
    }
}
