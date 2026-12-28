use std::collections::{HashMap, HashSet};

use bsl_syntax::{BinaryOp, UnaryOp};

use crate::air::*;

pub fn optimize_module(module: &AirModule) -> AirModule {
    let mut optimized = module.clone();
    for function in &mut optimized.functions {
        optimize_function(function);
    }
    optimized
}

pub fn optimize_function(function: &mut AirFunction) {
    for _ in 0..8 {
        let before = function.clone();
        fold_constants_and_branches(function);
        eliminate_dead_pure_ops(function);
        remove_unreachable_blocks(function);
        if *function == before {
            break;
        }
    }
}

fn fold_constants_and_branches(function: &mut AirFunction) {
    for block in &mut function.blocks {
        let mut constants: HashMap<ValueId, AirConst> = HashMap::new();
        for op in &mut block.ops {
            let folded = match &op.instr {
                AirInstr::Const { dest, value } => {
                    constants.insert(*dest, value.clone());
                    None
                }
                AirInstr::ToBool { dest, value } => match constants.get(value) {
                    Some(AirConst::Bool(b)) => Some((*dest, AirConst::Bool(*b))),
                    _ => None,
                },
                AirInstr::Unary { dest, op: UnaryOp::Not, operand } => match constants.get(operand) {
                    Some(AirConst::Bool(b)) => Some((*dest, AirConst::Bool(!*b))),
                    _ => None,
                },
                AirInstr::Binary { dest, op, left, right } => {
                    match (constants.get(left), constants.get(right)) {
                        (Some(left_const), Some(right_const)) => {
                            fold_binary(*op, left_const, right_const).map(|value| (*dest, value))
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some((dest, value)) = folded {
                op.instr = AirInstr::Const {
                    dest,
                    value: value.clone(),
                };
                op.unwind = None;
                constants.insert(dest, value);
            }
        }
        let folded_terminator = match &block.terminator {
            AirTerminator::Branch { condition, then_block, else_block } => {
                match constants.get(condition) {
                    Some(AirConst::Bool(value)) => Some(AirTerminator::Jump(if *value {
                        *then_block
                    } else {
                        *else_block
                    })),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(terminator) = folded_terminator {
            block.terminator = terminator;
        }
    }
}

fn simple_string_literal_inner(raw: &str) -> Option<&str> {
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    if inner.contains('"') || inner.contains('\n') || inner.contains('\r') {
        return None;
    }
    Some(inner)
}

fn fold_binary(op: BinaryOp, left: &AirConst, right: &AirConst) -> Option<AirConst> {
    match (op, left, right) {
        (BinaryOp::Add, AirConst::String(a), AirConst::String(b)) => {
            let left = simple_string_literal_inner(a)?;
            let right = simple_string_literal_inner(b)?;
            Some(AirConst::String(format!("\"{left}{right}\"")))
        }
        (BinaryOp::Eq, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(a == b)),
        (BinaryOp::NotEq, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(a != b)),
        (BinaryOp::Eq, AirConst::Null, AirConst::Null) => Some(AirConst::Bool(true)),
        (BinaryOp::Eq, AirConst::Undefined, AirConst::Undefined) => Some(AirConst::Bool(true)),
        (BinaryOp::NotEq, AirConst::Null, AirConst::Null) => Some(AirConst::Bool(false)),
        (BinaryOp::NotEq, AirConst::Undefined, AirConst::Undefined) => Some(AirConst::Bool(false)),
        (BinaryOp::And, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(*a && *b)),
        (BinaryOp::Or, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(*a || *b)),
        _ => None,
    }
}

fn instr_dest_if_pure(instr: &AirInstr) -> Option<ValueId> {
    match instr {
        AirInstr::Const { dest, .. }
        | AirInstr::SlotGet { dest, .. }
        | AirInstr::RefMakeSlot { dest, .. } => Some(*dest),
        _ => None,
    }
}

fn collect_used_values(function: &AirFunction) -> HashSet<ValueId> {
    let mut used = HashSet::new();
    for block in &function.blocks {
        for op in &block.ops {
            instr_uses(&op.instr, &mut used);
        }
        match &block.terminator {
            AirTerminator::Branch { condition, .. } => {
                used.insert(*condition);
            }
            AirTerminator::Return { value: Some(value) } => {
                used.insert(*value);
            }
            AirTerminator::Raise { value: Some(value), .. } => {
                used.insert(*value);
            }
            _ => {}
        }
    }
    used
}

fn instr_uses(instr: &AirInstr, used: &mut HashSet<ValueId>) {
    match instr {
        AirInstr::Const { .. }
        | AirInstr::This { .. }
        | AirInstr::MethodRef { .. }
        | AirInstr::GlobalFunctionRef { .. }
        | AirInstr::GlobalProperty { .. }
        | AirInstr::ModuleRef { .. }
        | AirInstr::ImportedVar { .. }
        | AirInstr::ImportedMethodRef { .. }
        | AirInstr::RefMakeSlot { .. }
        | AirInstr::CatchException { .. }
        | AirInstr::EndTry => {}
        AirInstr::SlotGet { .. } => {}
        AirInstr::SlotSet { value, .. } => {
            used.insert(*value);
        }
        AirInstr::RefMakeMember { object, .. } => {
            used.insert(*object);
        }
        AirInstr::RefMakeIndex { object, index, .. } => {
            used.insert(*object);
            used.insert(*index);
        }
        AirInstr::RefGet { reference, .. } => {
            used.insert(*reference);
        }
        AirInstr::RefSet { reference, value } => {
            used.insert(*reference);
            used.insert(*value);
        }
        AirInstr::ToBool { value, .. } => {
            used.insert(*value);
        }
        AirInstr::Unary { operand, .. } => {
            used.insert(*operand);
        }
        AirInstr::Binary { left, right, .. } => {
            used.insert(*left);
            used.insert(*right);
        }
        AirInstr::MemberGet { object, .. } => {
            used.insert(*object);
        }
        AirInstr::MemberSet { object, value, .. } => {
            used.insert(*object);
            used.insert(*value);
        }
        AirInstr::IndexGet { object, index, .. } => {
            used.insert(*object);
            used.insert(*index);
        }
        AirInstr::IndexSet { object, index, value } => {
            used.insert(*object);
            used.insert(*index);
            used.insert(*value);
        }
        AirInstr::Call { target, args, .. } => {
            if let AirCallTarget::Dynamic(callee) = target {
                used.insert(*callee);
            }
            for arg in args {
                used.insert(*arg);
            }
        }
        AirInstr::New { type_ref, args, .. } => {
            if let AirNewType::Dynamic(value) = type_ref {
                used.insert(*value);
            }
            for arg in args {
                used.insert(*arg);
            }
        }
        AirInstr::Execute { code } => {
            used.insert(*code);
        }
        AirInstr::AddHandler { event, handler }
        | AirInstr::RemoveHandler { event, handler } => {
            used.insert(*event);
            used.insert(*handler);
        }
        AirInstr::IteratorCreate { collection, .. } => {
            used.insert(*collection);
        }
        AirInstr::IteratorNext { iterator, .. } => {
            used.insert(*iterator);
        }
        AirInstr::IteratorClose { iterator } => {
            used.insert(*iterator);
        }
    }
}

fn eliminate_dead_pure_ops(function: &mut AirFunction) {
    loop {
        let used = collect_used_values(function);
        let mut changed = false;
        for block in &mut function.blocks {
            let before = block.ops.len();
            block.ops.retain(|op| {
                // Unused pure ops with an unwind target are may-throw
                // instructions (literal decoding, aliased slot access), so
                // dropping them would remove an observable exception.
                if op.unwind.is_some() {
                    return true;
                }
                match instr_dest_if_pure(&op.instr) {
                    Some(dest) if !used.contains(&dest) => false,
                    _ => true,
                }
            });
            if block.ops.len() != before {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

fn remove_unreachable_blocks(function: &mut AirFunction) {
    let count = function.blocks.len();
    if count == 0 || function.entry as usize >= count {
        return;
    }
    let mut reachable = HashSet::new();
    let mut stack = vec![function.entry];
    while let Some(block_id) = stack.pop() {
        if block_id as usize >= count || !reachable.insert(block_id) {
            continue;
        }
        let block = &function.blocks[block_id as usize];
        for op in &block.ops {
            if let Some(target) = op.unwind {
                stack.push(target);
            }
        }
        match block.terminator {
            AirTerminator::Jump(target) => stack.push(target),
            AirTerminator::Branch { then_block, else_block, .. } => {
                stack.push(then_block);
                stack.push(else_block);
            }
            AirTerminator::Raise { unwind: Some(target), .. } => stack.push(target),
            _ => {}
        }
    }

    let mut mapping: HashMap<BlockId, BlockId> = HashMap::new();
    let mut new_blocks = Vec::with_capacity(reachable.len());
    for (old_index, block) in function.blocks.iter().enumerate() {
        let old_id = old_index as BlockId;
        if reachable.contains(&old_id) {
            let new_id = new_blocks.len() as BlockId;
            mapping.insert(old_id, new_id);
            let mut cloned = block.clone();
            cloned.id = new_id;
            new_blocks.push(cloned);
        }
    }
    if new_blocks.len() == count {
        return;
    }

    let fallback = function.entry;
    for block in &mut new_blocks {
        for op in &mut block.ops {
            if let Some(target) = op.unwind {
                op.unwind = Some(mapping.get(&target).copied().unwrap_or(fallback));
            }
        }
        block.terminator = match std::mem::replace(&mut block.terminator, AirTerminator::Unreachable) {
            AirTerminator::Jump(target) => AirTerminator::Jump(mapping.get(&target).copied().unwrap_or(fallback)),
            AirTerminator::Branch { condition, then_block, else_block } => AirTerminator::Branch {
                condition,
                then_block: mapping.get(&then_block).copied().unwrap_or(fallback),
                else_block: mapping.get(&else_block).copied().unwrap_or(fallback),
            },
            AirTerminator::Raise { value, unwind, span } => AirTerminator::Raise {
                value,
                unwind: unwind.map(|target| mapping.get(&target).copied().unwrap_or(fallback)),
                span,
            },
            other => other,
        };
    }
    function.entry = mapping.get(&function.entry).copied().unwrap_or(fallback);
    function.blocks = new_blocks;
}
