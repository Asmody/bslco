use std::fmt::Write as _;

use bsl_abi::helpers::{
    ENSURE_MODULE, RT_FLUSH_OUTPUT, RT_FREE, RT_NEW, RT_PRINT_EXCEPTION, RT_REGISTER_MODULE,
    RT_SET_SCRIPT_PATH, RUN_TEST_MODULE,
};
use bsl_abi::{AbiType, HelperSpec};
use bsl_ir::AirModule;
use bsl_semantics::ModuleId;

use super::consts::escape_ir_bytes;
use super::{function_symbol, AotTarget, EmittedModule, LlvmError, TestExport};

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

pub(super) fn helper_declaration(spec: &HelperSpec) -> String {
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
}

#[derive(Clone, Copy)]
pub(super) enum MainMode<'a> {
    Normal,
    WithPath(&'a str),
    Test {
        script_path: &'a str,
        exports: &'a [TestExport],
    },
}

impl<'a> MainMode<'a> {
    fn script_path(self) -> Option<&'a str> {
        match self {
            Self::Normal => None,
            Self::WithPath(path) => Some(path),
            Self::Test { script_path, .. } => Some(script_path),
        }
    }

    fn is_test(self) -> bool {
        matches!(self, Self::Test { .. })
    }
}

pub(super) fn emit_main_ir(
    target: AotTarget,
    modules: &[AirModule],
    emitted_modules: &[EmittedModule],
) -> Result<String, LlvmError> {
    emit_main_ir_with_mode(target, modules, emitted_modules, MainMode::Normal)
}

pub(super) fn emit_main_ir_with_mode(
    target: AotTarget,
    modules: &[AirModule],
    emitted_modules: &[EmittedModule],
    mode: MainMode<'_>,
) -> Result<String, LlvmError> {
    let mut entries: Vec<(String, usize)> = Vec::with_capacity(emitted_modules.len());
    for (module_index, emitted) in emitted_modules.iter().enumerate() {
        let meta = &emitted.module;
        let module_id = module_index as ModuleId;
        let symbol = match &meta.entry_symbol {
            Some(symbol) => symbol.clone(),
            None => {
                // Compatibility for minimal single-function handcrafted AIR
                // fixtures: only a one-function module may omit `$entry`.
                // Real lowered modules always carry `$entry`; malformed
                // multi-function modules are rejected deterministically.
                let functions = modules
                    .get(module_index)
                    .map(|module| module.functions.as_slice())
                    .unwrap_or(&[]);
                match functions {
                    [only] => function_symbol(module_id, only.id),
                    _ => {
                        return Err(LlvmError::InvalidProgram(format!(
                            "module '{}' (id {module_id}) has no entry function named '$entry'",
                            meta.name
                        )));
                    }
                }
            }
        };
        entries.push((symbol, meta.global_count));
    }

    let test_mode = mode.is_test();
    let path = mode.script_path();
    let mut ir = String::new();
    if test_mode {
        writeln!(ir, "; bsl-llvm M4b generated test main").unwrap();
    } else {
        writeln!(ir, "; bsl-llvm M4a generated main").unwrap();
    }
    writeln!(ir, "source_filename = \"main\"").unwrap();
    writeln!(ir, "target triple = \"{}\"", target.triple()).unwrap();
    writeln!(ir).unwrap();
    if test_mode {
        writeln!(ir, "%bsl.NativeExport = type {{ ptr, i32, i32, ptr }}").unwrap();
        writeln!(ir).unwrap();
    }
    writeln!(ir, "; runtime helpers (bsl-abi manifest)").unwrap();
    let mut helper_specs: Vec<&HelperSpec> = vec![
        &RT_NEW,
        &RT_FREE,
        &RT_REGISTER_MODULE,
        &ENSURE_MODULE,
        &RT_FLUSH_OUTPUT,
        &RT_PRINT_EXCEPTION,
    ];
    if path.is_some() {
        helper_specs.push(&RT_SET_SCRIPT_PATH);
    }
    if test_mode {
        helper_specs.push(&RUN_TEST_MODULE);
    }
    for spec in helper_specs {
        writeln!(ir, "{}", helper_declaration(spec)).unwrap();
    }
    if !entries.is_empty() {
        writeln!(ir).unwrap();
        writeln!(ir, "; module entry functions").unwrap();
        for (symbol, _) in &entries {
            writeln!(ir, "declare i32 @{symbol}(ptr, ptr, i32, ptr)").unwrap();
        }
    }
    if let MainMode::Test { exports, .. } = mode {
        let extra_symbols: Vec<&str> = exports
            .iter()
            .map(|export| export.function_symbol.as_str())
            .filter(|symbol| !entries.iter().any(|(entry, _)| entry == symbol))
            .collect();
        if !extra_symbols.is_empty() {
            writeln!(ir).unwrap();
            writeln!(ir, "; test export functions").unwrap();
            let mut declared: Vec<&str> = Vec::new();
            for symbol in extra_symbols {
                if declared.contains(&symbol) {
                    continue;
                }
                declared.push(symbol);
                writeln!(ir, "declare i32 @{symbol}(ptr, ptr, i32, ptr)").unwrap();
            }
        }
    }
    if let Some(script_path) = path {
        if !script_path.is_empty() {
            writeln!(ir).unwrap();
            writeln!(ir, "; script path metadata").unwrap();
            writeln!(
                ir,
                "@bsl.main.script_path = private unnamed_addr constant [{} x i8] c\"{}\", align 1",
                script_path.len(),
                escape_ir_bytes(script_path.as_bytes())
            )
            .unwrap();
        }
    }
    if let MainMode::Test { exports, .. } = mode {
        if !exports.is_empty() {
            writeln!(ir).unwrap();
            writeln!(ir, "; test export table").unwrap();
            for (index, export) in exports.iter().enumerate() {
                if !export.name.is_empty() {
                    writeln!(
                        ir,
                        "@bsl.main.export_name.{index} = private unnamed_addr constant [{} x i8] c\"{}\", align 1",
                        export.name.len(),
                        escape_ir_bytes(export.name.as_bytes())
                    )
                    .unwrap();
                }
            }
            writeln!(
                ir,
                "@bsl.main.exports = private unnamed_addr constant [{} x %bsl.NativeExport] [",
                exports.len()
            )
            .unwrap();
            for (index, export) in exports.iter().enumerate() {
                let (name_ptr, name_len) = if export.name.is_empty() {
                    ("null".to_string(), 0)
                } else {
                    (format!("@bsl.main.export_name.{index}"), export.name.len())
                };
                let comma = if index + 1 < exports.len() { "," } else { "" };
                writeln!(
                    ir,
                    "  %bsl.NativeExport {{ ptr {name_ptr}, i32 {name_len}, i32 0, ptr @{} }}{comma}",
                    export.function_symbol
                )
                .unwrap();
            }
            writeln!(ir, "], align 8").unwrap();
        }
    }
    writeln!(ir).unwrap();
    writeln!(ir, "define i32 @main() {{").unwrap();
    let after_new = if !entries.is_empty() {
        "main.register.0".to_string()
    } else if path.is_some() {
        "main.set_path".to_string()
    } else if test_mode {
        "main.test.run".to_string()
    } else {
        "main.success".to_string()
    };
    writeln!(ir, "entry:").unwrap();
    writeln!(ir, "  %rt = call ptr @bsl_rt_new(i32 {})", entries.len()).unwrap();
    writeln!(ir, "  %rt.null = icmp eq ptr %rt, null").unwrap();
    writeln!(
        ir,
        "  br i1 %rt.null, label %main.no_rt, label %{after_new}"
    )
    .unwrap();

    for (index, (entry, global_count)) in entries.iter().enumerate() {
        let next = if index + 1 < entries.len() {
            format!("main.register.{}", index + 1)
        } else if path.is_some() {
            "main.set_path".to_string()
        } else if test_mode {
            "main.test.run".to_string()
        } else {
            "main.ensure.0".to_string()
        };
        writeln!(ir, "main.register.{index}:").unwrap();
        writeln!(
            ir,
            "  %st.reg.{index} = call i32 @bsl_rt_register_module(ptr %rt, i32 {index}, i32 {global_count}, ptr @{entry})"
        )
        .unwrap();
        writeln!(
            ir,
            "  switch i32 %st.reg.{index}, label %main.exit.internal [ i32 0, label %{next} ]"
        )
        .unwrap();
    }

    if let Some(script_path) = path {
        let (pointer, length) = if script_path.is_empty() {
            ("null".to_string(), 0)
        } else {
            ("@bsl.main.script_path".to_string(), script_path.len())
        };
        let next = if !entries.is_empty() {
            "main.ensure.0".to_string()
        } else if test_mode {
            "main.test.run".to_string()
        } else {
            "main.success".to_string()
        };
        writeln!(ir, "main.set_path:").unwrap();
        writeln!(
            ir,
            "  %st.path = call i32 @bsl_rt_set_script_path(ptr %rt, ptr {pointer}, i32 {length})"
        )
        .unwrap();
        writeln!(
            ir,
            "  switch i32 %st.path, label %main.exit.internal [ i32 0, label %{next} ]"
        )
        .unwrap();
    }

    for index in 0..entries.len() {
        let next = if index + 1 < entries.len() {
            format!("main.ensure.{}", index + 1)
        } else if test_mode {
            "main.test.run".to_string()
        } else {
            "main.success".to_string()
        };
        writeln!(ir, "main.ensure.{index}:").unwrap();
        writeln!(
            ir,
            "  %st.ensure.{index} = call i32 @bsl_ensure_module(ptr %rt, i32 {index})"
        )
        .unwrap();
        writeln!(
            ir,
            "  switch i32 %st.ensure.{index}, label %main.exit.internal [ i32 0, label %{next} i32 1, label %main.exit.bsl ]"
        )
        .unwrap();
    }

    if let MainMode::Test { exports, .. } = mode {
        let (pointer, length) = if exports.is_empty() {
            ("null".to_string(), 0)
        } else {
            ("@bsl.main.exports".to_string(), exports.len())
        };
        writeln!(ir, "main.test.run:").unwrap();
        writeln!(
            ir,
            "  %st.test = call i32 @bsl_run_test_module(ptr %rt, ptr {pointer}, i32 {length})"
        )
        .unwrap();
        writeln!(
            ir,
            "  switch i32 %st.test, label %main.exit.internal [ i32 0, label %main.success i32 1, label %main.exit.bsl i32 2, label %main.exit.internal ]"
        )
        .unwrap();
    }

    writeln!(ir, "main.success:").unwrap();
    writeln!(ir, "  call void @bsl_rt_flush_output(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_free(ptr %rt)").unwrap();
    writeln!(ir, "  ret i32 0").unwrap();
    writeln!(ir, "main.no_rt:").unwrap();
    writeln!(ir, "  ret i32 2").unwrap();
    writeln!(ir, "main.exit.bsl:").unwrap();
    writeln!(ir, "  call void @bsl_rt_print_exception(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_flush_output(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_free(ptr %rt)").unwrap();
    writeln!(ir, "  ret i32 1").unwrap();
    writeln!(ir, "main.exit.internal:").unwrap();
    writeln!(ir, "  call void @bsl_rt_print_exception(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_flush_output(ptr %rt)").unwrap();
    writeln!(ir, "  call void @bsl_rt_free(ptr %rt)").unwrap();
    writeln!(ir, "  ret i32 2").unwrap();
    writeln!(ir, "}}").unwrap();
    Ok(ir)
}

fn sanitize_file_component(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "module".to_string()
    } else {
        trimmed
    }
}

pub(super) fn sanitize_comment(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch == '\n' || ch == '\r' || ch.is_control() {
                ' '
            } else {
                ch
            }
        })
        .collect()
}

pub(super) fn module_file_name(module_id: ModuleId, name: &str) -> String {
    format!("module_{}_{}.ll", module_id, sanitize_file_component(name))
}
