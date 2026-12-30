use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn air(src: &str) -> AirModule {
    let text = SourceText::new(SourceId(0), "bc.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "bc");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.module.validate(), Ok(()));
    lowered.module
}

fn encoded(src: &str) -> BytecodeModule {
    let module = air(src);
    let bytecode = encode_module(&module).expect("encode");
    assert_eq!(bytecode.validate(), Ok(()), "{:?}", bytecode.validate());
    bytecode
}

#[test]
fn encodes_slots_constants_and_deduplicates_pool() {
    let module = encoded("Функция Ф(Х)\n Возврат Х + 1 + 1;\n КонецФункции");
    let f = module.functions.iter().find(|f| f.name == "Ф").unwrap();
    assert_eq!(
        f.constants.len(),
        1,
        "duplicate constants must be deduped: {:?}",
        f.constants
    );
    assert_eq!(f.constants[0], AirConst::Number("1".to_string()));
    assert!(f
        .ops
        .iter()
        .any(|op| matches!(op.instr, BytecodeInstr::LoadSlot { .. })));
    assert!(f
        .ops
        .iter()
        .any(|op| matches!(op.instr, BytecodeInstr::LoadConst { const_index: 0, .. })));
    assert!(f
        .ops
        .iter()
        .any(|op| matches!(op.instr, BytecodeInstr::Binary { .. })));
    assert!(matches!(
        f.ops.last().unwrap().instr,
        BytecodeInstr::Return { value: Some(_) }
    ));
    for op in &f.ops {
        assert!(op.span.end >= op.span.start);
    }
    let lines = f.line_table();
    assert_eq!(lines.first().unwrap().start_pc, 0);
    assert_eq!(lines.last().unwrap().end_pc as usize, f.ops.len());
}

#[test]
fn encodes_handler_ranges_from_air_unwinds() {
    let module = encoded(
        "Процедура П(К)\n\
         Попытка\n\
             Для Каждого Эл Из К Цикл\n\
                 А = 1 / 0;\n\
             КонецЦикла;\n\
         Исключение\n\
         КонецПопытки\n\
         КонецПроцедуры",
    );
    let f = module.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(
        f.handlers.len() >= 2,
        "expected iterator cleanup + catch ranges: {:?}",
        f.handlers
    );
    let mut last_end = 0;
    for handler in &f.handlers {
        assert!(handler.start_pc < handler.end_pc);
        assert!(handler.end_pc as usize <= f.ops.len());
        assert!((handler.handler_pc as usize) < f.ops.len());
        assert!(
            handler.start_pc >= last_end,
            "handlers must be sorted and disjoint"
        );
        last_end = handler.end_pc;
    }
}

#[test]
fn validation_rejects_bad_registers_constants_pcs_and_handlers() {
    let module = encoded("Функция Ф(Х)\n Возврат Х + 1;\n КонецФункции");

    let mut bad_reg = module.clone();
    let f = bad_reg
        .functions
        .iter_mut()
        .find(|f| f.name == "Ф")
        .unwrap();
    f.ops[0].instr = BytecodeInstr::LoadSlot {
        dest: 99,
        slot: SlotRef::Local(0),
    };
    assert!(bad_reg
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "bytecode.bad_reg"));

    let mut bad_const = module.clone();
    let f = bad_const
        .functions
        .iter_mut()
        .find(|f| f.name == "Ф")
        .unwrap();
    let const_pc = f
        .ops
        .iter()
        .position(|o| matches!(o.instr, BytecodeInstr::LoadConst { .. }))
        .unwrap();
    f.ops[const_pc].instr = BytecodeInstr::LoadConst {
        dest: 0,
        const_index: 99,
    };
    assert!(bad_const
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "bytecode.bad_const"));

    let mut bad_pc = module.clone();
    let f = bad_pc.functions.iter_mut().find(|f| f.name == "Ф").unwrap();
    f.ops.push(BytecodeOp {
        instr: BytecodeInstr::Jump { target: 999 },
        span: f.span,
    });
    assert!(bad_pc
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "bytecode.bad_pc"));

    let mut bad_handler = module.clone();
    let f = bad_handler
        .functions
        .iter_mut()
        .find(|f| f.name == "Ф")
        .unwrap();
    f.handlers.push(ExceptionHandler {
        start_pc: 2,
        end_pc: 1,
        handler_pc: 0,
    });
    assert!(bad_handler
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "bytecode.bad_handler"));

    assert_eq!(module.validate(), Ok(()));
}

#[test]
fn validation_rejects_bad_default_thunk() {
    let module = encoded("Функция Ф(Х)\n Возврат Х;\n КонецФункции");
    assert_eq!(module.functions.len(), 2);

    let mut bad_thunk = module.clone();
    let f = bad_thunk
        .functions
        .iter_mut()
        .find(|f| f.name == "Ф")
        .unwrap();
    f.params[0].default_thunk = Some(99);
    let errors = bad_thunk.validate().unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == "bytecode.bad_thunk"),
        "{errors:?}"
    );

    assert_eq!(module.validate(), Ok(()));
}

#[test]
fn encode_rejects_invalid_air() {
    let mut module = air("Функция Ф(Х)\n Возврат Х;\n КонецФункции");
    let f = module.functions.iter_mut().find(|f| f.name == "Ф").unwrap();
    f.blocks[0].ops[0].instr = AirInstr::SlotGet {
        dest: 0,
        slot: SlotRef::Local(99),
    };
    let errors = encode_module(&module).unwrap_err();
    assert!(errors.iter().any(|e| e.code == "air.bad_slot"));
}
