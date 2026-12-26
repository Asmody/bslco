use crate::bytecode::*;

pub fn disassemble_module(module: &BytecodeModule) -> String {
    let mut out = String::new();
    out.push_str(&format!("module {}\n", module.name));
    for (index, global) in module.globals.iter().enumerate() {
        out.push_str(&format!(
            "global #{} {} export={}\n",
            index, global.name, global.export
        ));
    }
    for function in &module.functions {
        let params: Vec<String> = function
            .params
            .iter()
            .map(|p| {
                if p.by_value {
                    format!("{}:val", p.name)
                } else if p.optional {
                    format!("{}:opt", p.name)
                } else {
                    p.name.clone()
                }
            })
            .collect();
        out.push_str(&format!(
            "func #{} {} registers={} params=[{}]\n",
            function.id,
            function.name,
            function.register_count,
            params.join(", ")
        ));
        if !function.constants.is_empty() {
            let constants: Vec<String> = function
                .constants
                .iter()
                .map(|c| format!("{c:?}"))
                .collect();
            out.push_str(&format!("  consts: [{}]\n", constants.join(", ")));
        }
        for (pc, op) in function.ops.iter().enumerate() {
            out.push_str(&format!("  pc {}: {:?}\n", pc, op.instr));
        }
        for handler in &function.handlers {
            out.push_str(&format!(
                "  handler {}..{} -> {}\n",
                handler.start_pc, handler.end_pc, handler.handler_pc
            ));
        }
    }
    out
}
