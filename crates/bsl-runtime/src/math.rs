use std::cmp::Ordering;

use crate::decimal::{Decimal, MAX_SCALE};
use crate::error::RuntimeError;
use crate::heap::Heap;
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

const INVALID_PARAMETER: &str = "Недопустимое значение параметра";
const MAX_SIGNIFICANT_DIGITS: usize = 29;

pub(crate) fn call_builtin(
    rt: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Option<Result<Value, RuntimeError>> {
    let result = match name {
        "окр" | "round" => round(rt, args, name),
        "log" => unary(rt, args, name, |value| {
            if value > 0.0 {
                Ok(value.ln())
            } else {
                Err("аргумент должен быть больше нуля")
            }
        }),
        "log10" => unary(rt, args, name, |value| {
            if value > 0.0 {
                Ok(value.log10())
            } else {
                Err("аргумент должен быть больше нуля")
            }
        }),
        "sin" => unary(rt, args, name, |value| Ok(value.sin())),
        "cos" => unary(rt, args, name, |value| Ok(value.cos())),
        "tan" => unary(rt, args, name, |value| Ok(value.tan())),
        "asin" => unary(rt, args, name, |value| {
            if (-1.0..=1.0).contains(&value) {
                Ok(value.asin())
            } else {
                Err("аргумент должен быть в диапазоне [-1, 1]")
            }
        }),
        "acos" => unary(rt, args, name, |value| {
            if (-1.0..=1.0).contains(&value) {
                Ok(value.acos())
            } else {
                Err("аргумент должен быть в диапазоне [-1, 1]")
            }
        }),
        "atan" => unary(rt, args, name, |value| Ok(value.atan())),
        "exp" => unary(rt, args, name, |value| Ok(value.exp())),
        "pow" => power(rt, args, name),
        "мин" | "min" => min_max(rt, args, name, true),
        "макс" | "max" => min_max(rt, args, name, false),
        _ => return None,
    };
    Some(result)
}

impl Runtime {
    pub(crate) fn builtin_ceil(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "1 аргумент",
                actual: args.len().to_string(),
            });
        }
        match args[0].tag() {
            ValueTag::Int => Ok(args[0]),
            ValueTag::Decimal => {
                let decimal = ops::decimal_from_value(&self.heap, args[0])?;
                let scale = u32::from(decimal.scale());
                let truncated = if scale == 0 {
                    decimal.mantissa()
                } else {
                    decimal.mantissa() / 10i128.pow(scale)
                };
                if let Ok(value) = i64::try_from(truncated) {
                    Ok(Value::int(value))
                } else {
                    Ok(self.alloc_decimal(Decimal::from_parts(truncated, 0)?))
                }
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Число",
                actual: ops::type_name(&self.heap, args[0]),
            }),
        }
    }
}

fn expect_args(
    name: &str,
    args: &[Value],
    minimum: usize,
    maximum: usize,
) -> Result<(), RuntimeError> {
    if args.len() < minimum {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > maximum {
        return Err(RuntimeError::TypeMismatch {
            expected: "ожидалось другое число аргументов",
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

fn domain_error(name: &str, detail: impl std::fmt::Display) -> RuntimeError {
    RuntimeError::Bsl(format!("Ошибка вычисления функции '{name}': {detail}"))
}

fn overflow_error() -> RuntimeError {
    RuntimeError::Bsl(format!(
        "{INVALID_PARAMETER}: переполнение числового значения"
    ))
}

fn missing_optional(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(value) => matches!(
            value.tag(),
            ValueTag::Omitted | ValueTag::Undefined
        ),
    }
}

fn numeric_decimal(
    heap: &Heap,
    value: Value,
    label: &str,
) -> Result<Decimal, RuntimeError> {
    match value.tag() {
        ValueTag::Int => Ok(Decimal::from_i64(value.as_int().unwrap_or(0))),
        ValueTag::Decimal => ops::decimal_from_value(heap, value),
        ValueTag::Str => {
            let text = ops::decode_string(heap, value)?;
            match ops::parse_number_text(text.trim()) {
                Ok(ops::ParsedNumber::Int(number)) => Ok(Decimal::from_i64(number)),
                Ok(ops::ParsedNumber::Decimal(decimal)) => Ok(decimal),
                Err(error) => Err(RuntimeError::Bsl(format!(
                    "{INVALID_PARAMETER}: {label} должно быть числом ({error})"
                ))),
            }
        }
        _ => Err(RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: {label} должно быть числом, получено {}",
            ops::type_name(heap, value)
        ))),
    }
}

fn decimal_to_f64(decimal: &Decimal) -> f64 {
    let mantissa = decimal.mantissa() as f64;
    let scale = decimal.scale();
    if scale == 0 {
        mantissa
    } else {
        mantissa / 10f64.powi(i32::from(scale))
    }
}

/// Rounds an `f64` result to 15 significant digits using its decimal
/// representation and parses the digits directly into the runtime decimal
/// type, avoiding intermediate strings on the hot path.
fn decimal_from_f64_15(value: f64, name: &str) -> Result<Decimal, RuntimeError> {
    if !value.is_finite() {
        return Err(domain_error(name, "результат не является конечным числом"));
    }
    let text = format!("{:.14e}", value);
    if let Some(decimal) = parse_scientific_decimal(&text) {
        return Ok(decimal);
    }
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, ""));
    let mantissa = match mantissa.split_once('.') {
        Some((whole, fraction)) => {
            let fraction = fraction.trim_end_matches('0');
            if fraction.is_empty() {
                whole.to_string()
            } else {
                format!("{whole}.{fraction}")
            }
        }
        None => mantissa.to_string(),
    };
    let trimmed = if exponent.is_empty() {
        mantissa
    } else {
        format!("{mantissa}e{exponent}")
    };
    Decimal::parse(&trimmed).map_err(|error| domain_error(name, error))
}

/// Parses the scientific text produced by `format!("{:.14e}")` without
/// intermediate string allocations.
fn parse_scientific_decimal(text: &str) -> Option<Decimal> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let negative = match bytes.first() {
        Some(b'-') => {
            pos += 1;
            true
        }
        Some(b'+') => {
            pos += 1;
            false
        }
        _ => false,
    };
    let int_start = pos;
    let mut mantissa: i128 = 0;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        mantissa = mantissa
            .checked_mul(10)?
            .checked_add(i128::from(bytes[pos] - b'0'))?;
        pos += 1;
    }
    if pos == int_start {
        return None;
    }
    let mut fraction_digits = 0i32;
    if pos < bytes.len() && bytes[pos] == b'.' {
        pos += 1;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            mantissa = mantissa
                .checked_mul(10)?
                .checked_add(i128::from(bytes[pos] - b'0'))?;
            fraction_digits += 1;
            pos += 1;
        }
    }
    while fraction_digits > 0 && mantissa % 10 == 0 {
        mantissa /= 10;
        fraction_digits -= 1;
    }
    if pos >= bytes.len() || !matches!(bytes[pos], b'e' | b'E') {
        return None;
    }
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
    let mut exponent: i32 = 0;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        exponent = exponent
            .checked_mul(10)?
            .checked_add(i32::from(bytes[pos] - b'0'))?;
        pos += 1;
    }
    if pos == exp_start || pos != bytes.len() {
        return None;
    }
    if exponent_negative {
        exponent = -exponent;
    }
    let final_scale = fraction_digits - exponent;
    let mantissa = if negative {
        mantissa.checked_neg()?
    } else {
        mantissa
    };
    if final_scale < 0 {
        let extra = (-final_scale) as u32;
        if mantissa != 0 {
            if extra > 39 {
                return None;
            }
            let factor = 10i128.checked_pow(extra)?;
            let mantissa = mantissa.checked_mul(factor)?;
            return Decimal::from_parts(mantissa, 0).ok();
        }
        return Decimal::from_parts(mantissa, 0).ok();
    }
    if final_scale > i32::from(MAX_SCALE) {
        return None;
    }
    Decimal::from_parts(mantissa, final_scale as u8).ok()
}

fn unary<F>(
    rt: &mut Runtime,
    args: &[Value],
    name: &str,
    evaluate: F,
) -> Result<Value, RuntimeError>
where
    F: FnOnce(f64) -> Result<f64, &'static str>,
{
    expect_args(name, args, 1, 1)?;
    let argument = numeric_decimal(&rt.heap, args[0], "аргумент")?;
    let input = decimal_to_f64(&argument);
    if !input.is_finite() {
        return Err(domain_error(name, "аргумент не является числом"));
    }
    let output = evaluate(input).map_err(|detail| domain_error(name, detail))?;
    let decimal = decimal_from_f64_15(output, name)?;
    Ok(rt.alloc_decimal(decimal))
}

fn round(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 1, 3)?;
    let value = numeric_decimal(&rt.heap, args[0], "число")?;
    let digits = if missing_optional(args.get(1)) {
        0
    } else {
        parse_integer_decimal(&rt.heap, args[1], "разрядность")?
    };
    let mode_nonzero = if missing_optional(args.get(2)) {
        true
    } else {
        !numeric_decimal(&rt.heap, args[2], "режим округления")?.is_zero()
    };
    let rounded = round_decimal(&value, digits, mode_nonzero)?;
    if rounded.scale() == 0 {
        if let Some(value) = rounded.to_i64_exact() {
            return Ok(Value::int(value));
        }
    }
    Ok(rt.alloc_decimal(rounded))
}

fn parse_integer_decimal(
    heap: &Heap,
    value: Value,
    label: &str,
) -> Result<i64, RuntimeError> {
    let decimal = numeric_decimal(heap, value, label)?;
    decimal.to_i64_exact().ok_or_else(|| {
        RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: {label} должно быть целым числом"
        ))
    })
}

/// Rounds a decimal value to `digits` fractional places. Mode zero keeps an
/// exact decimal midpoint toward zero; any nonzero mode rounds the midpoint
/// away from zero. Negative `digits` round to tens, hundreds, and so on.
fn round_decimal(
    value: &Decimal,
    digits: i64,
    mode_nonzero: bool,
) -> Result<Decimal, RuntimeError> {
    let scale = i64::from(value.scale());
    if digits >= scale {
        return Ok(*value);
    }
    let drop = i128::from(scale) - i128::from(digits);
    let mantissa = value.mantissa();
    if mantissa == 0 {
        return Decimal::from_parts(0, 0);
    }
    let mut rounded_magnitude: u128 = if drop > 38 {
        0
    } else {
        let divisor = 10u128.pow(drop as u32);
        let magnitude = mantissa.unsigned_abs();
        let mut quotient = magnitude / divisor;
        let remainder = magnitude % divisor;
        let half = divisor / 2;
        let round_away = remainder > half || (remainder == half && mode_nonzero);
        if round_away {
            quotient = quotient.checked_add(1).ok_or_else(overflow_error)?;
        }
        quotient
    };

    if digits < 0 {
        if rounded_magnitude != 0 {
            let power = (-i128::from(digits)).try_into().unwrap_or(usize::MAX);
            if power > 38 {
                return Err(overflow_error());
            }
            let factor = 10u128.pow(power as u32);
            rounded_magnitude = rounded_magnitude
                .checked_mul(factor)
                .ok_or_else(overflow_error)?;
        }
        let mantissa = i128::try_from(rounded_magnitude).map_err(|_| overflow_error())?;
        let signed = if value.mantissa() < 0 {
            mantissa.checked_neg().ok_or_else(overflow_error)?
        } else {
            mantissa
        };
        Decimal::from_parts(signed, 0)
    } else {
        let mantissa = i128::try_from(rounded_magnitude).map_err(|_| overflow_error())?;
        let signed = if value.mantissa() < 0 {
            mantissa.checked_neg().ok_or_else(overflow_error)?
        } else {
            mantissa
        };
        Decimal::from_parts(signed, digits as u8)
    }
}

fn power(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 2)?;
    let base = numeric_decimal(&rt.heap, args[0], "основание")?;
    let exponent = numeric_decimal(&rt.heap, args[1], "показатель")?;
    if exponent.scale() == 0 && exponent.mantissa() >= 0 {
        let exponent = u64::try_from(exponent.mantissa()).map_err(|_| overflow_error())?;
        let result = pow_exact(base, exponent)?;
        return Ok(rt.alloc_decimal(result));
    }
    let base = decimal_to_f64(&base);
    let exponent = decimal_to_f64(&exponent);
    let result = base.powf(exponent);
    let decimal = decimal_from_f64_15(result, name)?;
    Ok(rt.alloc_decimal(decimal))
}

/// Exact decimal exponentiation by squaring. Every multiplication uses a wide
/// schoolbook significand product rounded to 29 significant digits; rounding
/// after every step is required for reference parity (for example
/// `Pow(2.001, 50)`).
fn pow_exact(mut base: Decimal, mut exponent: u64) -> Result<Decimal, RuntimeError> {
    let mut result = Decimal::from_i64(1);
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = wide_mul_round29(&result, &base)?;
        }
        exponent >>= 1;
        if exponent > 0 {
            base = wide_mul_round29(&base, &base)?;
        }
    }
    Ok(result)
}

fn wide_mul_round29(left: &Decimal, right: &Decimal) -> Result<Decimal, RuntimeError> {
    let negative = (left.mantissa() < 0) ^ (right.mantissa() < 0);
    let left_magnitude = left.mantissa().unsigned_abs();
    let right_magnitude = right.mantissa().unsigned_abs();
    if left_magnitude == 0 || right_magnitude == 0 {
        return Decimal::from_parts(0, 0);
    }

    let left_digits = decimal_digits(left_magnitude);
    let right_digits = decimal_digits(right_magnitude);
    let mut product = vec![0u32; left_digits.len() + right_digits.len()];
    for (left_index, &left_digit) in left_digits.iter().enumerate() {
        let mut carry = 0u32;
        for (right_index, &right_digit) in right_digits.iter().enumerate() {
            let index = left_index + right_index;
            let sum = product[index]
                + u32::from(left_digit) * u32::from(right_digit)
                + carry;
            product[index] = sum % 10;
            carry = sum / 10;
        }
        let mut index = left_index + right_digits.len();
        while carry > 0 {
            if index == product.len() {
                product.push(0);
            }
            let sum = product[index] + carry;
            product[index] = sum % 10;
            carry = sum / 10;
            index += 1;
        }
    }
    let mut digits: Vec<u8> = product.into_iter().map(|digit| digit as u8).collect();
    while digits.len() > 1 && digits.last() == Some(&0) {
        digits.pop();
    }

    let mut scale = i64::from(left.scale()) + i64::from(right.scale());
    if digits.len() > MAX_SIGNIFICANT_DIGITS {
        let drop = digits.len() - MAX_SIGNIFICANT_DIGITS;
        drop_low_digits(&mut digits, drop, true);
        scale -= drop as i64;
    }
    if digits.is_empty() || (digits.len() == 1 && digits[0] == 0) {
        return Decimal::from_parts(0, 0);
    }

    let max_scale = i64::from(MAX_SCALE);
    if scale > max_scale {
        let excess = (scale - max_scale) as usize;
        drop_low_digits(&mut digits, excess, true);
        scale = max_scale;
        if digits.is_empty() || (digits.len() == 1 && digits[0] == 0) {
            return Decimal::from_parts(0, 0);
        }
    }

    if scale < 0 {
        let extra = (-scale) as usize;
        if extra > 38 {
            return Err(overflow_error());
        }
        if digits.len() + extra > 39 {
            return Err(overflow_error());
        }
        let mut shifted = vec![0u8; extra];
        shifted.extend_from_slice(&digits);
        digits = shifted;
        scale = 0;
    }

    let mut magnitude: i128 = 0;
    for &digit in digits.iter().rev() {
        magnitude = magnitude
            .checked_mul(10)
            .and_then(|value| value.checked_add(i128::from(digit)))
            .ok_or_else(overflow_error)?;
    }
    let mantissa = if negative {
        magnitude.checked_neg().ok_or_else(overflow_error)?
    } else {
        magnitude
    };
    Decimal::from_parts(mantissa, scale as u8)
}

fn decimal_digits(mut value: u128) -> Vec<u8> {
    if value == 0 {
        return vec![0];
    }
    let mut digits = Vec::new();
    while value > 0 {
        digits.push((value % 10) as u8);
        value /= 10;
    }
    digits
}

/// Drops `count` low-order decimal digits from a little-endian digit vector,
/// optionally rounding the retained digits half away from zero.
fn drop_low_digits(digits: &mut Vec<u8>, count: usize, round: bool) {
    if count == 0 || digits.is_empty() {
        return;
    }
    if count >= digits.len() {
        let round_digit = if count == digits.len() {
            digits[digits.len() - 1]
        } else {
            0
        };
        digits.clear();
        if round && round_digit >= 5 {
            digits.push(1);
        }
        return;
    }
    let round_digit = digits[count - 1];
    digits.drain(0..count);
    if round && round_digit >= 5 {
        let mut index = 0;
        loop {
            if index == digits.len() {
                digits.push(1);
                break;
            }
            if digits[index] < 9 {
                digits[index] += 1;
                break;
            }
            digits[index] = 0;
            index += 1;
        }
    }
}

fn min_max(
    rt: &mut Runtime,
    args: &[Value],
    name: &str,
    find_minimum: bool,
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() == 1 {
        return Ok(args[0]);
    }
    let kind = match args[0].tag() {
        ValueTag::Int | ValueTag::Decimal => CompareKind::Numeric,
        ValueTag::Str => CompareKind::Text,
        _ => return Err(comparison_error(&rt.heap, args[0], args[1])),
    };
    let mut best = args[0];
    for &candidate in &args[1..] {
        let ordering = match kind {
            CompareKind::Numeric => {
                if !ops::is_numeric(candidate.tag()) {
                    return Err(comparison_error(&rt.heap, best, candidate));
                }
                compare_numbers(&rt.heap, best, candidate)?
            }
            CompareKind::Text => {
                if candidate.tag() != ValueTag::Str {
                    return Err(comparison_error(&rt.heap, best, candidate));
                }
                let left = ops::string_units(&rt.heap, best)?;
                let right = ops::string_units(&rt.heap, candidate)?;
                left.cmp(right)
            }
        };
        let replace = if find_minimum {
            ordering == Ordering::Greater
        } else {
            ordering == Ordering::Less
        };
        if replace {
            best = candidate;
        }
    }
    Ok(best)
}

#[derive(Clone, Copy)]
enum CompareKind {
    Numeric,
    Text,
}

fn comparison_error(heap: &Heap, left: Value, right: Value) -> RuntimeError {
    RuntimeError::Bsl(format!(
        "Сравнение на больше/меньше не поддерживается для значений типов '{}' и '{}'",
        ops::type_name(heap, left),
        ops::type_name(heap, right)
    ))
}

fn compare_numbers(
    heap: &Heap,
    left: Value,
    right: Value,
) -> Result<Ordering, RuntimeError> {
    if let (Some(left), Some(right)) = (left.as_int(), right.as_int()) {
        return Ok(left.cmp(&right));
    }
    let left = ops::decimal_from_value(heap, left)?;
    let right = ops::decimal_from_value(heap, right)?;
    Ok(left.cmp(&right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_from_f64_15_trims_trailing_mantissa_zeros() {
        let tiny = decimal_from_f64_15(1e-28, "Pow").expect("1e-28 is representable");
        assert_eq!(tiny.to_string(), "0.0000000000000000000000000001");
        let two_tiny = decimal_from_f64_15(2e-28, "Pow").expect("2e-28 is representable");
        assert_eq!(two_tiny.to_string(), "0.0000000000000000000000000002");

        let regular = decimal_from_f64_15(8103.083927575384, "Exp").unwrap();
        assert_eq!(regular.to_string(), "8103.08392757538");
    }
}
