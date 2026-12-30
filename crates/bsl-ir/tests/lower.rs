use bsl_ir::*;
use bsl_semantics::{
    bind_module, ContextRegistry, HirCallTarget, HirExpr, HirModule, HirStmt, SymbolTable,
};
use bsl_syntax::{parse_module, BinaryOp, SourceId, SourceText, Span};

fn lower(src: &str) -> LowerResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse: {:?}",
        parsed.diagnostics
    );
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    let result = bind_module(&parsed.module, &registry);
    assert!(
        result.diagnostics.is_empty(),
        "bind: {:?}",
        result.diagnostics
    );
    let lowered = lower_module(&result.module, "test");
    assert_eq!(
        lowered.module.validate(),
        Ok(()),
        "{:?}",
        lowered.module.validate()
    );
    lowered
}

fn lower_with_hir(src: &str) -> (HirModule, LowerResult) {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse: {:?}",
        parsed.diagnostics
    );
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    let result = bind_module(&parsed.module, &registry);
    assert!(
        result.diagnostics.is_empty(),
        "bind: {:?}",
        result.diagnostics
    );
    let lowered = lower_module(&result.module, "test");
    assert_eq!(
        lowered.module.validate(),
        Ok(()),
        "{:?}",
        lowered.module.validate()
    );
    (result.module, lowered)
}

fn fn_body<'a>(lower: &'a LowerResult, name: &str) -> Vec<&'a AirInstr> {
    let f = lower
        .module
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap();
    f.blocks
        .iter()
        .flat_map(|b| b.ops.iter().map(|o| &o.instr))
        .collect()
}

fn find_function<'a>(lower: &'a LowerResult, name: &str) -> &'a AirFunction {
    lower
        .module
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap()
}

#[test]
fn lowers_globals_locals_arithmetic_and_calls() {
    let result = lower(
        "Перем Глоб;\n\
         Функция Ф(П)\n\
             А = П + 1;\n\
             Глоб = А;\n\
             Возврат Удвоить(А);\n\
         КонецФункции\n\
         Функция Удвоить(Х)\n\
             Возврат Х * 2;\n\
         КонецФункции",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = result
        .module
        .functions
        .iter()
        .find(|f| f.name == "Ф")
        .unwrap();
    let ops = fn_body(&result, "Ф");
    assert!(ops.iter().any(|i| matches!(
        i,
        AirInstr::Binary {
            op: bsl_syntax::BinaryOp::Add,
            ..
        }
    )));
    assert!(ops.iter().any(|i| matches!(
        i,
        AirInstr::SlotSet {
            slot: SlotRef::Global(_),
            ..
        }
    )));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Call { target: AirCallTarget::Method { name, .. }, .. } if name == "Удвоить")));
    assert!(f.name == "Ф");
}

#[test]
fn lowers_new_member_index_and_dynamic_calls() {
    let result = lower(
        "Процедура П(О)\n\
             М = Новый Массив(1, 2);\n\
             А = М[0];\n\
             Б = О.Поле;\n\
             В = М.Метод(1);\n\
             Г = Новый (О);\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let ops = fn_body(&result, "П");
    assert!(ops.iter().any(|i| matches!(i, AirInstr::New { type_ref: AirNewType::Resolved { name, .. }, .. } if name == "Массив")));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::IndexGet { .. })));
    assert!(ops
        .iter()
        .any(|i| matches!(i, AirInstr::MemberGet { name, .. } if name == "Поле")));
    assert!(ops.iter().any(|i| matches!(
        i,
        AirInstr::Call {
            target: AirCallTarget::Dynamic(_),
            ..
        }
    )));
    assert!(ops.iter().any(|i| matches!(
        i,
        AirInstr::New {
            type_ref: AirNewType::Dynamic(_),
            ..
        }
    )));
}

#[test]
fn lowers_ternary_and_short_circuit_with_branches_and_temps() {
    let result = lower(
        "Функция Ф(А, Б, В)\n\
             Х = Истина И (А = Б);\n\
             У = Ложь ИЛИ (А = В);\n\
             Возврат ?(Х, У, А);\n\
         КонецФункции",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = result
        .module
        .functions
        .iter()
        .find(|f| f.name == "Ф")
        .unwrap();
    let branch_count = f
        .blocks
        .iter()
        .filter(|b| matches!(b.terminator, AirTerminator::Branch { .. }))
        .count();
    assert!(
        branch_count >= 3,
        "expected ternary and short-circuit branches, got {branch_count}"
    );
    let has_to_bool = f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .any(|o| matches!(o.instr, AirInstr::ToBool { .. }));
    assert!(has_to_bool);
}

#[test]
fn lowers_if_while_for_foreach_and_iterators() {
    let result = lower(
        "Перем Массив;\n\
         Процедура П(Условие)\n\
             Если Условие Тогда\n\
                 А = 1;\n\
             ИначеЕсли Ложь Тогда\n\
                 А = 2;\n\
             Иначе\n\
                 А = 3;\n\
             КонецЕсли;\n\
             Пока Условие Цикл\n\
                 Продолжить;\n\
                 Прервать;\n\
             КонецЦикла;\n\
             Для Индекс = 1 По 3 Цикл\n\
                 А = Индекс;\n\
             КонецЦикла;\n\
             Для Каждого Эл Из Массив Цикл\n\
                 А = Эл;\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let ops = fn_body(&result, "П");
    assert!(ops
        .iter()
        .any(|i| matches!(i, AirInstr::IteratorCreate { .. })));
    assert!(ops
        .iter()
        .any(|i| matches!(i, AirInstr::IteratorNext { .. })));
    assert!(ops
        .iter()
        .any(|i| matches!(i, AirInstr::IteratorClose { .. })));
    assert!(
        ops.iter()
            .filter(|i| matches!(
                i,
                AirInstr::Binary {
                    op: bsl_syntax::BinaryOp::Le,
                    ..
                }
            ))
            .count()
            >= 1
    );
}

#[test]
fn lowers_try_raise_and_sets_unwind_edges() {
    let result = lower(
        "Процедура П()\n\
             Попытка\n\
                 А = 1 / 0;\n\
                 ВызватьИсключение \"ошибка\";\n\
             Исключение\n\
                 Б = 2;\n\
                 ВызватьИсключение;\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = result
        .module
        .functions
        .iter()
        .find(|f| f.name == "П")
        .unwrap();
    let catch_blocks: Vec<_> = f
        .blocks
        .iter()
        .filter(|b| {
            b.ops
                .iter()
                .any(|o| matches!(o.instr, AirInstr::CatchException { .. }))
        })
        .map(|b| b.id)
        .collect();
    assert_eq!(catch_blocks.len(), 1);
    assert!(f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .any(|o| matches!(o.unwind, Some(t) if t == catch_blocks[0])));
    assert!(f.blocks.iter().any(|b| matches!(b.terminator, AirTerminator::Raise { unwind: Some(t), .. } if t == catch_blocks[0])));
    assert!(f
        .blocks
        .iter()
        .any(|b| matches!(b.terminator, AirTerminator::Raise { value: None, .. })));
}

#[test]
fn lowers_goto_labels_handlers_execute_and_reports_bad_targets() {
    let result = lower(
        "Перем Событие;\n\
         Процедура Обработчик()\n\
         КонецПроцедуры\n\
         Процедура П()\n\
             Перейти ~Метка;\n\
             Выполнить \"А = 1\";\n\
             ДобавитьОбработчик Событие, Обработчик;\n\
             УдалитьОбработчик Событие, Обработчик;\n\
             ~Метка:\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let ops = fn_body(&result, "П");
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Execute { .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::AddHandler { .. })));
    assert!(ops
        .iter()
        .any(|i| matches!(i, AirInstr::RemoveHandler { .. })));

    let text = SourceText::new(
        SourceId(0),
        "bad.os",
        "Процедура П()\nПерейти ~Нет;\nПрервать;\nКонецПроцедуры",
    );
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let bad = lower_module(&bound.module, "bad");
    let codes: Vec<_> = bad.diagnostics.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"air.unknown_label"), "{codes:?}");
    assert!(codes.contains(&"air.break_outside_loop"), "{codes:?}");
}

#[test]
fn lower_assign_evaluates_target_before_rhs() {
    let result = lower(
        "Перем А;\n\
         Функция Ф()\n\
             Возврат 1;\n\
         КонецФункции\n\
         Функция Г()\n\
             Возврат 2;\n\
         КонецФункции\n\
         Функция Об()\n\
             Возврат Неопределено;\n\
         КонецФункции\n\
         Процедура П()\n\
             А[Ф()] = Г();\n\
             Об().Поле = Г();\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let ops = fn_body(&result, "П");
    let calls: Vec<_> = ops
        .iter()
        .filter_map(|instr| match instr {
            AirInstr::Call {
                target: AirCallTarget::Method { name, .. },
                ..
            } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(calls, vec!["Ф", "Г", "Об", "Г"]);
    let index_set_pos = ops
        .iter()
        .position(|i| matches!(i, AirInstr::IndexSet { .. }))
        .expect("IndexSet");
    let member_set_pos = ops
        .iter()
        .position(|i| matches!(i, AirInstr::MemberSet { .. }))
        .expect("MemberSet");
    assert!(index_set_pos > 1, "{index_set_pos}");
    assert!(
        member_set_pos > index_set_pos,
        "{member_set_pos} <= {index_set_pos}"
    );
}

#[test]
fn lower_for_initializes_counter_before_evaluating_bound() {
    let result = lower(
        "Функция Начало()\n\
             Возврат 1;\n\
         КонецФункции\n\
         Функция Конец()\n\
             Возврат 3;\n\
         КонецФункции\n\
         Процедура П()\n\
             Для Сч = Начало() По Конец() Цикл\n\
                 Сч = Сч;\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = find_function(&result, "П");
    let ops = fn_body(&result, "П");
    let counter_slot = f
        .slots
        .iter()
        .position(|s| s.name == "Сч")
        .expect("counter slot");
    let counter_slot = SlotRef::Local(counter_slot as SlotId);
    let start_call = ops
        .iter()
        .position(|i| {
            matches!(
                i,
                AirInstr::Call { target: AirCallTarget::Method { name, .. }, .. }
                    if name == "Начало"
            )
        })
        .expect("Начало call");
    let counter_init = ops
        .iter()
        .position(|i| matches!(i, AirInstr::SlotSet { slot, .. } if *slot == counter_slot))
        .expect("counter init");
    let end_call = ops
        .iter()
        .position(|i| {
            matches!(
                i,
                AirInstr::Call { target: AirCallTarget::Method { name, .. }, .. }
                    if name == "Конец"
            )
        })
        .expect("Конец call");
    assert!(start_call < counter_init, "{start_call} >= {counter_init}");
    assert!(counter_init < end_call, "{counter_init} >= {end_call}");
}

#[test]
fn lower_invalid_assignment_target_skips_rhs() {
    let span = Span::new(SourceId(0), 0, 1);
    let hir = HirModule {
        imports: vec![],
        module_objects: std::collections::HashMap::new(),
        vars: vec![],
        methods: vec![],
        body: vec![HirStmt::Assign {
            target: HirExpr::Number {
                raw: "1".to_string(),
                span,
            },
            value: HirExpr::Call {
                target: HirCallTarget::Dynamic(Box::new(HirExpr::Number {
                    raw: "2".to_string(),
                    span,
                })),
                args: vec![],
                arg_modes: vec![],
                span,
            },
            span,
        }],
        symbols: SymbolTable::default(),
        span,
    };
    let lowered = lower_module(&hir, "t");
    assert!(
        lowered
            .diagnostics
            .iter()
            .any(|d| d.code == "air.invalid_assignment_target"),
        "{:?}",
        lowered.diagnostics
    );
    let ops = fn_body(&lowered, "$entry");
    assert!(
        !ops.iter().any(|i| matches!(i, AirInstr::Call { .. })),
        "{ops:?}"
    );
    assert_eq!(lowered.module.validate(), Ok(()));
}

#[test]
fn conditions_convert_to_bool_with_unwind_inside_try() {
    let result = lower(
        "Процедура П()\n\
             Попытка\n\
                 Если \"с\" Тогда\n\
                     А = 1;\n\
                 КонецЕсли;\n\
                 Пока \"у\" Цикл\n\
                     Прервать;\n\
                 КонецЦикла;\n\
                 Б = ?(\"т\", 1, 2);\n\
                 В = Истина И \"л\";\n\
                 Г = Истина ИЛИ \"п\";\n\
             Исключение\n\
                 А = 0;\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = find_function(&result, "П");
    let catch_id = f
        .blocks
        .iter()
        .find(|b| {
            b.ops
                .iter()
                .any(|o| matches!(o.instr, AirInstr::CatchException { .. }))
        })
        .expect("catch block")
        .id;
    let to_bool: Vec<_> = f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .filter(|o| matches!(o.instr, AirInstr::ToBool { .. }))
        .collect();
    assert_eq!(to_bool.len(), 7, "{to_bool:?}");
    for op in &to_bool {
        assert_eq!(
            op.unwind,
            Some(catch_id),
            "ToBool without catch unwind: {op:?}"
        );
    }
}

#[test]
fn throwing_reference_lookups_inside_try_unwind_to_handler() {
    let result = lower(
        "Функция Вспомогательная()\n\
             Возврат 1;\n\
         КонецФункции\n\
         Процедура П()\n\
             Попытка\n\
                 Ф = Вспомогательная;\n\
                 Т = ЭтотОбъект;\n\
             Исключение\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = find_function(&result, "П");
    let catch_id = f
        .blocks
        .iter()
        .find(|b| {
            b.ops
                .iter()
                .any(|o| matches!(o.instr, AirInstr::CatchException { .. }))
        })
        .expect("catch block")
        .id;
    let method_ref = f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|o| matches!(o.instr, AirInstr::MethodRef { .. }))
        .expect("MethodRef op");
    assert_eq!(method_ref.unwind, Some(catch_id));
    let this_op = f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|o| matches!(o.instr, AirInstr::This { .. }))
        .expect("This op");
    assert_eq!(this_op.unwind, Some(catch_id));
}

#[test]
fn return_inside_foreach_closes_iterator() {
    let result = lower(
        "Процедура П(М)\n\
             Для Каждого Эл Из М Цикл\n\
                 Возврат;\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = find_function(&result, "П");
    let return_blocks: Vec<_> = f
        .blocks
        .iter()
        .filter(|b| matches!(b.terminator, AirTerminator::Return { .. }))
        .collect();
    let return_block = return_blocks
        .iter()
        .find(|b| {
            b.ops
                .iter()
                .any(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
        })
        .expect("return block with iterator close");
    let close = return_block
        .ops
        .iter()
        .find(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
        .expect("close op");
    assert_eq!(
        close.unwind, None,
        "unexpected own cleanup unwind: {close:?}"
    );
}

#[test]
fn foreach_cleanup_handles_body_exception_before_try_handler() {
    let result = lower(
        "Процедура П(М)\n\
             Попытка\n\
                 Для Каждого Эл Из М Цикл\n\
                     А = 1 + 2;\n\
                 КонецЦикла;\n\
             Исключение\n\
                 Б = 0;\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = find_function(&result, "П");
    let catch = f
        .blocks
        .iter()
        .find(|b| {
            b.ops
                .iter()
                .any(|o| matches!(o.instr, AirInstr::CatchException { .. }))
        })
        .expect("catch block");
    assert!(catch.handler);
    let cleanup = f
        .blocks
        .iter()
        .find(|b| {
            b.id != catch.id
                && b.handler
                && b.ops
                    .iter()
                    .any(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
                && matches!(
                    b.terminator,
                    AirTerminator::Raise { value: None, unwind: Some(t), .. } if t == catch.id
                )
        })
        .expect("foreach cleanup handler targeting catch");
    let body_op = f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|o| {
            matches!(
                o.instr,
                AirInstr::Binary {
                    op: BinaryOp::Add,
                    ..
                }
            )
        })
        .expect("body Binary op");
    assert_eq!(body_op.unwind, Some(cleanup.id), "{body_op:?}");
    assert_ne!(body_op.unwind, Some(catch.id));
    assert!(cleanup
        .ops
        .iter()
        .any(|o| matches!(o.instr, AirInstr::IteratorClose { .. })));
}

#[test]
fn goto_out_of_foreach_closes_iterator() {
    let result = lower(
        "Процедура П(М)\n\
             Для Каждого Эл Из М Цикл\n\
                 Перейти ~Метка;\n\
             КонецЦикла;\n\
             ~Метка:\n\
             А = 1;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = find_function(&result, "П");
    let label_block = f
        .blocks
        .iter()
        .find(|b| {
            b.ops.iter().any(|o| {
                matches!(o.instr, AirInstr::Const { value: AirConst::Number(ref n), .. } if n == "1")
            })
        })
        .expect("label block")
        .id;
    let goto_block = f.blocks.iter().find(|b| {
        matches!(b.terminator, AirTerminator::Jump(t) if t == label_block)
            && b.ops
                .iter()
                .any(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
    });
    let goto_block = goto_block.unwrap_or_else(|| {
        panic!("goto block closing iterator not found: {:#?}", f.blocks);
    });
    let close = goto_block
        .ops
        .iter()
        .find(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
        .expect("close op");
    assert_eq!(
        close.unwind, None,
        "unexpected own cleanup unwind: {close:?}"
    );
}

#[test]
fn nested_foreach_iterator_cleanup_chain_validates() {
    let result = lower(
        "Процедура П(М, Н)\n\
             Для Каждого А Из М Цикл\n\
                 Для Каждого Б Из Н Цикл\n\
                     Х = 1 + 2;\n\
                 КонецЦикла;\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = find_function(&result, "П");
    let cleanups: Vec<_> = f
        .blocks
        .iter()
        .filter(|b| b.handler && matches!(b.terminator, AirTerminator::Raise { value: None, .. }))
        .collect();
    assert_eq!(cleanups.len(), 2, "{cleanups:?}");
    let inner_cleanup = cleanups
        .iter()
        .find(|b| {
            matches!(
                b.terminator,
                AirTerminator::Raise { value: None, unwind: Some(t), .. } if t != b.id
            )
        })
        .expect("inner cleanup");
    let outer_cleanup = cleanups
        .iter()
        .find(|b| {
            matches!(
                b.terminator,
                AirTerminator::Raise {
                    value: None,
                    unwind: None,
                    ..
                }
            )
        })
        .expect("outer cleanup");
    assert!(matches!(
        inner_cleanup.terminator,
        AirTerminator::Raise { value: None, unwind: Some(t), .. } if t == outer_cleanup.id
    ));
    assert!(inner_cleanup
        .ops
        .iter()
        .any(|o| matches!(o.instr, AirInstr::IteratorClose { .. })));
    assert!(outer_cleanup
        .ops
        .iter()
        .any(|o| matches!(o.instr, AirInstr::IteratorClose { .. })));
    let body_op = f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|o| {
            matches!(
                o.instr,
                AirInstr::Binary {
                    op: BinaryOp::Add,
                    ..
                }
            )
        })
        .expect("body Binary op");
    assert_eq!(body_op.unwind, Some(inner_cleanup.id));
    assert_eq!(result.module.validate(), Ok(()));
}

#[test]
fn call_lowering_emits_ref_ops_for_byref_args_and_value_ops_otherwise() {
    let result = lower(
        "Перем Об, М;\n\
         Процедура Изменить(А)\n\
         КонецПроцедуры\n\
         Функция Значение(Знач А)\n\
             Возврат А;\n\
         КонецФункции\n\
         Процедура П(Х)\n\
             Изменить(Х);\n\
             Изменить(Об.Поле);\n\
             Изменить(М[1]);\n\
             Значение(Х);\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let ops = fn_body(&result, "П");
    assert_eq!(
        ops.iter()
            .filter(|i| matches!(i, AirInstr::RefMakeSlot { .. }))
            .count(),
        1
    );
    assert_eq!(
        ops.iter()
            .filter(|i| matches!(i, AirInstr::RefMakeMember { .. }))
            .count(),
        1
    );
    assert_eq!(
        ops.iter()
            .filter(|i| matches!(i, AirInstr::RefMakeIndex { .. }))
            .count(),
        1
    );
    assert!(ops
        .iter()
        .any(|i| matches!(i, AirInstr::RefMakeMember { name, .. } if name == "Поле")));
    let value_call_pos = ops
        .iter()
        .rposition(|i| matches!(i, AirInstr::Call { target: AirCallTarget::Method { name, .. }, .. } if name == "Значение"))
        .expect("Значение call");
    assert!(
        matches!(ops[value_call_pos - 1], AirInstr::SlotGet { .. }),
        "expected SlotGet before by-value call, got {:?}",
        ops[value_call_pos - 1]
    );
}

#[test]
fn air_spans_and_annotations_are_preserved() {
    let (hir, result) = lower_with_hir(
        "&АннотацияПеременной\n\
         Перем Значение Экспорт;\n\
         &АннотацияМетода\n\
         Процедура Метод(\n\
             &АннотацияПараметра\n\
             Знач П = 1\n\
         )\n\
             А = 1;\n\
             Если П = 1 Тогда\n\
                 Б = 2;\n\
             КонецЕсли;\n\
             В = 3;\n\
         КонецПроцедуры",
    );
    assert_eq!(result.module.module_id, None);
    let global = &result.module.globals[0];
    assert_eq!(global.annotations.len(), 1);
    assert_eq!(global.annotations[0].name.name, "АннотацияПеременной");
    let f = find_function(&result, "Метод");
    assert_eq!(f.annotations.len(), 1);
    assert_eq!(f.annotations[0].name.name, "АннотацияМетода");
    assert_eq!(f.params[0].annotations.len(), 1);
    assert_eq!(f.params[0].annotations[0].name.name, "АннотацияПараметра");

    let hir_method = &hir.methods[0];
    let stmt_assign_a = &hir_method.body[0];
    let stmt_if = &hir_method.body[1];
    let stmt_assign_v = &hir_method.body[2];
    let inner_assign_b = match stmt_if {
        HirStmt::If { branches, .. } => &branches[0].1[0],
        other => panic!("expected if, got {other:?}"),
    };
    let ops: Vec<_> = f.blocks.iter().flat_map(|b| &b.ops).collect();
    let assign_a_ops: Vec<_> = ops
        .iter()
        .filter(|o| o.span == stmt_assign_a.span())
        .collect();
    assert_eq!(assign_a_ops.len(), 2, "Const + SlotSet for A = 1");
    let assign_v_ops: Vec<_> = ops
        .iter()
        .filter(|o| o.span == stmt_assign_v.span())
        .collect();
    assert_eq!(assign_v_ops.len(), 2, "Const + SlotSet for V = 3");
    assert_ne!(assign_a_ops[0].span, assign_v_ops[0].span);
    let inner_ops: Vec<_> = ops
        .iter()
        .filter(|o| o.span == inner_assign_b.span())
        .collect();
    assert_eq!(inner_ops.len(), 2, "Const + SlotSet for B = 2");
    assert!(f
        .blocks
        .iter()
        .any(|b| b.span == stmt_if.span() && b.span != f.span));
    assert_ne!(stmt_assign_a.span(), f.span);
}

#[test]
fn nested_lowering_restores_enclosing_statement_spans() {
    let (hir, result) = lower_with_hir(
        "Процедура ЕслиТест(А)\n\
             Если А Тогда\n\
                 Б = 1;\n\
             ИначеЕсли А = 2 Тогда\n\
                 В = 3;\n\
             КонецЕсли;\n\
         КонецПроцедуры\n\
         Процедура ДляТест()\n\
             Для Сч = 1 По 3 Цикл\n\
                 Х = 5;\n\
             КонецЦикла;\n\
         КонецПроцедуры\n\
         Процедура ЦиклТест(М)\n\
             Для Каждого Эл Из М Цикл\n\
                 Х = 6;\n\
             КонецЦикла;\n\
         КонецПроцедуры\n\
         Процедура ПопыткаТест()\n\
             Попытка\n\
                 Х = 7;\n\
             Исключение\n\
                 Х = 8;\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    let if_span = hir.methods[0].body[0].span();
    let if_f = find_function(&result, "ЕслиТест");
    let num2 = if_f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|o| matches!(o.instr, AirInstr::Const { value: AirConst::Number(ref n), .. } if n == "2"))
        .expect("second condition const");
    assert_eq!(
        num2.span, if_span,
        "stale span on second condition: {num2:?}"
    );
    assert!(
        if_f.blocks.iter().filter(|b| b.span == if_span).count() >= 5,
        "expected all If branch/end block spans to be If span: {:?}",
        if_f.blocks
            .iter()
            .map(|b| (b.id, b.span))
            .collect::<Vec<_>>()
    );

    let for_span = hir.methods[1].body[0].span();
    let for_f = find_function(&result, "ДляТест");
    let inc_add = for_f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|o| {
            matches!(
                o.instr,
                AirInstr::Binary {
                    op: BinaryOp::Add,
                    ..
                }
            )
        })
        .expect("increment Add");
    assert_eq!(inc_add.span, for_span, "increment op span: {inc_add:?}");

    let foreach_span = hir.methods[2].body[0].span();
    let foreach_f = find_function(&result, "ЦиклТест");
    let closes: Vec<_> = foreach_f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .filter(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
        .collect();
    assert!(!closes.is_empty());
    for close in closes {
        assert_eq!(close.span, foreach_span, "iterator close span: {close:?}");
    }

    let try_span = hir.methods[3].body[0].span();
    let try_f = find_function(&result, "ПопыткаТест");
    let catch_op = try_f
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|o| matches!(o.instr, AirInstr::CatchException { .. }))
        .expect("CatchException");
    assert_eq!(catch_op.span, try_span, "catch span: {catch_op:?}");
}

#[test]
fn iterator_close_on_return_uses_outer_handler() {
    let result = lower(
        "Процедура П(М)\n\
             Попытка\n\
                 Для Каждого Эл Из М Цикл\n\
                     Возврат;\n\
                 КонецЦикла;\n\
             Исключение\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = find_function(&result, "П");
    let catch_id = f
        .blocks
        .iter()
        .find(|b| {
            b.ops
                .iter()
                .any(|o| matches!(o.instr, AirInstr::CatchException { .. }))
        })
        .expect("catch block")
        .id;
    let cleanup_id = f
        .blocks
        .iter()
        .find(|b| {
            b.handler
                && b.ops
                    .iter()
                    .any(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
                && matches!(
                    b.terminator,
                    AirTerminator::Raise { value: None, unwind: Some(t), .. } if t == catch_id
                )
        })
        .expect("iterator cleanup block")
        .id;
    let return_block = f
        .blocks
        .iter()
        .find(|b| {
            matches!(b.terminator, AirTerminator::Return { .. })
                && b.ops
                    .iter()
                    .any(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
        })
        .expect("return block with close");
    let close = return_block
        .ops
        .iter()
        .find(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
        .expect("close op");
    assert_eq!(
        close.unwind,
        Some(catch_id),
        "return close unwind: {close:?}"
    );
    assert_ne!(close.unwind, Some(cleanup_id));
}

#[test]
fn iterator_close_on_return_uses_outer_iterator_cleanup() {
    let result = lower(
        "Процедура П(М, Н)\n\
             Для Каждого А Из М Цикл\n\
                 Для Каждого Б Из Н Цикл\n\
                     Возврат;\n\
                 КонецЦикла;\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = find_function(&result, "П");
    let cleanups: Vec<_> = f
        .blocks
        .iter()
        .filter(|b| b.handler && matches!(b.terminator, AirTerminator::Raise { value: None, .. }))
        .collect();
    assert_eq!(cleanups.len(), 2, "{cleanups:?}");
    let outer_cleanup = cleanups
        .iter()
        .find(|b| {
            matches!(
                b.terminator,
                AirTerminator::Raise {
                    value: None,
                    unwind: None,
                    ..
                }
            )
        })
        .expect("outer cleanup");
    let inner_cleanup = cleanups
        .iter()
        .find(|b| {
            matches!(
                b.terminator,
                AirTerminator::Raise { value: None, unwind: Some(t), .. } if t == outer_cleanup.id
            )
        })
        .expect("inner cleanup");
    let return_block = f
        .blocks
        .iter()
        .find(|b| {
            matches!(b.terminator, AirTerminator::Return { .. })
                && b.ops
                    .iter()
                    .any(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
        })
        .expect("return block with close");
    let closes: Vec<_> = return_block
        .ops
        .iter()
        .filter(|o| matches!(o.instr, AirInstr::IteratorClose { .. }))
        .collect();
    assert_eq!(closes.len(), 2, "{closes:?}");
    assert_eq!(
        closes[0].unwind,
        Some(outer_cleanup.id),
        "inner close: {:?}",
        closes[0]
    );
    assert_eq!(closes[1].unwind, None, "outer close: {:?}", closes[1]);
    assert_ne!(closes[0].unwind, Some(inner_cleanup.id));
    assert_ne!(closes[1].unwind, Some(outer_cleanup.id));
}

#[test]
fn raise_span_propagates_to_bytecode_and_survives_optimization() {
    let source = "Процедура П()\n    ВызватьИсключение \"ошибка\";\nКонецПроцедуры";
    let text = SourceText::new(SourceId(0), "t.os", source);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "test");
    assert_eq!(lowered.module.validate(), Ok(()));

    let function = lowered
        .module
        .functions
        .iter()
        .find(|function| function.name == "П")
        .expect("function П");
    let raise_block = function
        .blocks
        .iter()
        .find(|block| {
            matches!(
                block.terminator,
                AirTerminator::Raise { value: Some(_), .. }
            )
        })
        .expect("explicit raise block");
    let span = match &raise_block.terminator {
        AirTerminator::Raise { span, .. } => *span,
        _ => unreachable!(),
    };
    assert_eq!(text.line_col(span.start).0, 2);
    assert!(
        source[span.start..span.end].starts_with("ВызватьИсключение"),
        "unexpected raise span slice: {:?}",
        &source[span.start..span.end]
    );

    let optimized = optimize_module(&lowered.module);
    let optimized_span = optimized
        .functions
        .iter()
        .find(|function| function.name == "П")
        .and_then(|function| {
            function
                .blocks
                .iter()
                .find_map(|block| match &block.terminator {
                    AirTerminator::Raise {
                        value: Some(_),
                        span,
                        ..
                    } => Some(*span),
                    _ => None,
                })
        })
        .expect("optimized explicit raise span");
    assert_eq!(optimized_span, span);

    let bytecode = encode_module(&optimized).expect("encode module");
    let bytecode_function = bytecode
        .functions
        .iter()
        .find(|function| function.name == "П")
        .expect("bytecode function П");
    let raise_op = bytecode_function
        .ops
        .iter()
        .find(|op| matches!(op.instr, BytecodeInstr::Raise { value: Some(_) }))
        .expect("bytecode raise op");
    assert_eq!(raise_op.span, span);
}

#[test]
fn deeply_nested_hir_reports_lowering_depth_diagnostic() {
    let span = Span::new(SourceId(0), 0, 1);
    let mut expr = HirExpr::Number {
        raw: "1".to_string(),
        span,
    };
    for _ in 0..300 {
        expr = HirExpr::Unary {
            op: bsl_syntax::UnaryOp::Not,
            operand: Box::new(expr),
            span,
        };
    }
    let hir = HirModule {
        imports: vec![],
        module_objects: std::collections::HashMap::new(),
        vars: vec![],
        methods: vec![],
        body: vec![HirStmt::Expr { expr, span }],
        symbols: SymbolTable::default(),
        span,
    };
    let lowered = lower_module(&hir, "t");
    assert!(
        lowered
            .diagnostics
            .iter()
            .any(|d| d.code == "air.nesting_too_deep"),
        "{:?}",
        lowered.diagnostics
    );
    assert_eq!(lowered.module.validate(), Ok(()));

    let mut stmt = HirStmt::Break { span };
    for _ in 0..300 {
        stmt = HirStmt::While {
            condition: HirExpr::Bool { value: true, span },
            body: vec![stmt],
            span,
        };
    }
    let hir = HirModule {
        imports: vec![],
        module_objects: std::collections::HashMap::new(),
        vars: vec![],
        methods: vec![],
        body: vec![stmt],
        symbols: SymbolTable::default(),
        span,
    };
    let lowered = lower_module(&hir, "t");
    assert!(
        lowered
            .diagnostics
            .iter()
            .any(|d| d.code == "air.nesting_too_deep"),
        "{:?}",
        lowered.diagnostics
    );
    assert_eq!(lowered.module.validate(), Ok(()));
}
