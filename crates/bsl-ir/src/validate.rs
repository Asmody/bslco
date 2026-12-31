use crate::air::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AirValidationError {
    pub code: &'static str,
    pub message: String,
}

impl AirValidationError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl AirModule {
    pub fn validate(&self) -> Result<(), Vec<AirValidationError>> {
        let mut errors = Vec::new();
        for (index, function) in self.functions.iter().enumerate() {
            if function.id as usize != index {
                errors.push(AirValidationError::new(
                    "air.bad_function_id",
                    format!(
                        "Function {} has id {} at index {}",
                        function.name, function.id, index
                    ),
                ));
            }
            if function.blocks.is_empty() {
                errors.push(AirValidationError::new(
                    "air.bad_entry",
                    format!("Function {} has no blocks", function.name),
                ));
                continue;
            }
            if function.entry as usize >= function.blocks.len() {
                errors.push(AirValidationError::new(
                    "air.bad_entry",
                    format!("Bad entry block in {}", function.name),
                ));
            }
            for (slot_index, param) in function.params.iter().enumerate() {
                if param.slot as usize >= function.slots.len() {
                    errors.push(AirValidationError::new(
                        "air.bad_param",
                        format!(
                            "Param {} of {} references missing slot {}",
                            slot_index, function.name, param.slot
                        ),
                    ));
                }
                if let Some(thunk) = param.default_thunk {
                    if thunk as usize >= self.functions.len() {
                        errors.push(AirValidationError::new(
                            "air.bad_thunk",
                            format!(
                                "Param {} of {} references missing thunk {}",
                                param.name, function.name, thunk
                            ),
                        ));
                    }
                }
            }
            for (block_index, block) in function.blocks.iter().enumerate() {
                if block.id as usize != block_index {
                    errors.push(AirValidationError::new(
                        "air.bad_block_id",
                        format!(
                            "Block {} has id {} in {}",
                            block_index, block.id, function.name
                        ),
                    ));
                }
                let mut seen_catch = false;
                for (op_index, op) in block.ops.iter().enumerate() {
                    if let Some(target) = op.unwind {
                        if target as usize >= function.blocks.len() {
                            errors.push(AirValidationError::new(
                                "air.bad_block",
                                format!(
                                    "Unwind target {} out of range in {}",
                                    target, function.name
                                ),
                            ));
                        } else if !function.blocks[target as usize].handler {
                            errors.push(AirValidationError::new(
                                "air.bad_unwind_target",
                                format!(
                                    "Unwind target {} is not a handler block in {}",
                                    target, function.name
                                ),
                            ));
                        }
                    }
                    if matches!(op.instr, AirInstr::CatchException { .. }) {
                        if op_index != 0 || !block.handler || seen_catch {
                            errors.push(AirValidationError::new(
                                "air.bad_catch_placement",
                                format!(
                                    "CatchException must be the single first instruction of a handler block in {}",
                                    function.name
                                ),
                            ));
                        }
                        seen_catch = true;
                    }
                    validate_instr(&op.instr, self, function, &mut errors);
                }
                match &block.terminator {
                    AirTerminator::Jump(target) => check_block(*target, function, &mut errors),
                    AirTerminator::Branch {
                        condition,
                        then_block,
                        else_block,
                    } => {
                        check_value(*condition, function, &mut errors);
                        check_block(*then_block, function, &mut errors);
                        check_block(*else_block, function, &mut errors);
                    }
                    AirTerminator::Return { value } => {
                        if let Some(value) = value {
                            check_value(*value, function, &mut errors);
                        }
                    }
                    AirTerminator::Raise {
                        value,
                        unwind,
                        span: _,
                    } => {
                        if let Some(value) = value {
                            check_value(*value, function, &mut errors);
                        }
                        if let Some(target) = unwind {
                            if *target as usize >= function.blocks.len() {
                                check_block(*target, function, &mut errors);
                            } else if !function.blocks[*target as usize].handler {
                                errors.push(AirValidationError::new(
                                    "air.bad_unwind_target",
                                    format!(
                                        "Raise unwind target {} is not a handler block in {}",
                                        target, function.name
                                    ),
                                ));
                            }
                        }
                    }
                    AirTerminator::Unreachable => {}
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

fn check_block(target: BlockId, function: &AirFunction, errors: &mut Vec<AirValidationError>) {
    if target as usize >= function.blocks.len() {
        errors.push(AirValidationError::new(
            "air.bad_block",
            format!("Target block {} out of range in {}", target, function.name),
        ));
    }
}

fn check_value(value: ValueId, function: &AirFunction, errors: &mut Vec<AirValidationError>) {
    if value >= function.value_count {
        errors.push(AirValidationError::new(
            "air.bad_value",
            format!("Value {} out of range in {}", value, function.name),
        ));
    }
}

fn check_eval_name(name: &str, function: &AirFunction, errors: &mut Vec<AirValidationError>) {
    if name.is_empty() {
        errors.push(AirValidationError::new(
            "air.empty_eval_name",
            format!("Empty eval name in {}", function.name),
        ));
    }
}

fn check_slot(
    slot: &SlotRef,
    module: &AirModule,
    function: &AirFunction,
    errors: &mut Vec<AirValidationError>,
) {
    let ok = match slot {
        SlotRef::Local(id) => (*id as usize) < function.slots.len(),
        SlotRef::Global(id) => (*id as usize) < module.globals.len(),
    };
    if !ok {
        errors.push(AirValidationError::new(
            "air.bad_slot",
            format!("Slot reference out of range in {}", function.name),
        ));
    }
}

fn validate_instr(
    instr: &AirInstr,
    module: &AirModule,
    function: &AirFunction,
    errors: &mut Vec<AirValidationError>,
) {
    let mut check_dest = |dest: ValueId| check_value(dest, function, errors);
    match instr {
        AirInstr::Const { dest, .. }
        | AirInstr::This { dest }
        | AirInstr::MethodRef { dest, .. }
        | AirInstr::GlobalFunctionRef { dest, .. }
        | AirInstr::GlobalProperty { dest, .. }
        | AirInstr::ModuleRef { dest, .. }
        | AirInstr::ImportedVar { dest, .. }
        | AirInstr::ImportedMethodRef { dest, .. }
        | AirInstr::CatchException { dest } => check_dest(*dest),
        AirInstr::SlotGet { dest, slot } => {
            check_dest(*dest);
            check_slot(slot, module, function, errors);
        }
        AirInstr::SlotSet { slot, value } => {
            check_slot(slot, module, function, errors);
            check_value(*value, function, errors);
        }
        AirInstr::RefMakeSlot { dest, slot } => {
            check_dest(*dest);
            check_slot(slot, module, function, errors);
        }
        AirInstr::RefMakeMember { dest, object, .. } => {
            check_dest(*dest);
            check_value(*object, function, errors);
        }
        AirInstr::RefMakeIndex {
            dest,
            object,
            index,
        } => {
            check_dest(*dest);
            check_value(*object, function, errors);
            check_value(*index, function, errors);
        }
        AirInstr::RefGet { dest, reference } => {
            check_dest(*dest);
            check_value(*reference, function, errors);
        }
        AirInstr::RefSet { reference, value } => {
            check_value(*reference, function, errors);
            check_value(*value, function, errors);
        }
        AirInstr::ToBool { dest, value } => {
            check_dest(*dest);
            check_value(*value, function, errors);
        }
        AirInstr::Unary { dest, operand, .. } => {
            check_dest(*dest);
            check_value(*operand, function, errors);
        }
        AirInstr::Binary {
            dest, left, right, ..
        } => {
            check_dest(*dest);
            check_value(*left, function, errors);
            check_value(*right, function, errors);
        }
        AirInstr::MemberGet { dest, object, .. } => {
            check_dest(*dest);
            check_value(*object, function, errors);
        }
        AirInstr::MemberSet { object, value, .. } => {
            check_value(*object, function, errors);
            check_value(*value, function, errors);
        }
        AirInstr::IndexGet {
            dest,
            object,
            index,
        } => {
            check_dest(*dest);
            check_value(*object, function, errors);
            check_value(*index, function, errors);
        }
        AirInstr::IndexSet {
            object,
            index,
            value,
        } => {
            check_value(*object, function, errors);
            check_value(*index, function, errors);
            check_value(*value, function, errors);
        }
        AirInstr::Call { dest, target, args } => {
            if let Some(dest) = dest {
                check_dest(*dest);
            }
            match target {
                AirCallTarget::Dynamic(callee) => check_value(*callee, function, errors),
                AirCallTarget::EvalName { name } => check_eval_name(name, function, errors),
                _ => {}
            }
            for arg in args {
                check_value(*arg, function, errors);
            }
        }
        AirInstr::New {
            dest,
            type_ref,
            args,
        } => {
            check_dest(*dest);
            if let AirNewType::Dynamic(value) = type_ref {
                check_value(*value, function, errors);
            }
            for arg in args {
                check_value(*arg, function, errors);
            }
        }
        AirInstr::Execute { code } => check_value(*code, function, errors),
        AirInstr::EvalNameGet { dest, name } => {
            check_dest(*dest);
            check_eval_name(name, function, errors);
        }
        AirInstr::EvalNameSet { name, value } => {
            check_eval_name(name, function, errors);
            check_value(*value, function, errors);
        }
        AirInstr::EvalNameRef { dest, name } => {
            check_dest(*dest);
            check_eval_name(name, function, errors);
        }
        AirInstr::EvalNameDeclare { name } => check_eval_name(name, function, errors),
        AirInstr::AddHandler { event, handler } | AirInstr::RemoveHandler { event, handler } => {
            check_value(*event, function, errors);
            check_value(*handler, function, errors);
        }
        AirInstr::IteratorCreate { dest, collection } => {
            check_dest(*dest);
            check_value(*collection, function, errors);
        }
        AirInstr::IteratorNext {
            value_dest,
            done_dest,
            iterator,
        } => {
            check_dest(*value_dest);
            check_dest(*done_dest);
            check_value(*iterator, function, errors);
        }
        AirInstr::IteratorClose { iterator } => check_value(*iterator, function, errors),
        AirInstr::EndTry => {}
    }
}
