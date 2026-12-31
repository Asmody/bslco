use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::error::RuntimeError;
use crate::heap::{Heap, HeapObject};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

const INVALID_PARAMETER: &str = "Недопустимое значение параметра";

pub(crate) fn call_builtin(
    rt: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Option<Result<Value, RuntimeError>> {
    let result = match name {
        "стрначинаетсяс" | "strstartswith" => starts_with(rt, args, name),
        "стрзаканчиваетсяна" | "strendswith" => ends_with(rt, args, name),
        "стрразделить" | "strsplit" => split(rt, args, name),
        "стршаблон" => template(rt, args, name),
        "стрсоединить" => join(rt, args, name),
        "стрнайти" | "найти" => find(rt, args, name),
        "стрчисловхождений" | "stroccurrencecount" => {
            count_occurrences(rt, args, name)
        }
        "стрчислострок" | "strlinecount" => line_count(rt, args, name),
        "стрполучитьстроку" | "strgetline" => get_line(rt, args, name),
        "сред" | "mid" => substring(rt, args, name),
        "лев" | "left" => left(rt, args, name),
        "прав" | "right" => right(rt, args, name),
        "символ" | "char" => symbol(rt, args, name),
        "стрзаменить" => replace_all(rt, args, name),
        "нстр" => localize(rt, args, name),
        "врег" | "upper" => case_convert(rt, args, name, true),
        "нрег" | "lower" => case_convert(rt, args, name, false),
        "трег" | "title" => title_case(rt, args, name),
        "стрсравнить" | "strcompare" => compare(rt, args, name),
        _ => return None,
    };
    Some(result)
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

fn integer_arg(heap: &Heap, value: Value, label: &str) -> Result<i64, RuntimeError> {
    if value.tag() == ValueTag::Int {
        Ok(value.as_int().unwrap_or(0))
    } else {
        Err(RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: {label} должно быть целым числом, получено {}",
            ops::type_name(heap, value)
        )))
    }
}

fn numeric_integer_arg(heap: &Heap, value: Value, label: &str) -> Result<i64, RuntimeError> {
    match value.tag() {
        ValueTag::Int => Ok(value.as_int().unwrap_or(0)),
        ValueTag::Decimal => ops::index_to_i64(heap, value).map_err(|_| {
            RuntimeError::Bsl(format!(
                "{INVALID_PARAMETER}: {label} должно быть целым числом, получено {}",
                ops::type_name(heap, value)
            ))
        }),
        _ => Err(RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: {label} должно быть целым числом, получено {}",
            ops::type_name(heap, value)
        ))),
    }
}

/// Borrows a string argument as UTF-16 units. Missing values (`Undefined`,
/// `Omitted` and `Null`) are treated as the empty string.
fn units_or_empty<'a>(
    heap: &'a Heap,
    value: Value,
) -> Result<std::borrow::Cow<'a, [u16]>, RuntimeError> {
    match value.tag() {
        ValueTag::Str => Ok(std::borrow::Cow::Borrowed(ops::string_units(heap, value)?)),
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
            Ok(std::borrow::Cow::Borrowed(&[]))
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(heap, value),
        }),
    }
}

fn optional_integer(
    heap: &Heap,
    arg: Option<&Value>,
    label: &str,
    default: i64,
) -> Result<i64, RuntimeError> {
    match arg {
        None => Ok(default),
        Some(value) if matches!(value.tag(), ValueTag::Omitted | ValueTag::Undefined) => {
            Ok(default)
        }
        Some(value) => numeric_integer_arg(heap, *value, label),
    }
}

fn starts_with(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 2)?;
    if matches!(args[0].tag(), ValueTag::Undefined | ValueTag::Null) {
        return Ok(Value::bool(false));
    }
    let haystack = units_or_empty(&rt.heap, args[0])?;
    let needle = units_or_empty(&rt.heap, args[1])?;
    if needle.is_empty() {
        return Err(RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: пустая строка поиска"
        )));
    }
    let matches = haystack.len() >= needle.len() && haystack[..needle.len()] == needle[..];
    Ok(Value::bool(matches))
}

fn ends_with(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 2)?;
    if matches!(args[0].tag(), ValueTag::Undefined | ValueTag::Null) {
        return Ok(Value::bool(false));
    }
    let haystack = units_or_empty(&rt.heap, args[0])?;
    let needle = units_or_empty(&rt.heap, args[1])?;
    if needle.is_empty() {
        return Err(RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: пустая строка поиска"
        )));
    }
    Ok(Value::bool(haystack.ends_with(&needle)))
}

fn split(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 3)?;
    let source = units_or_empty(&rt.heap, args[0])?;
    let separator = units_or_empty(&rt.heap, args[1])?;
    let include_empty = if args.len() < 3 {
        true
    } else {
        match args[2].tag() {
            ValueTag::Omitted | ValueTag::Undefined => true,
            _ => ops::to_bool(&rt.heap, args[2])?,
        }
    };
    let parts = if separator.is_empty() {
        vec![source.into_owned()]
    } else {
        split_units(&source, &separator, include_empty)
    };
    let items: Vec<Value> = parts
        .into_iter()
        .map(|part| rt.alloc_string_utf16(part))
        .collect();
    Ok(rt.alloc_array(items))
}

fn split_units(source: &[u16], separator: &[u16], include_empty: bool) -> Vec<Vec<u16>> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    while index + separator.len() <= source.len() {
        if &source[index..index + separator.len()] == separator {
            let part = source[start..index].to_vec();
            if include_empty || !part.is_empty() {
                parts.push(part);
            }
            index += separator.len();
            start = index;
        } else {
            index += 1;
        }
    }
    let tail = source[start..].to_vec();
    if include_empty || !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn template(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 1, usize::MAX)?;
    let template_units = units_or_empty(&rt.heap, args[0])?;
    let params = &args[1..];
    let mut output = Vec::new();
    let mut highest = 0usize;
    let mut index = 0usize;
    while index < template_units.len() {
        let unit = template_units[index];
        if unit != b'%' as u16 {
            output.push(unit);
            index += 1;
            continue;
        }
        if index + 1 >= template_units.len() {
            return Err(template_error("одиночный символ %"));
        }
        let next = template_units[index + 1];
        if next == b'%' as u16 {
            output.push(b'%' as u16);
            index += 2;
            continue;
        }
        let (number, consumed) = parse_placeholder(&template_units, index)?;
        if number == 0 || number > 10 {
            return Err(template_error(format!(
                "недопустимый номер параметра {number}"
            )));
        }
        highest = highest.max(number);
        if let Some(param) = params.get(number - 1) {
            append_parameter(&mut output, &rt.heap, *param)?;
        }
        index += consumed;
    }
    if params.len() > highest {
        for extra in &params[highest..] {
            if !matches!(extra.tag(), ValueTag::Omitted | ValueTag::Undefined) {
                return Err(RuntimeError::Bsl(format!(
                    "{INVALID_PARAMETER}: лишний параметр шаблона"
                )));
            }
        }
    }
    Ok(rt.alloc_string_utf16(output))
}

fn parse_placeholder(units: &[u16], percent: usize) -> Result<(usize, usize), RuntimeError> {
    let next = units[percent + 1];
    if next == b'(' as u16 {
        let mut cursor = percent + 2;
        let mut digits = 0usize;
        let mut number = 0usize;
        while cursor < units.len() && units[cursor] != b')' as u16 {
            let digit = digit_value(units[cursor])
                .ok_or_else(|| template_error("недопустимый номер параметра"))?;
            number = number
                .checked_mul(10)
                .and_then(|value| value.checked_add(digit))
                .ok_or_else(|| template_error("слишком большой номер параметра"))?;
            digits += 1;
            cursor += 1;
        }
        if cursor >= units.len() || digits == 0 {
            return Err(template_error("некорректный номер параметра в скобках"));
        }
        Ok((number, cursor + 1 - percent))
    } else if digit_value(next).is_some() {
        let mut cursor = percent + 1;
        let mut number = 0usize;
        while cursor < units.len() {
            let Some(digit) = digit_value(units[cursor]) else {
                break;
            };
            number = number
                .checked_mul(10)
                .and_then(|value| value.checked_add(digit))
                .ok_or_else(|| template_error("слишком большой номер параметра"))?;
            cursor += 1;
        }
        Ok((number, cursor - percent))
    } else {
        Err(template_error("недопустимый символ после %"))
    }
}

fn digit_value(unit: u16) -> Option<usize> {
    if unit >= b'0' as u16 && unit <= b'9' as u16 {
        Some((unit - b'0' as u16) as usize)
    } else {
        None
    }
}

fn template_error(detail: impl std::fmt::Display) -> RuntimeError {
    RuntimeError::Bsl(format!(
        "{INVALID_PARAMETER}: недопустимый шаблон строки ({detail})"
    ))
}

fn append_parameter(out: &mut Vec<u16>, heap: &Heap, param: Value) -> Result<(), RuntimeError> {
    match param.tag() {
        ValueTag::Str => out.extend_from_slice(ops::string_units(heap, param)?),
        ValueTag::Undefined | ValueTag::Omitted => {}
        _ => {
            let text = ops::value_to_string(heap, param)?;
            out.extend(crate::encode_utf16(&text));
        }
    }
    Ok(())
}

fn join(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 1, 2)?;
    let items: &[Value] = match args[0].tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => &[],
        ValueTag::Obj => {
            let id = args[0].as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match rt.heap.get(id)? {
                HeapObject::Array(items) | HeapObject::FixedArray(items) => items.as_slice(),
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Массив",
                        actual: ops::type_name(&rt.heap, args[0]),
                    })
                }
            }
        }
        _ => {
            return Err(RuntimeError::TypeMismatch {
                expected: "Массив",
                actual: ops::type_name(&rt.heap, args[0]),
            })
        }
    };
    let separator = if args.len() < 2 {
        std::borrow::Cow::Borrowed(&[][..])
    } else {
        units_or_empty(&rt.heap, args[1])?
    };
    let mut capacity = items
        .len()
        .saturating_sub(1)
        .saturating_mul(separator.len());
    for item in items {
        if item.tag() == ValueTag::Str {
            capacity = capacity.saturating_add(ops::string_units(&rt.heap, *item)?.len());
        } else {
            capacity = capacity.saturating_add(16);
        }
    }
    let mut output = Vec::with_capacity(capacity);
    for (position, item) in items.iter().enumerate() {
        if position > 0 {
            output.extend_from_slice(&separator[..]);
        }
        append_parameter(&mut output, &rt.heap, *item)?;
    }
    Ok(rt.alloc_string_utf16(output))
}

/// Search arguments accept strings and omitted values; numeric values are
/// coerced to their canonical string representation (numbers are valid
/// substring/search arguments in the reference implementation).
fn search_units<'a>(
    heap: &'a Heap,
    value: Value,
) -> Result<std::borrow::Cow<'a, [u16]>, RuntimeError> {
    match value.tag() {
        ValueTag::Str => Ok(std::borrow::Cow::Borrowed(ops::string_units(heap, value)?)),
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
            Ok(std::borrow::Cow::Borrowed(&[]))
        }
        ValueTag::Int | ValueTag::Decimal => {
            let text = ops::value_to_string(heap, value)?;
            Ok(std::borrow::Cow::Owned(crate::encode_utf16(&text)))
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(heap, value),
        }),
    }
}

fn find(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 5)?;
    let haystack = search_units(&rt.heap, args[0])?;
    let needle = search_units(&rt.heap, args[1])?;
    let direction = optional_integer(&rt.heap, args.get(2), "направление поиска", 0)?;
    if direction != 0 && direction != 1 {
        return Err(RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: недопустимое направление поиска {direction}"
        )));
    }
    let default_start = if direction == 0 {
        1
    } else {
        haystack.len().max(1) as i64
    };
    let start = optional_integer(&rt.heap, args.get(3), "начальная позиция", default_start)?;
    let occurrence = optional_integer(&rt.heap, args.get(4), "номер вхождения", 1)?;
    if start < 1 || start as u128 > haystack.len() as u128 + 1 {
        return Err(RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: начальная позиция {start}"
        )));
    }
    if occurrence == 0 {
        return Err(RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: номер вхождения 0"
        )));
    }
    if occurrence < 0 {
        return Ok(Value::int(0));
    }
    if needle.is_empty() {
        let position = if direction == 0 {
            let target = start as i128 + occurrence as i128 - 1;
            if target <= haystack.len() as i128 + 1 {
                target
            } else {
                0
            }
        } else {
            let target = start as i128 - occurrence as i128 + 1;
            if target >= 1 {
                target
            } else {
                0
            }
        };
        return Ok(Value::int(position as i64));
    }
    if needle.len() > haystack.len() {
        return Ok(Value::int(0));
    }
    let last_match_start = haystack.len() - needle.len() + 1;
    let mut remaining = occurrence;
    if direction == 0 {
        let first = start as usize;
        if first > last_match_start {
            return Ok(Value::int(0));
        }
        for position in first..=last_match_start {
            let offset = position - 1;
            if haystack[offset..offset + needle.len()] == needle[..] {
                remaining -= 1;
                if remaining == 0 {
                    return Ok(Value::int(position as i64));
                }
            }
        }
    } else {
        let mut position = (start as usize).min(last_match_start);
        while position >= 1 {
            let offset = position - 1;
            if haystack[offset..offset + needle.len()] == needle[..] {
                remaining -= 1;
                if remaining == 0 {
                    return Ok(Value::int(position as i64));
                }
            }
            position -= 1;
        }
    }
    Ok(Value::int(0))
}

fn count_occurrences(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 2)?;
    let source = units_or_empty(&rt.heap, args[0])?;
    let needle = units_or_empty(&rt.heap, args[1])?;
    if needle.is_empty() || needle.len() > source.len() {
        return Ok(Value::int(0));
    }
    let mut count = 0i64;
    let mut index = 0usize;
    while index + needle.len() <= source.len() {
        if source[index..index + needle.len()] == needle[..] {
            count += 1;
            index += needle.len();
        } else {
            index += 1;
        }
    }
    Ok(Value::int(count))
}

fn line_count(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 1, 1)?;
    let units = units_or_empty(&rt.heap, args[0])?;
    let mut count = 1i64;
    let mut index = 0usize;
    while index < units.len() {
        match units[index] {
            0x0D => {
                count += 1;
                index += 1;
                if index < units.len() && units[index] == 0x0A {
                    index += 1;
                }
            }
            0x0A => {
                count += 1;
                index += 1;
            }
            _ => index += 1,
        }
    }
    Ok(Value::int(count))
}

fn get_line(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 2)?;
    let units = units_or_empty(&rt.heap, args[0])?;
    let line_number = numeric_integer_arg(&rt.heap, args[1], "номер строки")?;
    if line_number < 1 {
        return Ok(rt.alloc_string_utf16(Vec::new()));
    }
    let target = usize::try_from(line_number).unwrap_or(usize::MAX);
    let mut line = 1usize;
    let mut start = 0usize;
    let mut index = 0usize;
    while index < units.len() {
        let unit = units[index];
        if unit != 0x0D && unit != 0x0A {
            index += 1;
            continue;
        }
        if line == target {
            return Ok(rt.alloc_string_utf16(units[start..index].to_vec()));
        }
        line += 1;
        index += 1;
        if unit == 0x0D && index < units.len() && units[index] == 0x0A {
            index += 1;
        }
        start = index;
    }
    if line == target {
        Ok(rt.alloc_string_utf16(units[start..].to_vec()))
    } else {
        Ok(rt.alloc_string_utf16(Vec::new()))
    }
}

fn substring(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 3)?;
    let source = units_or_empty(&rt.heap, args[0])?;
    let position = integer_arg(&rt.heap, args[1], "начальная позиция")?;
    let requested_length = match args.get(2) {
        None => None,
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null
            ) =>
        {
            None
        }
        Some(value) => Some(integer_arg(&rt.heap, *value, "длина")?),
    };
    if position < 1 || position as u128 > source.len() as u128 {
        return Err(RuntimeError::Bsl(format!(
            "{INVALID_PARAMETER}: начальная позиция {position}"
        )));
    }
    let start = (position - 1) as usize;
    let available = source.len() - start;
    let take = match requested_length {
        // OneScript: omitted/negative length means "to the end of the string".
        None => available,
        Some(requested_length) if requested_length <= 0 => 0,
        Some(requested_length) => usize::try_from(requested_length)
            .unwrap_or(usize::MAX)
            .min(available),
    };
    Ok(rt.alloc_string_utf16(source[start..start + take].to_vec()))
}

fn title_case(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 1, 1)?;
    let units = units_or_empty(&rt.heap, args[0])?;
    let mut output = units.to_vec();
    let mut in_word = false;
    for (index, slot) in output.iter_mut().enumerate() {
        let unit = *slot;
        let ch = char::from_u32(unit as u32).unwrap_or('\u{fffd}');
        let is_letter = ch.is_alphabetic();
        if index == 0 {
            if is_letter {
                in_word = true;
                if ch.is_lowercase() {
                    if let Some(upper) = simple_case_unit(unit, true) {
                        *slot = upper;
                    }
                }
            }
            continue;
        }
        if in_word && is_letter {
            if let Some(lower) = simple_case_unit(unit, false) {
                *slot = lower;
            }
        } else if is_title_separator_or_punctuation(ch) {
            in_word = false;
        } else if !in_word && is_letter {
            in_word = true;
            if ch.is_lowercase() {
                if let Some(upper) = simple_case_unit(unit, true) {
                    *slot = upper;
                }
            }
        }
    }
    Ok(rt.alloc_string_utf16(output))
}

fn is_title_separator_or_punctuation(ch: char) -> bool {
    if ch.is_whitespace() {
        return true;
    }
    if !ch.is_ascii() {
        // Approximate Unicode punctuation/separator categories for BMP
        // characters: anything non-alphanumeric that is not a control or a
        // math/currency symbol.
        return !ch.is_alphanumeric()
            && !ch.is_control()
            && !matches!(ch, '+' | '<' | '=' | '>' | '|' | '~' | '$' | '^' | '`');
    }
    matches!(
        ch,
        '!' | '"'
            | '#'
            | '%'
            | '&'
            | '\''
            | '('
            | ')'
            | '*'
            | ','
            | '-'
            | '.'
            | '/'
            | ':'
            | ';'
            | '?'
            | '@'
            | '['
            | '\\'
            | ']'
            | '_'
            | '{'
            | '}'
    )
}

fn compare(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 2)?;
    let first = units_or_empty(&rt.heap, args[0])?;
    let second = units_or_empty(&rt.heap, args[1])?;
    let mut index = 0;
    let result = loop {
        match (first.get(index), second.get(index)) {
            (None, None) => break 0,
            (None, Some(_)) => break -1,
            (Some(_), None) => break 1,
            (Some(&a), Some(&b)) => {
                let folded_a = simple_case_unit(a, false).unwrap_or(a);
                let folded_b = simple_case_unit(b, false).unwrap_or(b);
                if folded_a < folded_b {
                    break -1;
                }
                if folded_a > folded_b {
                    break 1;
                }
                index += 1;
            }
        }
    };
    Ok(Value::int(result))
}

fn left(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 2)?;
    let source = units_or_empty(&rt.heap, args[0])?;
    let requested_length = match args[1].tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => 0,
        _ => integer_arg(&rt.heap, args[1], "длина")?,
    };
    if requested_length <= 0 {
        return Ok(rt.alloc_string_utf16(Vec::new()));
    }
    let take = usize::try_from(requested_length)
        .unwrap_or(usize::MAX)
        .min(source.len());
    Ok(rt.alloc_string_utf16(source[..take].to_vec()))
}

fn right(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 2, 2)?;
    let source = units_or_empty(&rt.heap, args[0])?;
    let requested_length = match args[1].tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => 0,
        _ => integer_arg(&rt.heap, args[1], "длина")?,
    };
    if requested_length <= 0 {
        return Ok(rt.alloc_string_utf16(Vec::new()));
    }
    let take = usize::try_from(requested_length)
        .unwrap_or(usize::MAX)
        .min(source.len());
    Ok(rt.alloc_string_utf16(source[source.len() - take..].to_vec()))
}

fn symbol(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 1, 1)?;
    let code = match args[0].tag() {
        ValueTag::Int => args[0].as_int().unwrap_or(0),
        ValueTag::Decimal => {
            let decimal = ops::decimal_from_value(&rt.heap, args[0])?;
            if decimal.scale() != 0 {
                return Err(RuntimeError::Bsl(format!(
                    "{INVALID_PARAMETER}: код символа должен быть целым числом"
                )));
            }
            let mantissa = decimal.mantissa();
            if !(0..=0xFFFF_i128).contains(&mantissa) {
                return Ok(rt.alloc_string_utf16(Vec::new()));
            }
            mantissa as i64
        }
        _ => {
            return Err(RuntimeError::TypeMismatch {
                expected: "Число",
                actual: ops::type_name(&rt.heap, args[0]),
            })
        }
    };
    if !(0..=0xFFFF).contains(&code) {
        return Ok(rt.alloc_string_utf16(Vec::new()));
    }
    Ok(rt.alloc_string_utf16(vec![code as u16]))
}

fn replace_all(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 3, 3)?;
    let source = units_or_empty(&rt.heap, args[0])?;
    let search = units_or_empty(&rt.heap, args[1])?;
    let replacement = units_or_empty(&rt.heap, args[2])?;
    if source.is_empty() || search.is_empty() {
        return Ok(rt.alloc_string_utf16(source.into_owned()));
    }
    let mut output = Vec::with_capacity(source.len());
    let mut index = 0usize;
    while index < source.len() {
        if index + search.len() <= source.len() && source[index..index + search.len()] == search[..]
        {
            output.extend_from_slice(&replacement);
            index += search.len();
        } else {
            output.push(source[index]);
            index += 1;
        }
    }
    Ok(rt.alloc_string_utf16(output))
}

type LocalizedTemplate = Rc<Vec<(String, String)>>;

// Bounded per-thread cache of parsed localized-string templates (`НСтр`/
// `NStr`). Limited to `LOCALIZED_CACHE_LIMIT` (128) entries and cleared on
// overflow; it only avoids re-parsing, not shared runtime state.
thread_local! {
    static LOCALIZED_CACHE: RefCell<HashMap<String, LocalizedTemplate>> =
        RefCell::new(HashMap::new());
}

const LOCALIZED_CACHE_LIMIT: usize = 128;

fn parse_localized_uncached(template: &str) -> Result<LocalizedTemplate, RuntimeError> {
    parse_localized(template).map(Rc::new)
}

fn cached_localized(template: &str) -> Result<LocalizedTemplate, RuntimeError> {
    let cached = LOCALIZED_CACHE.with(|cache| cache.borrow().get(template).cloned());
    if let Some(cached) = cached {
        return Ok(cached);
    }
    let parsed = parse_localized_uncached(template)?;
    LOCALIZED_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= LOCALIZED_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(template.to_string(), parsed.clone());
    });
    Ok(parsed)
}

fn localize(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_args(name, args, 1, 2)?;
    let entries = match args[0].tag() {
        ValueTag::Str => {
            let template = ops::decode_string(&rt.heap, args[0])?;
            cached_localized(&template)?
        }
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => Rc::new(Vec::new()),
        _ => {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&rt.heap, args[0]),
            })
        }
    };
    let requested = if args.len() < 2 {
        None
    } else {
        match args[1].tag() {
            ValueTag::Str => Some(ops::decode_string(&rt.heap, args[1])?),
            ValueTag::Undefined | ValueTag::Omitted => None,
            ValueTag::Null => Some(String::new()),
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&rt.heap, args[1]),
                })
            }
        }
    };
    let value = match requested {
        None => entries
            .first()
            .map(|(_, value)| value.as_str())
            .unwrap_or(""),
        Some(language) => {
            let key = ops::lower_name(language.trim());
            entries
                .iter()
                .find(|(entry_language, _)| entry_language.as_str() == key.as_str())
                .map(|(_, value)| value.as_str())
                .unwrap_or("")
        }
    };
    Ok(rt.alloc_string(value))
}

fn parse_localized(template: &str) -> Result<Vec<(String, String)>, RuntimeError> {
    let mut entries = Vec::new();
    let mut rest = template.trim();
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix(';') {
            rest = stripped.trim_start();
            continue;
        }
        let Some(equal) = rest.find('=') else {
            return Err(localized_error());
        };
        let language = rest[..equal].trim();
        if language.is_empty() {
            return Err(localized_error());
        }
        rest = rest[equal + 1..].trim_start();
        let Some(after_quote) = rest.strip_prefix('\'') else {
            return Err(localized_error());
        };
        let mut value = String::new();
        let mut chars = after_quote.char_indices().peekable();
        let mut end = None;
        while let Some((index, ch)) = chars.next() {
            if ch == '\'' {
                if matches!(chars.peek(), Some((_, '\''))) {
                    chars.next();
                    value.push('\'');
                } else {
                    end = Some(index + ch.len_utf8());
                    break;
                }
            } else {
                value.push(ch);
            }
        }
        let Some(end) = end else {
            return Err(localized_error());
        };
        entries.push((ops::lower_name(language).into_owned(), value));
        rest = after_quote[end..].trim_start();
        if rest.is_empty() {
            break;
        }
        let Some(stripped) = rest.strip_prefix(';') else {
            return Err(localized_error());
        };
        rest = stripped.trim_start();
    }
    Ok(entries)
}

fn localized_error() -> RuntimeError {
    RuntimeError::Bsl(format!(
        "{INVALID_PARAMETER}: недопустимый формат локализованной строки"
    ))
}

fn case_convert(
    rt: &mut Runtime,
    args: &[Value],
    name: &str,
    upper: bool,
) -> Result<Value, RuntimeError> {
    expect_args(name, args, 1, 1)?;
    let units = units_or_empty(&rt.heap, args[0])?;
    Ok(rt.alloc_string_utf16(convert_units_case(&units, upper)))
}

fn simple_case_unit(unit: u16, upper: bool) -> Option<u16> {
    if unit < 0x80 {
        let byte = unit as u8;
        return Some(u16::from(if upper {
            byte.to_ascii_uppercase()
        } else {
            byte.to_ascii_lowercase()
        }));
    }
    if (0x0410..=0x042F).contains(&unit) {
        return Some(if upper { unit } else { unit + 0x20 });
    }
    if (0x0430..=0x044F).contains(&unit) {
        return Some(if upper { unit - 0x20 } else { unit });
    }
    if (0x0400..=0x040F).contains(&unit) {
        return Some(if upper { unit } else { unit + 0x50 });
    }
    if (0x0450..=0x045F).contains(&unit) {
        return Some(if upper { unit - 0x50 } else { unit });
    }
    None
}

fn convert_units_case(units: &[u16], upper: bool) -> Vec<u16> {
    let mut output = Vec::with_capacity(units.len());
    if units
        .iter()
        .all(|unit| simple_case_unit(*unit, upper).is_some())
    {
        output.extend(
            units
                .iter()
                .map(|unit| simple_case_unit(*unit, upper).unwrap_or(*unit)),
        );
        return output;
    }
    for decoded in std::char::decode_utf16(units.iter().copied()) {
        match decoded {
            Ok(character) => {
                if upper {
                    for mapped in character.to_uppercase() {
                        let mut buffer = [0u16; 2];
                        output.extend_from_slice(mapped.encode_utf16(&mut buffer));
                    }
                } else {
                    for mapped in character.to_lowercase() {
                        let mut buffer = [0u16; 2];
                        output.extend_from_slice(mapped.encode_utf16(&mut buffer));
                    }
                }
            }
            Err(error) => output.push(error.unpaired_surrogate()),
        }
    }
    output
}
