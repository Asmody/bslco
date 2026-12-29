use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText, UnaryOp};

fn lower(src: &str) -> AirModule {
    let text = SourceText::new(SourceId(0), "opt.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "opt");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.module.validate(), Ok(()));
    lowered.module
}

fn optimize(src: &str) -> AirModule {
    let module = lower(src);
    let optimized = optimize_module(&module);
    assert_eq!(optimized.validate(), Ok(()), "{:?}", optimized.validate());
    optimized
}

fn all_ops<'a>(module: &'a AirModule, name: &str) -> Vec<&'a AirInstr> {
    module
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap()
        .blocks
        .iter()
        .flat_map(|b| b.ops.iter().map(|o| &o.instr))
        .collect()
}

#[test]
fn dce_removes_unused_pure_ops_but_keeps_side_effects_and_throwing_ops() {
    let module = optimize(
        "Перем Г;\n\
         Процедура П()\n\
             42;\n\
             Г = 2;\n\
             1 / 0;\n\
         КонецПроцедуры",
    );
    let ops = all_ops(&module, "П");
    assert!(
        !ops.iter()
            .any(|i| matches!(i, AirInstr::Const { value: AirConst::Number(r), .. } if r == "42")),
        "dead literal 42 must be removed"
    );
    assert!(ops
        .iter()
        .any(|i| matches!(i, AirInstr::Const { value: AirConst::Number(r), .. } if r == "2")));
    assert!(ops.iter().any(|i| matches!(
        i,
        AirInstr::SlotSet {
            slot: SlotRef::Global(_),
            ..
        }
    )));
    assert!(ops.iter().any(|i| matches!(
        i,
        AirInstr::Binary {
            op: bsl_syntax::BinaryOp::Div,
            ..
        }
    )));
}

#[test]
fn dce_keeps_may_throw_unused_const_and_slot_get_inside_try() {
    let module = optimize(
        "Процедура П(Х)\n\
             Попытка\n\
                 1e100000;\n\
                 Х;\n\
             Исключение\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    let function = module.functions.iter().find(|f| f.name == "П").unwrap();
    let ops: Vec<_> = function.blocks.iter().flat_map(|b| &b.ops).collect();
    assert!(
        ops.iter().any(|op| matches!(&op.instr, AirInstr::Const { value: AirConst::Number(raw), .. } if raw == "1e100000")
            && op.unwind.is_some()),
        "unused may-throw const must survive DCE: {ops:?}"
    );
    assert!(
        ops.iter()
            .any(|op| matches!(op.instr, AirInstr::SlotGet { .. }) && op.unwind.is_some()),
        "unused may-throw slot get must survive DCE: {ops:?}"
    );
}

#[test]
fn dce_keeps_may_throw_unused_const_and_slot_get_outside_try() {
    let module = optimize(
        "Процедура П(Х)\n\
             1e100000;\n\
             42;\n\
             Х;\n\
         КонецПроцедуры",
    );
    let ops = all_ops(&module, "П");
    assert!(
        ops.iter().any(|i| matches!(i, AirInstr::Const { value: AirConst::Number(raw), .. } if raw == "1e100000")),
        "unused may-throw const outside try must survive DCE: {ops:?}"
    );
    assert!(
        !ops.iter().any(
            |i| matches!(i, AirInstr::Const { value: AirConst::Number(raw), .. } if raw == "42")
        ),
        "safe dead literal must still be removed: {ops:?}"
    );
    assert!(
        ops.iter().any(|i| matches!(i, AirInstr::SlotGet { .. })),
        "unused slot get may throw through an alias and must survive DCE: {ops:?}"
    );
}

#[test]
fn folds_bool_constants_and_collapses_constant_branches() {
    let module = optimize(
        "Функция Ф()\n\
             Если Истина Тогда\n\
                 Возврат Не Ложь;\n\
             Иначе\n\
                 Возврат Ложь;\n\
             КонецЕсли;\n\
         КонецФункции",
    );
    let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
    let ops = all_ops(&module, "Ф");
    assert!(!function
        .blocks
        .iter()
        .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })));
    assert!(!ops.iter().any(|i| matches!(i, AirInstr::ToBool { .. })));
    assert!(!ops.iter().any(|i| matches!(
        i,
        AirInstr::Unary {
            op: UnaryOp::Not,
            ..
        }
    )));
    assert!(ops.iter().any(|i| matches!(
        i,
        AirInstr::Const {
            value: AirConst::Bool(true),
            ..
        }
    )));
    assert!(
        function.blocks.len() < 4,
        "else branch/merge should be collapsed or unreachable-removed"
    );
    assert!(function
        .blocks
        .iter()
        .any(|b| matches!(b.terminator, AirTerminator::Return { value: Some(_) })));
}

#[test]
fn folds_ternary_with_constant_condition_and_drops_unreachable_branch() {
    let module = optimize("Функция Ф()\n Возврат ?(Истина, 1, 2);\n КонецФункции");
    let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
    let ops = all_ops(&module, "Ф");
    assert!(!function
        .blocks
        .iter()
        .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })));
    assert!(
        !ops.iter()
            .any(|i| matches!(i, AirInstr::Const { value: AirConst::Number(r), .. } if r == "2")),
        "unreachable else branch constants must be removed with the block"
    );
    assert!(ops
        .iter()
        .any(|i| matches!(i, AirInstr::Const { value: AirConst::Number(r), .. } if r == "1")));
}

#[test]
fn folds_simple_string_literal_concatenation() {
    let module = optimize("Функция Ф()\n Возврат \"abc\" + \"x\" + \"def\";\n КонецФункции");
    let ops = all_ops(&module, "Ф");
    assert!(
        !ops.iter().any(|i| matches!(
            i,
            AirInstr::Binary {
                op: bsl_syntax::BinaryOp::Add,
                ..
            }
        )),
        "constant string additions must be folded: {ops:?}"
    );
    assert!(
        ops.iter().any(|i| matches!(i, AirInstr::Const { value: AirConst::String(raw), .. } if raw == "\"abcxdef\"")),
        "folded string constant must be present: {ops:?}"
    );
}

#[test]
fn optimization_is_idempotent_and_keeps_validation() {
    let module = optimize(
        "Перем Г;\n\
         Функция Ф(А)\n\
             Если Не Истина Тогда Г = 0; КонецЕсли;\n\
             Возврат А + 1;\n\
         КонецФункции",
    );
    let twice = optimize_module(&module);
    assert_eq!(twice, module);
    assert_eq!(twice.validate(), Ok(()));
}
