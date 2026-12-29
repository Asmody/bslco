use bsl_abi::{AbiType, HelperSpec};
use bsl_semantics::ModuleId;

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
