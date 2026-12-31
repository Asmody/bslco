use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn optimize(src: &str) -> AirModule {
    let text = SourceText::new(SourceId(0), "opt.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "opt");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.module.validate(), Ok(()));
    let optimized = optimize_module(&lowered.module);
    assert_eq!(optimized.validate(), Ok(()), "{:?}", optimized.validate());
    optimized
}

fn render_function(module: &AirModule, name: &str) -> String {
    let function = module
        .functions
        .iter()
        .find(|f| f.name == name)
        .expect("function exists");
    let mut out = format!("func {} blocks={}\n", function.name, function.blocks.len());
    for block in &function.blocks {
        out.push_str(&format!("  block {}\n", block.id));
        for op in &block.ops {
            out.push_str(&format!("    {:?} unwind={:?}\n", op.instr, op.unwind));
        }
        out.push_str(&format!("    -> {:?}\n", block.terminator));
    }
    out
}

fn snapshot(src: &str, name: &str) -> String {
    render_function(&optimize(src), name)
}

#[test]
fn snapshot_if_true_branch() {
    let actual = snapshot(
        "Функция Ф()\n\
         \x20   Если Истина Тогда\n\
         \x20       Возврат 1;\n\
         \x20   Иначе\n\
         \x20       Возврат 2;\n\
         \x20   КонецЕсли;\n\
         КонецФункции",
        "Ф",
    );
    let expected = "\
func Ф blocks=2
  block 0
    -> Jump(1)
  block 1
    Const { dest: 2, value: Number(\"1\") } unwind=None
    -> Return { value: Some(2) }
";
    assert_eq!(actual, expected);
}

#[test]
fn snapshot_if_false_branch() {
    let actual = snapshot(
        "Функция Ф()\n\
         \x20   Если Ложь Тогда\n\
         \x20       Возврат 1;\n\
         \x20   Иначе\n\
         \x20       Возврат 2;\n\
         \x20   КонецЕсли;\n\
         КонецФункции",
        "Ф",
    );
    let expected = "\
func Ф blocks=2
  block 0
    -> Jump(1)
  block 1
    Const { dest: 3, value: Number(\"2\") } unwind=None
    -> Return { value: Some(3) }
";
    assert_eq!(actual, expected);
}

#[test]
fn snapshot_if_numeric_condition() {
    let actual = snapshot(
        "Функция Ф()\n\
         \x20   Если 1 Тогда\n\
         \x20       Возврат 1;\n\
         \x20   Иначе\n\
         \x20       Возврат 2;\n\
         \x20   КонецЕсли;\n\
         КонецФункции",
        "Ф",
    );
    let expected = "\
func Ф blocks=2
  block 0
    -> Jump(1)
  block 1
    Const { dest: 2, value: Number(\"1\") } unwind=None
    -> Return { value: Some(2) }
";
    assert_eq!(actual, expected);
}

#[test]
fn snapshot_elseif_chain_first_condition_true() {
    let actual = snapshot(
        "Функция Ф()\n\
         \x20   Если Истина Тогда\n\
         \x20       Возврат 1;\n\
         \x20   ИначеЕсли Истина Тогда\n\
         \x20       Возврат 2;\n\
         \x20   Иначе\n\
         \x20       Возврат 3;\n\
         \x20   КонецЕсли;\n\
         КонецФункции",
        "Ф",
    );
    let expected = "\
func Ф blocks=2
  block 0
    -> Jump(1)
  block 1
    Const { dest: 2, value: Number(\"1\") } unwind=None
    -> Return { value: Some(2) }
";
    assert_eq!(actual, expected);
}

#[test]
fn snapshot_elseif_chain_first_condition_false() {
    let actual = snapshot(
        "Функция Ф()\n\
         \x20   Если Ложь Тогда\n\
         \x20       Возврат 1;\n\
         \x20   ИначеЕсли Истина Тогда\n\
         \x20       Возврат 2;\n\
         \x20   Иначе\n\
         \x20       Возврат 3;\n\
         \x20   КонецЕсли;\n\
         КонецФункции",
        "Ф",
    );
    let expected = "\
func Ф blocks=3
  block 0
    -> Jump(1)
  block 1
    -> Jump(2)
  block 2
    Const { dest: 5, value: Number(\"2\") } unwind=None
    -> Return { value: Some(5) }
";
    assert_eq!(actual, expected);
}

#[test]
fn snapshot_while_false_removes_body() {
    let actual = snapshot(
        "Процедура П()\n\
         \x20   Пока Ложь Цикл\n\
         \x20       Х = 1;\n\
         \x20   КонецЦикла;\n\
         КонецПроцедуры",
        "П",
    );
    let expected = "\
func П blocks=3
  block 0
    -> Jump(1)
  block 1
    -> Jump(2)
  block 2
    -> Return { value: None }
";
    assert_eq!(actual, expected);
}

#[test]
fn snapshot_while_true_keeps_infinite_loop() {
    let actual = snapshot(
        "Процедура П()\n\
         \x20   Пока Истина Цикл\n\
         \x20       Х = 1;\n\
         \x20   КонецЦикла;\n\
         КонецПроцедуры",
        "П",
    );
    let expected = "\
func П blocks=3
  block 0
    -> Jump(1)
  block 1
    -> Jump(2)
  block 2
    Const { dest: 2, value: Number(\"1\") } unwind=None
    SlotSet { slot: Local(0), value: 2 } unwind=None
    -> Jump(1)
";
    assert_eq!(actual, expected);
}

#[test]
fn snapshot_for_empty_range_eliminates_body() {
    let actual = snapshot(
        "Процедура П()\n\
         \x20   Для Сч = 1 По 0 Цикл\n\
         \x20       Х = 1;\n\
         \x20   КонецЦикла;\n\
         КонецПроцедуры",
        "П",
    );
    let expected = "\
func П blocks=3
  block 0
    Const { dest: 0, value: Number(\"1\") } unwind=None
    SlotSet { slot: Local(0), value: 0 } unwind=None
    Const { dest: 1, value: Number(\"0\") } unwind=None
    SlotSet { slot: Local(1), value: 1 } unwind=None
    -> Jump(1)
  block 1
    -> Jump(2)
  block 2
    -> Return { value: None }
";
    assert_eq!(actual, expected);
}

#[test]
fn snapshot_for_constant_range_folds_bound_constant() {
    let actual = snapshot(
        "Процедура П()\n\
         \x20   Для Сч = 1 По 5 Цикл\n\
         \x20       Х = 1;\n\
         \x20   КонецЦикла;\n\
         КонецПроцедуры",
        "П",
    );
    let expected = "\
func П blocks=5
  block 0
    Const { dest: 0, value: Number(\"1\") } unwind=None
    SlotSet { slot: Local(0), value: 0 } unwind=None
    Const { dest: 1, value: Number(\"5\") } unwind=None
    SlotSet { slot: Local(1), value: 1 } unwind=None
    -> Jump(1)
  block 1
    SlotGet { dest: 2, slot: Local(0) } unwind=None
    Const { dest: 3, value: Number(\"5\") } unwind=None
    Binary { dest: 4, op: Le, left: 2, right: 3 } unwind=None
    -> Branch { condition: 4, then_block: 2, else_block: 4 }
  block 2
    Const { dest: 5, value: Number(\"1\") } unwind=None
    SlotSet { slot: Local(2), value: 5 } unwind=None
    -> Jump(3)
  block 3
    SlotGet { dest: 6, slot: Local(0) } unwind=None
    Const { dest: 7, value: Number(\"1\") } unwind=None
    Binary { dest: 8, op: Add, left: 6, right: 7 } unwind=None
    SlotSet { slot: Local(0), value: 8 } unwind=None
    -> Jump(1)
  block 4
    -> Return { value: None }
";
    assert_eq!(actual, expected);
}

#[test]
fn for_empty_range_with_break_continue_and_try_is_removed() {
    let module = optimize(
        "Процедура П()\n\
         \x20   Для Сч = 1 По 0 Цикл\n\
         \x20       Попытка\n\
         \x20           Если Сч = 1 Тогда\n\
         \x20               Прервать;\n\
         \x20           КонецЕсли;\n\
         \x20           Продолжить;\n\
         \x20       Исключение\n\
         \x20           ВызватьИсключение \"x\";\n\
         \x20       КонецПопытки;\n\
         \x20   КонецЦикла;\n\
         КонецПроцедуры",
    );
    let function = module.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(
        !function
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })),
        "empty loop branch must be removed: {:?}",
        function.blocks
    );
    assert!(
        function.blocks.len() <= 3,
        "loop body and try handler must be unreachable-removed: {:?}",
        function.blocks
    );
}

#[test]
fn for_empty_range_remaps_raise_and_unwind_targets() {
    let module = optimize(
        "Процедура П()\n\
         \x20   Попытка\n\
         \x20       Для Сч = 1 По 0 Цикл\n\
         \x20           Попытка\n\
         \x20               Х = Сч + 1;\n\
         \x20               Прервать;\n\
         \x20           Исключение\n\
         \x20               Продолжить;\n\
         \x20           КонецПопытки;\n\
         \x20       КонецЦикла;\n\
         \x20       ВызватьИсключение \"после\";\n\
         \x20   Исключение\n\
         \x20       ВызватьИсключение \"внешний\";\n\
         \x20   КонецПопытки;\n\
         КонецПроцедуры",
    );
    let function = module.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(
        !function
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })),
        "empty loop must be eliminated: {:?}",
        function.blocks
    );
    let raise = function
        .blocks
        .iter()
        .find_map(|block| match &block.terminator {
            AirTerminator::Raise {
                unwind: Some(target),
                ..
            } => Some((*target, block)),
            _ => None,
        })
        .expect("reachable raise after the loop must keep its unwind handler");
    let handler = &function.blocks[raise.0 as usize];
    assert!(
        handler.handler,
        "raise unwind target must be a handler block"
    );
    assert!(
        function
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter_map(|op| op.unwind)
            .all(|target| {
                function
                    .blocks
                    .get(target as usize)
                    .is_some_and(|block| block.handler)
            }),
        "all remapped unwind targets must point to handler blocks"
    );
    assert_eq!(module.validate(), Ok(()));
}

#[test]
fn for_constant_range_with_break_continue_and_try_keeps_control_flow() {
    let module = optimize(
        "Процедура П()\n\
         \x20   Для Сч = 1 По 5 Цикл\n\
         \x20       Попытка\n\
         \x20           Если Сч = 3 Тогда\n\
         \x20               Продолжить;\n\
         \x20           ИначеЕсли Сч = 5 Тогда\n\
         \x20               Прервать;\n\
         \x20           КонецЕсли;\n\
         \x20       Исключение\n\
         \x20           ВызватьИсключение \"ошибка\";\n\
         \x20       КонецПопытки;\n\
         \x20   КонецЦикла;\n\
         КонецПроцедуры",
    );
    let function = module.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(
        function
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })),
        "non-empty loop must keep its header branch: {:?}",
        function.blocks
    );
    assert!(
        function.blocks.iter().any(|b| b.handler),
        "handler block must remain reachable"
    );
    assert_eq!(module.validate(), Ok(()));
}

#[test]
fn for_empty_range_with_label_keeps_dynamic_loop() {
    let module = optimize(
        "Процедура П()\n\
         \x20   Для Сч = 1 По 0 Цикл\n\
         \x20       ~Метка:\n\
         \x20       Х = 1;\n\
         \x20   КонецЦикла;\n\
         КонецПроцедуры",
    );
    let function = module.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(
        function
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, AirTerminator::Branch { .. })),
        "a loop body with labels may be entered by Goto and must keep dynamic header: {:?}",
        function.blocks
    );
}
