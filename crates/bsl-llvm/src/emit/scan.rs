use std::fmt::Write as _;

use bsl_abi::HELPERS;
use bsl_ir::{
    AirCallTarget, AirConst, AirFunction, AirInstr, AirModule, AirNewType, AirTerminator, BlockId,
};
use bsl_semantics::{LinkedProgram, ModuleId};

use super::consts::StringPool;
use super::decls::{helper_declaration, module_file_name, sanitize_comment};
use super::function::emit_function_into;
use super::{
    function_symbol, AotTarget, EmittedModule, LlvmError, LlvmModule, LlvmSymbol, ProgramIndex,
    SourceLines, NOT_ENOUGH_ARGS_MESSAGE, TOO_MANY_ARGS_MESSAGE, UNREACHABLE_MESSAGE,
};

pub(super) fn instr_name(instr: &AirInstr) -> &'static str {
    match instr {
        AirInstr::Const { .. } => "Const",
        AirInstr::SlotGet { .. } => "SlotGet",
        AirInstr::SlotSet { .. } => "SlotSet",
        AirInstr::RefMakeSlot { .. } => "RefMakeSlot",
        AirInstr::RefMakeMember { .. } => "RefMakeMember",
        AirInstr::RefMakeIndex { .. } => "RefMakeIndex",
        AirInstr::RefGet { .. } => "RefGet",
        AirInstr::RefSet { .. } => "RefSet",
        AirInstr::This { .. } => "This",
        AirInstr::ToBool { .. } => "ToBool",
        AirInstr::Unary { .. } => "Unary",
        AirInstr::Binary { .. } => "Binary",
        AirInstr::MethodRef { .. } => "MethodRef",
        AirInstr::GlobalFunctionRef { .. } => "GlobalFunctionRef",
        AirInstr::GlobalProperty { .. } => "GlobalProperty",
        AirInstr::ModuleRef { .. } => "ModuleRef",
        AirInstr::ImportedVar { .. } => "ImportedVar",
        AirInstr::ImportedMethodRef { .. } => "ImportedMethodRef",
        AirInstr::MemberGet { .. } => "MemberGet",
        AirInstr::MemberSet { .. } => "MemberSet",
        AirInstr::IndexGet { .. } => "IndexGet",
        AirInstr::IndexSet { .. } => "IndexSet",
        AirInstr::Call {
            target: AirCallTarget::EvalName { .. },
            ..
        } => "Call(EvalName)",
        AirInstr::Call { .. } => "Call(Dynamic)",
        AirInstr::New { .. } => "New",
        AirInstr::Execute { .. } => "Execute",
        AirInstr::EvalNameGet { .. } => "EvalNameGet",
        AirInstr::EvalNameSet { .. } => "EvalNameSet",
        AirInstr::EvalNameRef { .. } => "EvalNameRef",
        AirInstr::EvalNameDeclare { .. } => "EvalNameDeclare",
        AirInstr::AddHandler { .. } => "AddHandler",
        AirInstr::RemoveHandler { .. } => "RemoveHandler",
        AirInstr::IteratorCreate { .. } => "IteratorCreate",
        AirInstr::IteratorNext { .. } => "IteratorNext",
        AirInstr::IteratorClose { .. } => "IteratorClose",
        AirInstr::CatchException { .. } => "CatchException",
        AirInstr::EndTry => "EndTry",
    }
}

fn unsupported_construct(instr: &AirInstr) -> String {
    match instr {
        AirInstr::MethodRef { name, .. } => format!("MethodRef '{name}'"),
        AirInstr::GlobalFunctionRef { name, .. } => format!("GlobalFunctionRef '{name}'"),
        AirInstr::ModuleRef { name, .. } => format!("ModuleRef '{name}'"),
        AirInstr::ImportedMethodRef { name, .. } => format!("ImportedMethodRef '{name}'"),
        AirInstr::Execute { .. } => "Execute (Выполнить)".to_string(),
        AirInstr::Call {
            target: AirCallTarget::EvalName { name },
            ..
        } => format!("Call(EvalName '{name}')"),
        AirInstr::EvalNameGet { name, .. } => format!("EvalNameGet '{name}'"),
        AirInstr::EvalNameSet { name, .. } => format!("EvalNameSet '{name}'"),
        AirInstr::EvalNameRef { name, .. } => format!("EvalNameRef '{name}'"),
        AirInstr::EvalNameDeclare { name } => format!("EvalNameDeclare '{name}'"),
        AirInstr::AddHandler { .. } => "AddHandler (ДобавитьОбработчик)".to_string(),
        AirInstr::RemoveHandler { .. } => "RemoveHandler (УдалитьОбработчик)".to_string(),
        AirInstr::New { .. } => "New(Dynamic)".to_string(),
        other => instr_name(other).to_string(),
    }
}

fn is_reflector_type_name(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "рефлектор" | "reflector")
}

fn unsupported_instruction(
    module: &AirModule,
    function: &AirFunction,
    block_id: BlockId,
    op_index: usize,
    instr: &AirInstr,
) -> LlvmError {
    LlvmError::Unsupported(format!(
        "unsupported AIR instruction {} in module '{}' function '{}' block {} op {} is unavailable in static AOT builds",
        unsupported_construct(instr),
        module.name,
        function.name,
        block_id,
        op_index
    ))
}

fn scan_module(
    program: &LinkedProgram,
    modules: &[AirModule],
    index: &ProgramIndex,
    module_id: ModuleId,
    module: &AirModule,
    source: Option<&SourceLines<'_>>,
    strings: &mut StringPool,
) -> Result<Vec<String>, LlvmError> {
    let mut external_functions: Vec<String> = Vec::new();
    if !module.functions.is_empty() {
        strings.intern(TOO_MANY_ARGS_MESSAGE);
        if module
            .functions
            .iter()
            .any(|function| function.params.iter().any(|param| !param.optional))
        {
            strings.intern(NOT_ENOUGH_ARGS_MESSAGE);
        }
    }
    for function in &module.functions {
        for block in &function.blocks {
            if matches!(block.terminator, AirTerminator::Unreachable) {
                strings.intern(UNREACHABLE_MESSAGE);
            }
            if let AirTerminator::Raise {
                value: Some(_),
                span,
                ..
            } = &block.terminator
            {
                if let Some(source) = source {
                    if span.start <= source.len() {
                        strings.intern(&module.name);
                        let (_, line_text) = source.line_at(span.start);
                        strings.intern(&line_text);
                    }
                }
            }
            for (op_index, op) in block.ops.iter().enumerate() {
                match &op.instr {
                    AirInstr::Const { value, .. } => match value {
                        AirConst::Number(raw) | AirConst::String(raw) | AirConst::Date(raw) => {
                            strings.intern(raw);
                        }
                        AirConst::Undefined
                        | AirConst::Null
                        | AirConst::Bool(_)
                        | AirConst::Omitted => {}
                    },
                    AirInstr::SlotGet { .. }
                    | AirInstr::SlotSet { .. }
                    | AirInstr::RefMakeSlot { .. }
                    | AirInstr::RefMakeIndex { .. }
                    | AirInstr::RefGet { .. }
                    | AirInstr::RefSet { .. }
                    | AirInstr::This { .. }
                    | AirInstr::ToBool { .. }
                    | AirInstr::Unary { .. }
                    | AirInstr::Binary { .. }
                    | AirInstr::ImportedVar { .. }
                    | AirInstr::IndexGet { .. }
                    | AirInstr::IndexSet { .. }
                    | AirInstr::IteratorCreate { .. }
                    | AirInstr::IteratorNext { .. }
                    | AirInstr::IteratorClose { .. }
                    | AirInstr::CatchException { .. }
                    | AirInstr::EndTry => {}
                    AirInstr::RefMakeMember { name, .. }
                    | AirInstr::MemberGet { name, .. }
                    | AirInstr::MemberSet { name, .. }
                    | AirInstr::GlobalProperty { name, .. } => {
                        strings.intern(name);
                    }
                    AirInstr::New { type_ref, .. } => match type_ref {
                        AirNewType::Resolved { name, .. } | AirNewType::Unresolved { name } => {
                            if is_reflector_type_name(name) {
                                return Err(LlvmError::Unsupported(format!(
                                    "unsupported AIR: type '{name}' is unavailable in static AOT builds"
                                )));
                            }
                            strings.intern(name);
                        }
                        AirNewType::Dynamic(_) => {
                            return Err(unsupported_instruction(
                                module, function, block.id, op_index, &op.instr,
                            ));
                        }
                    },
                    AirInstr::Call { target, .. } => match target {
                        AirCallTarget::Method { .. } => {}
                        AirCallTarget::Imported {
                            module: target_module,
                            export,
                            name,
                        } => {
                            let target_func = index.resolve_imported_function(
                                program,
                                modules,
                                *target_module,
                                *export,
                                name,
                            )?;
                            if *target_module != module_id {
                                let symbol = function_symbol(*target_module, target_func);
                                if !external_functions.contains(&symbol) {
                                    external_functions.push(symbol);
                                }
                            }
                        }
                        AirCallTarget::Global { name, .. } => {
                            if bsl_stdlib::is_vm_only_global(&name.to_lowercase()) {
                                return Err(LlvmError::Unsupported(format!(
                                    "unsupported AIR: global function '{name}' is unavailable in static AOT builds"
                                )));
                            }
                            strings.intern(name);
                        }
                        AirCallTarget::Dynamic(_) => {}
                        AirCallTarget::EvalName { .. } => {
                            return Err(unsupported_instruction(
                                module, function, block.id, op_index, &op.instr,
                            ));
                        }
                    },
                    AirInstr::MethodRef { .. }
                    | AirInstr::GlobalFunctionRef { .. }
                    | AirInstr::ModuleRef { .. }
                    | AirInstr::ImportedMethodRef { .. }
                    | AirInstr::Execute { .. }
                    | AirInstr::AddHandler { .. }
                    | AirInstr::RemoveHandler { .. }
                    | AirInstr::EvalNameGet { .. }
                    | AirInstr::EvalNameSet { .. }
                    | AirInstr::EvalNameRef { .. }
                    | AirInstr::EvalNameDeclare { .. } => {
                        return Err(unsupported_instruction(
                            module, function, block.id, op_index, &op.instr,
                        ));
                    }
                }
            }
        }
    }
    Ok(external_functions)
}

pub(super) fn emit_module(
    program: &LinkedProgram,
    modules: &[AirModule],
    index: &ProgramIndex,
    module_id: ModuleId,
    module: &AirModule,
    target: AotTarget,
    source: Option<&str>,
) -> Result<EmittedModule, LlvmError> {
    let mut strings = StringPool::new(module_id);
    let source_lines = source.map(SourceLines::new);
    let source_lines = source_lines.as_ref();
    let external_functions = scan_module(
        program,
        modules,
        index,
        module_id,
        module,
        source_lines,
        &mut strings,
    )?;

    let mut ir = String::new();
    writeln!(ir, "; bsl-llvm M4a core module").unwrap();
    writeln!(
        ir,
        "; module: {} (id {})",
        sanitize_comment(&module.name),
        module_id
    )
    .unwrap();
    writeln!(ir, "source_filename = \"module_{module_id}\"").unwrap();
    writeln!(ir, "target triple = \"{}\"", target.triple()).unwrap();
    writeln!(ir).unwrap();
    writeln!(ir, "%bsl.Value = type {{ i8, [7 x i8], i64 }}").unwrap();
    writeln!(ir, "%bsl.FrameDesc = type {{ i32, i32 }}").unwrap();
    writeln!(ir).unwrap();
    writeln!(ir, "; runtime helpers (bsl-abi manifest)").unwrap();
    for spec in HELPERS {
        writeln!(ir, "{}", helper_declaration(spec)).unwrap();
    }
    if !external_functions.is_empty() {
        writeln!(ir).unwrap();
        writeln!(ir, "; external module functions").unwrap();
        for symbol in &external_functions {
            writeln!(ir, "declare i32 @{symbol}(ptr, ptr, i32, ptr)").unwrap();
        }
    }
    writeln!(ir).unwrap();
    writeln!(ir, "; module constants").unwrap();
    strings.render_into(&mut ir);
    for function in &module.functions {
        let total_slots = function.slots.len() + function.value_count as usize;
        writeln!(
            ir,
            "@bsl.frame.m{module_id}.f{} = private unnamed_addr constant %bsl.FrameDesc {{ i32 {total_slots}, i32 0 }}, align 4",
            function.id
        )
        .unwrap();
    }

    let mut symbols = Vec::with_capacity(module.functions.len());
    let mut entry_symbol = None;
    if !module.functions.is_empty() {
        writeln!(ir).unwrap();
    }
    for (function_index, function) in module.functions.iter().enumerate() {
        if function_index > 0 {
            writeln!(ir).unwrap();
        }
        let symbol = function_symbol(module_id, function.id);
        let is_entry = function.name == "$entry";
        if is_entry && entry_symbol.is_none() {
            entry_symbol = Some(symbol.clone());
        }
        symbols.push(LlvmSymbol {
            module_id,
            func_id: function.id,
            symbol,
            air_name: function.name.clone(),
            is_entry,
        });
        emit_function_into(
            program,
            modules,
            index,
            module_id,
            module,
            function,
            &strings,
            source_lines,
            &mut ir,
        )?;
    }

    Ok(EmittedModule {
        module: LlvmModule {
            module_id,
            name: module.name.clone(),
            file: module_file_name(module_id, &module.name),
            ir,
            global_count: module.globals.len(),
            entry_symbol,
        },
        symbols,
    })
}
