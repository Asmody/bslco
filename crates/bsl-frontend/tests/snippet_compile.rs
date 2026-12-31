use bsl_frontend::{compile_snippet, SnippetKind};
use bsl_ir::BytecodeInstr;
use bsl_semantics::ContextRegistry;

fn compile_ok(kind: SnippetKind, source: &str) -> bsl_ir::BytecodeModule {
    let registry = ContextRegistry::new();
    let compiled = compile_snippet(kind, source, &registry)
        .unwrap_or_else(|error| panic!("compile {source:?} failed: {error}"));
    assert_eq!(compiled.kind, kind);
    assert_eq!(compiled.source_text, source);
    compiled
        .bytecode
        .validate()
        .unwrap_or_else(|errors| panic!("bytecode invalid for {source:?}: {errors:?}"));
    compiled.bytecode
}

#[test]
fn compiles_basic_snippet_expressions() {
    for source in ["1 + 2", "Лок + Парам", "Ф(1)", "Объект.Метод(А)"] {
        let bytecode = compile_ok(SnippetKind::Expression, source);
        assert_eq!(bytecode.name, "eval");
        assert_eq!(bytecode.functions.len(), 1);
        let function = &bytecode.functions[0];
        assert_eq!(function.id, 0);
        assert_eq!(function.name, "$eval");
        assert_eq!(function.entry_pc, 0);
    }

    let bytecode = compile_ok(SnippetKind::Expression, "Ф(1)");
    let function = &bytecode.functions[0];
    assert!(function.ops.iter().any(|op| matches!(
        &op.instr,
        BytecodeInstr::Call {
            target: bsl_ir::BytecodeCallTarget::EvalName { name },
            ..
        } if name.as_ref() == "Ф"
    )));

    let bytecode = compile_ok(SnippetKind::Expression, "Объект.Метод(А)");
    let function = &bytecode.functions[0];
    assert!(function.ops.iter().any(|op| matches!(
        &op.instr,
        BytecodeInstr::Call {
            target: bsl_ir::BytecodeCallTarget::Dynamic(_),
            ..
        }
    )));
    assert!(function.ops.iter().any(|op| matches!(
        &op.instr,
        BytecodeInstr::MemberGet { name, .. } if name.as_ref() == "Метод"
    )));
    assert!(function.ops.iter().any(
        |op| matches!(&op.instr, BytecodeInstr::EvalNameRef { name, .. } if name.as_ref() == "А")
    ));
}

#[test]
fn compiles_snippet_statements_constructs() {
    for source in [
        "Если Истина Тогда А = 1; КонецЕсли;",
        "Пока Ложь Цикл Прервать; КонецЦикла;",
        "Для Сч = 1 По 3 Цикл КонецЦикла;",
        "Для Каждого Элемент Из М Цикл КонецЦикла;",
        "Попытка ВызватьИсключение \"х\"; Исключение КонецПопытки;",
        "Перем А, Б;",
    ] {
        let bytecode = compile_ok(SnippetKind::Statements, source);
        assert_eq!(bytecode.name, "eval");
        assert_eq!(bytecode.functions.len(), 1);
        assert_eq!(bytecode.functions[0].name, "$eval");
    }

    let bytecode = compile_ok(SnippetKind::Statements, "Перем А, Б;");
    for name in ["А", "Б"] {
        assert!(bytecode.functions[0].ops.iter().any(|op| matches!(
            &op.instr,
            BytecodeInstr::EvalNameDeclare { name: actual } if actual.as_ref() == name
        )));
    }
}

#[test]
fn snippet_parse_errors_keep_legacy_text() {
    let registry = ContextRegistry::new();
    let error = compile_snippet(SnippetKind::Expression, "1 +", &registry)
        .expect_err("parse error expected");
    assert_eq!(
        error.message,
        "Ошибка разбора кода: parse.expected_expression: Ожидалось выражение, получено '' (строка 1, столбец 4)"
    );

    let error = compile_snippet(SnippetKind::Statements, "А = ;", &registry)
        .expect_err("parse error expected");
    assert!(
        error.message.starts_with("Ошибка разбора кода: "),
        "{}",
        error.message
    );
    assert!(
        error.message.contains("(строка 1, столбец "),
        "{}",
        error.message
    );
}

#[test]
fn snippet_typedbsl_literals_are_rejected_with_exact_message() {
    for source in ["[1, 2]", "{А: 1}"] {
        let registry = ContextRegistry::new();
        let error = compile_snippet(SnippetKind::Expression, source, &registry)
            .expect_err("TypedBSL literal must be rejected");
        assert_eq!(
            error.message,
            "Литералы TypedBSL не поддерживаются в Вычислить"
        );
    }
}

#[test]
fn snippet_long_left_associative_chain_does_not_abort() {
    let source = format!("{}1", "1 + ".repeat(100_000));
    let registry = ContextRegistry::new();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compile_snippet(SnippetKind::Expression, &source, &registry)
    }));
    assert!(result.is_ok(), "compilation must not panic or abort");
}
