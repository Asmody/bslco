use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::decimal::Decimal;
use crate::error::RuntimeError;
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

#[derive(Clone, Debug)]
struct Directive {
    /// `None` for a bare flag such as `ЧВН`; `Some` for `KEY=` / `KEY=value`.
    value: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Locale {
    EnUs,
    RuRu,
}

#[derive(Clone, Copy, Debug)]
struct DateParts {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

impl DateParts {
    fn from_ticks(ticks: i64) -> DateParts {
        let parts = crate::datetime::ticks_to_parts(ticks);
        DateParts {
            year: parts.year,
            month: parts.month,
            day: parts.day,
            hour: parts.hour,
            minute: parts.minute,
            second: parts.second,
        }
    }

    fn is_empty_date(&self) -> bool {
        self.year == 1
            && self.month == 1
            && self.day == 1
            && self.hour == 0
            && self.minute == 0
            && self.second == 0
    }
}

/// Formats a BSL value according to a format string. Strings are returned
/// unchanged; `Undefined`, `Omitted` and `Null` format to an empty string.
pub(crate) fn format_value(
    runtime: &mut Runtime,
    value: Value,
    format: &str,
) -> Result<Value, RuntimeError> {
    let text = match value.tag() {
        ValueTag::Str => return Ok(value),
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => String::new(),
        ValueTag::Bool => format_bool(value.as_bool().unwrap_or(false), format),
        ValueTag::Int => format_number(&Decimal::from_i64(value.as_int().unwrap_or(0)), format)?,
        ValueTag::Decimal => {
            let decimal = ops::decimal_from_value(&runtime.heap, value)?;
            format_number(&decimal, format)?
        }
        ValueTag::Date | ValueTag::EmptyDate => format_date_value(value, format),
        _ => ops::value_to_string(&runtime.heap, value)?,
    };
    Ok(runtime.alloc_string(&text))
}

type ParsedFormat = Rc<HashMap<String, Directive>>;

// Bounded per-thread cache of parsed `Формат`/`Format` templates. Limited to
// `FORMAT_CACHE_LIMIT` (256) entries and cleared on overflow; it only avoids
// re-parsing, not shared runtime state.
thread_local! {
    static FORMAT_CACHE: RefCell<HashMap<String, ParsedFormat>> = RefCell::new(HashMap::new());
}

const FORMAT_CACHE_LIMIT: usize = 256;

fn parsed_format(format: &str) -> ParsedFormat {
    let cached = FORMAT_CACHE.with(|cache| cache.borrow().get(format).cloned());
    if let Some(cached) = cached {
        return cached;
    }
    let parsed: ParsedFormat = Rc::new(parse_format(format));
    FORMAT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= FORMAT_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(format.to_string(), parsed.clone());
    });
    parsed
}

fn parse_format(format: &str) -> HashMap<String, Directive> {
    let chars: Vec<char> = format.chars().collect();
    let mut directives = HashMap::new();
    let mut start = 0usize;
    let mut index = 0usize;
    let mut in_quote = false;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\'' {
            if in_quote && index + 1 < chars.len() && chars[index + 1] == '\'' {
                index += 2;
                continue;
            }
            in_quote = !in_quote;
            index += 1;
            continue;
        }
        if ch == ';' && !in_quote {
            let segment: String = chars[start..index].iter().collect();
            parse_segment(&segment, &mut directives);
            start = index + 1;
        }
        index += 1;
    }
    let segment: String = chars[start..].iter().collect();
    parse_segment(&segment, &mut directives);
    directives
}

fn parse_segment(segment: &str, directives: &mut HashMap<String, Directive>) {
    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let equals = find_unquoted_equals(&chars);
    let (key_chars, raw_value) = match equals {
        Some(index) => (
            &chars[..index],
            Some(chars[index + 1..].iter().collect::<String>()),
        ),
        None => (&chars[..], None),
    };
    let key: String = key_chars.iter().collect();
    let lower = crate::ops::lower_name(key.trim());
    if lower.is_empty() {
        return;
    }
    let key = if lower.as_str() == "l" {
        "л".to_string()
    } else {
        lower.into_owned()
    };
    let value = raw_value.map(|raw| decode_quoted_value(&raw));
    directives.insert(key, Directive { value });
}

fn find_unquoted_equals(chars: &[char]) -> Option<usize> {
    let mut in_quote = false;
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\'' {
            if in_quote && index + 1 < chars.len() && chars[index + 1] == '\'' {
                index += 2;
                continue;
            }
            in_quote = !in_quote;
        } else if ch == '=' && !in_quote {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn decode_quoted_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('\'') {
        let inner = if trimmed.len() >= 2 && trimmed.ends_with('\'') {
            &trimmed[1..trimmed.len() - 1]
        } else {
            &trimmed[1..]
        };
        let chars: Vec<char> = inner.chars().collect();
        let mut result = String::with_capacity(inner.len());
        let mut index = 0usize;
        while index < chars.len() {
            if chars[index] == '\'' {
                if index + 1 < chars.len() && chars[index + 1] == '\'' {
                    result.push('\'');
                    index += 2;
                    continue;
                }
                result.push('\'');
            } else {
                result.push(chars[index]);
            }
            index += 1;
        }
        result
    } else {
        trimmed.to_string()
    }
}

fn locale_from(directives: &HashMap<String, Directive>) -> Locale {
    let Some(value) = directives.get("л").and_then(|dir| dir.value.as_deref()) else {
        return Locale::RuRu;
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "en_us" | "en-us" | "en" => Locale::EnUs,
        "ru_ru" | "ru-ru" | "ru" => Locale::RuRu,
        _ => Locale::RuRu,
    }
}

fn parse_directive_i64(directive: &Directive) -> Option<i64> {
    directive.value.as_deref()?.trim().parse::<i64>().ok()
}

fn format_bool(value: bool, format: &str) -> String {
    let directives = parsed_format(format);
    let key = if value { "би" } else { "бл" };
    if let Some(text) = directives.get(key).and_then(|dir| dir.value.as_deref()) {
        return text.to_string();
    }
    if value {
        "Да".to_string()
    } else {
        "Нет".to_string()
    }
}

#[derive(Clone, Debug)]
enum ZeroPresentation {
    DefaultNumeric,
    Literal(String),
}

const MAX_FORMAT_DIGITS: usize = 1024;

fn format_number(value: &Decimal, format: &str) -> Result<String, RuntimeError> {
    let directives = parsed_format(format);
    let directives = directives.as_ref();
    let locale = locale_from(directives);

    let width_directive = directives.get("чц");
    let explicit_width = width_directive.is_some();
    let width = match width_directive
        .and_then(parse_directive_i64)
        .filter(|&width| width > 0)
    {
        Some(width) => {
            let width = usize::try_from(width).map_err(|_| invalid_format_digits())?;
            if width > MAX_FORMAT_DIGITS {
                return Err(invalid_format_digits());
            }
            Some(width)
        }
        None => None,
    };

    let requested_fraction = match directives
        .get("чдц")
        .and_then(parse_directive_i64)
        .filter(|&fraction| fraction >= 0)
    {
        Some(fraction) => {
            let fraction = usize::try_from(fraction).map_err(|_| invalid_format_digits())?;
            if fraction > MAX_FORMAT_DIGITS {
                return Err(invalid_format_digits());
            }
            Some(fraction)
        }
        None => None,
    };

    let (int_digits, frac_digits) = decimal_digits(value);
    let natural_fraction = frac_digits.len();
    let fraction_digits = match requested_fraction {
        Some(fraction) => fraction,
        None if explicit_width => 0,
        None => natural_fraction,
    };
    let effective_fraction = match width {
        Some(width) => fraction_digits.min(width),
        None => fraction_digits,
    };

    let (rounded_int, rounded_frac) = round_digits(&int_digits, &frac_digits, effective_fraction);
    let is_zero = rounded_int == "0" && rounded_frac.bytes().all(|byte| byte == b'0');

    let zero_presentation = match directives.get("чн") {
        None => None,
        Some(directive) => match directive.value.as_deref() {
            None | Some("") => Some(ZeroPresentation::DefaultNumeric),
            Some(text) => Some(ZeroPresentation::Literal(text.to_string())),
        },
    };

    if is_zero {
        match &zero_presentation {
            Some(ZeroPresentation::Literal(text)) => return Ok(text.clone()),
            None if explicit_width => return Ok(String::new()),
            Some(ZeroPresentation::DefaultNumeric) | None => {}
        }
    }

    let leading_zeros = directives
        .get("чвн")
        .map(|directive| directive.value.is_some())
        .unwrap_or(false);

    let negative = value.mantissa() < 0 && !is_zero;
    let negative_mode = directives
        .get("чо")
        .and_then(parse_directive_i64)
        .unwrap_or(1);

    let (int_out, frac_out) = match width {
        Some(width) => {
            let capacity = width.saturating_sub(effective_fraction);
            let overflow = if capacity == 0 {
                rounded_int != "0"
            } else {
                rounded_int.len() > capacity
            };
            if overflow {
                (
                    "9".repeat(capacity),
                    "9".repeat(effective_fraction),
                )
            } else if capacity == 0 {
                (String::new(), rounded_frac)
            } else if leading_zeros {
                (
                    format!("{:0>width$}", rounded_int, width = capacity),
                    rounded_frac,
                )
            } else {
                (rounded_int, rounded_frac)
            }
        }
        None => (rounded_int, rounded_frac),
    };

    let grouping = match directives.get("чг") {
        None => Some((3usize, 3usize)),
        Some(directive) => match directive.value.as_deref() {
            None => Some((3usize, 3usize)),
            Some(raw) => parse_grouping(raw),
        },
    };

    let group_separator = match directives.get("чрг") {
        Some(directive) => match directive.value.as_deref() {
            Some(text) if !text.is_empty() => text.chars().next().unwrap().to_string(),
            _ => locale_group_separator(locale).to_string(),
        },
        None => locale_group_separator(locale).to_string(),
    };

    let fraction_separator = match directives.get("чрд") {
        Some(directive) => match directive.value.as_deref() {
            Some(text) if !text.is_empty() => text.chars().next().unwrap().to_string(),
            _ => locale_fraction_separator(locale).to_string(),
        },
        None => locale_fraction_separator(locale).to_string(),
    };

    let mut integer_text = int_out;
    if let Some((first, repeat)) = grouping {
        if !integer_text.is_empty() {
            integer_text =
                insert_group_separators(&integer_text, first, repeat, &group_separator);
        }
    }

    let mut rendered = integer_text;
    if effective_fraction > 0 {
        rendered.push_str(&fraction_separator);
        rendered.push_str(&frac_out);
    }
    if negative {
        rendered = apply_negative(rendered, negative_mode);
    }
    Ok(rendered)
}

fn invalid_format_digits() -> RuntimeError {
    RuntimeError::InvalidOperand(format!(
        "разрядность формата превышает допустимый предел ({MAX_FORMAT_DIGITS})"
    ))
}

fn locale_group_separator(locale: Locale) -> &'static str {
    match locale {
        Locale::EnUs => ",",
        Locale::RuRu => "\u{a0}",
    }
}

fn locale_fraction_separator(locale: Locale) -> &'static str {
    match locale {
        Locale::EnUs => ".",
        Locale::RuRu => ",",
    }
}

fn decimal_digits(value: &Decimal) -> (String, String) {
    let magnitude = value.mantissa().unsigned_abs();
    let scale = value.scale() as usize;
    let mut digits = magnitude.to_string();
    if scale == 0 {
        return (digits, String::new());
    }
    if digits.len() <= scale {
        let mut padded = "0".repeat(scale + 1 - digits.len());
        padded.push_str(&digits);
        digits = padded;
    }
    let split = digits.len() - scale;
    (digits[..split].to_string(), digits[split..].to_string())
}

fn round_digits(int_digits: &str, frac_digits: &str, fraction: usize) -> (String, String) {
    if fraction >= frac_digits.len() {
        let mut output = String::with_capacity(fraction);
        output.push_str(frac_digits);
        while output.len() < fraction {
            output.push('0');
        }
        return (normalize_integer(int_digits), output);
    }
    let mut combined = String::with_capacity(int_digits.len() + fraction);
    combined.push_str(int_digits);
    combined.push_str(&frac_digits[..fraction]);
    if frac_digits.as_bytes()[fraction] >= b'5' {
        combined = increment_decimal(&combined);
    }
    let split = combined.len() - fraction;
    (
        normalize_integer(&combined[..split]),
        combined[split..].to_string(),
    )
}

fn increment_decimal(digits: &str) -> String {
    let mut bytes = digits.as_bytes().to_vec();
    let mut index = bytes.len();
    let mut carry = true;
    while index > 0 && carry {
        index -= 1;
        if bytes[index] == b'9' {
            bytes[index] = b'0';
        } else {
            bytes[index] += 1;
            carry = false;
        }
    }
    let mut result = String::with_capacity(bytes.len() + usize::from(carry));
    if carry {
        result.push('1');
    }
    if let Ok(text) = std::str::from_utf8(&bytes) {
        result.push_str(text);
    }
    result
}

fn normalize_integer(digits: &str) -> String {
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_grouping(raw: &str) -> Option<(usize, usize)> {
    let mut runs = Vec::new();
    let mut current: Option<usize> = None;
    for ch in raw.chars() {
        if let Some(digit) = ch.to_digit(10) {
            let digit = digit as usize;
            current = Some(
                current
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(digit),
            );
        } else if let Some(value) = current.take() {
            runs.push(value);
        }
    }
    if let Some(value) = current.take() {
        runs.push(value);
    }
    let first = *runs.first()?;
    if first == 0 {
        return None;
    }
    let repeat = runs.get(1).copied().unwrap_or(0);
    Some((first, repeat))
}

fn insert_group_separators(
    digits: &str,
    first: usize,
    repeat: usize,
    separator: &str,
) -> String {
    let length = digits.len();
    if length == 0 || first == 0 {
        return digits.to_string();
    }
    if length <= first {
        return digits.to_string();
    }
    if repeat == 0 {
        return format!(
            "{}{}{}",
            &digits[..length - first],
            separator,
            &digits[length - first..]
        );
    }
    let mut chunks = Vec::new();
    let mut end = length;
    let first_length = first.min(end);
    end -= first_length;
    chunks.push(&digits[end..]);
    while end > 0 {
        let chunk = repeat.min(end);
        end -= chunk;
        chunks.push(&digits[end..end + chunk]);
    }
    chunks.reverse();
    chunks.join(separator)
}

fn apply_negative(text: String, mode: i64) -> String {
    match mode {
        0 => format!("({text})"),
        2 => format!("- {text}"),
        3 => format!("{text}-"),
        4 => format!("{text} -"),
        _ => format!("-{text}"),
    }
}

fn format_date_value(value: Value, format: &str) -> String {
    let directives = parsed_format(format);
    let parts = date_parts(value);
    let Some(parts) = parts else {
        if let Some(directive) = directives.get("дп") {
            return directive.value.clone().unwrap_or_default();
        }
        return String::new();
    };
    let locale = locale_from(&directives);
    if let Some(pattern) = directives.get("длф").and_then(|dir| dir.value.as_deref()) {
        return format_localized_date(&parts, pattern, locale);
    }
    if let Some(pattern) = directives.get("дф").and_then(|dir| dir.value.as_deref()) {
        return format_date_pattern(&parts, pattern, locale);
    }
    format_localized_date(&parts, "Д", locale)
}

fn date_parts(value: Value) -> Option<DateParts> {
    match value.tag() {
        ValueTag::EmptyDate => None,
        ValueTag::Date => {
            let parts = DateParts::from_ticks(value.as_date_ticks()?);
            if parts.is_empty_date() {
                None
            } else {
                Some(parts)
            }
        }
        _ => None,
    }
}

fn format_localized_date(parts: &DateParts, pattern: &str, locale: Locale) -> String {
    let localized_pattern = pattern.trim().to_uppercase();
    let date = local_date(parts, locale);
    let time = local_time(parts);
    match localized_pattern.as_str() {
        "Д" => date,
        "ДВ" => format!("{date} {time}"),
        "В" => time,
        "ДД" => long_date(parts, locale),
        "ДДВ" => format!("{} {time}", long_date(parts, locale)),
        _ => date,
    }
}

fn local_date(parts: &DateParts, locale: Locale) -> String {
    match locale {
        Locale::RuRu => format!("{:02}.{:02}.{:04}", parts.day, parts.month, parts.year),
        Locale::EnUs => format!("{:02}/{:02}/{:04}", parts.month, parts.day, parts.year),
    }
}

fn local_time(parts: &DateParts) -> String {
    format!("{}:{:02}:{:02}", parts.hour, parts.minute, parts.second)
}

fn long_date(parts: &DateParts, locale: Locale) -> String {
    let month_index = (parts.month - 1).clamp(0, 11) as usize;
    match locale {
        Locale::RuRu => format!(
            "{} {} {:04} г.",
            parts.day,
            RU_MONTHS_GENITIVE[month_index],
            parts.year
        ),
        Locale::EnUs => format!(
            "{} {}, {:04}",
            EN_MONTHS_FULL[month_index], parts.day, parts.year
        ),
    }
}

fn format_date_pattern(parts: &DateParts, pattern: &str, locale: Locale) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut output = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        let mut run = 1usize;
        while index + run < chars.len() && chars[index + run] == ch {
            run += 1;
        }
        match ch {
            'д' => {
                if run >= 2 {
                    output.push_str(&format!("{:02}", parts.day));
                } else {
                    output.push_str(&parts.day.to_string());
                }
            }
            'М' | 'M' => {
                let month_index = (parts.month - 1).clamp(0, 11) as usize;
                match run {
                    1 => output.push_str(&parts.month.to_string()),
                    2 => output.push_str(&format!("{:02}", parts.month)),
                    3 => output.push_str(month_short(locale, month_index)),
                    _ => output.push_str(month_full(locale, month_index)),
                }
            }
            'г' => match run {
                1 => output.push_str(&parts.year.to_string()),
                2 => output.push_str(&format!("{:02}", parts.year.rem_euclid(100))),
                _ => output.push_str(&format!("{:04}", parts.year)),
            },
            'ч' | 'Ч' => {
                if run >= 2 {
                    output.push_str(&format!("{:02}", parts.hour));
                } else {
                    output.push_str(&parts.hour.to_string());
                }
            }
            'м' => {
                if run >= 2 {
                    output.push_str(&format!("{:02}", parts.minute));
                } else {
                    output.push_str(&parts.minute.to_string());
                }
            }
            'с' => {
                if run >= 2 {
                    output.push_str(&format!("{:02}", parts.second));
                } else {
                    output.push_str(&parts.second.to_string());
                }
            }
            'р' => {
                for _ in 0..run {
                    output.push('0');
                }
            }
            'y' | 'Y' => match run {
                1 => output.push_str(&parts.year.to_string()),
                2 => output.push_str(&format!("{:02}", parts.year.rem_euclid(100))),
                _ => output.push_str(&format!("{:04}", parts.year)),
            },
            'd' | 'D' => {
                if run >= 2 {
                    output.push_str(&format!("{:02}", parts.day));
                } else {
                    output.push_str(&parts.day.to_string());
                }
            }
            'H' | 'h' => {
                if run >= 2 {
                    output.push_str(&format!("{:02}", parts.hour));
                } else {
                    output.push_str(&parts.hour.to_string());
                }
            }
            'm' => {
                if run >= 2 {
                    output.push_str(&format!("{:02}", parts.minute));
                } else {
                    output.push_str(&parts.minute.to_string());
                }
            }
            's' => {
                if run >= 2 {
                    output.push_str(&format!("{:02}", parts.second));
                } else {
                    output.push_str(&parts.second.to_string());
                }
            }
            _ => {
                for _ in 0..run {
                    output.push(ch);
                }
            }
        }
        index += run;
    }
    output
}

fn month_short(locale: Locale, month_index: usize) -> &'static str {
    let months = match locale {
        Locale::RuRu => &RU_MONTHS_SHORT,
        Locale::EnUs => &EN_MONTHS_SHORT,
    };
    months.get(month_index).copied().unwrap_or("")
}

fn month_full(locale: Locale, month_index: usize) -> &'static str {
    let months = match locale {
        Locale::RuRu => &RU_MONTHS_FULL,
        Locale::EnUs => &EN_MONTHS_FULL,
    };
    months.get(month_index).copied().unwrap_or("")
}

const RU_MONTHS_FULL: [&str; 12] = [
    "январь",
    "февраль",
    "март",
    "апрель",
    "май",
    "июнь",
    "июль",
    "август",
    "сентябрь",
    "октябрь",
    "ноябрь",
    "декабрь",
];

const RU_MONTHS_SHORT: [&str; 12] = [
    "янв", "фев", "мар", "апр", "май", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
];

const RU_MONTHS_GENITIVE: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

const EN_MONTHS_FULL: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const EN_MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
