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
        module_id: None,
        span: span(),
        globals: vec![AirGlobal {
            name: "Г".to_string(),
            symbol: 0,
            annotations: vec![],
            export: true,
            span: span(),
        }],
        functions: vec![AirFunction {
            id: 0,
            name: "Ф".to_string(),
            symbol: Some(1),
            annotations: vec![],
            is_function: true,
            params: vec![AirParam {
                slot: 0,
                name: "А".to_string(),
                annotations: vec![],
                by_value: true,
                optional: false,
                default_thunk: None,
            }],
            slots: vec![AirSlot {
                name: "А".to_string(),
            }],
            value_count: 3,
            entry: 0,
            blocks: vec![AirBlock {
                id: 0,
                handler: false,
                ops: vec![
                    AirOp {
                        instr: AirInstr::SlotGet {
                            dest: 1,
                            slot: SlotRef::Local(0),
                        },
                        unwind: None,
                        span: span(),
                    },
                    AirOp {
                        instr: AirInstr::Const {
                            dest: 2,
                            value: AirConst::Number("1".to_string()),
                        },
                        unwind: None,
                        span: span(),
                    },
                    AirOp {
                        instr,
                        unwind: None,
                        span: span(),
                    },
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
    assert!(module
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "air.bad_slot"));

    let mut module = valid_module();
    module.functions[0].blocks[0].ops[1].unwind = Some(9);
    assert!(module
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "air.bad_block"));

    let mut module = valid_module();
    module.functions[0].blocks[0].terminator = AirTerminator::Return { value: Some(42) };
    assert!(module
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "air.bad_value"));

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
    assert!(module
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "air.bad_function_id"));

    let empty = AirModule {
        name: "e".into(),
        module_id: None,
        span: span(),
        globals: vec![],
        functions: vec![],
    };
    assert_eq!(empty.validate(), Ok(()));
}

#[test]
fn validator_requires_unwind_targets_to_be_handler_blocks() {
    let mut module = valid_module();
    module.functions[0].blocks[0].ops[0].unwind = Some(0);
    let errors = module.validate().unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == "air.bad_unwind_target"),
        "{errors:?}"
    );

    let mut module = valid_module();
    module.functions[0].blocks[0].terminator = AirTerminator::Raise {
        value: None,
        unwind: Some(0),
        span: span(),
    };
    let errors = module.validate().unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == "air.bad_unwind_target"),
        "{errors:?}"
    );
}

#[test]
fn validator_restricts_catch_exception_placement() {
    let mut module = valid_module();
    module.functions[0].blocks[0].ops.insert(
        0,
        AirOp {
            instr: AirInstr::CatchException { dest: 0 },
            unwind: None,
            span: span(),
        },
    );
    let errors = module.validate().unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == "air.bad_catch_placement"),
        "{errors:?}"
    );

    let mut module = valid_module();
    module.functions[0].blocks[0].handler = true;
    module.functions[0].blocks[0].ops.insert(
        1,
        AirOp {
            instr: AirInstr::CatchException { dest: 0 },
            unwind: None,
            span: span(),
        },
    );
    let errors = module.validate().unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == "air.bad_catch_placement"),
        "{errors:?}"
    );

    let mut module = valid_module();
    module.functions[0].blocks[0].ops.insert(
        0,
        AirOp {
            instr: AirInstr::CatchException { dest: 0 },
            unwind: None,
            span: span(),
        },
    );
    module.functions[0].blocks[0].handler = true;
    module.functions[0].blocks[0].ops.insert(
        1,
        AirOp {
            instr: AirInstr::CatchException { dest: 1 },
            unwind: None,
            span: span(),
        },
    );
    let errors = module.validate().unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == "air.bad_catch_placement"),
        "{errors:?}"
    );
}

#[test]
fn validator_accepts_try_and_cleanup_handler_blocks() {
    let mut module = valid_module();
    module.functions[0].blocks[0].terminator = AirTerminator::Jump(1);
    module.functions[0].blocks.push(AirBlock {
        id: 1,
        handler: true,
        ops: vec![AirOp {
            instr: AirInstr::CatchException { dest: 0 },
            unwind: None,
            span: span(),
        }],
        terminator: AirTerminator::Return { value: None },
        span: span(),
    });
    assert_eq!(module.validate(), Ok(()));

    let mut module = valid_module();
    module.functions[0].blocks[0].terminator = AirTerminator::Jump(1);
    module.functions[0].blocks.push(AirBlock {
        id: 1,
        handler: true,
        ops: vec![AirOp {
            instr: AirInstr::IteratorClose { iterator: 0 },
            unwind: None,
            span: span(),
        }],
        terminator: AirTerminator::Raise {
            value: None,
            unwind: None,
            span: span(),
        },
        span: span(),
    });
    assert_eq!(module.validate(), Ok(()));
}

#[test]
fn validator_rejects_bad_default_thunk() {
    let mut module = valid_module();
    module.functions[0].params[0].default_thunk = Some(99);
    let errors = module.validate().unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == "air.bad_thunk"),
        "{errors:?}"
    );
}

#[test]
fn validator_checks_ref_operations_ids_and_slots() {
    let mut module = valid_module();
    module.functions[0].blocks[0].ops[0].instr = AirInstr::RefMakeSlot {
        dest: 0,
        slot: SlotRef::Local(7),
    };
    assert!(module
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "air.bad_slot"));

    let mut module = valid_module();
    module.functions[0].blocks[0].ops[0].instr = AirInstr::RefSet {
        reference: 0,
        value: 42,
    };
    assert!(module
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "air.bad_value"));

    let mut module = valid_module();
    module.functions[0].blocks[0].ops[0].instr = AirInstr::RefMakeMember {
        dest: 0,
        object: 9,
        name: "П".into(),
    };
    assert!(module
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "air.bad_value"));

    let mut module = valid_module();
    module.functions[0].blocks[0].ops[0].instr = AirInstr::RefMakeIndex {
        dest: 0,
        object: 1,
        index: 9,
    };
    assert!(module
        .validate()
        .unwrap_err()
        .iter()
        .any(|e| e.code == "air.bad_value"));
}
