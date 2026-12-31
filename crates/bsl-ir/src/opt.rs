use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};

use bsl_literal::{
    decode_string_literal, encode_string_literal, parse_number_literal, parse_number_text, Decimal,
    ParsedNumber,
};
use bsl_syntax::{BinaryOp, UnaryOp};

use crate::air::*;

pub fn optimize_module(module: &AirModule) -> AirModule {
    let mut optimized = module.clone();
    optimize_module_in_place(&mut optimized);
    optimized
}

/// Optimizes every function of `module` in place, avoiding a full module
/// clone in the compile pipeline.
pub fn optimize_module_in_place(module: &mut AirModule) {
    for function in &mut module.functions {
        optimize_function(function);
    }
}

pub fn optimize_function(function: &mut AirFunction) {
    for _ in 0..8 {
        let mut changed = propagate_slot_constants(function);
        changed |= fold_constants_and_branches(function);
        changed |= eliminate_dead_pure_ops(function);
        changed |= remove_unreachable_blocks(function);
        if !changed {
            break;
        }
    }
}

/// Forward constant propagation over local slots and the CFG.
///
/// Only local slots whose address is never taken (`RefMakeSlot`) and that are
/// not by-reference parameters are tracked: a call or alias cannot mutate
/// them, so a constant written on every reaching path is still that constant
/// at a `SlotGet`. `Execute` may mutate any local visible by name, so it
/// clears all tracked slot facts. Facts are not propagated over unwind edges
/// or into handler blocks except from handler entry (unknown) and normal
/// successors of the handler body.
fn propagate_slot_constants(function: &mut AirFunction) -> bool {
    let block_count = function.blocks.len();
    if block_count == 0 || function.entry as usize >= block_count {
        return false;
    }
    let safe_slots = collect_propagatable_slots(function);
    let mut in_states: Vec<Option<HashMap<SlotId, AirConst>>> = vec![None; block_count];
    in_states[function.entry as usize] = Some(HashMap::new());
    for (index, block) in function.blocks.iter().enumerate() {
        if block.handler {
            in_states[index] = Some(HashMap::new());
        }
    }
    let mut queue: VecDeque<usize> = in_states
        .iter()
        .enumerate()
        .filter_map(|(index, state)| state.as_ref().map(|_| index))
        .collect();
    while let Some(index) = queue.pop_front() {
        let Some(state) = in_states[index].clone() else {
            continue;
        };
        let out_state = simulate_slot_state(&function.blocks[index].ops, state, &safe_slots);
        let successors: Vec<usize> = match &function.blocks[index].terminator {
            AirTerminator::Jump(target) => vec![*target as usize],
            AirTerminator::Branch {
                then_block,
                else_block,
                ..
            } => vec![*then_block as usize, *else_block as usize],
            _ => Vec::new(),
        };
        for successor in successors {
            if successor >= block_count {
                continue;
            }
            let changed = match &mut in_states[successor] {
                None => {
                    in_states[successor] = Some(out_state.clone());
                    true
                }
                Some(existing) => merge_slot_states(existing, &out_state),
            };
            if changed {
                queue.push_back(successor);
            }
        }
    }

    let mut changed = false;
    for (index, block) in function.blocks.iter_mut().enumerate() {
        let Some(state) = in_states[index].clone() else {
            continue;
        };
        if rewrite_slot_constants(&mut block.ops, state, &safe_slots) {
            changed = true;
        }
    }
    changed
}

fn collect_propagatable_slots(function: &AirFunction) -> HashSet<SlotId> {
    let mut excluded: HashSet<SlotId> = function
        .params
        .iter()
        .filter(|param| !param.by_value)
        .map(|param| param.slot)
        .collect();
    for block in &function.blocks {
        for op in &block.ops {
            if let AirInstr::RefMakeSlot {
                slot: SlotRef::Local(slot),
                ..
            } = &op.instr
            {
                excluded.insert(*slot);
            }
        }
    }
    function
        .slots
        .iter()
        .enumerate()
        .filter_map(|(index, _)| {
            let slot = index as SlotId;
            (!excluded.contains(&slot)).then_some(slot)
        })
        .collect()
}

fn propagatable_slot_index(slot: &SlotRef, safe_slots: &HashSet<SlotId>) -> Option<SlotId> {
    match slot {
        SlotRef::Local(index) if safe_slots.contains(index) => Some(*index),
        _ => None,
    }
}

fn merge_slot_states(
    existing: &mut HashMap<SlotId, AirConst>,
    incoming: &HashMap<SlotId, AirConst>,
) -> bool {
    let before = existing.len();
    existing.retain(|slot, value| incoming.get(slot) == Some(value));
    existing.len() != before
}

fn simulate_slot_state(
    ops: &[AirOp],
    mut state: HashMap<SlotId, AirConst>,
    safe_slots: &HashSet<SlotId>,
) -> HashMap<SlotId, AirConst> {
    let mut values: HashMap<ValueId, AirConst> = HashMap::new();
    for op in ops {
        match &op.instr {
            AirInstr::Const { dest, value } => {
                values.insert(*dest, value.clone());
            }
            AirInstr::SlotSet { slot, value } => {
                if let Some(slot) = propagatable_slot_index(slot, safe_slots) {
                    match values.get(value) {
                        Some(constant) => {
                            state.insert(slot, constant.clone());
                        }
                        None => {
                            state.remove(&slot);
                        }
                    }
                }
            }
            AirInstr::SlotGet { dest, slot } => {
                if let Some(slot) = propagatable_slot_index(slot, safe_slots) {
                    if let Some(constant) = state.get(&slot) {
                        values.insert(*dest, constant.clone());
                    }
                }
            }
            _ if instr_invalidates_local_slot_facts(&op.instr) => {
                state.clear();
            }
            _ => {}
        }
    }
    state
}

/// `Execute` and dynamic calls can run a snippet rooted at the current frame,
/// which resolves and rewrites local slots by name (`EvalNameSet`/by-ref
/// arguments). The builtin `Вычислить`/`Eval` is the direct such call;
/// dynamic call targets may hold a reference to it, so they are conservative.
fn instr_invalidates_local_slot_facts(instr: &AirInstr) -> bool {
    match instr {
        AirInstr::Execute { .. } => true,
        AirInstr::Call { target, .. } => match target {
            AirCallTarget::Method { .. } | AirCallTarget::Imported { .. } => false,
            AirCallTarget::Dynamic(_) | AirCallTarget::EvalName { .. } => true,
            AirCallTarget::Global { name, .. } => {
                let lower = name.to_lowercase();
                lower == "вычислить" || lower == "eval"
            }
        },
        _ => false,
    }
}

fn rewrite_slot_constants(
    ops: &mut [AirOp],
    mut state: HashMap<SlotId, AirConst>,
    safe_slots: &HashSet<SlotId>,
) -> bool {
    let mut values: HashMap<ValueId, AirConst> = HashMap::new();
    let mut changed = false;
    for op in ops {
        let replacement = match &op.instr {
            AirInstr::Const { dest, value } => {
                values.insert(*dest, value.clone());
                None
            }
            AirInstr::SlotSet { slot, value } => {
                if let Some(slot) = propagatable_slot_index(slot, safe_slots) {
                    match values.get(value) {
                        Some(constant) => {
                            state.insert(slot, constant.clone());
                        }
                        None => {
                            state.remove(&slot);
                        }
                    }
                }
                None
            }
            AirInstr::SlotGet { dest, slot } => propagatable_slot_index(slot, safe_slots)
                .and_then(|slot| state.get(&slot).cloned().map(|constant| (*dest, constant))),
            _ if instr_invalidates_local_slot_facts(&op.instr) => {
                state.clear();
                None
            }
            _ => None,
        };
        if let Some((dest, constant)) = replacement {
            op.instr = AirInstr::Const {
                dest,
                value: constant.clone(),
            };
            values.insert(dest, constant);
            changed = true;
        }
    }
    changed
}

fn fold_constants_and_branches(function: &mut AirFunction) -> bool {
    let mut changed = false;
    for block in &mut function.blocks {
        let mut constants: HashMap<ValueId, AirConst> = HashMap::new();
        for op in &mut block.ops {
            let folded = match &op.instr {
                AirInstr::Const { dest, value } => {
                    constants.insert(*dest, value.clone());
                    None
                }
                AirInstr::ToBool { dest, value } => constants
                    .get(value)
                    .and_then(const_truthiness)
                    .map(|truthy| (*dest, AirConst::Bool(truthy))),
                AirInstr::Unary { dest, op, operand } => match (op, constants.get(operand)) {
                    (UnaryOp::Not, Some(constant)) => {
                        const_truthiness(constant).map(|truthy| (*dest, AirConst::Bool(!truthy)))
                    }
                    (UnaryOp::Plus, Some(AirConst::Number(raw))) => {
                        fold_unary_number(UnaryOp::Plus, raw).map(|value| (*dest, value))
                    }
                    (UnaryOp::Minus, Some(AirConst::Number(raw))) => {
                        fold_unary_number(UnaryOp::Minus, raw).map(|value| (*dest, value))
                    }
                    _ => None,
                },
                AirInstr::Binary {
                    dest,
                    op,
                    left,
                    right,
                } => match (constants.get(left), constants.get(right)) {
                    (Some(left_const), Some(right_const)) => {
                        fold_binary(*op, left_const, right_const).map(|value| (*dest, value))
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some((dest, value)) = folded {
                // Folded constants still decode literals at runtime, so keep
                // the original unwind target instead of silently discarding it.
                op.instr = AirInstr::Const {
                    dest,
                    value: value.clone(),
                };
                constants.insert(dest, value);
                changed = true;
            }
        }
        let folded_terminator = match &block.terminator {
            AirTerminator::Branch {
                condition,
                then_block,
                else_block,
            } => match constants.get(condition) {
                Some(AirConst::Bool(value)) => Some(AirTerminator::Jump(if *value {
                    *then_block
                } else {
                    *else_block
                })),
                _ => None,
            },
            _ => None,
        };
        if let Some(terminator) = folded_terminator {
            block.terminator = terminator;
            changed = true;
        }
    }
    changed
}

/// Mirrors runtime `bsl_rt_core::ops::to_bool` for constants that can be
/// decoded without raising. Returns `None` when runtime evaluation would
/// throw or when the rule is not known to match runtime semantics.
fn const_truthiness(constant: &AirConst) -> Option<bool> {
    match constant {
        AirConst::Undefined | AirConst::Null | AirConst::Omitted => Some(false),
        AirConst::Bool(value) => Some(*value),
        AirConst::Number(raw) => match parse_number_text(raw.trim()).ok()? {
            ParsedNumber::Int(value) => Some(value != 0),
            ParsedNumber::Decimal(decimal) => Some(!decimal.is_zero()),
        },
        AirConst::String(raw) => decode_string_literal(raw).ok().map(|text| !text.is_empty()),
        AirConst::Date(raw) => date_literal_truthiness(raw),
    }
}

fn date_literal_truthiness(raw: &str) -> Option<bool> {
    let digits = date_literal_digits(raw);
    if !date_digits_are_valid(&digits) {
        return None;
    }
    Some(digits.iter().any(|&digit| digit != 0))
}

#[derive(Clone, Copy)]
enum NumericConst {
    Int(i64),
    Decimal(Decimal),
}

impl NumericConst {
    fn to_decimal(self) -> Decimal {
        match self {
            NumericConst::Int(value) => Decimal::from_i64(value),
            NumericConst::Decimal(decimal) => decimal,
        }
    }
}

fn parse_numeric_const(raw: &str) -> Option<NumericConst> {
    match parse_number_text(raw.trim()).ok()? {
        ParsedNumber::Int(value) => Some(NumericConst::Int(value)),
        ParsedNumber::Decimal(decimal) => Some(NumericConst::Decimal(decimal)),
    }
}

fn encode_decimal_const(decimal: Decimal) -> AirConst {
    let mut text = decimal.to_string();
    if !text.contains('.') && !text.contains('e') && !text.contains('E') {
        // Keep the Decimal tag on runtime decode instead of narrowing to Int.
        text.push_str(".0");
    }
    AirConst::Number(text)
}

fn numeric_const_op(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod
            | BinaryOp::Eq
            | BinaryOp::NotEq
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge
    )
}

fn fold_unary_number(op: UnaryOp, raw: &str) -> Option<AirConst> {
    match parse_number_text(raw.trim()).ok()? {
        ParsedNumber::Int(value) => match op {
            UnaryOp::Plus => Some(AirConst::Number(value.to_string())),
            UnaryOp::Minus => {
                if let Some(negated) = value.checked_neg() {
                    Some(AirConst::Number(negated.to_string()))
                } else {
                    // Negating i64::MIN produces a Decimal at runtime.
                    let negated = Decimal::from_i64(value).neg().ok()?;
                    Some(encode_decimal_const(negated))
                }
            }
            UnaryOp::Not => None,
        },
        ParsedNumber::Decimal(decimal) => match op {
            UnaryOp::Plus => Some(encode_decimal_const(decimal)),
            UnaryOp::Minus => {
                let negated = decimal.neg().ok()?;
                Some(encode_decimal_const(negated))
            }
            UnaryOp::Not => None,
        },
    }
}

fn fold_numeric_binary(op: BinaryOp, left: NumericConst, right: NumericConst) -> Option<AirConst> {
    match op {
        BinaryOp::Add => {
            if let (NumericConst::Int(a), NumericConst::Int(b)) = (left, right) {
                if let Some(value) = a.checked_add(b) {
                    return Some(AirConst::Number(value.to_string()));
                }
            }
            let sum = left.to_decimal().add(&right.to_decimal()).ok()?;
            Some(encode_decimal_const(sum))
        }
        BinaryOp::Sub => {
            if let (NumericConst::Int(a), NumericConst::Int(b)) = (left, right) {
                if let Some(value) = a.checked_sub(b) {
                    return Some(AirConst::Number(value.to_string()));
                }
            }
            let difference = left.to_decimal().sub(&right.to_decimal()).ok()?;
            Some(encode_decimal_const(difference))
        }
        BinaryOp::Mul => {
            if let (NumericConst::Int(a), NumericConst::Int(b)) = (left, right) {
                if let Some(value) = a.checked_mul(b) {
                    return Some(AirConst::Number(value.to_string()));
                }
            }
            let product = left.to_decimal().mul(&right.to_decimal()).ok()?;
            Some(encode_decimal_const(product))
        }
        BinaryOp::Div => {
            let right_is_zero = match right {
                NumericConst::Int(value) => value == 0,
                NumericConst::Decimal(decimal) => decimal.is_zero(),
            };
            if right_is_zero {
                return None;
            }
            if let (NumericConst::Int(a), NumericConst::Int(b)) = (left, right) {
                if let Some(quotient) = a.checked_div(b) {
                    if a.checked_rem(b) == Some(0) {
                        return Some(AirConst::Number(quotient.to_string()));
                    }
                }
            }
            let quotient = left.to_decimal().div(&right.to_decimal()).ok()?;
            Some(encode_decimal_const(quotient))
        }
        BinaryOp::Mod => {
            let right_is_zero = match right {
                NumericConst::Int(value) => value == 0,
                NumericConst::Decimal(decimal) => decimal.is_zero(),
            };
            if right_is_zero {
                return None;
            }
            if let (NumericConst::Int(a), NumericConst::Int(b)) = (left, right) {
                return Some(AirConst::Number(a.checked_rem(b).unwrap_or(0).to_string()));
            }
            let remainder = left.to_decimal().rem(&right.to_decimal()).ok()?;
            Some(encode_decimal_const(remainder))
        }
        BinaryOp::Eq
        | BinaryOp::NotEq
        | BinaryOp::Lt
        | BinaryOp::Le
        | BinaryOp::Gt
        | BinaryOp::Ge => {
            let ordering = compare_numeric(left, right);
            let result = match op {
                BinaryOp::Eq => ordering == Ordering::Equal,
                BinaryOp::NotEq => ordering != Ordering::Equal,
                BinaryOp::Lt => ordering == Ordering::Less,
                BinaryOp::Le => ordering != Ordering::Greater,
                BinaryOp::Gt => ordering == Ordering::Greater,
                BinaryOp::Ge => ordering != Ordering::Less,
                _ => unreachable!(),
            };
            Some(AirConst::Bool(result))
        }
        BinaryOp::And | BinaryOp::Or => None,
    }
}

fn compare_numeric(left: NumericConst, right: NumericConst) -> Ordering {
    match (left, right) {
        (NumericConst::Int(a), NumericConst::Int(b)) => a.cmp(&b),
        _ => left.to_decimal().compare(&right.to_decimal()),
    }
}

fn string_cmp_units(left_raw: &str, right_raw: &str) -> Option<Ordering> {
    let left = decode_string_literal(left_raw).ok()?;
    let right = decode_string_literal(right_raw).ok()?;
    Some(left.encode_utf16().cmp(right.encode_utf16()))
}

fn fold_binary(op: BinaryOp, left: &AirConst, right: &AirConst) -> Option<AirConst> {
    if let (AirConst::Number(a), AirConst::Number(b)) = (left, right) {
        if numeric_const_op(op) {
            let left = parse_numeric_const(a)?;
            let right = parse_numeric_const(b)?;
            return fold_numeric_binary(op, left, right);
        }
    }
    match (op, left, right) {
        (BinaryOp::Add, AirConst::String(a), AirConst::String(b)) => {
            let mut value = decode_string_literal(a).ok()?;
            value.push_str(&decode_string_literal(b).ok()?);
            Some(AirConst::String(encode_string_literal(&value)))
        }
        (BinaryOp::Eq, AirConst::String(a), AirConst::String(b)) => {
            Some(AirConst::Bool(string_cmp_units(a, b)? == Ordering::Equal))
        }
        (BinaryOp::NotEq, AirConst::String(a), AirConst::String(b)) => {
            Some(AirConst::Bool(string_cmp_units(a, b)? != Ordering::Equal))
        }
        (BinaryOp::Lt, AirConst::String(a), AirConst::String(b)) => {
            Some(AirConst::Bool(string_cmp_units(a, b)? == Ordering::Less))
        }
        (BinaryOp::Le, AirConst::String(a), AirConst::String(b)) => {
            Some(AirConst::Bool(string_cmp_units(a, b)? != Ordering::Greater))
        }
        (BinaryOp::Gt, AirConst::String(a), AirConst::String(b)) => {
            Some(AirConst::Bool(string_cmp_units(a, b)? == Ordering::Greater))
        }
        (BinaryOp::Ge, AirConst::String(a), AirConst::String(b)) => {
            Some(AirConst::Bool(string_cmp_units(a, b)? != Ordering::Less))
        }
        (BinaryOp::Eq, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(a == b)),
        (BinaryOp::NotEq, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(a != b)),
        (BinaryOp::Eq, AirConst::Null, AirConst::Null) => Some(AirConst::Bool(true)),
        (BinaryOp::Eq, AirConst::Undefined, AirConst::Undefined) => Some(AirConst::Bool(true)),
        (BinaryOp::NotEq, AirConst::Null, AirConst::Null) => Some(AirConst::Bool(false)),
        (BinaryOp::NotEq, AirConst::Undefined, AirConst::Undefined) => Some(AirConst::Bool(false)),
        (BinaryOp::And, left, right) => Some(AirConst::Bool(
            const_truthiness(left)? && const_truthiness(right)?,
        )),
        (BinaryOp::Or, left, right) => Some(AirConst::Bool(
            const_truthiness(left)? || const_truthiness(right)?,
        )),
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
            AirTerminator::Raise {
                value: Some(value), ..
            } => {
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
        AirInstr::IndexSet {
            object,
            index,
            value,
        } => {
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
        AirInstr::EvalNameGet { .. }
        | AirInstr::EvalNameRef { .. }
        | AirInstr::EvalNameDeclare { .. } => {}
        AirInstr::EvalNameSet { value, .. } => {
            used.insert(*value);
        }
        AirInstr::AddHandler { event, handler } | AirInstr::RemoveHandler { event, handler } => {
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

fn eliminate_dead_pure_ops(function: &mut AirFunction) -> bool {
    let mut any_changed = false;
    loop {
        let used = collect_used_values(function);
        let mut changed = false;
        for block in &mut function.blocks {
            let before = block.ops.len();
            block.ops.retain(|op| {
                match instr_dest_if_pure(&op.instr) {
                    Some(dest) if !used.contains(&dest) => {
                        // Dropping an unused may-throw instruction would remove
                        // an observable exception, whether or not it is inside
                        // a `Попытка` block (`unwind` is `None` outside try, so
                        // it cannot be used as the throwability predicate).
                        match &op.instr {
                            AirInstr::SlotGet { .. } => true,
                            AirInstr::Const { value, .. } => const_may_throw(value),
                            _ => false,
                        }
                    }
                    _ => true,
                }
            });
            if block.ops.len() != before {
                changed = true;
            }
        }
        if changed {
            any_changed = true;
        } else {
            break;
        }
    }
    any_changed
}

/// Returns true when decoding the constant at runtime can raise a BSL
/// exception (invalid number/date literal). Number validation reuses the
/// shared runtime parser from `bsl-literal`; date validation mirrors
/// `parse_date_literal`.
fn const_may_throw(value: &AirConst) -> bool {
    match value {
        AirConst::Number(raw) => parse_number_literal(raw).is_err(),
        AirConst::Date(raw) => !date_literal_is_valid(raw),
        AirConst::String(_) => false,
        AirConst::Undefined | AirConst::Null | AirConst::Bool(_) | AirConst::Omitted => false,
    }
}

fn date_literal_digits(raw: &str) -> Vec<u8> {
    let trimmed = raw.trim();
    let inner = if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    inner
        .bytes()
        .filter(|byte| byte.is_ascii_digit())
        .map(|byte| byte - b'0')
        .collect()
}

fn date_digits_are_valid(digits: &[u8]) -> bool {
    if !matches!(digits.len(), 8 | 12 | 14) {
        return false;
    }
    if digits.iter().all(|&digit| digit == 0) {
        return true;
    }
    let number = |start: usize, end: usize| -> i64 {
        digits[start..end]
            .iter()
            .fold(0i64, |value, &digit| value * 10 + i64::from(digit))
    };
    let year = number(0, 4);
    let month = number(4, 6);
    let day = number(6, 8);
    let (hour, minute, second) = match digits.len() {
        8 => (0, 0, 0),
        12 => (number(8, 10), number(10, 12), 0),
        _ => (number(8, 10), number(10, 12), number(12, 14)),
    };
    year != 0
        && (1..=12).contains(&month)
        && day >= 1
        && day <= days_in_month(year, month)
        && (0..=23).contains(&hour)
        && (0..=59).contains(&minute)
        && (0..=59).contains(&second)
}

fn date_literal_is_valid(raw: &str) -> bool {
    date_digits_are_valid(&date_literal_digits(raw))
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn remove_unreachable_blocks(function: &mut AirFunction) -> bool {
    let count = function.blocks.len();
    if count == 0 || function.entry as usize >= count {
        return false;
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
            AirTerminator::Branch {
                then_block,
                else_block,
                ..
            } => {
                stack.push(then_block);
                stack.push(else_block);
            }
            AirTerminator::Raise {
                unwind: Some(target),
                ..
            } => stack.push(target),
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
        return false;
    }

    let fallback = function.entry;
    for block in &mut new_blocks {
        for op in &mut block.ops {
            if let Some(target) = op.unwind {
                op.unwind = Some(mapping.get(&target).copied().unwrap_or(fallback));
            }
        }
        block.terminator =
            match std::mem::replace(&mut block.terminator, AirTerminator::Unreachable) {
                AirTerminator::Jump(target) => {
                    AirTerminator::Jump(mapping.get(&target).copied().unwrap_or(fallback))
                }
                AirTerminator::Branch {
                    condition,
                    then_block,
                    else_block,
                } => AirTerminator::Branch {
                    condition,
                    then_block: mapping.get(&then_block).copied().unwrap_or(fallback),
                    else_block: mapping.get(&else_block).copied().unwrap_or(fallback),
                },
                AirTerminator::Raise {
                    value,
                    unwind,
                    span,
                } => AirTerminator::Raise {
                    value,
                    unwind: unwind.map(|target| mapping.get(&target).copied().unwrap_or(fallback)),
                    span,
                },
                other => other,
            };
    }
    function.entry = mapping.get(&function.entry).copied().unwrap_or(fallback);
    function.blocks = new_blocks;
    true
}
