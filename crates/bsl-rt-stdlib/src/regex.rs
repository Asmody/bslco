//! Runtime object integration for `РегулярноеВыражение` and regex global
//! functions; the UTF-16 engine lives in `bsl-rt-core`.

use crate::error::RuntimeError;
use crate::heap::{
    Heap, HeapObject, RegexGroupCollectionState, RegexGroupState, RegexMatchCollectionState,
    RegexMatchState, RegexPatternState, RegexSearchGroupState, RegexSearchResultState,
};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{ObjId, Value, ValueTag};
pub use bsl_rt_core::regex::{Capture, Regex, RegexFlags, RegexMatch};

// Runtime object integration.

fn expect_method_args(name: &str, args: &[Value], expected: usize) -> Result<(), RuntimeError> {
    if args.len() < expected {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > expected {
        let expected_label = match expected {
            0 => "0 аргументов",
            1 => "1 аргумент",
            2 => "2 аргумента",
            _ => "неверное число аргументов",
        };
        return Err(RuntimeError::TypeMismatch {
            expected: expected_label,
            actual: args.len().to_string(),
        });
    }
    Ok(())
}

fn string_argument<'a>(
    rt: &'a Runtime,
    value: Value,
) -> Result<std::borrow::Cow<'a, [u16]>, RuntimeError> {
    if value.tag() == ValueTag::Str {
        return Ok(std::borrow::Cow::Borrowed(ops::string_units(
            &rt.heap, value,
        )?));
    }
    // OneScript context methods taking `string` coerce arbitrary values via
    // their BSL string representation (e.g. boolean `true` -> "Да").
    let text = ops::value_to_string(&rt.heap, value)?;
    Ok(std::borrow::Cow::Owned(crate::encode_utf16(&text)))
}

fn pattern_state(heap: &Heap, id: ObjId) -> Result<&RegexPatternState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexPattern(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект РегулярноеВыражение".to_string(),
        )),
    }
}

fn match_collection_state(
    heap: &Heap,
    id: ObjId,
) -> Result<&RegexMatchCollectionState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexMatchCollection(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась коллекция совпадений регулярного выражения".to_string(),
        )),
    }
}

fn match_state(heap: &Heap, id: ObjId) -> Result<&RegexMatchState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexMatch(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект СовпадениеРегулярногоВыражения".to_string(),
        )),
    }
}

fn group_collection_state(
    heap: &Heap,
    id: ObjId,
) -> Result<&RegexGroupCollectionState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexGroupCollection(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидалась коллекция групп регулярного выражения".to_string(),
        )),
    }
}

fn group_state(heap: &Heap, id: ObjId) -> Result<&RegexGroupState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexGroup(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ГруппаРегулярногоВыражения".to_string(),
        )),
    }
}

pub(crate) fn new_pattern_object(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::Bsl(
            "Недостаточно фактических параметров: не указан шаблон регулярного выражения"
                .to_string(),
        ));
    }
    if args.len() > 1 {
        return Err(RuntimeError::Bsl(
            "Слишком много фактических параметров для конструктора РегулярноеВыражение".to_string(),
        ));
    }
    let argument = args[0];
    if argument.tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: ops::type_name(&rt.heap, argument),
        });
    }
    let pattern = ops::string_units(&rt.heap, argument)?;
    let regex = Regex::compile_utf16(pattern)?;
    let id = rt
        .heap
        .alloc(HeapObject::RegexPattern(Box::new(RegexPatternState {
            regex,
            ignore_case: true,
            multiline: true,
        })));
    Ok(Value::obj(id))
}

pub(crate) fn alloc_match(rt: &mut Runtime, mat: RegexMatch) -> Value {
    let id = rt
        .heap
        .alloc(HeapObject::RegexMatch(Box::new(RegexMatchState { mat })));
    Value::obj(id)
}

pub(crate) fn alloc_group(rt: &mut Runtime, group: Capture) -> Value {
    let id = rt
        .heap
        .alloc(HeapObject::RegexGroup(Box::new(RegexGroupState { group })));
    Value::obj(id)
}

fn alloc_match_collection(rt: &mut Runtime, matches: Vec<RegexMatch>) -> Value {
    let id = rt.heap.alloc(HeapObject::RegexMatchCollection(
        RegexMatchCollectionState { matches },
    ));
    Value::obj(id)
}

fn alloc_group_collection(rt: &mut Runtime, groups: Vec<Capture>) -> Value {
    let id = rt.heap.alloc(HeapObject::RegexGroupCollection(
        RegexGroupCollectionState { groups },
    ));
    Value::obj(id)
}

pub(crate) fn is_pattern_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "совпадает"
            | "ismatch"
            | "найтисовпадения"
            | "matches"
            | "разделить"
            | "split"
            | "заменить"
            | "replace"
    )
}

pub(crate) fn is_match_collection_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "количество" | "count"
    )
}

pub(crate) fn is_group_collection_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "количество" | "count" | "поимени" | "fromname"
    )
}

pub(crate) fn pattern_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "игнорироватьрегистр" | "ignorecase" => {
            Ok(Some(Value::bool(pattern_state(&rt.heap, id)?.ignore_case)))
        }
        "многострочный" | "multiline" => {
            Ok(Some(Value::bool(pattern_state(&rt.heap, id)?.multiline)))
        }
        _ if is_pattern_method(&lower) => Ok(Some(rt.make_bound_method(Value::obj(id), name))),
        _ => Ok(None),
    }
}

pub(crate) fn pattern_member_set(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    match crate::ops::lower_name(name).as_str() {
        "игнорироватьрегистр" | "ignorecase" => {
            let flag = bool_argument(rt, value)?;
            match rt.heap.get_mut(id)? {
                HeapObject::RegexPattern(state) => {
                    state.ignore_case = flag;
                    Ok(())
                }
                _ => Err(RuntimeError::InvalidOperand(
                    "Ожидался объект РегулярноеВыражение".to_string(),
                )),
            }
        }
        "многострочный" | "multiline" => {
            let flag = bool_argument(rt, value)?;
            match rt.heap.get_mut(id)? {
                HeapObject::RegexPattern(state) => {
                    state.multiline = flag;
                    Ok(())
                }
                _ => Err(RuntimeError::InvalidOperand(
                    "Ожидался объект РегулярноеВыражение".to_string(),
                )),
            }
        }
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}

fn bool_argument(rt: &Runtime, value: Value) -> Result<bool, RuntimeError> {
    if value.tag() == ValueTag::Bool {
        Ok(value.as_bool().unwrap_or(false))
    } else {
        Err(RuntimeError::TypeMismatch {
            expected: "Булево",
            actual: ops::type_name(&rt.heap, value),
        })
    }
}

pub(crate) fn match_collection_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Option<Value> {
    if is_match_collection_method(name) {
        Some(rt.make_bound_method(Value::obj(id), name))
    } else {
        None
    }
}

pub(crate) fn group_collection_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Option<Value> {
    if is_group_collection_method(name) {
        Some(rt.make_bound_method(Value::obj(id), name))
    } else {
        None
    }
}

pub(crate) fn match_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "длина" | "length" => {
            let length = match_state(&rt.heap, id)?.mat.length;
            Ok(Some(Value::int(length as i64)))
        }
        "индекс" | "index" => {
            let start = match_state(&rt.heap, id)?.mat.start;
            Ok(Some(Value::int(start as i64)))
        }
        "значение" | "value" => {
            let units = match_state(&rt.heap, id)?.mat.units.clone();
            Ok(Some(rt.alloc_string_utf16(units)))
        }
        "группы" | "groups" => {
            let groups = match_state(&rt.heap, id)?.mat.groups.clone();
            Ok(Some(alloc_group_collection(rt, groups)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn group_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "длина" | "length" => {
            let length = group_state(&rt.heap, id)?.group.length;
            Ok(Some(Value::int(length as i64)))
        }
        "индекс" | "index" => {
            let start = group_state(&rt.heap, id)?.group.start;
            Ok(Some(Value::int(start as i64)))
        }
        "значение" | "value" => {
            let units = group_state(&rt.heap, id)?.group.units.clone();
            Ok(Some(rt.alloc_string_utf16(units)))
        }
        "имя" | "name" => {
            let group_name = group_state(&rt.heap, id)?.group.name.clone();
            Ok(Some(rt.alloc_string(&group_name)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn call_pattern_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "совпадает" | "ismatch" => {
            expect_method_args(name, &args, 1)?;
            let input = string_argument(rt, args[0])?;
            let matched = {
                let state = pattern_state(&rt.heap, id)?;
                state.regex.is_match(
                    &input,
                    RegexFlags {
                        ignore_case: state.ignore_case,
                        multiline: state.multiline,
                    },
                )?
            };
            Ok(Value::bool(matched))
        }
        "найтисовпадения" | "matches" => {
            expect_method_args(name, &args, 1)?;
            let input = string_argument(rt, args[0])?;
            let matches = {
                let state = pattern_state(&rt.heap, id)?;
                state.regex.find_all(
                    &input,
                    RegexFlags {
                        ignore_case: state.ignore_case,
                        multiline: state.multiline,
                    },
                )?
            };
            Ok(alloc_match_collection(rt, matches))
        }
        "разделить" | "split" => {
            expect_method_args(name, &args, 1)?;
            let input = string_argument(rt, args[0])?;
            let parts = {
                let state = pattern_state(&rt.heap, id)?;
                state.regex.split(
                    &input,
                    RegexFlags {
                        ignore_case: state.ignore_case,
                        multiline: state.multiline,
                    },
                )?
            };
            let items = parts
                .into_iter()
                .map(|part| rt.alloc_string_utf16(part))
                .collect();
            Ok(rt.alloc_array(items))
        }
        "заменить" | "replace" => {
            expect_method_args(name, &args, 2)?;
            let input = string_argument(rt, args[0])?;
            let replacement = string_argument(rt, args[1])?;
            let result = {
                let state = pattern_state(&rt.heap, id)?;
                state.regex.replace_all(
                    &input,
                    &replacement,
                    RegexFlags {
                        ignore_case: state.ignore_case,
                        multiline: state.multiline,
                    },
                )?
            };
            Ok(rt.alloc_string_utf16(result))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_match_collection_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "количество" | "count" => {
            expect_method_args(name, &args, 0)?;
            let length = match_collection_state(&rt.heap, id)?.matches.len();
            Ok(Value::int(length as i64))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_group_collection_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "количество" | "count" => {
            expect_method_args(name, &args, 0)?;
            let length = group_collection_state(&rt.heap, id)?.groups.len();
            Ok(Value::int(length as i64))
        }
        "поимени" | "fromname" => {
            expect_method_args(name, &args, 1)?;
            let group_name = string_argument(rt, args[0])?;
            let wanted = String::from_utf16_lossy(&group_name);
            let found = group_collection_state(&rt.heap, id)?
                .groups
                .iter()
                .find(|group| crate::ops::names_equal_ci(&group.name, &wanted))
                .cloned();
            match found {
                Some(group) => Ok(alloc_group(rt, group)),
                None => Err(RuntimeError::Bsl(format!(
                    "Группа с именем '{}' не найдена",
                    String::from_utf16_lossy(&group_name)
                ))),
            }
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn match_collection_index_get(
    rt: &mut Runtime,
    id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let numeric = ops::index_to_i64(&rt.heap, index)?;
    let matched = {
        let state = match_collection_state(&rt.heap, id)?;
        let position = ops::zero_based_position(numeric, state.matches.len())?;
        state.matches[position].clone()
    };
    Ok(alloc_match(rt, matched))
}

pub(crate) fn group_collection_index_get(
    rt: &mut Runtime,
    id: ObjId,
    index: Value,
) -> Result<Value, RuntimeError> {
    let numeric = ops::index_to_i64(&rt.heap, index)?;
    let group = {
        let state = group_collection_state(&rt.heap, id)?;
        let position = ops::zero_based_position(numeric, state.groups.len())?;
        state.groups[position].clone()
    };
    Ok(alloc_group(rt, group))
}

pub(crate) fn match_collection_items(
    rt: &mut Runtime,
    id: ObjId,
) -> Result<Vec<Value>, RuntimeError> {
    let count = match_collection_state(&rt.heap, id)?.matches.len();
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let matched = match_collection_state(&rt.heap, id)?.matches[index].clone();
        items.push(alloc_match(rt, matched));
    }
    Ok(items)
}

pub(crate) fn group_collection_items(
    rt: &mut Runtime,
    id: ObjId,
) -> Result<Vec<Value>, RuntimeError> {
    let count = group_collection_state(&rt.heap, id)?.groups.len();
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let group = group_collection_state(&rt.heap, id)?.groups[index].clone();
        items.push(alloc_group(rt, group));
    }
    Ok(items)
}

// ---------------------------------------------------------------------------
// 1C:Enterprise 8.3.23+ regex global functions and result objects.
// ---------------------------------------------------------------------------

fn expect_builtin_args(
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

fn invalid_regex_parameter(label: &str) -> RuntimeError {
    RuntimeError::Bsl(format!("Недопустимое значение параметра: {label}"))
}

fn optional_regex_bool(
    rt: &Runtime,
    arg: Option<&Value>,
    default: bool,
) -> Result<bool, RuntimeError> {
    match arg.copied() {
        None => Ok(default),
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            Ok(default)
        }
        Some(value) if value.tag() == ValueTag::Bool => Ok(value.as_bool().unwrap_or(false)),
        Some(value) => Err(RuntimeError::TypeMismatch {
            expected: "Булево",
            actual: ops::type_name(&rt.heap, value),
        }),
    }
}

fn optional_regex_int(
    rt: &Runtime,
    arg: Option<&Value>,
    default: i64,
    label: &str,
) -> Result<i64, RuntimeError> {
    match arg.copied() {
        None => Ok(default),
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            Ok(default)
        }
        Some(value) if value.tag() == ValueTag::Int => Ok(value.as_int().unwrap_or(0)),
        Some(value) if value.tag() == ValueTag::Decimal => {
            ops::index_to_i64(&rt.heap, value).map_err(|_| invalid_regex_parameter(label))
        }
        Some(_) => Err(invalid_regex_parameter(label)),
    }
}

fn regex_flags(ignore_case: bool, multiline: bool) -> RegexFlags {
    RegexFlags {
        ignore_case,
        multiline,
    }
}

fn alloc_search_result(rt: &mut Runtime, mat: Option<RegexMatch>) -> Value {
    let id = rt.heap.alloc(HeapObject::RegexSearchResult(Box::new(
        RegexSearchResultState { mat },
    )));
    Value::obj(id)
}

fn alloc_search_group(rt: &mut Runtime, group: Capture) -> Value {
    let id = rt.heap.alloc(HeapObject::RegexSearchGroup(Box::new(
        RegexSearchGroupState { group },
    )));
    Value::obj(id)
}

fn search_result_state(heap: &Heap, id: ObjId) -> Result<&RegexSearchResultState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexSearchResult(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект РезультатПоискаПоРегулярномуВыражению".to_string(),
        )),
    }
}

fn search_group_state(heap: &Heap, id: ObjId) -> Result<&RegexSearchGroupState, RuntimeError> {
    match heap.get(id)? {
        HeapObject::RegexSearchGroup(state) => Ok(state),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ГруппаРезультатаПоискаПоРегулярномуВыражению".to_string(),
        )),
    }
}

pub(crate) fn is_search_result_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "получитьгруппы" | "getgroups"
    )
}

pub(crate) fn search_result_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "длина" | "length" => {
            let length = search_result_state(&rt.heap, id)?
                .mat
                .as_ref()
                .map(|mat| mat.length)
                .unwrap_or(0);
            Ok(Some(Value::int(length as i64)))
        }
        "значение" | "value" => {
            let units = search_result_state(&rt.heap, id)?
                .mat
                .as_ref()
                .map(|mat| mat.units.clone())
                .unwrap_or_default();
            Ok(Some(rt.alloc_string_utf16(units)))
        }
        "начальнаяпозиция" | "startindex" => {
            let start = search_result_state(&rt.heap, id)?
                .mat
                .as_ref()
                .map(|mat| mat.start + 1)
                .unwrap_or(0);
            Ok(Some(Value::int(start as i64)))
        }
        _ if is_search_result_method(&lower) => {
            Ok(Some(rt.make_bound_method(Value::obj(id), name)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn search_group_member_get(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let lower = crate::ops::lower_name(name);
    match lower.as_str() {
        "длина" | "length" => {
            let group = &search_group_state(&rt.heap, id)?.group;
            Ok(Some(Value::int(if group.matched {
                group.length as i64
            } else {
                0
            })))
        }
        "значение" | "value" => {
            let units = search_group_state(&rt.heap, id)?.group.units.clone();
            Ok(Some(rt.alloc_string_utf16(units)))
        }
        "начальнаяпозиция" | "startindex" => {
            let group = &search_group_state(&rt.heap, id)?.group;
            Ok(Some(Value::int(if group.matched {
                (group.start + 1) as i64
            } else {
                0
            })))
        }
        _ => Ok(None),
    }
}

pub(crate) fn call_search_result_method(
    rt: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match crate::ops::lower_name(name).as_str() {
        "получитьгруппы" | "getgroups" => {
            expect_method_args(name, &args, 0)?;
            let groups = search_result_state(&rt.heap, id)?
                .mat
                .as_ref()
                .map(|mat| mat.groups.clone())
                .unwrap_or_default();
            let items = groups
                .into_iter()
                .map(|group| alloc_search_group(rt, group))
                .collect();
            Ok(rt.alloc_array(items))
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn regex_like(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_builtin_args(name, args, 2, 4)?;
    let input = string_argument(rt, args[0])?;
    let pattern = string_argument(rt, args[1])?;
    let ignore_case = optional_regex_bool(rt, args.get(2), false)?;
    let multiline = optional_regex_bool(rt, args.get(3), false)?;
    let regex = Regex::compile_utf16(&pattern)?;
    let matched = regex.is_full_match(&input, regex_flags(ignore_case, multiline))?;
    Ok(Value::bool(matched))
}

fn regex_find_all(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_builtin_args(name, args, 2, 4)?;
    let input = string_argument(rt, args[0])?;
    let pattern = string_argument(rt, args[1])?;
    let ignore_case = optional_regex_bool(rt, args.get(2), false)?;
    let multiline = optional_regex_bool(rt, args.get(3), false)?;
    let regex = Regex::compile_utf16(&pattern)?;
    let matches = regex.find_all(&input, regex_flags(ignore_case, multiline))?;
    let items = matches
        .into_iter()
        .map(|mat| alloc_search_result(rt, Some(mat)))
        .collect();
    Ok(rt.alloc_array(items))
}

fn regex_replace(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_builtin_args(name, args, 3, 5)?;
    let input = string_argument(rt, args[0])?;
    let pattern = string_argument(rt, args[1])?;
    let replacement = string_argument(rt, args[2])?;
    let ignore_case = optional_regex_bool(rt, args.get(3), false)?;
    let multiline = optional_regex_bool(rt, args.get(4), false)?;
    let regex = Regex::compile_utf16(&pattern)?;
    let result = regex.replace_all(&input, &replacement, regex_flags(ignore_case, multiline))?;
    Ok(rt.alloc_string_utf16(result))
}

fn regex_find(rt: &mut Runtime, args: &[Value], name: &str) -> Result<Value, RuntimeError> {
    expect_builtin_args(name, args, 2, 7)?;
    let input = string_argument(rt, args[0])?;
    let pattern = string_argument(rt, args[1])?;
    let from_end = match args.get(2).copied() {
        None => false,
        Some(value)
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) =>
        {
            false
        }
        Some(value) => match value.tag() {
            ValueTag::Int | ValueTag::Decimal => {
                let direction = optional_regex_int(rt, Some(&value), 0, "направление поиска")?;
                match direction {
                    0 => false,
                    1 => true,
                    _ => return Err(invalid_regex_parameter("направление поиска")),
                }
            }
            _ => return Err(invalid_regex_parameter("направление поиска")),
        },
    };
    let default_start = if from_end {
        input.len().max(1) as i64
    } else {
        1
    };
    let start = optional_regex_int(rt, args.get(3), default_start, "начальная позиция")?;
    if start < 1
        || (!input.is_empty() && start as u128 > input.len() as u128)
        || (input.is_empty() && start != 1)
    {
        return Err(invalid_regex_parameter("начальная позиция"));
    }
    let occurrence = optional_regex_int(rt, args.get(4), 1, "номер вхождения")?;
    if occurrence == 0 {
        return Err(invalid_regex_parameter("номер вхождения"));
    }
    let ignore_case = optional_regex_bool(rt, args.get(5), false)?;
    let multiline = optional_regex_bool(rt, args.get(6), false)?;
    let regex = Regex::compile_utf16(&pattern)?;
    let flags = regex_flags(ignore_case, multiline);
    if occurrence < 0 {
        return Ok(alloc_search_result(rt, None));
    }
    let occurrence = occurrence as usize;
    let found = if from_end {
        let matches = regex.find_all(&input, flags)?;
        let limit = start as usize;
        let mut remaining = occurrence;
        let mut selected = None;
        for mat in matches.into_iter().rev() {
            if mat.start < limit {
                remaining -= 1;
                if remaining == 0 {
                    selected = Some(mat);
                    break;
                }
            }
        }
        selected
    } else {
        regex.find_nth_from(&input, (start - 1) as usize, occurrence, flags)?
    };
    Ok(alloc_search_result(rt, found))
}

/// Implements the 1C:Enterprise 8.3.23+ regex global functions.
pub(crate) fn call_builtin(
    rt: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Option<Result<Value, RuntimeError>> {
    let result = match crate::ops::lower_name(name).as_str() {
        "стрподобнапорегулярномувыражению" | "strlikebyregularexpression" => {
            regex_like(rt, args, name)
        }
        "стрнайтипорегулярномувыражению" | "strfindbyregularexpression" => {
            regex_find(rt, args, name)
        }
        "стрнайтивсепорегулярномувыражению" | "strfindallbyregularexpression" => {
            regex_find_all(rt, args, name)
        }
        "стрзаменитьпорегулярномувыражению" | "strreplacebyregularexpression" => {
            regex_replace(rt, args, name)
        }
        _ => return None,
    };
    Some(result)
}
