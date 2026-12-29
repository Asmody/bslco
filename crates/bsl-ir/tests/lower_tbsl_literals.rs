use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

#[test]
fn lowers_tbsl_array_and_struct_literals_and_spread() {
    let text = SourceText::new(
        SourceId(0),
        "t.tbsl",
        "Перем А, Б, В, Г;\nА = [1, ...Б];\nВ = {X: 1, ...Г};",
    );
    let parsed = parse_module(&text);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse: {:?}",
        parsed.diagnostics
    );
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    registry.register_type("Структура", &["Structure"], true);
    let bound = bind_module(&parsed.module, &registry);
    assert!(
        bound.diagnostics.is_empty(),
        "bind: {:?}",
        bound.diagnostics
    );
    let lowered = lower_module(&bound.module, "test");
    assert!(
        lowered.diagnostics.is_empty(),
        "lower: {:?}",
        lowered.diagnostics
    );
    assert_eq!(
        lowered.module.validate(),
        Ok(()),
        "{:?}",
        lowered.module.validate()
    );

    let ops: Vec<_> = lowered
        .module
        .functions
        .iter()
        .flat_map(|f| f.blocks.iter())
        .flat_map(|b| b.ops.iter().map(|op| &op.instr))
        .collect();
    assert!(
        ops.iter().any(|instr| matches!(
            instr,
            AirInstr::New {
                type_ref: AirNewType::Resolved { name, .. },
                ..
            } if name == "Массив"
        )),
        "missing array New"
    );
    assert!(
        ops.iter().any(|instr| matches!(
            instr,
            AirInstr::New {
                type_ref: AirNewType::Resolved { name, .. },
                ..
            } if name == "Структура"
        )),
        "missing struct New"
    );
    assert!(ops
        .iter()
        .any(|instr| matches!(instr, AirInstr::IteratorCreate { .. })));
    assert!(ops
        .iter()
        .any(|instr| matches!(instr, AirInstr::IteratorNext { .. })));
    assert!(ops
        .iter()
        .any(|instr| matches!(instr, AirInstr::IteratorClose { .. })));
    let dynamic_calls: Vec<_> = ops
        .iter()
        .filter_map(|instr| match instr {
            AirInstr::MemberGet { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert!(dynamic_calls.contains(&"Добавить"), "{dynamic_calls:?}");
    assert!(dynamic_calls.contains(&"Вставить"), "{dynamic_calls:?}");
    assert!(dynamic_calls.contains(&"Удалить"), "{dynamic_calls:?}");
}
