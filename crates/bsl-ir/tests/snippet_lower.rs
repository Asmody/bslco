use bsl_ir::{
    encode_module, lower_snippet_expression, lower_snippet_statements, optimize_module,
    AirCallTarget, AirConst, AirInstr, AirModule, AirTerminator,
};
use bsl_semantics::{
    bind_snippet_expression, bind_snippet_statements, ContextRegistry, HirExpr, HirStmt,
};
use bsl_syntax::{parse_code_batch, parse_expression, Expr, SourceId, SourceText, Stmt};

fn parse_expr(src: &str) -> Expr {
    let source = SourceText::new(SourceId(0), "eval", src);
    let (expr, diagnostics) = parse_expression(&source);
    assert!(diagnostics.is_empty(), "parse diagnostics: {diagnostics:?}");
    expr.expect("expression")
}

fn parse_stmts(src: &str) -> Vec<Stmt> {
    let source = SourceText::new(SourceId(0), "eval", src);
    let output = parse_code_batch(&source);
    assert!(
        output.diagnostics.is_empty(),
        "parse diagnostics: {:?}",
        output.diagnostics
    );
    output.statements
}

fn lower_expr(src: &str) -> AirModule {
    let bound = bind_snippet_expression(&parse_expr(src), &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let expr: HirExpr = bound.expression.expect("expression");
    let lowered = lower_snippet_expression(&expr, "eval");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.module.validate(), Ok(()));
    lowered.module
}

fn lower_stmts(src: &str) -> AirModule {
    let bound = bind_snippet_statements(&parse_stmts(src), &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let stmts: Vec<HirStmt> = bound.statements;
    let lowered = lower_snippet_statements(&stmts, "eval");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.module.validate(), Ok(()));
    lowered.module
}

fn instrs(module: &AirModule) -> Vec<&AirInstr> {
    module
        .functions
        .iter()
        .flat_map(|function| function.blocks.iter())
        .flat_map(|block| block.ops.iter().map(|op| &op.instr))
        .collect()
}

fn terminators(module: &AirModule) -> Vec<&AirTerminator> {
    module
        .functions
        .iter()
        .flat_map(|function| function.blocks.iter())
        .map(|block| &block.terminator)
        .collect()
}

#[test]
fn snippet_expression_lowers_identifiers_to_eval_names() {
    let module = lower_expr("x + 1");
    assert_eq!(module.name, "eval");
    assert_eq!(module.functions.len(), 1);
    let function = &module.functions[0];
    assert_eq!(function.name, "$eval");
    assert_eq!(function.id, 0);
    assert_eq!(function.entry, 0);
    assert!(instrs(&module)
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameGet { dest: 0, name } if name == "x")));
    assert!(matches!(
        terminators(&module).last(),
        Some(AirTerminator::Return { value: Some(_) })
    ));
    let bytecode = encode_module(&module).expect("encode");
    bytecode.validate().expect("validate bytecode");
}

#[test]
fn snippet_statements_lower_declares_assignments_and_byref_calls() {
    let module = lower_stmts("Перем А, Б; Лок = А + 1; Проц(Лок);");
    let all = instrs(&module);
    assert!(all
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameDeclare { name } if name == "А")));
    assert!(all
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameDeclare { name } if name == "Б")));
    assert!(all
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameSet { name, .. } if name == "Лок")));
    assert!(all
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameGet { name, .. } if name == "А")));
    let call_args = all
        .iter()
        .find_map(|instr| match instr {
            AirInstr::Call {
                target: AirCallTarget::EvalName { name },
                args,
                ..
            } if name == "Проц" => Some((args.clone(), args.len())),
            _ => None,
        })
        .expect("call target EvalName Проц");
    assert_eq!(call_args.1, 1);
    let arg = call_args.0[0];
    assert!(all.iter().any(|instr| matches!(
        instr,
        AirInstr::EvalNameRef { dest, name } if *dest == arg && name == "Лок"
    )));
    assert!(matches!(
        terminators(&module).last(),
        Some(AirTerminator::Return { value: None })
    ));
}

#[test]
fn snippet_for_uses_eval_name_counter_and_temp_to_slot() {
    let module = lower_stmts("Для й = 1 По 3 Цикл КонецЦикла;");
    let all = instrs(&module);
    assert_eq!(
        all.iter()
            .filter(|instr| matches!(instr, AirInstr::EvalNameSet { name, .. } if name == "й"))
            .count(),
        2
    );
    assert_eq!(
        all.iter()
            .filter(|instr| matches!(instr, AirInstr::EvalNameGet { name, .. } if name == "й"))
            .count(),
        2
    );
    assert!(module.functions[0]
        .slots
        .iter()
        .any(|slot| slot.name.starts_with("$for_to")));

    let optimized = optimize_module(&module);
    let optimized_ops = instrs(&optimized);
    assert!(optimized_ops
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameGet { name, .. } if name == "й")));
    assert!(optimized_ops
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameSet { name, .. } if name == "й")));
}

fn raise_message(module: &AirModule, block_index: usize) -> (String, Option<u32>) {
    let block = &module.functions[0].blocks[block_index];
    let AirTerminator::Raise {
        value: Some(reg),
        unwind,
        ..
    } = block.terminator
    else {
        panic!("expected Raise terminator in block {block_index}");
    };
    let message = block
        .ops
        .iter()
        .find_map(|op| match &op.instr {
            AirInstr::Const {
                dest,
                value: AirConst::String(raw),
            } if *dest == reg => Some(raw.clone()),
            _ => None,
        })
        .expect("raise message constant");
    (message, unwind)
}

#[test]
fn snippet_return_raises_a_catchable_error() {
    let module = lower_stmts("Возврат 1;");
    let (message, unwind) = raise_message(&module, 0);
    assert!(message.contains("Возврат"), "{message}");
    assert_eq!(unwind, None);
    assert!(!instrs(&module)
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameGet { .. })));

    let module = lower_stmts("Попытка Возврат 1; Исключение КонецПопытки;");
    let caught = module.functions[0]
        .blocks
        .iter()
        .enumerate()
        .find_map(|(index, _)| {
            let (message, unwind) = raise_message(&module, index);
            message.contains("Возврат").then_some(unwind)
        })
        .expect("return raise");
    assert!(caught.is_some(), "Return inside Try must be catchable");
}

#[test]
fn snippet_break_continue_outside_loop_raise_uncatchable_errors() {
    for (src, needle) in [
        ("Прервать;", "Прервать"),
        ("Продолжить;", "Продолжить"),
        ("Попытка Прервать; Исключение КонецПопытки;", "Прервать"),
        ("Попытка Продолжить; Исключение КонецПопытки;", "Продолжить"),
    ] {
        let module = lower_stmts(src);
        let found = module.functions[0]
            .blocks
            .iter()
            .enumerate()
            .find_map(|(index, _)| {
                let block = &module.functions[0].blocks[index];
                let AirTerminator::Raise {
                    value: Some(_),
                    unwind,
                    ..
                } = block.terminator
                else {
                    return None;
                };
                let block = &module.functions[0].blocks[index];
                block
                    .ops
                    .iter()
                    .any(|op| matches!(&op.instr, AirInstr::Const { value: AirConst::String(raw), .. } if raw.contains(needle)))
                    .then_some(unwind)
            })
            .expect("raise terminator");
        assert_eq!(found, None, "{src}: break/continue must not be catchable");
    }
}

#[test]
fn snippet_unsupported_statements_raise_exact_messages() {
    for (src, expected) in [
        ("Перейти ~М;", "Операция не поддерживается: Перейти"),
        ("~М:", "Операция не поддерживается: Метка"),
    ] {
        let module = lower_stmts(src);
        let found = module.functions[0]
            .blocks
            .iter()
            .find_map(|block| {
                let AirTerminator::Raise {
                    value: Some(reg), ..
                } = block.terminator
                else {
                    return None;
                };
                block.ops.iter().find_map(|op| match &op.instr {
                    AirInstr::Const {
                        dest,
                        value: AirConst::String(raw),
                    } if *dest == reg => Some(raw.clone()),
                    _ => None,
                })
            })
            .expect("raise constant");
        assert!(found.contains(expected), "{src}: {found}");
    }
}

#[test]
fn snippet_optimizer_preserves_eval_name_instructions() {
    let module = lower_stmts("х;");
    let optimized = optimize_module(&module);
    assert!(instrs(&optimized)
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameGet { name, .. } if name == "х")));

    let module = lower_stmts("Лок = 1;");
    let optimized = optimize_module(&module);
    assert!(instrs(&optimized)
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameSet { name, .. } if name == "Лок")));

    let module = lower_expr("х");
    let optimized = optimize_module(&module);
    assert!(instrs(&optimized)
        .iter()
        .any(|instr| matches!(instr, AirInstr::EvalNameGet { name, .. } if name == "х")));
}

#[test]
fn snippet_validation_rejects_empty_eval_names_and_bad_registers() {
    let mut module = lower_stmts("Перем А;");
    module.functions[0].blocks[0].ops[0].instr = AirInstr::EvalNameDeclare {
        name: String::new(),
    };
    let errors = module.validate().expect_err("empty name must fail");
    assert!(errors
        .iter()
        .any(|error| error.code == "air.empty_eval_name"));

    let mut module = lower_stmts("Перем А;");
    module.functions[0].blocks[0].ops[0].instr = AirInstr::EvalNameGet {
        dest: 99,
        name: "А".to_string(),
    };
    let errors = module.validate().expect_err("bad register must fail");
    assert!(errors.iter().any(|error| error.code == "air.bad_value"));

    let module = lower_stmts("Перем А;");
    assert!(encode_module(&module).is_ok());
}
