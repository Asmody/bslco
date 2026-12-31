use crate::decimal::Decimal;
use crate::error::RuntimeError;

/// Numeric text parsed by `Число` and unary `+`: an exact integer when it fits
/// in `i64`, otherwise a decimal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ParsedNumber {
    Int(i64),
    Decimal(Decimal),
}

/// Decoded BSL number literal: plain integers that fit in `i64` stay exact,
/// everything else becomes a decimal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NumberLiteral {
    Int(i64),
    Decimal(Decimal),
}

/// Decodes a raw BSL number literal using the shared constant rules: trimmed
/// plain integers (no `.`, `e`, or `E`) that fit in `i64` become `Int`, all
/// other accepted forms are parsed as `Decimal`.
pub fn parse_number_literal(raw: &str) -> Result<NumberLiteral, RuntimeError> {
    match parse_number_text(raw.trim())? {
        ParsedNumber::Int(value) => Ok(NumberLiteral::Int(value)),
        ParsedNumber::Decimal(decimal) => Ok(NumberLiteral::Decimal(decimal)),
    }
}

pub fn parse_number_text(text: &str) -> Result<ParsedNumber, RuntimeError> {
    if text.is_empty() {
        return Err(RuntimeError::InvalidOperand(
            "пустая строка числа".to_string(),
        ));
    }
    // BSL accepts a trailing decimal point such as `17.` even though
    // `Decimal::parse` deliberately rejects an empty fractional part.
    let normalized = text
        .strip_suffix('.')
        .filter(|prefix| !prefix.is_empty())
        .unwrap_or(text);
    if !normalized.contains('.') {
        if let Ok(value) = normalized.parse::<i64>() {
            return Ok(ParsedNumber::Int(value));
        }
    }
    Ok(ParsedNumber::Decimal(Decimal::parse(normalized)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_integers_trailing_dot_decimals_and_exponents() {
        assert!(matches!(
            parse_number_text("17").unwrap(),
            ParsedNumber::Int(17)
        ));
        assert!(matches!(
            parse_number_text("17.").unwrap(),
            ParsedNumber::Int(17)
        ));
        assert!(matches!(
            parse_number_literal("+17").unwrap(),
            NumberLiteral::Int(17)
        ));
        match parse_number_text("1e2").unwrap() {
            ParsedNumber::Decimal(decimal) => assert_eq!(decimal.to_string(), "100"),
            other => panic!("expected decimal, got {other:?}"),
        }
        match parse_number_text("0.1").unwrap() {
            ParsedNumber::Decimal(decimal) => assert_eq!(decimal.to_string(), "0.1"),
            other => panic!("expected decimal, got {other:?}"),
        }
    }

    #[test]
    fn rejects_invalid_numbers() {
        assert!(parse_number_text("").is_err());
        assert!(parse_number_text("1e100000").is_err());
        assert!(parse_number_text("1.2.3").is_err());
    }

    #[test]
    fn decimal_add_matches_runtime_semantics() {
        let (ParsedNumber::Decimal(a), ParsedNumber::Decimal(b)) = (
            parse_number_text("0.1").unwrap(),
            parse_number_text("0.2").unwrap(),
        ) else {
            panic!("expected decimals");
        };
        assert_eq!(a.add(&b).unwrap().to_string(), "0.3");
    }
}
