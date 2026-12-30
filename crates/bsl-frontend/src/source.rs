use bsl_ir::{encode_module, lower_module, optimize_module, BytecodeModule};
use bsl_semantics::{bind_module, ContextRegistry, HirModule};
use bsl_syntax::{parse_module, Diagnostic, Module, Severity, SourceId, SourceText};

use crate::format::{format_air_errors, format_bytecode_errors};

#[derive(Debug)]
pub enum SourceCompileError {
    Diagnostics {
        stage: &'static str,
        diagnostics: Vec<Diagnostic>,
    },
    Bytecode(String),
    Build(String),
}

/// Compiled single-module source (snippet) ready for VM assembly.
#[derive(Debug, Clone)]
pub struct CompiledSourceModule {
    pub module_name: String,
    pub hir: HirModule,
    pub bytecode: BytecodeModule,
    pub source_text: String,
}

fn has_error(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
}

fn parse_source_module(source_text: &str, module_name: &str) -> Result<Module, SourceCompileError> {
    let source = SourceText::new(SourceId(0), module_name, source_text);
    let parsed = parse_module(&source);
    if has_error(&parsed.diagnostics) {
        return Err(SourceCompileError::Diagnostics {
            stage: "parse",
            diagnostics: parsed.diagnostics,
        });
    }
    // Standalone source snippets (used by both ЗагрузитьСценарийИзСтроки and
    // runtime ПроверитьКодСОшибкой) may assign top-level variables without
    // declaring them via Перем; the binder collects those body assignments
    // into the body scope exactly like it does for file modules (see
    // `bind_module`), so snippets and files share one rule.
    Ok(parsed.module)
}

fn bind_source_module(
    module: &Module,
    registry: &ContextRegistry,
) -> Result<HirModule, SourceCompileError> {
    let bound = bind_module(module, registry);
    if has_error(&bound.diagnostics) {
        return Err(SourceCompileError::Diagnostics {
            stage: "bind",
            diagnostics: bound.diagnostics,
        });
    }
    Ok(bound.module)
}

fn lower_source_module(
    module: &HirModule,
    module_name: &str,
) -> Result<bsl_ir::AirModule, SourceCompileError> {
    let lowered = lower_module(module, module_name);
    if has_error(&lowered.diagnostics) {
        return Err(SourceCompileError::Diagnostics {
            stage: "lower",
            diagnostics: lowered.diagnostics,
        });
    }
    Ok(lowered.module)
}

/// Validates standalone module source through parsing, implicit top-level
/// variable normalization, binding and lowering without encoding.
pub fn validate_source_module(
    source_text: &str,
    module_name: &str,
    registry: &ContextRegistry,
) -> Result<(), SourceCompileError> {
    let module = parse_source_module(source_text, module_name)?;
    let bound = bind_source_module(&module, registry)?;
    let _lowered = lower_source_module(&bound, module_name)?;
    Ok(())
}

/// Compiles standalone module source into HIR + validated bytecode.
pub fn compile_source_module(
    source_text: &str,
    module_name: &str,
    registry: &ContextRegistry,
) -> Result<CompiledSourceModule, SourceCompileError> {
    let module = parse_source_module(source_text, module_name)?;
    let bound = bind_source_module(&module, registry)?;
    let lowered = lower_source_module(&bound, module_name)?;
    let optimized = optimize_module(&lowered);
    let bytecode = encode_module(&optimized)
        .map_err(|errors| SourceCompileError::Bytecode(format_air_errors(&errors)))?;
    bytecode
        .validate()
        .map_err(|errors| SourceCompileError::Bytecode(format_bytecode_errors(&errors)))?;
    let stored_source = source_text
        .strip_prefix('\u{feff}')
        .unwrap_or(source_text)
        .to_string();
    Ok(CompiledSourceModule {
        module_name: module_name.to_string(),
        hir: bound,
        bytecode,
        source_text: stored_source,
    })
}
