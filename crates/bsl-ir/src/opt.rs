use std::collections::{HashMap, HashSet};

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
        let mut changed = fold_constants_and_branches(function);
        changed |= eliminate_dead_pure_ops(function);
        changed |= remove_unreachable_blocks(function);
        if !changed {
            break;
        }
    }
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
                AirInstr::ToBool { dest, value } => match constants.get(value) {
                    Some(AirConst::Bool(b)) => Some((*dest, AirConst::Bool(*b))),
                    Some(AirConst::Number(raw)) => {
                        parse_int_const(raw).map(|value| (*dest, AirConst::Bool(value != 0)))
                    }
                    _ => None,
                },
                AirInstr::Unary { dest, op, operand } => match (op, constants.get(operand)) {
                    (UnaryOp::Not, Some(AirConst::Bool(b))) => Some((*dest, AirConst::Bool(!*b))),
                    (UnaryOp::Not, Some(AirConst::Number(raw))) => {
                        parse_int_const(raw).map(|value| (*dest, AirConst::Bool(value == 0)))
                    }
                    (UnaryOp::Plus, Some(constant @ AirConst::Number(raw))) => {
                        parse_int_const(raw).map(|_| (*dest, constant.clone()))
                    }
                    (UnaryOp::Minus, Some(AirConst::Number(raw))) => {
                        parse_int_const(raw).and_then(|value| {
                            // i64::MIN negation produces a Decimal at runtime.
                            value
                                .checked_neg()
                                .map(|negated| (*dest, AirConst::Number(negated.to_string())))
                        })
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

fn simple_string_literal_inner(raw: &str) -> Option<&str> {
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    if inner.contains('"') || inner.contains('\n') || inner.contains('\r') {
        return None;
    }
    Some(inner)
}

fn parse_int_const(raw: &str) -> Option<i64> {
    let text = raw.trim();
    if text.contains('.') || text.contains('e') || text.contains('E') {
        return None;
    }
    text.parse::<i64>().ok()
}

fn fold_binary(op: BinaryOp, left: &AirConst, right: &AirConst) -> Option<AirConst> {
    if let (AirConst::Number(a), AirConst::Number(b)) = (left, right) {
        let a = parse_int_const(a)?;
        let b = parse_int_const(b)?;
        let folded = match op {
            BinaryOp::Add => a
                .checked_add(b)
                .map(|value| AirConst::Number(value.to_string())),
            BinaryOp::Sub => a
                .checked_sub(b)
                .map(|value| AirConst::Number(value.to_string())),
            BinaryOp::Mul => a
                .checked_mul(b)
                .map(|value| AirConst::Number(value.to_string())),
            BinaryOp::Div => {
                if b == 0 {
                    None
                } else if a.checked_rem(b) == Some(0) {
                    a.checked_div(b)
                        .map(|value| AirConst::Number(value.to_string()))
                } else {
                    // Exact integer division only; non-exact results are Decimal.
                    None
                }
            }
            BinaryOp::Mod => {
                if b == 0 {
                    None
                } else {
                    Some(AirConst::Number(a.checked_rem(b).unwrap_or(0).to_string()))
                }
            }
            BinaryOp::Eq => Some(AirConst::Bool(a == b)),
            BinaryOp::NotEq => Some(AirConst::Bool(a != b)),
            BinaryOp::Lt => Some(AirConst::Bool(a < b)),
            BinaryOp::Le => Some(AirConst::Bool(a <= b)),
            BinaryOp::Gt => Some(AirConst::Bool(a > b)),
            BinaryOp::Ge => Some(AirConst::Bool(a >= b)),
            _ => None,
        };
        if folded.is_some() {
            return folded;
        }
    }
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
/// exception (invalid number/date literal). The checks mirror
/// `parse_number_literal` / `Decimal::parse` / `parse_date_literal` in
/// `bsl-runtime` without allocating.
fn const_may_throw(value: &AirConst) -> bool {
    match value {
        AirConst::Number(raw) => !number_literal_is_valid(raw),
        AirConst::Date(raw) => !date_literal_is_valid(raw),
        AirConst::String(_) => false,
        AirConst::Undefined | AirConst::Null | AirConst::Bool(_) | AirConst::Omitted => false,
    }
}

fn number_literal_is_valid(raw: &str) -> bool {
    let text = raw.trim();
    let plain_integer = !text.contains('.') && !text.contains('e') && !text.contains('E');
    if plain_integer && text.parse::<i64>().is_ok() {
        return true;
    }
    decimal_parse_is_valid(text)
}

fn decimal_parse_is_valid(text: &str) -> bool {
    const MAX_SCALE: i128 = 28;
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut pos = 0usize;
    let mut negative = false;
    match bytes[0] {
        b'+' => pos += 1,
        b'-' => {
            negative = true;
            pos += 1;
        }
        _ => {}
    }
    let int_start = pos;
    let mut mantissa: i128 = 0;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        let digit = i128::from(bytes[pos] - b'0');
        let Some(next) = mantissa
            .checked_mul(10)
            .and_then(|value| value.checked_add(digit))
        else {
            return false;
        };
        mantissa = next;
        pos += 1;
    }
    if pos == int_start {
        return false;
    }
    let mut scale: i128 = 0;
    if pos < bytes.len() && bytes[pos] == b'.' {
        pos += 1;
        let frac_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            if scale == MAX_SCALE {
                return false;
            }
            let digit = i128::from(bytes[pos] - b'0');
            let Some(next) = mantissa
                .checked_mul(10)
                .and_then(|value| value.checked_add(digit))
            else {
                return false;
            };
            mantissa = next;
            pos += 1;
            scale += 1;
        }
        if pos == frac_start {
            return false;
        }
    }
    if pos < bytes.len() && matches!(bytes[pos], b'e' | b'E') {
        pos += 1;
        let mut exponent_negative = false;
        match bytes.get(pos) {
            Some(b'+') => pos += 1,
            Some(b'-') => {
                exponent_negative = true;
                pos += 1;
            }
            _ => {}
        }
        let exp_start = pos;
        let mut exponent: i64 = 0;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            let digit = i64::from(bytes[pos] - b'0');
            let Some(next) = exponent
                .checked_mul(10)
                .and_then(|value| value.checked_add(digit))
            else {
                return false;
            };
            exponent = next;
            pos += 1;
        }
        if pos == exp_start {
            return false;
        }
        let signed_exponent = if exponent_negative {
            -exponent
        } else {
            exponent
        };
        let final_scale = scale - i128::from(signed_exponent);
        if final_scale < 0 {
            let extra = (-final_scale) as u128;
            if mantissa != 0 {
                if extra > 39 {
                    return false;
                }
                let Some(factor) = pow10_checked(extra as u32) else {
                    return false;
                };
                let Some(next) = mantissa.checked_mul(factor) else {
                    return false;
                };
                mantissa = next;
            }
        } else if final_scale > MAX_SCALE {
            return false;
        }
    }
    if pos != bytes.len() {
        return false;
    }
    if negative && mantissa.checked_neg().is_none() {
        return false;
    }
    true
}

fn pow10_checked(exp: u32) -> Option<i128> {
    let mut value: i128 = 1;
    for _ in 0..exp {
        value = value.checked_mul(10)?;
    }
    Some(value)
}

fn date_literal_is_valid(raw: &str) -> bool {
    let trimmed = raw.trim();
    let inner = if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    let digits: Vec<u8> = inner
        .bytes()
        .filter(|byte| byte.is_ascii_digit())
        .map(|byte| byte - b'0')
        .collect();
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
