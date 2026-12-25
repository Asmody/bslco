use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn lower(src: &str) -> LowerResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "parse: {:?}", parsed.diagnostics);
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    let result = bind_module(&parsed.module, &registry);
    assert!(result.diagnostics.is_empty(), "bind: {:?}", result.diagnostics);
    let lowered = lower_module(&result.module, "test");
    assert_eq!(lowered.module.validate(), Ok(()), "{:?}", lowered.module.validate());
    lowered
}

fn fn_body<'a>(lower: &'a LowerResult, name: &str) -> Vec<&'a AirInstr> {
    let f = lower.module.functions.iter().find(|f| f.name == name).unwrap();
    f.blocks.iter().flat_map(|b| b.ops.iter().map(|o| &o.instr)).collect()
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
    let f = result.module.functions.iter().find(|f| f.name == "Ф").unwrap();
    let ops = fn_body(&result, "Ф");
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Binary { op: bsl_syntax::BinaryOp::Add, .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::SlotSet { slot: SlotRef::Global(_), .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Call { target: AirCallTarget::Method { name, .. }, .. } if name == "Удвоить")));
    assert!(f.name == "Ф");
}

#[test]
fn lowers_new_member_index_dynamic_calls_and_imported_exprs() {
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
    assert!(ops.iter().any(|i| matches!(i, AirInstr::MemberGet { name, .. } if name == "Поле")));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Call { target: AirCallTarget::Dynamic(_), .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::New { type_ref: AirNewType::Dynamic(_), .. })));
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
    let f = result.module.functions.iter().find(|f| f.name == "Ф").unwrap();
    let branch_count = f.blocks.iter().filter(|b| matches!(b.terminator, AirTerminator::Branch { .. })).count();
    assert!(branch_count >= 3, "expected ternary and short-circuit branches, got {branch_count}");
    let has_to_bool = f.blocks.iter().flat_map(|b| &b.ops).any(|o| matches!(o.instr, AirInstr::ToBool { .. }));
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
    assert!(ops.iter().any(|i| matches!(i, AirInstr::IteratorCreate { .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::IteratorNext { .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::IteratorClose { .. })));
    assert!(ops.iter().filter(|i| matches!(i, AirInstr::Binary { op: bsl_syntax::BinaryOp::Le, .. })).count() >= 1);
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
    let f = result.module.functions.iter().find(|f| f.name == "П").unwrap();
    let catch_blocks: Vec<_> = f
        .blocks
        .iter()
        .filter(|b| b.ops.iter().any(|o| matches!(o.instr, AirInstr::CatchException { .. })))
        .map(|b| b.id)
        .collect();
    assert_eq!(catch_blocks.len(), 1);
    assert!(f.blocks.iter().flat_map(|b| &b.ops).any(|o| matches!(o.unwind, Some(t) if t == catch_blocks[0])));
    assert!(f.blocks.iter().any(|b| matches!(b.terminator, AirTerminator::Raise { unwind: Some(t), .. } if t == catch_blocks[0])));
    assert!(f.blocks.iter().any(|b| matches!(b.terminator, AirTerminator::Raise { value: None, .. })));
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
    assert!(ops.iter().any(|i| matches!(i, AirInstr::RemoveHandler { .. })));

    let text = SourceText::new(SourceId(0), "bad.os", "Процедура П()\nПерейти ~Нет;\nПрервать;\nКонецПроцедуры");
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let bad = lower_module(&bound.module, "bad");
    let codes: Vec<_> = bad.diagnostics.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"air.unknown_label"), "{codes:?}");
    assert!(codes.contains(&"air.break_outside_loop"), "{codes:?}");
}
