use std::cell::RefCell;
use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::filesystem::temp_file_name;
use crate::ops::{to_bool, type_name, value_to_string, values_equal};
use crate::{
    decode_utf16, Decimal, Heap, HeapObject, HostObject, RuntimeError, Value, ValueTag,
};

/// Callback used by [`UnitTestHost`] to implement `ПроверитьКодСОшибкой`.
///
/// The runtime crate never compiles or executes BSL code itself. Callers that
/// have a compiler/VM (the conformance runner) install a checker through
/// [`UnitTestState::with_code_checker`]. Static AOT hosts leave it unset so
/// the method reports a deterministic unsupported failure.
pub type CodeChecker = Rc<dyn Fn(&str, &str) -> Result<(), String>>;

pub struct UnitTestState {
    pub checks: usize,
    pub failures: Vec<String>,
    pub current_test: Option<String>,
    pub temp_files: Vec<PathBuf>,
    pub code_checker: Option<CodeChecker>,
}

impl Default for UnitTestState {
    fn default() -> Self {
        Self {
            checks: 0,
            failures: Vec::new(),
            current_test: None,
            temp_files: Vec::new(),
            code_checker: None,
        }
    }
}

impl UnitTestState {
    pub fn with_code_checker(checker: CodeChecker) -> Self {
        Self {
            code_checker: Some(checker),
            ..Self::default()
        }
    }
}

impl Clone for UnitTestState {
    fn clone(&self) -> Self {
        Self {
            checks: self.checks,
            failures: self.failures.clone(),
            current_test: self.current_test.clone(),
            temp_files: self.temp_files.clone(),
            code_checker: self.code_checker.clone(),
        }
    }
}

impl fmt::Debug for UnitTestState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnitTestState")
            .field("checks", &self.checks)
            .field("failures", &self.failures)
            .field("current_test", &self.current_test)
            .field("temp_files", &self.temp_files)
            .field("code_checker", &self.code_checker.is_some())
            .finish()
    }
}

pub struct UnitTestHost {
    pub state: Rc<RefCell<UnitTestState>>,
}

impl UnitTestHost {
    fn bump_checks(&self) {
        let mut state = self.state.borrow_mut();
        state.checks += 1;
    }

    fn push_failure(&self, message: String) {
        let mut state = self.state.borrow_mut();
        state.failures.push(message);
    }
}

impl HostObject for UnitTestHost {
    fn type_name(&self) -> &str {
        "ЮнитТестирование"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        heap: &mut Heap,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let lower = crate::ops::lower_name(name);
        match lower.as_str() {
            "проверить" | "проверитьистину" => {
                let arg = require_arg(name, args, 0)?;
                let truthy = to_bool(heap, arg)?;
                self.bump_checks();
                if !truthy {
                    self.push_failure("Проверка не пройдена".to_string());
                }
            }
            "проверитьложь" => {
                let arg = require_arg(name, args, 0)?;
                let truthy = to_bool(heap, arg)?;
                self.bump_checks();
                if truthy {
                    self.push_failure("Ожидалось ложное значение".to_string());
                }
            }
            "проверитьравенство" | "проверитьнеравенство" => {
                let equality = lower == "проверитьравенство";
                let expected = require_arg(name, args, 0)?;
                let actual = require_arg(name, args, 1)?;
                let equal = values_equal(heap, expected, actual)?;
                self.bump_checks();
                if equal != equality {
                    let label = if equality {
                        "Проверка равенства"
                    } else {
                        "Проверка неравенства"
                    };
                    let comment = match args.get(2).copied() {
                        Some(value) => value_to_string(heap, value).unwrap_or_default(),
                        None => String::new(),
                    };
                    let comment = if comment.is_empty() {
                        label.to_string()
                    } else {
                        comment
                    };
                    let expected_text = value_to_string(heap, expected)?;
                    let actual_text = value_to_string(heap, actual)?;
                    self.push_failure(format!(
                        "{comment}: ожидалось '{expected_text}', получено '{actual_text}'"
                    ));
                }
            }
            "проверитьвхождение" => {
                let value = require_arg(name, args, 0)?;
                let needle = require_arg(name, args, 1)?;
                let found = contains(heap, value, needle)?;
                self.bump_checks();
                if !found {
                    let comment = match args.get(2).copied() {
                        Some(argument) => {
                            value_to_string(heap, argument).unwrap_or_default()
                        }
                        None => String::new(),
                    };
                    let label = if comment.is_empty() {
                        "Проверка вхождения".to_string()
                    } else {
                        comment
                    };
                    let value_text = value_to_string(heap, value)?;
                    let needle_text = value_to_string(heap, needle)?;
                    self.push_failure(format!(
                        "{label}: ожидалось вхождение '{needle_text}' в '{value_text}'"
                    ));
                }
            }
            "тестпройден" => {}
            "тестпровален" | "прерватьтест" => {
                let message = require_arg(name, args, 0)?;
                let text = value_to_string(heap, message)?;
                self.bump_checks();
                self.push_failure(text);
            }
            "подробныеописанияошибок" => {
                let _ = require_arg(name, args, 0)?;
            }
            "проверитькодсошибкой" => {
                let code_value = require_arg(name, args, 0)?;
                let expected_value = require_arg(name, args, 1)?;
                let code = decode_string_value(heap, code_value)?;
                let expected = decode_string_value(heap, expected_value)?;
                let checker = self.state.borrow().code_checker.clone();
                self.bump_checks();
                match checker {
                    Some(checker) => match checker(&code, &expected) {
                        Ok(()) => {}
                        Err(message) => self.push_failure(message),
                    },
                    None => self.push_failure(
                        "ПроверитьКодСОшибкой не поддерживается в статической AOT-сборке"
                            .to_string(),
                    ),
                }
            }
            "проверитьбольше"
            | "проверитьменьше"
            | "проверитьбольшеилиравно"
            | "проверитьменьшеилиравно" => {
                let left = require_arg(name, args, 0)?;
                let right = require_arg(name, args, 1)?;
                let ordering = numeric_cmp(heap, left, right)?;
                let ok = match lower.as_str() {
                    "проверитьбольше" => matches!(ordering, Some(Ordering::Greater)),
                    "проверитьменьше" => matches!(ordering, Some(Ordering::Less)),
                    "проверитьбольшеилиравно" => {
                        matches!(ordering, Some(Ordering::Greater | Ordering::Equal))
                    }
                    "проверитьменьшеилиравно" => {
                        matches!(ordering, Some(Ordering::Less | Ordering::Equal))
                    }
                    _ => false,
                };
                self.bump_checks();
                if !ok {
                    let comment = match args.get(2).copied() {
                        Some(value) => value_to_string(heap, value).unwrap_or_default(),
                        None => String::new(),
                    };
                    let label = match comment.is_empty() {
                        true => match lower.as_str() {
                            "проверитьбольше" => "Проверка больше",
                            "проверитьменьше" => "Проверка меньше",
                            "проверитьбольшеилиравно" => "Проверка больше или равно",
                            _ => "Проверка меньше или равно",
                        },
                        false => comment.as_str(),
                    };
                    let relation = match lower.as_str() {
                        "проверитьбольше" => "больше",
                        "проверитьменьше" => "меньше",
                        "проверитьбольшеилиравно" => "больше или равно",
                        _ => "меньше или равно",
                    };
                    let left_text = value_to_string(heap, left).unwrap_or_default();
                    let right_text = value_to_string(heap, right).unwrap_or_default();
                    self.push_failure(format!(
                        "{label}: ожидалось значение {relation} '{right_text}', получено '{left_text}'"
                    ));
                }
            }
            "имявременногофайла" => {
                if args.len() > 1 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "от 0 до 1 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let extension = match args.first().copied() {
                    None => None,
                    Some(value)
                        if matches!(
                            value.tag(),
                            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                        ) =>
                    {
                        None
                    }
                    Some(value) if value.tag() == ValueTag::Str => {
                        let raw = decode_string_value(heap, value)?;
                        let trimmed = raw.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_string())
                        }
                    }
                    Some(value) => {
                        return Err(RuntimeError::TypeMismatch {
                            expected: "Строка",
                            actual: type_name(heap, value),
                        })
                    }
                };
                let name = temp_file_name(extension.as_deref());
                self.state
                    .borrow_mut()
                    .temp_files
                    .push(PathBuf::from(&name));
                let units = name.encode_utf16().collect();
                let id = heap.alloc(HeapObject::String(units));
                return Ok(Value::string(id));
            }
            "удалитьвременныефайлы" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                cleanup_temp_files(&self.state);
            }
            "проверитьтип" => {
                let value = require_arg(name, args, 0)?;
                let expected = require_arg(name, args, 1)?;
                let actual = type_name(heap, value);
                let expected_name = expected_type_name(heap, expected)?;
                let canonical = canonical_type_label(&expected_name);
                let ok = actual.to_lowercase() == canonical.to_lowercase();
                self.bump_checks();
                if !ok {
                    let comment = match args.get(2).copied() {
                        Some(value) => value_to_string(heap, value).unwrap_or_default(),
                        None => String::new(),
                    };
                    let prefix = if comment.is_empty() {
                        "Проверка типа".to_string()
                    } else {
                        comment
                    };
                    self.push_failure(format!(
                        "{prefix}: ожидался '{canonical}', получен '{actual}'"
                    ));
                }
            }
            _ => return Err(RuntimeError::UnknownMethod(name.to_string())),
        }
        Ok(Value::undefined())
    }
}

/// Root host object installed as the named global `Ожидаем`.
///
/// `Ожидаем.Что(значение[, сообщение])` spawns an [`AssertionHost`] which
/// keeps the checked value rooted for the lifetime of the fluent assertion.
pub struct AssertRootHost {
    pub state: Rc<RefCell<UnitTestState>>,
    spawned: Option<Box<dyn HostObject>>,
}

impl AssertRootHost {
    pub fn new(state: Rc<RefCell<UnitTestState>>) -> Self {
        Self {
            state,
            spawned: None,
        }
    }
}

impl HostObject for AssertRootHost {
    fn type_name(&self) -> &str {
        "Ожидаем"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        heap: &mut Heap,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        match crate::ops::lower_name(name).as_str() {
            "что" => {
                let value = require_arg(name, args, 0)?;
                let message = match args.get(1).copied() {
                    Some(argument)
                        if !matches!(argument.tag(), ValueTag::Undefined | ValueTag::Omitted) =>
                    {
                        Some(value_to_string(heap, argument)?)
                    }
                    _ => None,
                };
                self.spawned = Some(Box::new(AssertionHost {
                    state: self.state.clone(),
                    value,
                    message,
                    negated: false,
                    spawned: None,
                }));
                Ok(Value::undefined())
            }
            _ => Err(RuntimeError::UnknownMethod(name.to_string())),
        }
    }

    fn take_spawned_host(&mut self) -> Option<Box<dyn HostObject>> {
        self.spawned.take()
    }
}

/// Fluent assertion host returned by `Ожидаем.Что(...)`.
pub struct AssertionHost {
    pub state: Rc<RefCell<UnitTestState>>,
    value: Value,
    message: Option<String>,
    negated: bool,
    spawned: Option<Box<dyn HostObject>>,
}

impl AssertionHost {
    fn bump_checks(&self) {
        let mut state = self.state.borrow_mut();
        state.checks += 1;
    }

    fn push_failure(&self, message: String) {
        let mut state = self.state.borrow_mut();
        state.failures.push(message);
    }

    fn format_failure(&self, detail: &str) -> String {
        match &self.message {
            Some(message) if !message.is_empty() => format!("{message}: {detail}"),
            _ => detail.to_string(),
        }
    }
}

impl HostObject for AssertionHost {
    fn type_name(&self) -> &str {
        "Утверждение"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        heap: &mut Heap,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        match crate::ops::lower_name(name).as_str() {
            "не_" => {
                self.spawned = Some(Box::new(AssertionHost {
                    state: self.state.clone(),
                    value: self.value,
                    message: self.message.clone(),
                    negated: !self.negated,
                    spawned: None,
                }));
            }
            "равно" => {
                let expected = require_arg(name, args, 0)?;
                let equal = values_equal(heap, self.value, expected)?;
                self.bump_checks();
                if equal == self.negated {
                    let expected_text = value_to_string(heap, expected).unwrap_or_default();
                    let actual_text = value_to_string(heap, self.value).unwrap_or_default();
                    self.push_failure(self.format_failure(&format!(
                        "ожидалось '{expected_text}', получено '{actual_text}'"
                    )));
                }
            }
            "содержит" => {
                let needle = require_arg(name, args, 0)?;
                let found = contains(heap, self.value, needle)?;
                self.bump_checks();
                if found == self.negated {
                    let container_text = value_to_string(heap, self.value).unwrap_or_default();
                    let needle_text = value_to_string(heap, needle).unwrap_or_default();
                    self.push_failure(self.format_failure(&format!(
                        "ожидалось, что '{container_text}' содержит '{needle_text}'"
                    )));
                }
            }
            "этоистина" => {
                let ok = self.value.tag() == ValueTag::Bool && self.value.as_bool() == Some(true);
                self.bump_checks();
                if ok == self.negated {
                    let actual_text = value_to_string(heap, self.value).unwrap_or_default();
                    self.push_failure(self.format_failure(&format!(
                        "ожидалось значение 'Истина', получено '{actual_text}'"
                    )));
                }
            }
            "этоложь" => {
                let ok = self.value.tag() == ValueTag::Bool && self.value.as_bool() == Some(false);
                self.bump_checks();
                if ok == self.negated {
                    let actual_text = value_to_string(heap, self.value).unwrap_or_default();
                    self.push_failure(self.format_failure(&format!(
                        "ожидалось значение 'Ложь', получено '{actual_text}'"
                    )));
                }
            }
            "имеетдлину" => {
                let expected = require_arg(name, args, 0)?;
                let length = value_length(heap, self.value);
                let ok = match length {
                    Some(length) => values_equal(heap, Value::int(length as i64), expected)?,
                    None => false,
                };
                self.bump_checks();
                if ok == self.negated {
                    let expected_text = value_to_string(heap, expected).unwrap_or_default();
                    let actual_text = match length {
                        Some(length) => length.to_string(),
                        None => "неопределена".to_string(),
                    };
                    self.push_failure(self.format_failure(&format!(
                        "ожидалась длина '{expected_text}', получено '{actual_text}'"
                    )));
                }
            }
            "большеилиравно" => {
                let expected = require_arg(name, args, 0)?;
                let ordering = numeric_cmp(heap, self.value, expected)?;
                let ok = matches!(ordering, Some(Ordering::Greater | Ordering::Equal));
                self.bump_checks();
                if ok == self.negated {
                    let expected_text = value_to_string(heap, expected).unwrap_or_default();
                    let actual_text = value_to_string(heap, self.value).unwrap_or_default();
                    self.push_failure(self.format_failure(&format!(
                        "ожидалось значение больше или равно '{expected_text}', получено '{actual_text}'"
                    )));
                }
            }
            "существует" => {
                let ok = !matches!(
                    self.value.tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                );
                self.bump_checks();
                if ok == self.negated {
                    self.push_failure(self.format_failure("ожидалось существующее значение"));
                }
            }
            _ => return Err(RuntimeError::UnknownMethod(name.to_string())),
        }
        Ok(Value::undefined())
    }

    fn roots(&self, out: &mut Vec<Value>) {
        out.push(self.value);
    }

    fn take_spawned_host(&mut self) -> Option<Box<dyn HostObject>> {
        self.spawned.take()
    }
}

fn require_arg(name: &str, args: &[Value], index: usize) -> Result<Value, RuntimeError> {
    args.get(index)
        .copied()
        .ok_or_else(|| RuntimeError::InsufficientArguments(name.to_string()))
}

fn heap_string_units<'a>(heap: &'a Heap, value: Value) -> Option<&'a [u16]> {
    let id = value.heap_obj()?;
    match heap.get(id).ok()? {
        HeapObject::String(units) => Some(units.as_slice()),
        _ => None,
    }
}

fn decode_string_value(heap: &Heap, value: Value) -> Result<String, RuntimeError> {
    match heap_string_units(heap, value) {
        Some(units) => Ok(decode_utf16(units)),
        None => Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: type_name(heap, value),
        }),
    }
}

fn expected_type_name(heap: &Heap, value: Value) -> Result<String, RuntimeError> {
    match value.tag() {
        ValueTag::Str => decode_string_value(heap, value),
        ValueTag::Obj => {
            let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match heap.get(id)? {
                HeapObject::Type { name } => Ok(name.clone()),
                _ => Err(RuntimeError::TypeMismatch {
                    expected: "Тип или Строка",
                    actual: type_name(heap, value),
                }),
            }
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected: "Тип или Строка",
            actual: type_name(heap, value),
        }),
    }
}

fn canonical_type_label(name: &str) -> String {
    match crate::ops::lower_name(name).as_str() {
        "string" | "строка" => "Строка".to_string(),
        "number" | "число" => "Число".to_string(),
        "boolean" | "булево" => "Булево".to_string(),
        "date" | "дата" => "Дата".to_string(),
        "undefined" | "неопределено" => "Неопределено".to_string(),
        "null" => "Null".to_string(),
        "array" | "массив" => "Массив".to_string(),
        "structure" | "структура" => "Структура".to_string(),
        "map" | "соответствие" => "Соответствие".to_string(),
        "fixedarray" | "фиксированныймассив" => {
            "ФиксированныйМассив".to_string()
        }
        "fixedstructure" | "фиксированнаяструктура" => {
            "ФиксированнаяСтруктура".to_string()
        }
        "fixedmap" | "фиксированноесоответствие" => {
            "ФиксированноеСоответствие".to_string()
        }
        "type" | "тип" => "Тип".to_string(),
        "script" | "сценарий" => "Сценарий".to_string(),
        "uuid" | "уникальныйидентификатор" => {
            "УникальныйИдентификатор".to_string()
        }
        "errorinfo" | "информацияобошибке" => "ИнформацияОбОшибке".to_string(),
        "jsonreader" | "чтениеjson" => "ЧтениеJSON".to_string(),
        "jsonwriter" | "записьjson" => "ЗаписьJSON".to_string(),
        "textwriter" | "записьтекста" => "ЗаписьТекста".to_string(),
        "textreader" | "чтениетекста" => "ЧтениеТекста".to_string(),
        "textdocument" | "текстовыйдокумент" => "ТекстовыйДокумент".to_string(),
        "memorystream" | "потоквпамяти" => "ПотокВПамяти".to_string(),
        "binarydata" | "двоичныеданные" => "ДвоичныеДанные".to_string(),
        "datawriter" | "записьданных" => "ЗаписьДанных".to_string(),
        "positioninstream" | "позициявпотоке" => "ПозицияВПотоке".to_string(),
        "кодировкатекста" => "КодировкаТекста".to_string(),
        "file" | "файл" => "Файл".to_string(),
        "systeminfo" | "системнаяинформация" => "СистемнаяИнформация".to_string(),
        "object" | "объект" => "Объект".to_string(),
        "ref" | "ссылка" => "Ссылка".to_string(),
        "regex" | "регулярноевыражение" => "РегулярноеВыражение".to_string(),
        "regexmatchcollection" | "коллекциясовпаденийрегулярноговыражения" => {
            "КоллекцияСовпаденийРегулярногоВыражения".to_string()
        }
        "regexmatch" | "совпадениерегулярноговыражения" => {
            "СовпадениеРегулярногоВыражения".to_string()
        }
        "regexgroupcollection" | "коллекциягруппрегулярноговыражения" => {
            "КоллекцияГруппРегулярногоВыражения".to_string()
        }
        "regexgroup" | "группарегулярноговыражения" => {
            "ГруппаРегулярногоВыражения".to_string()
        }
        "httpсоединение" | "httpconnection" => "HTTPСоединение".to_string(),
        "httpзапрос" | "httprequest" => "HTTPЗапрос".to_string(),
        "httpответ" | "httpresponse" => "HTTPОтвет".to_string(),
        _ => name.to_string(),
    }
}

fn contains(heap: &Heap, haystack: Value, needle: Value) -> Result<bool, RuntimeError> {
    match haystack.tag() {
        ValueTag::Str => {
            let Some(haystack_units) = heap_string_units(heap, haystack) else {
                return Ok(false);
            };
            if needle.tag() != ValueTag::Str {
                return Ok(false);
            }
            let Some(needle_units) = heap_string_units(heap, needle) else {
                return Ok(false);
            };
            if needle_units.is_empty() {
                return Ok(true);
            }
            Ok(haystack_units
                .windows(needle_units.len())
                .any(|window| window == needle_units))
        }
        ValueTag::Obj => {
            let id = haystack.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match heap.get(id)? {
                HeapObject::Array(items) | HeapObject::FixedArray(items) => {
                    for item in items {
                        if values_equal(heap, *item, needle)? {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                }
                _ => Ok(false),
            }
        }
        _ => Ok(false),
    }
}

fn value_length(heap: &Heap, value: Value) -> Option<usize> {
    match value.tag() {
        ValueTag::Str => heap_string_units(heap, value).map(<[u16]>::len),
        ValueTag::Obj => {
            let id = value.as_obj()?;
            match heap.get(id).ok()? {
                HeapObject::Array(items) | HeapObject::FixedArray(items) => Some(items.len()),
                HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
                    Some(fields.len())
                }
                HeapObject::Map(state) => Some(state.len()),
                HeapObject::FixedMap(entries) => Some(entries.len()),
                _ => None,
            }
        }
        _ => None,
    }
}

fn decimal_value(heap: &Heap, value: Value) -> Result<Option<Decimal>, RuntimeError> {
    match value.tag() {
        ValueTag::Int => Ok(Some(Decimal::from_i64(value.as_int().unwrap_or(0)))),
        ValueTag::Decimal => {
            let id = value.heap_obj().ok_or(RuntimeError::InvalidHandle)?;
            match heap.get(id)? {
                HeapObject::Decimal(decimal) => Ok(Some(*decimal)),
                _ => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

fn numeric_cmp(heap: &Heap, left: Value, right: Value) -> Result<Option<Ordering>, RuntimeError> {
    if left.tag() == ValueTag::Date && right.tag() == ValueTag::Date {
        return Ok(match (left.as_date_ticks(), right.as_date_ticks()) {
            (Some(left), Some(right)) => Some(left.cmp(&right)),
            _ => None,
        });
    }
    if let (Some(left_int), Some(right_int)) = (left.as_int(), right.as_int()) {
        return Ok(Some(left_int.cmp(&right_int)));
    }
    let (Some(left_decimal), Some(right_decimal)) =
        (decimal_value(heap, left)?, decimal_value(heap, right)?)
    else {
        return Ok(None);
    };
    Ok(Some(left_decimal.cmp(&right_decimal)))
}

fn remove_temp_path(path: &Path) {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => {
            let _ = fs::remove_dir_all(path);
        }
        Ok(_) => {
            let _ = fs::remove_file(path);
        }
        Err(_) => {}
    }
}

pub fn cleanup_temp_files(state: &Rc<RefCell<UnitTestState>>) {
    let paths: Vec<PathBuf> = {
        let mut state = state.borrow_mut();
        std::mem::take(&mut state.temp_files)
    };
    for path in paths {
        remove_temp_path(&path);
    }
}

/// Extracts test method names from the value returned by
/// `ПолучитьСписокТестов`.
///
/// Errors are returned as the exact message expected by
/// `RunError::InvalidTestList`.
pub fn extract_test_names(heap: &Heap, value: Value) -> Result<Vec<String>, String> {
    if value.tag() != ValueTag::Obj {
        return Err(format!(
            "ПолучитьСписокТестов должен вернуть Массив, получен тип {}",
            type_name(heap, value)
        ));
    }
    let Some(object_id) = value.as_obj() else {
        return Err("ПолучитьСписокТестов вернул некорректную ссылку на массив".to_string());
    };
    let items = match heap.get(object_id) {
        Ok(HeapObject::Array(items)) => items.clone(),
        Ok(_) => {
            return Err(format!(
                "ПолучитьСписокТестов должен вернуть Массив, получено значение типа {}",
                type_name(heap, value)
            ))
        }
        Err(error) => {
            return Err(format!("Не удалось прочитать список тестов: {error}"))
        }
    };

    let mut names = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        if item.tag() != ValueTag::Str {
            return Err(format!(
                "Элемент списка тестов {index} не является строкой (тип {})",
                type_name(heap, *item)
            ));
        }
        let Some(item_id) = item.heap_obj() else {
            return Err(format!(
                "Элемент списка тестов {index} содержит некорректную строковую ссылку"
            ));
        };
        let units = match heap.get(item_id) {
            Ok(HeapObject::String(units)) => units,
            Ok(_) => {
                return Err(format!(
                    "Элемент списка тестов {index} не является строкой"
                ))
            }
            Err(error) => {
                return Err(format!(
                    "Не удалось прочитать элемент списка тестов {index}: {error}"
                ))
            }
        };
        names.push(decode_utf16(units));
    }
    Ok(names)
}
