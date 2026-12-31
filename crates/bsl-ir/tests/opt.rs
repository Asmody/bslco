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

#[test]
fn does_not_propagate_local_constants_across_execute() {
    let module = optimize(
        "Процедура П()\n\
             Х = 1;\n\
             Выполнить \"Х = 2\";\n\
             Если Х = 1 Тогда\n\
                 Х = 3;\n\
             КонецЕсли;\n\
         КонецПроцедуры",
    );
    let function = module.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(
        function
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })),
        "Execute may rewrite locals by name; condition must stay dynamic: {:?}",
        function.blocks
    );
}

#[test]
fn does_not_propagate_local_constants_across_eval_call() {
    let text = SourceText::new(
        SourceId(0),
        "opt_eval.os",
        "Процедура П()\n\
             Х = 1;\n\
             Вычислить(\"Х = 2\");\n\
             Если Х = 1 Тогда\n\
                 Х = 3;\n\
             КонецЕсли;\n\
         КонецПроцедуры",
    );
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &bsl_semantics::standard_registry());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "opt");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    let module = optimize_module(&lowered.module);
    assert_eq!(module.validate(), Ok(()), "{:?}", module.validate());
    let function = module.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(
        function
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })),
        "Вычислить may rewrite locals by name; condition must stay dynamic: {:?}",
        function.blocks
    );
}

fn returned_const_value(module: &AirModule, name: &str) -> AirConst {
    let function = module.functions.iter().find(|f| f.name == name).unwrap();
    let dest = function
        .blocks
        .iter()
        .find_map(|block| match &block.terminator {
            AirTerminator::Return { value: Some(value) } => Some(*value),
            _ => None,
        })
        .expect("return with value");
    function
        .blocks
        .iter()
        .flat_map(|block| &block.ops)
        .find_map(|op| match &op.instr {
            AirInstr::Const { dest: d, value } if *d == dest => Some(value.clone()),
            _ => None,
        })
        .expect("returned constant")
}

fn folded_if_returns(condition: &str) -> AirConst {
    let source = format!(
        "Функция Ф()\nЕсли {condition} Тогда\nВозврат 1;\nИначе\nВозврат 2;\nКонецЕсли;\nКонецФункции"
    );
    let module = optimize(&source);
    let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
    assert!(
        !function
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })),
        "condition {condition:?} must fold: {:?}",
        function.blocks
    );
    returned_const_value(&module, "Ф")
}

#[test]
fn folds_tobool_of_string_undefined_null_decimal_and_date_constants() {
    let cases = [
        ("\"\"", "2"),
        ("\"abc\"", "1"),
        ("\"\"\"\"", "1"),
        ("\"\" \"\"", "1"),
        ("Неопределено", "2"),
        ("Null", "2"),
        ("0.0", "2"),
        ("0.", "2"),
        ("0.1", "1"),
        ("1.5", "1"),
        ("0e10", "2"),
        ("1e2", "1"),
        ("'00000000'", "2"),
        ("'20240101'", "1"),
        ("Истина", "1"),
        ("Ложь", "2"),
        ("1", "1"),
        ("0", "2"),
    ];
    for (condition, expected) in cases {
        assert_eq!(
            folded_if_returns(condition),
            AirConst::Number(expected.to_string()),
            "condition {condition:?}"
        );
    }
}

#[test]
fn folds_not_over_truthy_constants() {
    let cases = [
        ("Не \"abc\"", false),
        ("Не \"\"", true),
        ("Не Неопределено", true),
        ("Не Null", true),
        ("Не 0.0", true),
        ("Не 1.5", false),
        ("Не '00000000'", true),
        ("Не '20240101'", false),
    ];
    for (expression, expected) in cases {
        let source = format!("Функция Ф()\nВозврат {expression};\nКонецФункции");
        let module = optimize(&source);
        let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
        assert!(
            !function
                .blocks
                .iter()
                .flat_map(|block| &block.ops)
                .any(|op| matches!(
                    op.instr,
                    AirInstr::Unary {
                        op: UnaryOp::Not,
                        ..
                    }
                )),
            "expression {expression:?} must fold: {:?}",
            function.blocks
        );
        assert_eq!(
            returned_const_value(&module, "Ф"),
            AirConst::Bool(expected),
            "expression {expression:?}"
        );
    }
}

#[test]
fn does_not_fold_tobool_of_invalid_number_literal() {
    let condition = "1e100000";
    let source = format!(
        "Функция Ф()\nЕсли {condition} Тогда\nВозврат 1;\nИначе\nВозврат 2;\nКонецЕсли;\nКонецФункции"
    );
    let text = SourceText::new(SourceId(0), "opt_invalid.os", &source);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "opt");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    let module = optimize_module(&lowered.module);
    assert_eq!(module.validate(), Ok(()), "{:?}", module.validate());
    let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
    assert!(
        function
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })),
        "condition {condition:?} must keep its runtime decode error: {:?}",
        function.blocks
    );
}

fn folded_return(expression: &str) -> AirModule {
    let source = format!("Функция Ф()\nВозврат {expression};\nКонецФункции");
    optimize(&source)
}

#[test]
fn folds_decimal_and_mixed_numeric_arithmetic() {
    let cases = [
        ("0.1 + 0.2", "0.3"),
        ("1 / 2", "0.5"),
        ("4 / 2", "2"),
        ("1 + 0.5", "1.5"),
        ("0.5 + 0.5", "1.0"),
        ("5.5 % 2", "1.5"),
        ("-5.5 % 2", "-1.5"),
        ("9223372036854775807 + 1", "9223372036854775808.0"),
        ("-9223372036854775808", "-9223372036854775808.0"),
        ("1e2 + 0.5", "100.5"),
        ("7 % 3", "1"),
        ("1.5 * 2", "3.0"),
        ("3.0 - 1.5", "1.5"),
    ];
    for (expression, expected) in cases {
        let module = folded_return(expression);
        let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
        assert!(
            !function
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op.instr, AirInstr::Binary { .. } | AirInstr::Unary { .. })),
            "expression {expression:?} must fold: {:?}",
            function.blocks
        );
        assert_eq!(
            returned_const_value(&module, "Ф"),
            AirConst::Number(expected.to_string()),
            "expression {expression:?}"
        );
    }
}

#[test]
fn folds_numeric_and_string_comparisons() {
    let cases = [
        ("0.1 + 0.2 = 0.3", true),
        ("1 = 1.0", true),
        ("1 <> 1.5", true),
        ("0.1 < 0.2", true),
        ("2.5 >= 2", true),
        ("2 < 2.0", false),
        ("\"a\" = \"a\"", true),
        ("\"a\" <> \"b\"", true),
        ("\"a\" < \"b\"", true),
        ("\"b\" <= \"a\"", false),
        ("\"a\" >= \"b\"", false),
        ("\"a\" > \"b\"", false),
        ("\"a\" + \"\" = \"a\"", true),
        ("\"a\"\"b\" = \"a\"\"b\"", true),
    ];
    for (expression, expected) in cases {
        let module = folded_return(expression);
        let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
        assert!(
            !function
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op.instr, AirInstr::Binary { .. } | AirInstr::Unary { .. })),
            "expression {expression:?} must fold: {:?}",
            function.blocks
        );
        assert_eq!(
            returned_const_value(&module, "Ф"),
            AirConst::Bool(expected),
            "expression {expression:?}"
        );
    }
}

#[test]
fn folds_string_literals_over_decoded_values() {
    let cases = [
        ("\"a\"\"b\" + \"c\"", "\"a\"\"bc\""),
        ("\"a\" \"b\" + \"c\"", "\"a\n|bc\""),
        ("\"a\n|b\" + \"c\"", "\"a\n|bc\""),
        ("\"\" + \"\"", "\"\""),
        ("\"a\" + \"\" + \"b\"", "\"ab\""),
    ];
    for (expression, expected) in cases {
        let module = folded_return(expression);
        let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
        assert!(
            !function
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op.instr, AirInstr::Binary { .. } | AirInstr::Unary { .. })),
            "expression {expression:?} must fold: {:?}",
            function.blocks
        );
        assert_eq!(
            returned_const_value(&module, "Ф"),
            AirConst::String(expected.to_string()),
            "expression {expression:?}"
        );
    }
}

#[test]
fn does_not_fold_numeric_errors_or_overflow() {
    for expression in [
        "1 / 0",
        "1.0 / 0.0",
        "1e38 + 1e38",
        "1e30 * 1e30",
        "5.5 % 0",
    ] {
        let module = folded_return(expression);
        let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
        assert!(
            function
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op.instr, AirInstr::Binary { .. } | AirInstr::Unary { .. })),
            "expression {expression:?} must stay dynamic to keep its runtime error: {:?}",
            function.blocks
        );
    }
}
