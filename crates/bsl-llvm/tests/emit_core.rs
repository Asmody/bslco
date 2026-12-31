use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use bsl_abi::{AbiType, HELPERS};
use bsl_frontend::ModuleLoader;
use bsl_ir::{
    lower_module, lower_program, AirBlock, AirCallTarget, AirConst, AirFunction, AirGlobal,
    AirInstr, AirModule, AirNewType, AirOp, AirSlot, AirTerminator, SlotRef,
};
use bsl_llvm::{
    emit_program_core, emit_program_core_with_script_path,
    emit_program_core_with_script_path_and_sources, emit_test_program_core,
    emit_test_program_core_with_sources, find_clang, AotTarget, LlvmError, LlvmProgram,
};
use bsl_semantics::{
    bind_graph, bind_module, ContextRegistry, ExportId, ExportInfo, ExportKind, GlobalFunctionId,
    HirModule, LinkedProgram, ModuleExports, ParamInfo, TypeId,
};
use bsl_stdlib::VM_ONLY_GLOBALS;
use bsl_syntax::{parse_module, BinaryOp, SourceId, SourceText, Span, UnaryOp};

fn test_registry() -> ContextRegistry {
    let mut registry = ContextRegistry::new();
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
    register("Строка", 1, 0);
    register("ОписаниеОшибки", 0, 0);
    register("ИнформацияОбОшибке", 0, 0);
    register("ТекущийСценарий", 0, 0);
    registry
}

fn test_exports(module: &HirModule) -> ModuleExports {
    let mut exports = Vec::new();
    for var in &module.vars {
        if !var.export {
            continue;
        }
        let id = ExportId(exports.len() as u32);
        exports.push(ExportInfo {
            id,
            module: 0,
            name: var.name.clone(),
            kind: ExportKind::Var,
            params: Vec::new(),
            target_symbol: Some(var.symbol),
        });
    }
    for method in &module.methods {
        if !method.export {
            continue;
        }
        let id = ExportId(exports.len() as u32);
        let params = method
            .params
            .iter()
            .map(|param| ParamInfo {
                name: param.name.clone(),
                by_value: param.by_value,
                optional: param.default.is_some(),
                variadic: false,
            })
            .collect();
        exports.push(ExportInfo {
            id,
            module: 0,
            name: method.name.clone(),
            kind: ExportKind::Method,
            params,
            target_symbol: Some(method.symbol),
        });
    }
    ModuleExports {
        module: 0,
        name: "main".to_string(),
        exports,
    }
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
    let exports = test_exports(&bound.module);
    let program = LinkedProgram {
        modules: vec![bound.module],
        exports: vec![exports],
        class_symbols: Vec::new(),
        class_only_modules: Vec::new(),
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
    dir.push(format!("bslco_m4a_task3_{}_{}", name, std::process::id()));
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

fn emit(source: &str) -> LlvmProgram {
    let (program, modules) = compile_single(source);
    emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).expect("emit core")
}

fn emit_with_target(source: &str, target: AotTarget) -> LlvmProgram {
    let (program, modules) = compile_single(source);
    emit_program_core(&program, &modules, target).expect("emit core")
}

fn module_by_name<'a>(program: &'a LlvmProgram, name: &str) -> &'a bsl_llvm::LlvmModule {
    program
        .modules
        .iter()
        .find(|module| module.name == name)
        .unwrap_or_else(|| panic!("module {name} not found"))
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
        if !line.starts_with(' ') && line.ends_with(':') {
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

fn extract_slot_gep_indices(ir: &str) -> Vec<usize> {
    let prefix = "getelementptr inbounds %bsl.Value, ptr %slots, i64 ";
    let mut indices = Vec::new();
    for line in ir.lines() {
        if let Some(pos) = line.find(prefix) {
            let rest = &line[pos + prefix.len()..];
            let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
            if let Ok(index) = digits.parse::<usize>() {
                indices.push(index);
            }
        }
    }
    indices
}

fn extract_helper_slot_indices(ir: &str, helper: &str) -> Vec<u32> {
    let prefix = format!("@{helper}(ptr %rt, ptr %slots, i32 ");
    let mut indices = Vec::new();
    for line in ir.lines() {
        if let Some(pos) = line.find(&prefix) {
            let rest = &line[pos + prefix.len()..];
            let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
            if let Ok(index) = digits.parse::<u32>() {
                indices.push(index);
            }
        }
    }
    indices
}

fn abi_llvm_type(ty: AbiType) -> &'static str {
    match ty {
        AbiType::Void => "void",
        AbiType::Status | AbiType::U32 => "i32",
        AbiType::PtrMutRt
        | AbiType::PtrConstValue
        | AbiType::PtrMutValue
        | AbiType::PtrConstU8
        | AbiType::PtrMutI32
        | AbiType::PtrConstFrameDesc
        | AbiType::PtrConstNativeExport
        | AbiType::NativeEntry => "ptr",
    }
}

fn module_with_instr(instr: AirInstr, value_count: u32) -> AirModule {
    AirModule {
        name: "main".to_string(),
        module_id: Some(0),
        span: Span::default(),
        globals: Vec::new(),
        functions: vec![AirFunction {
            id: 0,
            name: "Ф".to_string(),
            symbol: None,
            annotations: Vec::new(),
            is_function: false,
            params: Vec::new(),
            slots: Vec::new(),
            value_count,
            entry: 0,
            blocks: vec![AirBlock {
                id: 0,
                handler: false,
                ops: vec![AirOp {
                    instr,
                    unwind: None,
                    span: Span::default(),
                }],
                terminator: AirTerminator::Return { value: None },
                span: Span::default(),
            }],
            span: Span::default(),
        }],
    }
}

fn emit_handcrafted(module: AirModule) -> Result<LlvmProgram, LlvmError> {
    let program = linked_program_only("Перем Значение;");
    emit_program_core(&program, &[module], AotTarget::WindowsX64Msvc)
}

// ---------------------------------------------------------------------------
// Snapshot tests
// ---------------------------------------------------------------------------

#[test]
fn snapshot_empty_module_windows() {
    let program = emit("Перем Значение;");
    assert_eq!(program.modules.len(), 1);
    let module = &program.modules[0];
    assert_eq!(module.module_id, 0);
    assert_eq!(module.name, "main");
    assert_eq!(module.file, "module_0_main.ll");
    assert_eq!(module.global_count, 1);
    assert_eq!(module.entry_symbol.as_deref(), Some("bsl_fn_m0_f0"));
    assert_eq!(
        module.ir,
        include_str!("snapshots/empty_module_windows.ll").replace("\r\n", "\n")
    );
}

#[test]
fn snapshot_core_function_windows() {
    let program = emit(
        "Перем Счетчик;\n\
         Функция Ф(А, Б = 2)\n\
             Счетчик = А + Б;\n\
             Возврат Счетчик;\n\
         КонецФункции",
    );
    let ir = &program.modules[0].ir;
    let function = extract_function(ir, "bsl_fn_m0_f1");
    assert_eq!(
        function,
        include_str!("snapshots/core_function_windows.ll").replace("\r\n", "\n")
    );
}

// ---------------------------------------------------------------------------
// Determinism, target and metadata invariants
// ---------------------------------------------------------------------------

#[test]
fn emission_is_deterministic_and_target_aware() {
    let source = "Перем Г;\n\
                  Процедура П(Знач А)\n\
                      Г = А;\n\
                  КонецПроцедуры";
    let (linked, modules) = compile_single(source);
    let first = emit_program_core(&linked, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let second = emit_program_core(&linked, &modules, AotTarget::WindowsX64Msvc).unwrap();
    assert_eq!(first, second);

    let linux = emit_program_core(&linked, &modules, AotTarget::LinuxX64Gnu).unwrap();
    assert_eq!(first.target, AotTarget::WindowsX64Msvc);
    assert_eq!(linux.target, AotTarget::LinuxX64Gnu);
    assert_eq!(first.modules[0].file, linux.modules[0].file);
    assert_eq!(first.modules[0].name, linux.modules[0].name);
    assert_ne!(first.modules[0].ir, linux.modules[0].ir);
    assert!(first.modules[0]
        .ir
        .contains("target triple = \"x86_64-pc-windows-msvc\""));
    assert!(linux.modules[0]
        .ir
        .contains("target triple = \"x86_64-unknown-linux-gnu\""));
    assert!(!first.modules[0].ir.contains("C:\\"));
    assert!(!first.modules[0].ir.contains("C:/"));
    assert!(!first.modules[0].ir.contains("main.os"));
    assert!(!linux.modules[0].ir.contains("main.os"));

    assert_eq!(AotTarget::WindowsX64Msvc.triple(), "x86_64-pc-windows-msvc");
    assert_eq!(AotTarget::LinuxX64Gnu.triple(), "x86_64-unknown-linux-gnu");
    #[cfg(windows)]
    assert_eq!(AotTarget::host(), AotTarget::WindowsX64Msvc);
    #[cfg(target_os = "linux")]
    assert_eq!(AotTarget::host(), AotTarget::LinuxX64Gnu);
}

#[test]
fn helper_declarations_match_abi_manifest() {
    let program = emit("Перем Значение;");
    let ir = &program.modules[0].ir;
    let expected: Vec<String> = HELPERS
        .iter()
        .map(|spec| {
            let params: Vec<&str> = spec
                .params
                .iter()
                .map(|param| abi_llvm_type(param.ty))
                .collect();
            format!(
                "declare {} @{}({})",
                abi_llvm_type(spec.ret),
                spec.name,
                params.join(", ")
            )
        })
        .collect();
    let actual: Vec<&str> = ir
        .lines()
        .filter(|line| line.starts_with("declare "))
        .collect();
    let expected_refs: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_eq!(actual, expected_refs);
    assert_eq!(actual.len(), 47);
    assert!(ir.contains("%bsl.Value = type { i8, [7 x i8], i64 }"));
    assert!(ir.contains("%bsl.FrameDesc = type { i32, i32 }"));
    assert!(!ir.contains("ptr addrspace"));
    assert!(!ir.contains("*%bsl.Value"));
}

#[test]
fn function_symbols_and_metadata_for_program() {
    let (program, modules) = compile_two_modules(
        "symbols",
        "#Использовать lib\n\
         Функция Основная()\n\
             Возврат lib.Сложить(1, 2);\n\
         КонецФункции",
        "Функция Сложить(А, Б) Экспорт\n\
             Возврат А + Б;\n\
         КонецФункции",
    );
    let emitted = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let main_id = module_id_by_name(&program, "main");
    let lib_id = module_id_by_name(&program, "lib");

    let mut all_symbols = BTreeSet::new();
    for (mid, air) in modules.iter().enumerate() {
        let mid = mid as u32;
        let meta = emitted
            .modules
            .iter()
            .find(|module| module.module_id == mid)
            .unwrap();
        assert_eq!(meta.name, air.name);
        assert_eq!(meta.global_count, air.globals.len());
        assert_eq!(
            meta.entry_symbol.as_deref(),
            Some(format!("bsl_fn_m{mid}_f0").as_str())
        );
        assert!(meta.file.starts_with(&format!("module_{mid}_")));
        assert!(meta.file.ends_with(".ll"));
        for function in &air.functions {
            let symbol = format!("bsl_fn_m{mid}_f{}", function.id);
            assert!(all_symbols.insert(symbol.clone()), "duplicate {symbol}");
            assert!(
                meta.ir.contains(&format!(
                    "define dso_local i32 @{symbol}(ptr %rt, ptr %args, i32 %argc, ptr %out)"
                )),
                "missing definition {symbol} in:\n{}",
                meta.ir
            );
            let symbol_meta = emitted
                .symbols
                .iter()
                .find(|item| item.symbol == symbol)
                .unwrap_or_else(|| panic!("missing metadata {symbol}"));
            assert_eq!(symbol_meta.module_id, mid);
            assert_eq!(symbol_meta.func_id, function.id);
            assert_eq!(symbol_meta.air_name, function.name);
            assert_eq!(symbol_meta.is_entry, function.name == "$entry");
        }
    }
    assert_eq!(emitted.symbols.len(), all_symbols.len());
    let main_meta = module_by_name(&emitted, "main");
    let lib_meta = module_by_name(&emitted, "lib");
    let lib_function = modules[lib_id as usize]
        .functions
        .iter()
        .find(|function| function.name == "Сложить")
        .unwrap();
    assert!(main_meta.ir.contains(&format!(
        "call i32 @bsl_fn_m{lib_id}_f{}(ptr %rt",
        lib_function.id
    )));
    assert!(lib_meta.ir.contains(&format!(
        "define dso_local i32 @bsl_fn_m{lib_id}_f{}(ptr %rt, ptr %args, i32 %argc, ptr %out)",
        lib_function.id
    )));
    assert_eq!(main_id, module_id_by_name(&program, "main"));
}

// ---------------------------------------------------------------------------
// Frames, slots, raw SSA temporaries and zero-slot functions
// ---------------------------------------------------------------------------

#[test]
fn frame_layout_slot_access_and_zero_slot_function() {
    let source = "Перем Глоб;\n\
                  Функция Ф(А, Б)\n\
                      Л = А + Б;\n\
                      Глоб = Л;\n\
                      Л = Глоб;\n\
                      Возврат Л;\n\
                  КонецФункции";
    let (linked, modules) = compile_single(source);
    let emitted = emit_program_core(&linked, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let ir = &emitted.modules[0].ir;
    let air_function = modules[0]
        .functions
        .iter()
        .find(|function| function.name == "Ф")
        .unwrap();
    let fid = air_function.id;
    let local_slots = air_function.slots.len();
    let total_slots = local_slots + air_function.value_count as usize;
    let alloc_slots = total_slots.max(1);
    let function_ir = extract_function(ir, &format!("bsl_fn_m0_f{fid}"));

    assert!(function_ir.contains(&format!(
        "%slots = alloca [{alloc_slots} x %bsl.Value], align 8"
    )));
    assert!(ir.contains(&format!(
        "@bsl.frame.m0.f{fid} = private unnamed_addr constant %bsl.FrameDesc {{ i32 {total_slots}, i32 0 }}, align 4"
    )));
    // Every function registers a GC shadow frame (leaves can still take the
    // Ref-alias slow paths, and the runtime depth limit counts every call);
    // exit paths emit safepoints so leaf allocations stay visible to GC.
    assert!(function_ir.contains("@bsl_frame_push"));
    assert!(function_ir.contains("@bsl_frame_pop"));
    assert!(function_ir.contains("@bsl_safepoint"));

    let entry = &function_ir[..function_ir
        .find("%argc.too_many")
        .expect("prologue arity check")];
    let init_stores = entry
        .lines()
        .filter(|line| {
            line.contains("store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp")
        })
        .count();
    assert_eq!(init_stores, alloc_slots);

    assert!(function_ir.contains("call i32 @bsl_local_get(ptr %rt, ptr %slots, i32 "));
    assert!(function_ir.contains("call i32 @bsl_local_set(ptr %rt, ptr %slots, i32 "));
    assert!(function_ir.contains("call i32 @bsl_global_get(ptr %rt, i32 0, i32 0, ptr "));
    assert!(function_ir.contains("call i32 @bsl_global_set(ptr %rt, i32 0, i32 0, ptr "));

    let get_indices = extract_helper_slot_indices(&function_ir, "bsl_local_get");
    let set_indices = extract_helper_slot_indices(&function_ir, "bsl_local_set");
    assert!(!get_indices.is_empty());
    assert!(!set_indices.is_empty());
    for index in get_indices.iter().chain(set_indices.iter()) {
        assert!(
            (*index as usize) < local_slots,
            "named-local helper accessed non-local slot {index}"
        );
    }
    let gep_indices = extract_slot_gep_indices(&function_ir);
    assert!(gep_indices.iter().all(|index| *index < total_slots));
    assert!(
        gep_indices.iter().any(|index| *index >= local_slots),
        "expected raw SSA temporary accesses, got {gep_indices:?}"
    );
    assert!(function_ir.contains("load %bsl.Value, ptr "));

    // Zero-slot entry function: max(1, 0) alloca, FrameDesc slot_count 0,
    // one Undefined initialization store, and pop on every exit path.
    let entry_ir = extract_function(ir, "bsl_fn_m0_f0");
    assert!(entry_ir.contains("%slots = alloca [1 x %bsl.Value], align 8"));
    assert!(ir.contains(
        "@bsl.frame.m0.f0 = private unnamed_addr constant %bsl.FrameDesc { i32 0, i32 0 }, align 4"
    ));
    let entry_init = entry_ir
        .lines()
        .filter(|line| {
            line.contains("store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp")
        })
        .count();
    assert_eq!(entry_init, 1);
    let pop_count = entry_ir
        .matches("call void @bsl_frame_pop(ptr %rt)")
        .count();
    assert_eq!(pop_count, 3);

    let ok_ret = block_lines(&entry_ir, "bsl.exit.ok.ret");
    assert!(ok_ret.contains(&"  call void @bsl_frame_pop(ptr %rt)"));
    assert!(ok_ret.contains(&"  ret i32 0"));
    let bsl_exit = block_lines(&entry_ir, "bsl.exit.bsl");
    assert!(bsl_exit
        .iter()
        .any(|line| line.contains("call void @bsl_safepoint(ptr %rt)")));
    assert!(bsl_exit.contains(&"  call void @bsl_frame_pop(ptr %rt)"));
    assert!(bsl_exit.contains(&"  ret i32 1"));
    let internal_exit = block_lines(&entry_ir, "bsl.exit.internal");
    assert!(internal_exit.contains(&"  call void @bsl_frame_pop(ptr %rt)"));
    assert!(internal_exit.contains(&"  ret i32 2"));
}

// ---------------------------------------------------------------------------
// Constants, operators and flags
// ---------------------------------------------------------------------------

#[test]
fn constants_and_operator_helpers() {
    let program = emit(
        "Функция Ф()\n\
             А = 1.5 + 2 * 3;\n\
             Б = -А;\n\
             В = Не А;\n\
             Г = (А = Б) И (Б <> В);\n\
             Д = Неопределено;\n\
             Е = Null;\n\
             Ж = \"привет\";\n\
             З = '20240101';\n\
             Возврат Ж;\n\
         КонецФункции",
    );
    let ir = &program.modules[0].ir;
    let function = extract_function(ir, "bsl_fn_m0_f1");

    assert!(function.contains("call i32 @bsl_const_number("));
    assert!(function.contains("call i32 @bsl_const_string("));
    assert!(function.contains("call i32 @bsl_const_date("));
    assert!(function.contains("call i32 @bsl_binary("));
    assert!(function.contains("call i32 @bsl_unary("));
    assert!(function.contains("call i32 @bsl_to_bool("));
    assert!(function.contains("call i32 @bsl_condition("));

    assert!(function.contains("store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr "));
    assert!(function.contains("store %bsl.Value { i8 1, [7 x i8] zeroinitializer, i64 0 }, ptr "));
    assert!(
        function.contains("insertvalue %bsl.Value { i8 2, [7 x i8] zeroinitializer, i64 0 }, i64 ")
    );
    assert!(function.contains("zext i32 "));
    assert!(function.contains("to i64"));

    let raw = "\"привет\"";
    let expected_global = format!(
        "private unnamed_addr constant [{} x i8] c\"{}\\00\", align 1",
        raw.len() + 1,
        llvm_escape(raw.as_bytes())
    );
    assert!(
        ir.contains(&expected_global),
        "missing escaped string global {expected_global}\n{ir}"
    );
    let date_raw = "'20240101'";
    let expected_date = format!(
        "private unnamed_addr constant [{} x i8] c\"{}\\00\", align 1",
        date_raw.len() + 1,
        llvm_escape(date_raw.as_bytes())
    );
    assert!(ir.contains(&expected_date), "missing date literal global");
}

#[test]
fn omitted_constant_uses_direct_tag_10() {
    let program = emit(
        "Функция Ф(А = 1, Б = 2)\n\
             Возврат А + Б;\n\
         КонецФункции\n\
         Функция Г()\n\
             Возврат Ф(, 5);\n\
         КонецФункции",
    );
    let ir = &program.modules[0].ir;
    let caller = extract_function(ir, "bsl_fn_m0_f2");
    assert!(caller.contains("store %bsl.Value { i8 10, [7 x i8] zeroinitializer, i64 0 }, ptr "));
    assert!(caller.contains("@bsl_fn_m0_f1(ptr %rt, ptr %bsl.args,"));
}

#[test]
fn all_unary_and_binary_operation_discriminants_are_emitted() {
    let unary_ops = [UnaryOp::Plus, UnaryOp::Minus, UnaryOp::Not];
    let binary_ops = [
        BinaryOp::Add,
        BinaryOp::Sub,
        BinaryOp::Mul,
        BinaryOp::Div,
        BinaryOp::Mod,
        BinaryOp::Eq,
        BinaryOp::NotEq,
        BinaryOp::Lt,
        BinaryOp::Le,
        BinaryOp::Gt,
        BinaryOp::Ge,
        BinaryOp::And,
        BinaryOp::Or,
    ];
    let mut ops = Vec::new();
    for op in unary_ops {
        ops.push(AirOp {
            instr: AirInstr::Unary {
                dest: 1,
                op,
                operand: 0,
            },
            unwind: None,
            span: Span::default(),
        });
    }
    for op in binary_ops {
        ops.push(AirOp {
            instr: AirInstr::Binary {
                dest: 2,
                op,
                left: 0,
                right: 1,
            },
            unwind: None,
            span: Span::default(),
        });
    }
    let module = AirModule {
        name: "main".to_string(),
        module_id: Some(0),
        span: Span::default(),
        globals: Vec::new(),
        functions: vec![AirFunction {
            id: 0,
            name: "Ф".to_string(),
            symbol: None,
            annotations: Vec::new(),
            is_function: false,
            params: Vec::new(),
            slots: Vec::new(),
            value_count: 3,
            entry: 0,
            blocks: vec![AirBlock {
                id: 0,
                handler: false,
                ops,
                terminator: AirTerminator::Return { value: None },
                span: Span::default(),
            }],
            span: Span::default(),
        }],
    };
    let emitted = emit_handcrafted(module).expect("emit op discriminants");
    let ir = &emitted.modules[0].ir;
    for code in 0..=2 {
        assert!(
            ir.contains(&format!("call i32 @bsl_unary(ptr %rt, i32 {code}, ptr ")),
            "missing unary op {code}\n{ir}"
        );
    }
    for code in 0..=12 {
        assert!(
            ir.contains(&format!("call i32 @bsl_binary(ptr %rt, i32 {code}, ptr ")),
            "missing binary op {code}\n{ir}"
        );
    }
}

// ---------------------------------------------------------------------------
// Prologue parameter binding
// ---------------------------------------------------------------------------

#[test]
fn prologue_param_binding_paths() {
    let source = "Функция Ф(А, Знач Б = 2)\n\
                      Возврат А + Б;\n\
                  КонецФункции";
    let (linked, modules) = compile_single(source);
    let function = modules[0]
        .functions
        .iter()
        .find(|function| function.name == "Ф")
        .unwrap();
    assert_eq!(function.id, 1);
    assert_eq!(function.params.len(), 2);
    assert!(!function.params[0].by_value);
    assert!(!function.params[0].optional);
    assert!(function.params[0].default_thunk.is_none());
    assert!(function.params[1].by_value);
    assert!(function.params[1].optional);
    let thunk_id = function.params[1].default_thunk.expect("default thunk");
    assert!(function.symbol.is_some());

    let emitted = emit_program_core(&linked, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let ir = &emitted.modules[0].ir;
    let function_ir = extract_function(ir, "bsl_fn_m0_f1");

    let push_pos = function_ir.find("call i32 @bsl_frame_push").unwrap();
    let arity_pos = function_ir
        .find("%argc.too_many = icmp ugt i32 %argc, 2")
        .unwrap();
    assert!(push_pos < arity_pos);

    let too_many_block = block_lines(&function_ir, "bsl.bind.too_many");
    assert!(too_many_block.iter().any(
        |line| line.contains("call i32 @bsl_raise_message(ptr %rt") && line.contains("i32 69")
    ));
    assert!(too_many_block
        .iter()
        .any(|line| line.contains("switch i32") && line.contains("i32 1, label %bsl.exit.bsl")));
    assert!(!too_many_block
        .iter()
        .any(|line| line.contains("label %air.b")));

    let missing_required = block_lines(&function_ir, "bsl.bind.0.missing");
    assert!(missing_required.iter().any(|line| line
        .contains("call i32 @bsl_raise_message(ptr %rt")
        && line.contains("i32 68")));
    assert!(!missing_required
        .iter()
        .any(|line| line.contains("label %air.b")));

    let omitted_required = block_lines(&function_ir, "bsl.bind.0.omitted");
    assert!(omitted_required.iter().any(|line| {
        line.contains("store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr ")
    }));
    assert!(omitted_required
        .iter()
        .any(|line| line.contains("br label %bsl.bind.1")));

    let omitted_optional = block_lines(&function_ir, "bsl.bind.1.omitted");
    assert!(omitted_optional
        .iter()
        .any(|line| line.contains("br label %bsl.bind.1.default")));

    let missing_optional = block_lines(&function_ir, "bsl.bind.1.missing");
    assert!(missing_optional
        .iter()
        .any(|line| line.contains("br label %bsl.bind.1.default")));

    let default_block = block_lines(&function_ir, "bsl.bind.1.default");
    assert!(default_block.iter().any(|line| {
        line.contains(&format!(
            "call i32 @bsl_fn_m0_f{thunk_id}(ptr %rt, ptr null, i32 0, ptr "
        ))
    }));

    let refget_block = block_lines(&function_ir, "bsl.bind.1.refget");
    assert!(refget_block
        .iter()
        .any(|line| line.contains("call i32 @bsl_ref_get(ptr %rt, ptr ")));
    assert!(!function_ir.contains("bsl.bind.0.refget"));

    let presented_zero = block_lines(&function_ir, "bsl.bind.0.present");
    assert!(presented_zero
        .iter()
        .any(|line| line.contains("icmp eq i8 ")));
    let presented_one = block_lines(&function_ir, "bsl.bind.1.present");
    assert!(presented_one
        .iter()
        .any(|line| line.contains("icmp eq i8 ")));
    let tag_checks = function_ir
        .lines()
        .filter(|line| line.contains("icmp eq i8 ") && line.ends_with(", 10"))
        .count();
    assert_eq!(tag_checks, 2);

    // Prologue binds named slots directly; named-slot helpers appear only in body.
    let body_start = function_ir.find("air.b0:").expect("entry block");
    let prologue = &function_ir[..body_start];
    assert!(!prologue.contains("@bsl_local_get"));
    assert!(!prologue.contains("@bsl_local_set"));
    assert!(!prologue.contains("%bsl.flag"));
}

// ---------------------------------------------------------------------------
// References, RefMake* and This
// ---------------------------------------------------------------------------

#[test]
fn ref_ops_and_this_are_emitted() {
    let module = AirModule {
        name: "main".to_string(),
        module_id: Some(0),
        span: Span::default(),
        globals: vec![AirGlobal {
            name: "Г".to_string(),
            symbol: 0,
            annotations: Vec::new(),
            export: false,
            span: Span::default(),
        }],
        functions: vec![AirFunction {
            id: 0,
            name: "Ф".to_string(),
            symbol: None,
            annotations: Vec::new(),
            is_function: false,
            params: Vec::new(),
            slots: vec![AirSlot {
                name: "Л".to_string(),
            }],
            value_count: 7,
            entry: 0,
            blocks: vec![AirBlock {
                id: 0,
                handler: false,
                ops: vec![
                    AirOp {
                        instr: AirInstr::Const {
                            dest: 0,
                            value: AirConst::Undefined,
                        },
                        unwind: None,
                        span: Span::default(),
                    },
                    AirOp {
                        instr: AirInstr::RefMakeSlot {
                            dest: 1,
                            slot: SlotRef::Local(0),
                        },
                        unwind: None,
                        span: Span::default(),
                    },
                    AirOp {
                        instr: AirInstr::RefMakeSlot {
                            dest: 2,
                            slot: SlotRef::Global(0),
                        },
                        unwind: None,
                        span: Span::default(),
                    },
                    AirOp {
                        instr: AirInstr::RefMakeMember {
                            dest: 3,
                            object: 0,
                            name: "Поле".to_string(),
                        },
                        unwind: None,
                        span: Span::default(),
                    },
                    AirOp {
                        instr: AirInstr::RefMakeIndex {
                            dest: 4,
                            object: 0,
                            index: 0,
                        },
                        unwind: None,
                        span: Span::default(),
                    },
                    AirOp {
                        instr: AirInstr::RefGet {
                            dest: 5,
                            reference: 1,
                        },
                        unwind: None,
                        span: Span::default(),
                    },
                    AirOp {
                        instr: AirInstr::RefSet {
                            reference: 1,
                            value: 0,
                        },
                        unwind: None,
                        span: Span::default(),
                    },
                ],
                terminator: AirTerminator::Return { value: Some(6) },
                span: Span::default(),
            }],
            span: Span::default(),
        }],
    };
    let emitted = emit_handcrafted(module).expect("emit refs");
    let ir = &emitted.modules[0].ir;
    let function = extract_function(ir, "bsl_fn_m0_f0");
    assert!(function.contains("call i32 @bsl_ref_make_local(ptr %rt, ptr %slots, i32 0, ptr "));
    assert!(function.contains("call i32 @bsl_ref_make_global(ptr %rt, i32 0, i32 0, ptr "));
    let member_global = "call i32 @bsl_ref_make_member(ptr %rt, ptr ";
    assert!(function.contains(member_global));
    assert!(function.contains(", i32 8, ptr "));
    let name_global = format!(
        "private unnamed_addr constant [{} x i8] c\"{}\\00\", align 1",
        "Поле".len() + 1,
        llvm_escape("Поле".as_bytes())
    );
    assert!(
        ir.contains(&name_global),
        "missing member name global\n{ir}"
    );
    assert!(function.contains("call i32 @bsl_ref_make_index(ptr %rt, ptr "));
    assert!(function.contains("call i32 @bsl_ref_get(ptr %rt, ptr "));
    assert!(function.contains("call i32 @bsl_ref_set(ptr %rt, ptr "));
    assert!(!function.contains("@bsl_local_get"));
    assert!(!function.contains("@bsl_local_set"));
}

#[test]
fn this_is_rejected_in_static_aot() {
    // ЭтотОбъект/This used to be emitted as `Неопределено` silently; the
    // static build now fails with a clear unsupported-AIR diagnostic.
    let module = module_with_instr(AirInstr::This { dest: 6 }, 7);
    let error = emit_handcrafted(module).unwrap_err();
    match &error {
        LlvmError::Unsupported(message) => {
            assert!(message.contains("unsupported AIR instruction This"));
            assert!(message.contains("ЭтотОбъект"));
        }
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Static, imported, global calls, imported vars
// ---------------------------------------------------------------------------

#[test]
fn static_imported_global_calls_and_imported_vars() {
    let (program, modules) = compile_two_modules(
        "calls",
        "#Использовать lib\n\
         Функция Ноль()\n\
             Возврат 0;\n\
         КонецФункции\n\
         Функция Основная()\n\
             А = lib.Значение;\n\
             Б = lib.Сложить(1, 2);\n\
             В = СтрДлина(\"тест\");\n\
             Г = Ноль();\n\
             Возврат А;\n\
         КонецФункции",
        "Перем Значение Экспорт;\n\
         Функция Сложить(А, Б) Экспорт\n\
             Возврат А + Б;\n\
         КонецФункции",
    );
    let emitted = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let main_id = module_id_by_name(&program, "main");
    let lib_id = module_id_by_name(&program, "lib");
    let main_ir = &module_by_name(&emitted, "main").ir;
    let main_module = &modules[main_id as usize];
    let lib_module = &modules[lib_id as usize];

    let main_fn = main_module
        .functions
        .iter()
        .find(|function| function.name == "Основная")
        .unwrap();
    let zero_fn = main_module
        .functions
        .iter()
        .find(|function| function.name == "Ноль")
        .unwrap();
    let add_fn = lib_module
        .functions
        .iter()
        .find(|function| function.name == "Сложить")
        .unwrap();
    let value_global = lib_module
        .globals
        .iter()
        .position(|global| global.name == "Значение")
        .unwrap();

    let function = extract_function(main_ir, &format!("bsl_fn_m{main_id}_f{}", main_fn.id));
    let ensure_calls: Vec<usize> = function
        .match_indices(&format!(
            "call i32 @bsl_ensure_module(ptr %rt, i32 {lib_id})"
        ))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(ensure_calls.len(), 2, "{function}");
    let global_get = function
        .find(&format!(
            "call i32 @bsl_global_get(ptr %rt, i32 {lib_id}, i32 {value_global}, ptr "
        ))
        .expect("imported var global_get");
    assert!(global_get < ensure_calls[1]);
    let external_declaration = format!(
        "declare i32 @bsl_fn_m{lib_id}_f{}(ptr, ptr, i32, ptr)",
        add_fn.id
    );
    assert!(
        main_ir.contains(&external_declaration),
        "missing external declaration {external_declaration}\n{main_ir}"
    );
    let direct = function
        .find(&format!(
            "call i32 @bsl_fn_m{lib_id}_f{}(ptr %rt, ptr %bsl.args,",
            add_fn.id
        ))
        .expect("imported direct call");
    assert!(
        ensure_calls[1] < direct,
        "imported call must ensure module first"
    );
    let direct_line = function[direct..].lines().next().unwrap();
    assert!(direct_line.contains(", i32 2, ptr "), "{direct_line}");

    assert!(function.contains(&format!(
        "call i32 @bsl_fn_m{main_id}_f{}(ptr %rt, ptr null, i32 0, ptr ",
        zero_fn.id
    )));
    let builtin_call = function
        .lines()
        .find(|line| line.contains("@bsl_call_builtin("))
        .expect("builtin call");
    assert!(builtin_call.contains("ptr %rt"));
    assert!(builtin_call.contains("i32 16, ptr "), "{builtin_call}");
    assert!(builtin_call.contains(", i32 1, ptr "), "{builtin_call}");
    assert!(function.contains("alloca [2 x %bsl.Value], align 8"));
    assert!(function.contains("load %bsl.Value, ptr "));
    assert!(function.contains("store %bsl.Value %"));
}

// ---------------------------------------------------------------------------
// Status routing, exceptions, Try/Catch/EndTry
// ---------------------------------------------------------------------------

#[test]
fn status_routing_and_exception_helpers() {
    let (linked, modules) = compile_single(
        "Функция Ф()\n\
             Попытка\n\
                 ВызватьИсключение \"бум\";\n\
             Исключение\n\
                 Х = 1;\n\
             КонецПопытки;\n\
             Возврат 1;\n\
         КонецФункции",
    );
    let air_fn = modules[0]
        .functions
        .iter()
        .find(|function| function.name == "Ф")
        .unwrap();
    let handler_block = air_fn
        .blocks
        .iter()
        .find(|block| block.handler)
        .expect("handler block")
        .id;
    let has_raise_none = air_fn
        .blocks
        .iter()
        .any(|block| matches!(block.terminator, AirTerminator::Raise { value: None, .. }));
    assert!(has_raise_none);

    let emitted = emit_program_core(&linked, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let ir = &emitted.modules[0].ir;
    let function = extract_function(ir, "bsl_fn_m0_f1");
    let handler_label = format!("air.b{handler_block}");

    let handler = block_lines(&function, &handler_label);
    assert!(handler
        .iter()
        .any(|line| line.contains("@bsl_catch_exception(ptr %rt, ptr ")));

    let catch_call = function
        .lines()
        .find(|line| line.contains("@bsl_catch_exception("))
        .unwrap();
    let catch_pos = function.find(catch_call).unwrap();
    assert!(function[..catch_pos].contains("call i32 @bsl_raise_value(ptr %rt, ptr "));
    assert!(function.contains("call i32 @bsl_raise_current(ptr %rt)"));
    assert!(function.contains("call void @bsl_end_try(ptr %rt)"));

    // Only status 1 may branch to an unwind target; status 2 is the default
    // internal exit and never enters a handler.
    assert!(function.contains("label %bsl.exit.internal [ i32 0, label %air.cont."));
    assert!(function.lines().any(|line| line.contains("switch i32")
        && line.contains(&format!("i32 1, label %{handler_label}"))));
    assert!(function.lines().any(|line| line.contains("switch i32")
        && line.contains("i32 1, label %air.b")
        && line.contains("label %bsl.exit.internal")));
    assert!(!function
        .lines()
        .any(|line| line.contains("i32 2, label %air.b")));
    assert!(!function
        .lines()
        .any(|line| line.contains("i32 2, label %bsl.exit.bsl")));
    for line in function.lines().filter(|line| line.contains("switch i32")) {
        if line.contains("label %air.b") {
            assert!(line.contains("i32 1, label %air.b"), "{line}");
            assert!(line.contains("label %bsl.exit.internal"), "{line}");
        }
    }

    let ret_lines: Vec<&str> = function
        .lines()
        .filter(|line| line.trim_start().starts_with("ret i32 "))
        .collect();
    assert_eq!(ret_lines.len(), 3, "{ret_lines:?}");
    assert!(ret_lines.contains(&"  ret i32 0"));
    assert!(ret_lines.contains(&"  ret i32 1"));
    assert!(ret_lines.contains(&"  ret i32 2"));
    for line in function.lines() {
        if line.trim_start().starts_with("ret i32 ") {
            assert!(line.starts_with("  ret i32 "));
        }
    }
    let lines: Vec<&str> = function.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("ret i32 ") {
            assert!(
                index > 0 && lines[index - 1].contains("call void @bsl_frame_pop(ptr %rt)"),
                "return without frame_pop: {line}"
            );
        }
    }
    assert!(block_lines(&function, "bsl.exit.bsl").contains(&"  ret i32 1"));
    assert!(block_lines(&function, "bsl.exit.internal").contains(&"  ret i32 2"));
    assert!(block_lines(&function, "bsl.exit.ok.ret").contains(&"  ret i32 0"));
}

// ---------------------------------------------------------------------------
// Safepoint placement
// ---------------------------------------------------------------------------

#[test]
fn safepoints_at_block_entries_helpers_and_returns() {
    let (linked, modules) = compile_single(
        "Функция Ф(А)\n\
             Сумма = 0;\n\
             Пока А > 0 Цикл\n\
                 Сумма = Сумма + А;\n\
                 А = А - 1;\n\
             КонецЦикла;\n\
             Возврат Сумма;\n\
         КонецФункции",
    );
    let air_fn = modules[0]
        .functions
        .iter()
        .find(|function| function.name == "Ф")
        .unwrap();
    let emitted = emit_program_core(&linked, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let ir = &emitted.modules[0].ir;
    let function = extract_function(ir, "bsl_fn_m0_f1");

    let entry_block = air_fn.entry;
    assert!(function.contains(&format!("br label %air.b{entry_block}")));

    // Loop backedges emit a safepoint immediately before the branch.
    let header = air_fn
        .blocks
        .iter()
        .find(|block| {
            block
                .ops
                .iter()
                .any(|op| matches!(op.instr, AirInstr::ToBool { .. }))
        })
        .expect("loop header with condition");
    let header_label = format!("air.b{}", header.id);
    let lines: Vec<&str> = function.lines().collect();
    let backedge = format!("br label %{header_label}");
    assert!(
        lines.iter().enumerate().any(|(index, line)| {
            line.contains(&backedge)
                && index > 0
                && lines[index - 1].contains("call void @bsl_safepoint(ptr %rt)")
        }),
        "loop back edge must emit a safepoint: {function}"
    );

    // Inline involving status helpers does not emit a safepoint after each
    // helper: the continuation block starts with regular instructions.
    let binary_line_index = function
        .lines()
        .position(|line| line.contains("call i32 @bsl_binary("))
        .expect("binary helper slow path");
    let switch_line = lines[binary_line_index + 1];
    assert!(switch_line.contains("switch i32"), "{switch_line}");
    let cont_label = switch_line
        .split("label %")
        .nth(2)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let cont = block_lines(&function, cont_label);
    assert!(
        !cont[0].contains("call void @bsl_safepoint(ptr %rt)"),
        "continuation {cont_label} must not start with a safepoint"
    );

    // ToBool fast/slow paths inline the Bool synthesis without a safepoint.
    if let Some(to_bool_index) = function
        .lines()
        .position(|line| line.contains("call i32 @bsl_to_bool("))
    {
        let after = function[function.find(lines[to_bool_index]).unwrap()..]
            .lines()
            .collect::<Vec<_>>();
        let flag_store = after
            .iter()
            .position(|line| line.contains("insertvalue %bsl.Value { i8 2"))
            .expect("insertvalue bool");
        let next_line = after.get(flag_store + 1).copied().unwrap_or("");
        assert!(
            !next_line.contains("call void @bsl_safepoint(ptr %rt)"),
            "to_bool must not emit an unconditional safepoint"
        );
    }

    for exit in ["bsl.exit.ok", "bsl.exit.bsl", "bsl.exit.internal"] {
        let lines = block_lines(&function, exit);
        assert!(
            lines[0].contains("call void @bsl_safepoint(ptr %rt)"),
            "{exit} must start with safepoint"
        );
    }
}

// ---------------------------------------------------------------------------
// Script path metadata and test-mode main
// ---------------------------------------------------------------------------

#[test]
fn emit_program_core_with_script_path_sets_metadata_before_ensure() {
    let (program, modules) = compile_single(
        "Перем Значение;\n\
         Функция Ф()\n\
             Возврат 1;\n\
         КонецФункции",
    );
    let script_path = "C:\\тест\\main.os";
    let first = emit_program_core_with_script_path(
        &program,
        &modules,
        AotTarget::WindowsX64Msvc,
        script_path,
    )
    .expect("emit with script path");
    let second = emit_program_core_with_script_path(
        &program,
        &modules,
        AotTarget::WindowsX64Msvc,
        script_path,
    )
    .expect("emit with script path second");
    assert_eq!(first, second, "script path main must be deterministic");

    let main_ir = &first.main_ir;
    assert!(main_ir.contains("declare i32 @bsl_rt_set_script_path(ptr, ptr, i32)"));
    assert!(
        !main_ir.contains("@bsl_run_test_module"),
        "normal main must not declare test runner:\n{main_ir}"
    );
    let escaped = llvm_escape(script_path.as_bytes());
    let literal = format!(
        "@bsl.main.script_path = private unnamed_addr constant [{} x i8] c\"{escaped}\", align 1",
        script_path.len()
    );
    assert!(main_ir.contains(&literal), "{main_ir}");
    assert!(!main_ir.contains("\\00"), "{main_ir}");
    let call = format!(
        "call i32 @bsl_rt_set_script_path(ptr %rt, ptr @bsl.main.script_path, i32 {})",
        script_path.len()
    );
    assert!(main_ir.contains(&call), "{main_ir}");

    let register = main_ir
        .find("call i32 @bsl_rt_register_module")
        .expect("register call");
    let set_path = main_ir.find(&call).expect("set path call");
    let ensure = main_ir
        .find("call i32 @bsl_ensure_module")
        .expect("ensure call");
    assert!(
        register < set_path && set_path < ensure,
        "script path must be set after registration and before ensure:\n{main_ir}"
    );
    assert!(
        main_ir.contains(
            "switch i32 %st.path, label %main.exit.internal [ i32 0, label %main.ensure.0 ]"
        ),
        "{main_ir}"
    );

    let baseline = emit_program_core(&program, &modules, AotTarget::WindowsX64Msvc).unwrap();
    assert!(!baseline.main_ir.contains("bsl_rt_set_script_path"));
    assert!(!baseline.main_ir.contains("bsl.main.script_path"));
    assert_eq!(
        baseline.modules, first.modules,
        "module IR must not depend on script path metadata"
    );
    assert_eq!(baseline.symbols, first.symbols);
}

#[test]
fn emit_program_core_with_empty_script_path_uses_null_pointer() {
    let (program, modules) = compile_single("Перем Значение;");
    let emitted =
        emit_program_core_with_script_path(&program, &modules, AotTarget::WindowsX64Msvc, "")
            .expect("emit with empty script path");
    let main_ir = &emitted.main_ir;
    assert!(main_ir.contains("declare i32 @bsl_rt_set_script_path(ptr, ptr, i32)"));
    let call = "call i32 @bsl_rt_set_script_path(ptr %rt, ptr null, i32 0)";
    assert!(main_ir.contains(call), "{main_ir}");
    assert!(!main_ir.contains("bsl.main.script_path"), "{main_ir}");
    let set_path = main_ir.find(call).unwrap();
    let ensure = main_ir.find("call i32 @bsl_ensure_module").unwrap();
    assert!(set_path < ensure, "{main_ir}");
}

#[test]
fn emit_test_program_core_emits_export_table_and_routing() {
    let (program, modules) = compile_single(
        "Перем Глоб Экспорт;\n\
         Процедура ТестА() Экспорт\n\
         КонецПроцедуры\n\
         Процедура Скрытая()\n\
         КонецПроцедуры\n\
         Функция ТестБ() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    );
    let method_exports: Vec<_> = program
        .module_exports(0)
        .expect("module exports")
        .exports
        .iter()
        .filter(|export| export.kind == bsl_semantics::ExportKind::Method)
        .collect();
    assert_eq!(
        method_exports
            .iter()
            .map(|export| export.name.as_str())
            .collect::<Vec<_>>(),
        vec!["ТестА", "ТестБ"]
    );
    let expected_symbols: Vec<String> = method_exports
        .iter()
        .map(|export| {
            let symbol = export.target_symbol.expect("resolved export symbol");
            let function = modules[0]
                .functions
                .iter()
                .find(|function| function.symbol == Some(symbol))
                .expect("exported method function");
            format!("bsl_fn_m0_f{}", function.id)
        })
        .collect();
    let hidden_symbol = modules[0]
        .functions
        .iter()
        .find(|function| function.name == "Скрытая")
        .map(|function| format!("bsl_fn_m0_f{}", function.id))
        .expect("hidden method function");

    let script_path = "/opt/tests/main.os";
    let emitted = emit_test_program_core(
        &program,
        &modules,
        AotTarget::WindowsX64Msvc,
        0,
        script_path,
    )
    .expect("emit test program");
    let repeated = emit_test_program_core(
        &program,
        &modules,
        AotTarget::WindowsX64Msvc,
        0,
        script_path,
    )
    .expect("emit test program again");
    assert_eq!(emitted, repeated, "test main must be deterministic");

    let main_ir = &emitted.main_ir;
    assert!(
        main_ir.contains("%bsl.NativeExport = type { ptr, i32, i32, ptr }"),
        "{main_ir}"
    );
    assert!(main_ir.contains("declare i32 @bsl_rt_set_script_path(ptr, ptr, i32)"));
    assert!(main_ir.contains("declare i32 @bsl_run_test_module(ptr, ptr, i32)"));
    for symbol in &expected_symbols {
        assert!(
            main_ir.contains(&format!("declare i32 @{symbol}(ptr, ptr, i32, ptr)")),
            "missing export function declaration for {symbol}:\n{main_ir}"
        );
    }

    let path_literal = format!(
        "@bsl.main.script_path = private unnamed_addr constant [{} x i8] c\"{}\", align 1",
        script_path.len(),
        llvm_escape(script_path.as_bytes())
    );
    assert!(main_ir.contains(&path_literal), "{main_ir}");
    assert!(
        main_ir.contains(&format!(
            "call i32 @bsl_rt_set_script_path(ptr %rt, ptr @bsl.main.script_path, i32 {})",
            script_path.len()
        )),
        "{main_ir}"
    );

    for (index, name) in ["ТестА", "ТестБ"].iter().enumerate() {
        let literal = format!(
            "@bsl.main.export_name.{index} = private unnamed_addr constant [{} x i8] c\"{}\", align 1",
            name.len(),
            llvm_escape(name.as_bytes())
        );
        assert!(main_ir.contains(&literal), "{main_ir}");
    }
    assert!(!main_ir.contains("\\00"), "{main_ir}");
    assert!(!main_ir.contains("@bsl.main.export_name.2"), "{main_ir}");
    assert!(
        main_ir.contains(
            "@bsl.main.exports = private unnamed_addr constant [2 x %bsl.NativeExport] ["
        ),
        "{main_ir}"
    );
    assert!(main_ir.contains("], align 8"), "{main_ir}");
    for (index, (name, symbol)) in ["ТестА", "ТестБ"]
        .iter()
        .zip(expected_symbols.iter())
        .enumerate()
    {
        let entry = format!(
            "%bsl.NativeExport {{ ptr @bsl.main.export_name.{index}, i32 {}, i32 0, ptr @{symbol} }}",
            name.len()
        );
        assert!(main_ir.contains(&entry), "missing {entry}\n{main_ir}");
    }
    assert!(
        !main_ir.contains(&hidden_symbol),
        "non-exported method leaked into main.ir:\n{main_ir}"
    );
    assert!(
        main_ir.contains("call i32 @bsl_run_test_module(ptr %rt, ptr @bsl.main.exports, i32 2)"),
        "{main_ir}"
    );

    let register = main_ir.find("main.register.0:").expect("register label");
    let set_path = main_ir.find("main.set_path:").expect("set path label");
    let ensure = main_ir.find("main.ensure.0:").expect("ensure label");
    let test_run = main_ir.find("main.test.run:").expect("test run label");
    assert!(
        register < set_path && set_path < ensure && ensure < test_run,
        "expected register -> set_path -> ensure -> test.run order:\n{main_ir}"
    );
    assert!(
        main_ir.contains(
            "switch i32 %st.path, label %main.exit.internal [ i32 0, label %main.ensure.0 ]"
        ),
        "{main_ir}"
    );
    assert!(
        main_ir.contains(
            "switch i32 %st.test, label %main.exit.internal [ i32 0, label %main.success i32 1, label %main.exit.bsl i32 2, label %main.exit.internal ]"
        ),
        "{main_ir}"
    );
    assert!(block_lines(main_ir, "main.success").contains(&"  ret i32 0"));
    assert!(block_lines(main_ir, "main.exit.bsl").contains(&"  ret i32 1"));
    assert!(block_lines(main_ir, "main.exit.internal").contains(&"  ret i32 2"));
}

#[test]
fn emit_test_program_core_without_exports_passes_null_table() {
    let (program, modules) = compile_single("Перем Значение;");
    let emitted = emit_test_program_core(&program, &modules, AotTarget::WindowsX64Msvc, 0, "")
        .expect("emit test program without exports");
    let main_ir = &emitted.main_ir;
    assert!(
        main_ir.contains("%bsl.NativeExport = type { ptr, i32, i32, ptr }"),
        "{main_ir}"
    );
    assert!(
        main_ir.contains("call i32 @bsl_rt_set_script_path(ptr %rt, ptr null, i32 0)"),
        "{main_ir}"
    );
    assert!(
        main_ir.contains("call i32 @bsl_run_test_module(ptr %rt, ptr null, i32 0)"),
        "{main_ir}"
    );
    assert!(!main_ir.contains("@bsl.main.exports"), "{main_ir}");
    assert!(!main_ir.contains("export_name"), "{main_ir}");
    assert!(!main_ir.contains("bsl.main.script_path"), "{main_ir}");

    let set_path = main_ir.find("main.set_path:").unwrap();
    let ensure = main_ir.find("main.ensure.0:").unwrap();
    let test_run = main_ir.find("main.test.run:").unwrap();
    assert!(set_path < ensure && ensure < test_run, "{main_ir}");
    assert!(
        main_ir.contains(
            "switch i32 %st.path, label %main.exit.internal [ i32 0, label %main.ensure.0 ]"
        ),
        "{main_ir}"
    );
}

#[test]
fn emit_test_program_core_rejects_unresolved_and_duplicate_exports() {
    let (program, modules) = compile_single(
        "Процедура Тест() Экспорт\n\
         КонецПроцедуры",
    );

    let mut missing_symbol = program.clone();
    let export = missing_symbol.exports[0]
        .exports
        .iter_mut()
        .find(|export| export.name == "Тест")
        .expect("Тест export");
    export.target_symbol = None;
    let error = emit_test_program_core(
        &missing_symbol,
        &modules,
        AotTarget::WindowsX64Msvc,
        0,
        "/x",
    )
    .unwrap_err();
    assert!(
        matches!(&error, LlvmError::InvalidProgram(message)
            if message.contains("Тест") && message.contains("export")),
        "{error:?}"
    );

    let mut missing_function = program.clone();
    let export = missing_function.exports[0]
        .exports
        .iter_mut()
        .find(|export| export.name == "Тест")
        .expect("Тест export");
    export.target_symbol = Some(9999);
    let error = emit_test_program_core(
        &missing_function,
        &modules,
        AotTarget::WindowsX64Msvc,
        0,
        "/x",
    )
    .unwrap_err();
    assert!(
        matches!(&error, LlvmError::InvalidProgram(message)
            if message.contains("Тест") && message.contains("9999")),
        "{error:?}"
    );

    let mut duplicate = program.clone();
    let original = duplicate.exports[0]
        .exports
        .iter()
        .find(|export| export.name == "Тест")
        .expect("Тест export")
        .clone();
    let mut copy = original.clone();
    copy.id = ExportId(original.id.0 + 1);
    copy.name = "тЕст".to_string();
    duplicate.exports[0].exports.push(copy);
    let error = emit_test_program_core(&duplicate, &modules, AotTarget::WindowsX64Msvc, 0, "/x")
        .unwrap_err();
    assert!(
        matches!(&error, LlvmError::InvalidProgram(message)
            if message.contains("duplicate") && message.contains("тЕст") && message.contains("Тест")),
        "{error:?}"
    );

    let error =
        emit_test_program_core(&program, &modules, AotTarget::WindowsX64Msvc, 1, "/x").unwrap_err();
    assert!(
        matches!(&error, LlvmError::InvalidProgram(message)
            if message.contains("entry") && message.contains("1")),
        "{error:?}"
    );
}

#[test]
fn emit_test_program_exports_come_from_entry_module_not_module_zero() {
    let (program, modules) = compile_two_modules(
        "test_exports_entry",
        "#Использовать lib\n\
         Процедура ТестГлавный() Экспорт\n\
         КонецПроцедуры",
        "Процедура ТестБиблиотеки() Экспорт\n\
         КонецПроцедуры",
    );
    let entry_module = module_id_by_name(&program, "main");
    assert_eq!(entry_module, 1, "imports load before the entry module");
    let emitted = emit_test_program_core(
        &program,
        &modules,
        AotTarget::WindowsX64Msvc,
        entry_module,
        "/x",
    )
    .expect("emit multi-module test program");
    let main_ir = &emitted.main_ir;
    let export = program
        .module_exports(entry_module)
        .unwrap()
        .exports
        .iter()
        .find(|export| export.name == "ТестГлавный")
        .expect("entry export");
    let symbol = export.target_symbol.expect("entry export symbol");
    let function = modules[entry_module as usize]
        .functions
        .iter()
        .find(|function| function.symbol == Some(symbol))
        .expect("entry export function");
    let symbol_name = format!("bsl_fn_m{entry_module}_f{}", function.id);
    assert!(
        main_ir.contains(&format!("ptr @{symbol_name} }}")),
        "{main_ir}"
    );
    assert!(main_ir.contains("[1 x %bsl.NativeExport]"), "{main_ir}");
    let lib_export = program
        .module_exports(0)
        .unwrap()
        .exports
        .iter()
        .find(|export| export.name == "ТестБиблиотеки")
        .expect("lib export");
    let lib_symbol = lib_export.target_symbol.expect("lib export symbol");
    let lib_function = modules[0]
        .functions
        .iter()
        .find(|function| function.symbol == Some(lib_symbol))
        .expect("lib export function");
    assert!(
        !main_ir.contains(&format!("bsl_fn_m0_f{}", lib_function.id)),
        "module 0 export leaked into test table:\n{main_ir}"
    );
    assert!(
        main_ir.contains("call i32 @bsl_run_test_module(ptr %rt, ptr @bsl.main.exports, i32 1)"),
        "{main_ir}"
    );
}

// ---------------------------------------------------------------------------
// Static AOT policy
// ---------------------------------------------------------------------------

#[test]
fn static_policy_rejects_vm_only_globals_with_diagnostic() {
    let mut names: Vec<String> = VM_ONLY_GLOBALS
        .iter()
        .map(|name| name.to_string())
        .collect();
    names.push("Eval".to_string());
    names.push("EVAL".to_string());
    for name in names {
        for candidate in [name.clone(), name.to_uppercase()] {
            let module = module_with_instr(
                AirInstr::Call {
                    dest: None,
                    target: AirCallTarget::Global {
                        id: GlobalFunctionId(0),
                        name: candidate.clone(),
                    },
                    args: Vec::new(),
                },
                1,
            );
            let error = emit_handcrafted(module).expect_err("VM-only global must be rejected");
            match error {
                LlvmError::Unsupported(message) => {
                    assert!(message.contains("unsupported AIR"), "{message}");
                    assert!(
                        message.contains(&candidate),
                        "message {message:?} must name {candidate}"
                    );
                    assert!(message.contains("static AOT"), "{message}");
                    assert!(
                        message.contains("is unavailable in static AOT builds"),
                        "{message}"
                    );
                }
                other => panic!("expected Unsupported for global {candidate}, got {other:?}"),
            }
        }
    }
}

#[test]
fn static_policy_rejects_reflector_new_with_diagnostic() {
    for name in ["Рефлектор", "Reflector", "рефлектор", "РЕФЛЕКТОР"] {
        for type_ref in [
            AirNewType::Resolved {
                id: TypeId(0),
                name: name.to_string(),
            },
            AirNewType::Unresolved {
                name: name.to_string(),
            },
        ] {
            let module = module_with_instr(
                AirInstr::New {
                    dest: 0,
                    type_ref,
                    args: Vec::new(),
                },
                1,
            );
            let error = emit_handcrafted(module).expect_err("Reflector New must be rejected");
            match error {
                LlvmError::Unsupported(message) => {
                    assert!(message.contains("unsupported AIR"), "{message}");
                    assert!(
                        message.contains(name),
                        "message {message:?} must name {name}"
                    );
                    assert!(message.contains("static AOT"), "{message}");
                    assert!(
                        message.contains(&format!(
                            "type '{name}' is unavailable in static AOT builds"
                        )),
                        "{message}"
                    );
                }
                other => panic!("expected Unsupported for reflector {name}, got {other:?}"),
            }
        }
    }
}

#[test]
fn current_script_is_allowed_by_static_policy() {
    let module = module_with_instr(
        AirInstr::Call {
            dest: None,
            target: AirCallTarget::Global {
                id: GlobalFunctionId(0),
                name: "ТекущийСценарий".to_string(),
            },
            args: Vec::new(),
        },
        1,
    );
    let emitted = emit_handcrafted(module).expect("ТекущийСценарий global must emit");
    let function = extract_function(&emitted.modules[0].ir, "bsl_fn_m0_f0");
    assert!(function.contains("@bsl_call_builtin("), "{function}");

    let emitted_source = emit("Перем Х;\nХ = ТекущийСценарий();");
    assert!(
        emitted_source.modules[0].ir.contains("@bsl_call_builtin("),
        "{}",
        emitted_source.modules[0].ir
    );
}

// ---------------------------------------------------------------------------
// Unsupported AIR instructions and emitter errors
// ---------------------------------------------------------------------------

#[test]
fn unsupported_air_instructions_are_rejected_deterministically() {
    let cases: Vec<(&str, AirInstr, u32)> = vec![
        (
            "MethodRef",
            AirInstr::MethodRef {
                dest: 0,
                symbol: 0,
                name: "М".to_string(),
            },
            1,
        ),
        (
            "GlobalFunctionRef",
            AirInstr::GlobalFunctionRef {
                dest: 0,
                id: GlobalFunctionId(0),
                name: "Ф".to_string(),
            },
            1,
        ),
        (
            "ModuleRef",
            AirInstr::ModuleRef {
                dest: 0,
                module: 0,
                name: "m".to_string(),
            },
            1,
        ),
        (
            "ImportedMethodRef",
            AirInstr::ImportedMethodRef {
                dest: 0,
                module: 0,
                export: ExportId(0),
                name: "Э".to_string(),
            },
            1,
        ),
        (
            "New(Dynamic)",
            AirInstr::New {
                dest: 0,
                type_ref: AirNewType::Dynamic(0),
                args: Vec::new(),
            },
            2,
        ),
        ("Execute", AirInstr::Execute { code: 0 }, 1),
        (
            "AddHandler",
            AirInstr::AddHandler {
                event: 0,
                handler: 1,
            },
            2,
        ),
        (
            "RemoveHandler",
            AirInstr::RemoveHandler {
                event: 0,
                handler: 1,
            },
            2,
        ),
    ];
    for (label, instr, value_count) in cases {
        let expected_name = label.split('(').next().unwrap();
        let first = emit_handcrafted(module_with_instr(instr.clone(), value_count));
        let second = emit_handcrafted(module_with_instr(instr, value_count));
        match first {
            Err(LlvmError::Unsupported(message)) => {
                assert!(
                    message.contains(expected_name),
                    "message {message:?} for {label} should name {expected_name}"
                );
                assert!(
                    message.contains("unsupported AIR"),
                    "message {message:?} for {label} must include unsupported AIR"
                );
                assert!(
                    message.contains("static AOT"),
                    "message {message:?} for {label} must include static AOT"
                );
                assert!(
                    message.contains("is unavailable in static AOT builds"),
                    "message {message:?} for {label} must include the static AOT suffix"
                );
                if label == "Execute" {
                    assert!(message.contains("Выполнить"), "{message}");
                }
                assert!(message.contains("main"), "{message}");
                assert!(message.contains("Ф"), "{message}");
                assert_eq!(
                    Err(LlvmError::Unsupported(message.clone())),
                    second,
                    "unsupported error must be deterministic"
                );
            }
            other => panic!("expected Unsupported for {label}, got {other:?}"),
        }
    }
}

#[test]
fn unsupported_air_eval_name_instructions_are_rejected() {
    let cases: Vec<(&str, AirInstr, u32)> = vec![
        (
            "EvalNameGet",
            AirInstr::EvalNameGet {
                dest: 0,
                name: "х".to_string(),
            },
            1,
        ),
        (
            "EvalNameSet",
            AirInstr::EvalNameSet {
                name: "х".to_string(),
                value: 0,
            },
            1,
        ),
        (
            "EvalNameRef",
            AirInstr::EvalNameRef {
                dest: 0,
                name: "х".to_string(),
            },
            1,
        ),
        (
            "EvalNameDeclare",
            AirInstr::EvalNameDeclare {
                name: "х".to_string(),
            },
            0,
        ),
        (
            "Call(EvalName",
            AirInstr::Call {
                dest: Some(0),
                target: AirCallTarget::EvalName {
                    name: "Ф".to_string(),
                },
                args: Vec::new(),
            },
            1,
        ),
    ];
    for (label, instr, value_count) in cases {
        let result = emit_handcrafted(module_with_instr(instr, value_count));
        match result {
            Err(LlvmError::Unsupported(message)) => {
                assert!(
                    message.contains(label),
                    "message {message:?} for {label} should name the instruction"
                );
                assert!(
                    message.contains("unsupported AIR"),
                    "message {message:?} for {label} must include unsupported AIR"
                );
                assert!(
                    message.contains("static AOT"),
                    "message {message:?} for {label} must include static AOT"
                );
                assert!(message.contains("main"), "{message}");
                assert!(message.contains("Ф"), "{message}");
            }
            other => panic!("expected Unsupported for {label}, got {other:?}"),
        }
    }
}

#[test]
fn unreachable_terminator_sets_internal_error_message() {
    let mut module = module_with_instr(
        AirInstr::Const {
            dest: 0,
            value: AirConst::Undefined,
        },
        1,
    );
    module.functions[0].blocks[0].ops.clear();
    module.functions[0].blocks[0].terminator = AirTerminator::Unreachable;
    let emitted = emit_handcrafted(module).expect("emit unreachable terminator");
    let ir = &emitted.modules[0].ir;
    let message = "Достигнута недостижимая инструкция";
    let literal = format!("c\"{}\\00\"", llvm_escape(message.as_bytes()));
    assert!(ir.contains(&literal), "missing message literal in:\n{ir}");
    let fail_line = ir
        .lines()
        .find(|line| line.contains("call i32 @bsl_fail_internal"))
        .unwrap_or_else(|| panic!("missing fail_internal call in:\n{ir}"));
    assert!(fail_line.contains("ptr %rt"), "{fail_line}");
    assert!(
        fail_line.contains(&format!("i32 {}", message.len())),
        "{fail_line}"
    );
    let function_ir = extract_function(ir, "bsl_fn_m0_f0");
    assert!(function_ir.contains("br label %bsl.exit.internal"));
}

#[test]
fn invalid_program_inputs_are_rejected() {
    // Unresolved static call target.
    let module = module_with_instr(
        AirInstr::Call {
            dest: Some(0),
            target: AirCallTarget::Method {
                symbol: 99,
                name: "Нет".to_string(),
            },
            args: Vec::new(),
        },
        1,
    );
    let error = emit_handcrafted(module).unwrap_err();
    assert!(
        matches!(&error, LlvmError::InvalidProgram(message) if message.contains("Нет") || message.contains("99")),
        "{error:?}"
    );

    // Module count mismatch.
    let program = linked_program_only("Перем Значение;");
    let error = emit_program_core(&program, &[], AotTarget::WindowsX64Msvc).unwrap_err();
    assert!(
        matches!(&error, LlvmError::InvalidProgram(message) if message.contains("module")),
        "{error:?}"
    );

    // Module id out of place.
    let mut module = module_with_instr(
        AirInstr::Const {
            dest: 0,
            value: AirConst::Undefined,
        },
        1,
    );
    module.module_id = Some(1);
    let error = emit_handcrafted(module).unwrap_err();
    assert!(
        matches!(&error, LlvmError::InvalidProgram(message) if message.contains("module id")),
        "{error:?}"
    );

    // AIR validation failures are surfaced as invalid program errors.
    let mut invalid = module_with_instr(AirInstr::This { dest: 7 }, 1);
    // Keep module id valid so validation is the failing check.
    invalid.module_id = Some(0);
    let error = emit_handcrafted(invalid).unwrap_err();
    assert!(matches!(error, LlvmError::InvalidProgram(_)), "{error:?}");
}

// ---------------------------------------------------------------------------
// Clang syntax/compile checks (skip cleanly when clang is unavailable)
// ---------------------------------------------------------------------------

#[test]
fn by_value_param_prologue_path_is_emitted_and_compiles_with_clang() {
    let program = emit_with_target(
        "Функция Ф(Знач А, Знач Б = 2)\n\
             Возврат А + Б;\n\
         КонецФункции",
        AotTarget::host(),
    );
    let ir = &program.modules[0].ir;
    let function = extract_function(ir, "bsl_fn_m0_f1");
    assert!(function.contains("bsl.bind.0.refget"), "{function}");
    assert!(function.contains("bsl.bind.1.refget"), "{function}");
    assert!(
        function.contains("call i32 @bsl_ref_get(ptr %rt, ptr "),
        "{function}"
    );

    let Some(clang) = find_clang() else {
        eprintln!("skipping by_value clang test: clang not found");
        return;
    };
    let mut dir: PathBuf = std::env::temp_dir();
    dir.push(format!(
        "bslco_m4a_task4_by_value_clang_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let ll = dir.join(&program.modules[0].file);
    let obj = ll.with_extension("o");
    fs::write(&ll, ir).unwrap();
    let output = Command::new(&clang)
        .arg("-c")
        .arg(&ll)
        .arg("-o")
        .arg(&obj)
        .output()
        .unwrap_or_else(|error| panic!("failed to run clang: {error}"));
    if !output.status.success() {
        panic!(
            "clang rejected by_value IR:\nstdout: {}\nstderr: {}\n--- IR ---\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            ir
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn clang_compiles_emitted_ir() {
    let Some(clang) = find_clang() else {
        eprintln!("skipping clang syntax test: clang not found");
        return;
    };

    let mut cases: Vec<(&str, LlvmProgram)> = vec![
        (
            "empty",
            emit_with_target("Перем Значение;", AotTarget::host()),
        ),
        (
            "control",
            emit_with_target(
                "Функция Ф(А, Б = 2)\n\
                 Сумма = 0;\n\
                 Пока А > 0 Цикл\n\
                     Сумма = Сумма + А;\n\
                     А = А - 1;\n\
                 КонецЦикла;\n\
                 Если Сумма > 10 Тогда\n\
                     Возврат Сумма / Б;\n\
                 КонецЕсли;\n\
                 Возврат Сумма;\n\
             КонецФункции",
                AotTarget::host(),
            ),
        ),
    ];
    cases.push((
        "exceptions",
        emit_with_target(
            "Функция Ф()\n\
                 Попытка\n\
                     ВызватьИсключение \"бум\";\n\
                 Исключение\n\
                     Х = 1;\n\
                 КонецПопытки;\n\
                 Возврат 1;\n\
             КонецФункции",
            AotTarget::host(),
        ),
    ));
    cases.push((
        "refs",
        emit_with_target(
            "Перем Глоб;\n\
             Процедура Увеличить(Х)\n\
                 Х = Х + 1;\n\
             КонецПроцедуры\n\
             Функция Ф()\n\
                 А = 1;\n\
                 Увеличить(А);\n\
                 Увеличить(Глоб);\n\
                 Возврат А;\n\
             КонецФункции",
            AotTarget::host(),
        ),
    ));
    cases.push((
        "calls",
        emit_with_target(
            "Функция Первая()\n\
                 Возврат Вторая() + 1;\n\
             КонецФункции\n\
             Функция Вторая()\n\
                 Возврат 2;\n\
             КонецФункции\n\
             Функция Факториал(Н)\n\
                 Если Н <= 1 Тогда\n\
                     Возврат 1;\n\
                 КонецЕсли;\n\
                 Возврат Н * Факториал(Н - 1);\n\
             КонецФункции",
            AotTarget::host(),
        ),
    ));

    let (program, modules) = compile_two_modules(
        "clang_imports",
        "#Использовать lib\n\
         Функция Основная()\n\
             А = lib.Значение;\n\
             Б = lib.Сложить(1, 2);\n\
             В = СтрДлина(\"тест\");\n\
             Сообщить(В);\n\
             Возврат А;\n\
         КонецФункции",
        "Перем Значение Экспорт;\n\
         Функция Сложить(А, Б) Экспорт\n\
             Возврат А + Б;\n\
         КонецФункции",
    );
    let imports = emit_program_core(&program, &modules, AotTarget::host()).unwrap();
    cases.push(("imports", imports));

    let mut dir: PathBuf = std::env::temp_dir();
    dir.push(format!("bslco_m4a_task3_clang_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut failures = Vec::new();
    for (case, program) in &cases {
        for module in &program.modules {
            let ll = dir.join(format!("{case}_{}", module.file));
            let obj = ll.with_extension("o");
            fs::write(&ll, &module.ir).unwrap();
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
                    module.ir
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

#[test]
fn source_aware_emit_uses_located_raise_without_sources_fallback() {
    let source = "Процедура П()\n    ВызватьИсключение \"бум\";\nКонецПроцедуры";
    let (linked, modules) = compile_single(source);

    let without = emit_program_core(&linked, &modules, AotTarget::WindowsX64Msvc).unwrap();
    let ir_without = &without.modules[0].ir;
    assert!(ir_without.contains("call i32 @bsl_raise_value(ptr %rt, ptr "));
    assert!(!ir_without.contains("call i32 @bsl_raise_value_at("));

    let with = emit_program_core_with_script_path_and_sources(
        &linked,
        &modules,
        AotTarget::WindowsX64Msvc,
        "main.os",
        &[Some(source)],
    )
    .unwrap();
    let ir = &with.modules[0].ir;
    assert!(ir.contains("call i32 @bsl_raise_value_at(ptr %rt, ptr "));
    assert!(ir.contains(", i32 4, i32 2, "), "line/module args:\n{ir}");
    assert!(
        ir.lines()
            .filter(|line| line.starts_with("@bsl.str.m0."))
            .count()
            >= 3,
        "expected message, module and source-line constants:\n{ir}"
    );

    let test_with = emit_test_program_core_with_sources(
        &linked,
        &modules,
        AotTarget::WindowsX64Msvc,
        0,
        "main.os",
        &[Some(source)],
    )
    .unwrap();
    assert!(test_with.modules[0]
        .ir
        .contains("call i32 @bsl_raise_value_at(ptr %rt, ptr "));
    let test_without =
        emit_test_program_core(&linked, &modules, AotTarget::WindowsX64Msvc, 0, "main.os").unwrap();
    assert!(test_without.modules[0]
        .ir
        .contains("call i32 @bsl_raise_value(ptr %rt, ptr "));
    assert!(!test_without.modules[0]
        .ir
        .contains("call i32 @bsl_raise_value_at("));
}
