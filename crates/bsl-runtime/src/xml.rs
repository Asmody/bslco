//! XML value conversion helpers used by `XMLСтрока` and `XMLЗначение`.

use crate::datetime;
use crate::encoding::{base64_decode, base64_encode, format_uuid, parse_uuid};
use crate::error::RuntimeError;
use crate::heap::{BinaryDataState, Heap, HeapObject};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

fn xml_error(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(message.into())
}

fn is_allowed_xml_enum(enum_name: &str) -> bool {
    matches!(
        crate::ops::lower_name(enum_name).as_str(),
        "допустимыйзнак" | "допустимаядлина"
    )
}

pub(crate) fn xml_string_builtin(
    runtime: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > 1 {
        return Err(RuntimeError::TypeMismatch {
            expected: "1 аргумент",
            actual: args.len().to_string(),
        });
    }
    let text = xml_string(&runtime.heap, args[0])?;
    Ok(runtime.alloc_string(&text))
}

/// Converts a BSL value to its XML string presentation.
pub(crate) fn xml_string(heap: &Heap, value: Value) -> Result<String, RuntimeError> {
    match value.tag() {
        ValueTag::Str => ops::decode_string(heap, value),
        ValueTag::Bool => Ok(if value.as_bool().unwrap_or(false) {
            "true".to_string()
        } else {
            "false".to_string()
        }),
        ValueTag::Int => Ok(value.as_int().unwrap_or(0).to_string()),
        ValueTag::Decimal => Ok(ops::decimal_from_value(heap, value)?.to_string()),
        ValueTag::Date => {
            let ticks = value.as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
            Ok(datetime::format_iso_naive(ticks))
        }
        ValueTag::EmptyDate => Ok(datetime::format_iso_naive(datetime::year_one_ticks())),
        ValueTag::Null | ValueTag::Undefined | ValueTag::Omitted => Ok(String::new()),
        ValueTag::Obj => {
            let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match heap.get(id)? {
                HeapObject::Uuid { bytes } => Ok(format_uuid(bytes)),
                HeapObject::BinaryData(state) => Ok(base64_encode(&state.data)),
                HeapObject::EnumValue {
                    enum_name,
                    value_name,
                } if is_allowed_xml_enum(enum_name) => Ok(value_name.clone()),
                _ => Err(xml_error(format!(
                    "Недопустимый тип значения для XMLСтрока: {}",
                    ops::type_name(heap, value)
                ))),
            }
        }
        _ => Err(xml_error(format!(
            "Недопустимый тип значения для XMLСтрока: {}",
            ops::type_name(heap, value)
        ))),
    }
}

pub(crate) fn xml_value_builtin(
    runtime: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    if args.len() < 2 {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > 2 {
        return Err(RuntimeError::TypeMismatch {
            expected: "2 аргумента",
            actual: args.len().to_string(),
        });
    }
    xml_value(runtime, args[0], args[1])
}

/// Converts an XML string presentation into a value of the requested BSL type.
pub(crate) fn xml_value(
    runtime: &mut Runtime,
    type_value: Value,
    text_value: Value,
) -> Result<Value, RuntimeError> {
    let canonical = match type_value.tag() {
        ValueTag::Obj => {
            let id = type_value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match runtime.heap.get(id)? {
                HeapObject::Type { name } => ops::canonical_type_name(name),
                _ => {
                    return Err(xml_error(format!(
                        "Первый аргумент XMLЗначение должен иметь тип Тип, получен {}",
                        ops::type_name(&runtime.heap, type_value)
                    )))
                }
            }
        }
        _ => {
            return Err(xml_error(format!(
                "Первый аргумент XMLЗначение должен иметь тип Тип, получен {}",
                ops::type_name(&runtime.heap, type_value)
            )))
        }
    };
    if text_value.tag() != ValueTag::Str {
        return Err(xml_error(format!(
            "Второй аргумент XMLЗначение должен быть строкой, получен {}",
            ops::type_name(&runtime.heap, text_value)
        )));
    }
    let text = ops::decode_string(&runtime.heap, text_value)?;
    match ops::lower_name(&canonical).as_str() {
        "строка" => Ok(text_value),
        "булево" => match ops::lower_name(text.trim()).as_str() {
            "true" => Ok(Value::bool(true)),
            "false" => Ok(Value::bool(false)),
            _ => Err(xml_error(format!(
                "Некорректное представление Булево в XMLЗначение: {text}"
            ))),
        },
        "число" => {
            let parsed = ops::parse_number_text(text.trim()).map_err(|_| {
                xml_error(format!(
                    "Некорректное представление Число в XMLЗначение: {text}"
                ))
            })?;
            Ok(runtime.alloc_parsed_number(parsed))
        }
        "дата" => {
            let parsed = datetime::parse_iso_date(&text).map_err(|_| {
                xml_error(format!(
                    "Некорректное представление Дата в XMLЗначение: {text}"
                ))
            })?;
            Ok(Value::date_ticks(parsed.local_ticks()))
        }
        "null" => {
            if text.trim().is_empty() {
                Ok(Value::null())
            } else {
                Err(xml_error(format!(
                    "Некорректное представление Null в XMLЗначение: {text}"
                )))
            }
        }
        "неопределено" => {
            if text.trim().is_empty() {
                Ok(Value::undefined())
            } else {
                Err(xml_error(format!(
                    "Некорректное представление Неопределено в XMLЗначение: {text}"
                )))
            }
        }
        "уникальныйидентификатор" => {
            let bytes = parse_uuid(&text).map_err(|_| {
                xml_error(format!(
                    "Некорректный уникальный идентификатор: '{text}'"
                ))
            })?;
            let id = runtime.heap.alloc(HeapObject::Uuid { bytes });
            Ok(Value::obj(id))
        }
        "двоичныеданные" => {
            let data = base64_decode(&text).map_err(|_| {
                xml_error(format!(
                    "Некорректное представление ДвоичныеДанные в XMLЗначение: {text}"
                ))
            })?;
            let id = runtime
                .heap
                .alloc(HeapObject::BinaryData(BinaryDataState { data }));
            Ok(Value::obj(id))
        }
        "допустимыйзнак" | "допустимаядлина" => {
            let (enum_name, value_name) = parse_xml_enum(&canonical, &text)?;
            Ok(runtime.alloc_enum_value(enum_name, value_name))
        }
        _ => Err(xml_error(format!(
            "Недопустимый тип для XMLЗначение: {canonical}"
        ))),
    }
}

fn parse_xml_enum(
    enum_name: &str,
    text: &str,
) -> Result<(&'static str, &'static str), RuntimeError> {
    let normalized = ops::lower_name(text.trim());
    match crate::ops::lower_name(enum_name).as_str() {
        "допустимыйзнак" => match normalized.as_str() {
            "любой" | "any" => Ok(("ДопустимыйЗнак", "Любой")),
            "неотрицательный" | "nonnegative" | "non_negative" => {
                Ok(("ДопустимыйЗнак", "Неотрицательный"))
            }
            _ => Err(xml_error(format!(
                "Недопустимое значение перечисления ДопустимыйЗнак в XMLЗначение: {text}"
            ))),
        },
        "допустимаядлина" => match normalized.as_str() {
            "переменная" | "variable" => Ok(("ДопустимаяДлина", "Переменная")),
            "фиксированная" | "fixed" => Ok(("ДопустимаяДлина", "Фиксированная")),
            _ => Err(xml_error(format!(
                "Недопустимое значение перечисления ДопустимаяДлина в XMLЗначение: {text}"
            ))),
        },
        _ => Err(xml_error(format!(
            "Недопустимый тип для XMLЗначение: {enum_name}"
        ))),
    }
}
