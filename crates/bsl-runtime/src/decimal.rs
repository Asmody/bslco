use crate::error::RuntimeError;
use std::cmp::Ordering;

pub(crate) const MAX_SCALE: u8 = 28;
const DIV_SCALE: u8 = 12;

/// Minimal fixed-point decimal: `mantissa / 10^scale`, always stored in
/// normalized form (no trailing fractional zeros, zero has scale 0).
#[derive(Debug, Clone, Copy)]
pub struct Decimal {
    mantissa: i128,
    scale: u8,
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.compare(other) == Ordering::Equal
    }
}

impl std::fmt::Display for Decimal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.render())
    }
}

fn overflow() -> RuntimeError {
    RuntimeError::InvalidOperand("Переполнение десятичного числа".to_string())
}

fn invalid(message: impl Into<String>) -> RuntimeError {
    RuntimeError::InvalidOperand(message.into())
}

fn pow10(exp: u32) -> Option<i128> {
    let mut value: i128 = 1;
    for _ in 0..exp {
        value = value.checked_mul(10)?;
    }
    Some(value)
}

fn rescale(mantissa: i128, shift: u8) -> Result<i128, RuntimeError> {
    if shift == 0 {
        return Ok(mantissa);
    }
    let factor = pow10(shift as u32).ok_or_else(overflow)?;
    mantissa.checked_mul(factor).ok_or_else(overflow)
}

impl Decimal {
    pub const fn from_i64(value: i64) -> Decimal {
        Decimal {
            mantissa: value as i128,
            scale: 0,
        }
    }

    /// Returns the normalized `(mantissa, scale)` pair used for hashing.
    pub(crate) fn normalized_parts(&self) -> (i128, u8) {
        (self.mantissa, self.scale)
    }

    pub fn from_parts(mantissa: i128, scale: u8) -> Result<Decimal, RuntimeError> {
        if scale > MAX_SCALE {
            return Err(invalid(format!(
                "Масштаб {scale} превышает максимальный ({MAX_SCALE})"
            )));
        }
        let mut mantissa = mantissa;
        let mut scale = scale;
        while scale > 0 && mantissa % 10 == 0 {
            mantissa /= 10;
            scale -= 1;
        }
        Ok(Decimal { mantissa, scale })
    }

    /// Parses an optional sign, decimal digits, an optional fractional part
    /// (`digits` or `digits.digits`), and an optional exponent (`e`/`E` with
    /// optional sign and digits). The final scale must not exceed 28.
    pub fn parse(text: &str) -> Result<Decimal, RuntimeError> {
        Self::parse_ascii_bytes(text.as_bytes())
    }

    /// Parses an ASCII decimal token directly from UTF-16 JSON units without
    /// allocating an intermediate `String`.
    pub(crate) fn parse_ascii_units(units: &[u16]) -> Result<Decimal, RuntimeError> {
        let mut stack = [0u8; 64];
        if units.len() <= stack.len() {
            for (index, &unit) in units.iter().enumerate() {
                if unit > 0x7F {
                    return Err(invalid("недопустимый символ в числе"));
                }
                stack[index] = unit as u8;
            }
            return Self::parse_ascii_bytes(&stack[..units.len()]);
        }
        let mut bytes = Vec::with_capacity(units.len());
        for &unit in units {
            if unit > 0x7F {
                return Err(invalid("недопустимый символ в числе"));
            }
            bytes.push(unit as u8);
        }
        Self::parse_ascii_bytes(&bytes)
    }

    fn parse_ascii_bytes(bytes: &[u8]) -> Result<Decimal, RuntimeError> {
        let display = || String::from_utf8_lossy(bytes);
        if bytes.is_empty() {
            return Err(invalid("пустая строка числа"));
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
            let digit = (bytes[pos] - b'0') as i128;
            mantissa = mantissa
                .checked_mul(10)
                .and_then(|value| value.checked_add(digit))
                .ok_or_else(overflow)?;
            pos += 1;
        }
        if pos == int_start {
            return Err(invalid(format!("ожидались цифры в числе {:?}", display())));
        }
        let mut scale = 0i128;
        if pos < bytes.len() && bytes[pos] == b'.' {
            pos += 1;
            let frac_start = pos;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                if scale == MAX_SCALE as i128 {
                    return Err(invalid(format!(
                        "Масштаб числа {:?} превышает максимальный ({MAX_SCALE})",
                        display()
                    )));
                }
                let digit = (bytes[pos] - b'0') as i128;
                mantissa = mantissa
                    .checked_mul(10)
                    .and_then(|value| value.checked_add(digit))
                    .ok_or_else(overflow)?;
                pos += 1;
                scale += 1;
            }
            if pos == frac_start {
                return Err(invalid(format!(
                    "пустая дробная часть в числе {:?}",
                    display()
                )));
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
                exponent = exponent
                    .checked_mul(10)
                    .and_then(|value| value.checked_add(digit))
                    .ok_or_else(|| {
                        if exponent_negative {
                            invalid(format!(
                                "Масштаб числа {:?} превышает максимальный ({MAX_SCALE})",
                                display()
                            ))
                        } else {
                            overflow()
                        }
                    })?;
                pos += 1;
            }
            if pos == exp_start {
                return Err(invalid(format!(
                    "пустая экспонента в числе {:?}",
                    display()
                )));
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
                    // A non-zero i128 multiplied by 10^39 always overflows.
                    if extra > 39 {
                        return Err(overflow());
                    }
                    let factor = pow10(extra as u32).ok_or_else(overflow)?;
                    mantissa = mantissa.checked_mul(factor).ok_or_else(overflow)?;
                }
                scale = 0;
            } else if final_scale > i128::from(MAX_SCALE) {
                return Err(invalid(format!(
                    "Масштаб числа {:?} превышает максимальный ({MAX_SCALE})",
                    display()
                )));
            } else {
                scale = final_scale;
            }
        }
        if pos != bytes.len() {
            return Err(invalid(format!(
                "недопустимый символ в числе {:?}",
                display()
            )));
        }
        if negative {
            mantissa = mantissa.checked_neg().ok_or_else(overflow)?;
        }
        Decimal::from_parts(mantissa, scale as u8)
    }

    /// Canonical formatting: no trailing fractional zeros, no leading zero
    /// suppression for values below one. Exposed through `Display`.
    fn render(&self) -> String {
        let magnitude = self.mantissa.unsigned_abs();
        let scale = self.scale as u32;
        let divisor = 10u128.pow(scale);
        let int_part = magnitude / divisor;
        let frac_part = magnitude % divisor;
        let mut out = String::new();
        if self.mantissa < 0 && magnitude != 0 {
            out.push('-');
        }
        out.push_str(&int_part.to_string());
        if frac_part != 0 && scale > 0 {
            let mut fraction = format!("{:0width$}", frac_part, width = scale as usize);
            while fraction.ends_with('0') {
                fraction.pop();
            }
            if !fraction.is_empty() {
                out.push('.');
                out.push_str(&fraction);
            }
        }
        out
    }

    pub fn add(&self, other: &Decimal) -> Result<Decimal, RuntimeError> {
        let scale = self.scale.max(other.scale);
        let left = rescale(self.mantissa, scale - self.scale)?;
        let right = rescale(other.mantissa, scale - other.scale)?;
        let sum = left.checked_add(right).ok_or_else(overflow)?;
        Decimal::from_parts(sum, scale)
    }

    pub fn sub(&self, other: &Decimal) -> Result<Decimal, RuntimeError> {
        let scale = self.scale.max(other.scale);
        let left = rescale(self.mantissa, scale - self.scale)?;
        let right = rescale(other.mantissa, scale - other.scale)?;
        let difference = left.checked_sub(right).ok_or_else(overflow)?;
        Decimal::from_parts(difference, scale)
    }

    pub fn mul(&self, other: &Decimal) -> Result<Decimal, RuntimeError> {
        let product = self
            .mantissa
            .checked_mul(other.mantissa)
            .ok_or_else(overflow)?;
        let mut mantissa = product;
        let mut scale = self.scale as u32 + other.scale as u32;
        while scale > MAX_SCALE as u32 && mantissa % 10 == 0 {
            mantissa /= 10;
            scale -= 1;
        }
        if scale > MAX_SCALE as u32 {
            return Err(invalid(format!(
                "Масштаб произведения {scale} превышает максимальный ({MAX_SCALE})"
            )));
        }
        Decimal::from_parts(mantissa, scale as u8)
    }

    /// Division with a target scale of 12 fractional digits, truncating toward zero.
    pub fn div(&self, other: &Decimal) -> Result<Decimal, RuntimeError> {
        if other.mantissa == 0 {
            return Err(RuntimeError::DivisionByZero);
        }
        let target = DIV_SCALE;
        let shift = target as i32 + other.scale as i32 - self.scale as i32;
        let (numerator, denominator) = if shift >= 0 {
            let factor = pow10(shift as u32).ok_or_else(overflow)?;
            let numerator = self.mantissa.checked_mul(factor).ok_or_else(overflow)?;
            (numerator, other.mantissa)
        } else {
            let factor = pow10((-shift) as u32).ok_or_else(overflow)?;
            let denominator = other.mantissa.checked_mul(factor).ok_or_else(overflow)?;
            (self.mantissa, denominator)
        };
        let quotient = numerator.checked_div(denominator).ok_or_else(overflow)?;
        Decimal::from_parts(quotient, target)
    }

    /// Remainder with C# decimal semantics: `self - other * trunc(self/other)`,
    /// so the result keeps the sign of the dividend (`5.5 % 2 = 1.5`,
    /// `-5.5 % 2 = -1.5`). Truncation happens on the 12-digit division
    /// quotient, matching how integer division rounds toward zero.
    pub fn rem(&self, other: &Decimal) -> Result<Decimal, RuntimeError> {
        let quotient = self.div(other)?;
        let factor = pow10(quotient.scale as u32).ok_or_else(overflow)?;
        let truncated = quotient.mantissa / factor;
        let whole = Decimal::from_parts(truncated, 0)?;
        let product = other.mul(&whole)?;
        self.sub(&product)
    }

    pub fn neg(&self) -> Result<Decimal, RuntimeError> {
        let mantissa = self.mantissa.checked_neg().ok_or_else(overflow)?;
        Decimal::from_parts(mantissa, self.scale)
    }

    /// Domain ordering of two decimals; named `compare` to stay distinct from
    /// the `Ord` trait convention.
    pub fn compare(&self, other: &Decimal) -> Ordering {
        let left_sign = self.mantissa.signum();
        let right_sign = other.mantissa.signum();
        if left_sign != right_sign {
            return left_sign.cmp(&right_sign);
        }
        if left_sign == 0 {
            return Ordering::Equal;
        }
        let magnitude = self.cmp_magnitude(other);
        if left_sign < 0 {
            magnitude.reverse()
        } else {
            magnitude
        }
    }

    pub fn is_zero(&self) -> bool {
        self.mantissa == 0
    }

    pub fn to_i64_exact(&self) -> Option<i64> {
        if self.scale != 0 {
            return None;
        }
        i64::try_from(self.mantissa).ok()
    }

    pub fn mantissa(&self) -> i128 {
        self.mantissa
    }

    pub fn scale(&self) -> u8 {
        self.scale
    }

    fn cmp_magnitude(&self, other: &Decimal) -> Ordering {
        let left = self.mantissa.unsigned_abs();
        let right = other.mantissa.unsigned_abs();
        match self.scale.cmp(&other.scale) {
            Ordering::Equal => left.cmp(&right),
            Ordering::Less => {
                let factor = 10u128.pow(u32::from(other.scale - self.scale));
                match left.checked_mul(factor) {
                    Some(scaled) => scaled.cmp(&right),
                    // A scaled magnitude that overflows u128 is strictly
                    // greater than any representable i128 magnitude.
                    None => Ordering::Greater,
                }
            }
            Ordering::Greater => {
                let factor = 10u128.pow(u32::from(self.scale - other.scale));
                match right.checked_mul(factor) {
                    Some(scaled) => left.cmp(&scaled),
                    None => Ordering::Less,
                }
            }
        }
    }
}
