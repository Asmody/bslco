use bsl_ir::*;
use bsl_syntax::{BinaryOp, Span};

fn span() -> Span {
    Span::new(bsl_syntax::SourceId(0), 0, 1)
}

fn valid_module() -> AirModule {
    let instr = AirInstr::Binary {
        dest: 0,
        op: BinaryOp::Add,
        left: 1,
        right: 2,
    };
    AirModule {
        name: "m".to_string(),
        span: span(),
        globals: vec![AirGlobal {
            name: "Г".to_string(),
            symbol: 0,
            ty: AirType::Any,
            export: true,
            span: span(),
        }],
        functions: vec![AirFunction {
            id: 0,
            name: "Ф".to_string(),
            symbol: Some(1),
            params: vec![AirParam {
                slot: 0,
                name: "А".to_string(),
                by_value: true,
                optional: false,
            }],
            slots: vec![AirSlot {
                name: "А".to_string(),
                ty: AirType::Any,
            }],
            value_count: 3,
            entry: 0,
            blocks: vec![AirBlock {
                id: 0,
                ops: vec![
                    AirOp { instr: AirInstr::SlotGet { dest: 1, slot: SlotRef::Local(0) }, unwind: None },
                    AirOp { instr: AirInstr::Const { dest: 2, value: AirConst::Number("1".to_string()) }, unwind: None },
                    AirOp { instr, unwind: None },
                ],
                terminator: AirTerminator::Return { value: Some(0) },
                span: span(),
            }],
            span: span(),
        }],
    }
}

#[test]
fn valid_module_passes_validation() {
    assert_eq!(valid_module().validate(), Ok(()));
}

#[test]
fn validator_rejects_bad_block_targets_and_entry() {
    let mut module = valid_module();
    module.functions[0].blocks[0].terminator = AirTerminator::Jump(99);
    let errors = module.validate().unwrap_err();
    assert!(errors.iter().any(|e| e.code == "air.bad_block"));

    let mut module = valid_module();
    module.functions[0].entry = 5;
    let errors = module.validate().unwrap_err();
    assert!(errors.iter().any(|e| e.code == "air.bad_entry"));
}

#[test]
fn validator_rejects_bad_slots_globals_values_and_unwind() {
    let mut module = valid_module();
    module.functions[0].blocks[0].ops[0].instr = AirInstr::SlotGet {
        dest: 1,
        slot: SlotRef::Local(7),
    };
    assert!(module.validate().unwrap_err().iter().any(|e| e.code == "air.bad_slot"));

    let mut module = valid_module();
    module.functions[0].blocks[0].ops[1].unwind = Some(9);
    assert!(module.validate().unwrap_err().iter().any(|e| e.code == "air.bad_block"));

    let mut module = valid_module();
    module.functions[0].blocks[0].terminator = AirTerminator::Return { value: Some(42) };
    assert!(module.validate().unwrap_err().iter().any(|e| e.code == "air.bad_value"));

    let mut module = valid_module();
    module.functions[0].slots.clear();
    module.functions[0].params[0].slot = 0;
    let errors = module.validate().unwrap_err();
    assert!(errors.iter().any(|e| e.code == "air.bad_param"));
}

#[test]
fn validator_rejects_function_id_mismatch_or_empty_functions() {
    let mut module = valid_module();
    module.functions[0].id = 7;
    assert!(module.validate().unwrap_err().iter().any(|e| e.code == "air.bad_function_id"));

    let empty = AirModule { name: "e".into(), span: span(), globals: vec![], functions: vec![] };
    assert_eq!(empty.validate(), Ok(()));
}
