use crate::error::RuntimeError;
use crate::heap::Heap;
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

pub(crate) fn call_builtin(
    rt: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Option<Result<Value, RuntimeError>> {
    let result = match name.to_lowercase().as_str() {
        "побитовоеи" => binary(&rt.heap, args, name, |left, right| left & right),
        "побитовоеине" => binary(&rt.heap, args, name, |left, right| left & !right),
        "побитовоеили" => binary(&rt.heap, args, name, |left, right| left | right),
        "побитовоеисключительноеили" => binary(&rt.heap, args, name, |left, right| left ^ right),
        "побитовыйсдвигвлево" => shift(&rt.heap, args, name, true),
        "побитовыйсдвигвправо" => shift(&rt.heap, args, name, false),
        "установитьбит" => set_bit(rt, args, name),
        "проверитьбит" => check_bit(&rt.heap, args, name),
        "проверитьпобитовоймаске" => check_mask(&rt.heap, args, name),
        _ => return None,
    };
    Some(result)
}

fn expect_args(name: &str, args: &[Value], expected: usize) -> Result<(), RuntimeError> {
    if args.len() < expected {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > expected {
        return Err(RuntimeError::TypeMismatch {
            expected: "ожидалось другое число аргументов",
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

fn int_arg(heap: &Heap, value: Value, label: &str) -> Result<i64, RuntimeError> {
    if value.tag() == ValueTag::Int {
        Ok(value.as_int().unwrap_or(0))
    } else {
        Err(RuntimeError::Bsl(format!(
            "Недопустимое значение параметра: {label} должно быть целым числом, получено {}",
            ops::type_name(heap, value)
        )))
    }
}

fn bit_arg(heap: &Heap, value: Value, label: &str) -> Result<u32, RuntimeError> {
    let bit = int_arg(heap, value, label)?;
    if !(0..=31).contains(&bit) {
        return Err(RuntimeError::Bsl(format!(
            "Недопустимое значение параметра: номер бита {bit} вне диапазона 0..31"
        )));
    }
    Ok(bit as u32)
}

fn binary(
    heap: &Heap,
    args: &[Value],
    name: &str,
    operation: impl Fn(u32, u32) -> u32,
) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2)?;
    let left = int_arg(heap, args[0], "первый аргумент")? as u32;
    let right = int_arg(heap, args[1], "второй аргумент")? as u32;
    Ok(Value::int(operation(left, right) as i64))
}

fn shift(
    heap: &Heap,
    args: &[Value],
    name: &str,
    left_shift: bool,
) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2)?;
    let number = int_arg(heap, args[0], "число")? as u32;
    let shift = int_arg(heap, args[1], "смещение")?;
    if !(0..=31).contains(&shift) {
        return Err(RuntimeError::Bsl(format!(
            "Недопустимое значение параметра: смещение {shift} вне диапазона 0..31"
        )));
    }
    let result = if left_shift {
        number.wrapping_shl(shift as u32)
    } else {
        number >> (shift as u32)
    };
    Ok(Value::int(result as i64))
}

fn set_bit(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 3)?;
    let number = int_arg(&rt.heap, args[0], "число")? as u32;
    let bit = bit_arg(&rt.heap, args[1], "номер бита")?;
    let value = ops::to_bool(&rt.heap, args[2])?;
    let mask = 1u32 << bit;
    let result = if value {
        number | mask
    } else {
        number & !mask
    };
    Ok(Value::int(result as i64))
}

fn check_bit(heap: &Heap, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2)?;
    let number = int_arg(heap, args[0], "число")? as u32;
    let bit = bit_arg(heap, args[1], "номер бита")?;
    Ok(Value::bool((number & (1u32 << bit)) != 0))
}

fn check_mask(heap: &Heap, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2)?;
    let number = int_arg(heap, args[0], "число")? as u32;
    let mask = int_arg(heap, args[1], "битовая маска")? as u32;
    Ok(Value::bool((number & mask) == mask))
}
