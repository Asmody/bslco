use std::cmp::Ordering;

use crate::datetime;
use crate::decimal::Decimal;
use crate::encoding::format_uuid;
use crate::error::RuntimeError;
use crate::heap::{Heap, HeapObject};
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

/// Binary operators supported by the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

/// Unary operators supported by the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Plus,
    Minus,
    Not,
}

/// Numeric text parsed by `Число` and unary `+`: an exact integer when it fits
/// in `i64`, otherwise a decimal.
pub(crate) enum ParsedNumber {
    Int(i64),
    Decimal(Decimal),
}

pub(crate) fn is_numeric(tag: ValueTag) -> bool {
    matches!(tag, ValueTag::Int | ValueTag::Decimal)
}

pub(crate) fn string_units<'a>(heap: &'a Heap, value: Value) -> Result<&'a [u16], RuntimeError> {
    if value.tag() != ValueTag::Str {
        return Err(RuntimeError::TypeMismatch {
            expected: "Строка",
            actual: type_name(heap, value),
        });
    }
    let id = value.heap_obj().ok_or(RuntimeError::InvalidHandle)?;
    match heap.get(id)? {
        HeapObject::String(units) => Ok(units),
        _ => Err(RuntimeError::InvalidOperand(
            "Повреждённое строковое значение".to_string(),
        )),
    }
}

pub(crate) fn decode_string(heap: &Heap, value: Value) -> Result<String, RuntimeError> {
    let units = string_units(heap, value)?;
    Ok(crate::decode_utf16(units))
}

pub(crate) fn decimal_from_value(heap: &Heap, value: Value) -> Result<Decimal, RuntimeError> {
    match value.tag() {
        ValueTag::Int => Ok(Decimal::from_i64(value.as_int().unwrap_or(0))),
        ValueTag::Decimal => {
            let id = value.heap_obj().ok_or(RuntimeError::InvalidHandle)?;
            match heap.get(id)? {
                HeapObject::Decimal(decimal) => Ok(*decimal),
                _ => Err(RuntimeError::InvalidOperand(
                    "Повреждённое десятичное значение".to_string(),
                )),
            }
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected: "Число",
            actual: type_name(heap, value),
        }),
    }
}

pub(crate) fn index_to_i64(heap: &Heap, index: Value) -> Result<i64, RuntimeError> {
    match index.tag() {
        ValueTag::Int => Ok(index.as_int().unwrap_or(0)),
        ValueTag::Decimal => {
            let decimal = decimal_from_value(heap, index)?;
            decimal
                .to_i64_exact()
                .ok_or_else(|| RuntimeError::TypeMismatch {
                    expected: "целое число",
                    actual: "Число".to_string(),
                })
        }
        _ => Err(RuntimeError::TypeMismatch {
            expected: "Число",
            actual: type_name(heap, index),
        }),
    }
}

pub(crate) fn one_based_position(index: i64, len: usize) -> Result<usize, RuntimeError> {
    if index < 1 || index as u128 > len as u128 {
        return Err(RuntimeError::IndexOutOfBounds(format!(
            "индекс {index} вне диапазона 1..={len}"
        )));
    }
    usize::try_from(index - 1).map_err(|_| {
        RuntimeError::IndexOutOfBounds(format!("индекс {index} вне диапазона 1..={len}"))
    })
}

pub(crate) fn zero_based_position(index: i64, len: usize) -> Result<usize, RuntimeError> {
    if index < 0 || index as u128 >= len as u128 {
        return Err(RuntimeError::IndexOutOfBounds(format!(
            "индекс {index} вне диапазона 0..{}",
            len as i128 - 1
        )));
    }
    usize::try_from(index).map_err(|_| {
        RuntimeError::IndexOutOfBounds(format!(
            "индекс {index} вне диапазона 0..{}",
            len as i128 - 1
        ))
    })
}

const CANONICAL_TYPE_NAMES: &[&str] = &[
    "Строка",
    "Число",
    "Булево",
    "Дата",
    "Неопределено",
    "Null",
    "Массив",
    "Структура",
    "Соответствие",
    "ФиксированныйМассив",
    "ФиксированнаяСтруктура",
    "ФиксированноеСоответствие",
    "Тип",
    "Сценарий",
    "УникальныйИдентификатор",
    "ЧтениеJSON",
    "ЗаписьJSON",
    "СписокЗначений",
    "ЭлементСпискаЗначений",
    "ОписаниеТипов",
    "КвалификаторыЧисла",
    "КвалификаторыСтроки",
    "КвалификаторыДаты",
    "ЗаписьXML",
    "ЗаписьТекста",
    "ЧтениеТекста",
    "ТекстовыйДокумент",
    "ПотокВПамяти",
    "ДвоичныеДанные",
    "ЗаписьДанных",
    "ПозицияВПотоке",
    "Файл",
    "СистемнаяИнформация",
    "КодировкаТекста",
    "Рефлектор",
    "ТаблицаЗначений",
    "КолонкиТаблицыЗначений",
    "КолонкаТаблицыЗначений",
    "СтрокаТаблицыЗначений",
    "ИндексыТаблицыЗначений",
    "ИндексТаблицыЗначений",
    "ДеревоЗначений",
    "КолонкиДереваЗначений",
    "КолонкаДереваЗначений",
    "СтрокаДереваЗначений",
    "СтрокиДереваЗначений",
    "Объект",
    "Ссылка",
    "РегулярноеВыражение",
    "КоллекцияСовпаденийРегулярногоВыражения",
    "СовпадениеРегулярногоВыражения",
    "КоллекцияГруппРегулярногоВыражения",
    "ГруппаРегулярногоВыражения",
    "РезультатПоискаПоРегулярномуВыражению",
    "ГруппаРезультатаПоискаПоРегулярномуВыражению",
    "HTTPСоединение",
    "HTTPЗапрос",
    "HTTPОтвет",
    "ИнформацияОбОшибке",
];

/// Normalizes BSL type names and their English aliases to the canonical
/// spelling used by `Тип`, `ТипЗнч` and `Строка(Type)`. The canonical-static
/// case borrows without allocating.
pub(crate) fn canonical_type_name_ref(name: &str) -> std::borrow::Cow<'_, str> {
    if let Some(canonical) = CANONICAL_TYPE_NAMES
        .iter()
        .find(|&&candidate| candidate == name)
    {
        return std::borrow::Cow::Borrowed(canonical);
    }
    let lower = lower_name(name);
    let canonical = match lower.as_str() {
        "string" | "строка" => Some("Строка"),
        "number" | "число" => Some("Число"),
        "boolean" | "булево" => Some("Булево"),
        "date" | "дата" => Some("Дата"),
        "undefined" | "неопределено" => Some("Неопределено"),
        "null" => Some("Null"),
        "array" | "массив" => Some("Массив"),
        "structure" | "структура" => Some("Структура"),
        "map" | "соответствие" => Some("Соответствие"),
        "fixedarray" | "фиксированныймассив" => Some("ФиксированныйМассив"),
        "fixedstructure" | "фиксированнаяструктура" => {
            Some("ФиксированнаяСтруктура")
        }
        "fixedmap" | "фиксированноесоответствие" => {
            Some("ФиксированноеСоответствие")
        }
        "type" | "тип" => Some("Тип"),
        "script" | "сценарий" => Some("Сценарий"),
        "uuid" | "уникальныйидентификатор" => {
            Some("УникальныйИдентификатор")
        }
        "jsonreader" | "чтениеjson" => Some("ЧтениеJSON"),
        "jsonwriter" | "записьjson" => Some("ЗаписьJSON"),
        "valuelist" | "списокзначений" => Some("СписокЗначений"),
        "valuelistelement" | "valuelistitem" | "listitem" | "элементсписказначений" => {
            Some("ЭлементСпискаЗначений")
        }
        "typedescription" | "описаниетипов" => Some("ОписаниеТипов"),
        "numberqualifiers" | "квалификаторычисла" => Some("КвалификаторыЧисла"),
        "stringqualifiers" | "квалификаторыстроки" => {
            Some("КвалификаторыСтроки")
        }
        "datequalifiers" | "квалификаторыдаты" => Some("КвалификаторыДаты"),
        "binaryqualifiers" | "квалификаторыдвоичныхданных" => {
            Some("КвалификаторыДвоичныхДанных")
        }
        "xmlwriter" | "записьxml" => Some("ЗаписьXML"),
        "internetproxy" | "интернетпрокси" => Some("ИнтернетПрокси"),
        "process" | "процесс" => Some("Процесс"),
        "поток" | "stream" => Some("Поток"),
        "консоль" | "console" => Some("Консоль"),
        "driveinfo" | "информацияодиске" => Some("ИнформацияОДиске"),
        "типплатформы" | "platformtype" => Some("ТипПлатформы"),
        "специальнаяпапка" | "specialfolder" => Some("СпециальнаяПапка"),
        "xmlreader" | "чтениеxml" => Some("ЧтениеXML"),
        "action" | "действие" => Some("Действие"),
        "генераторслучайныхчисел" | "randomnumbergenerator" | "randomgenerator" => {
            Some("ГенераторСлучайныхЧисел")
        }
        "textwriter" | "записьтекста" => Some("ЗаписьТекста"),
        "textreader" | "чтениетекста" => Some("ЧтениеТекста"),
        "textdocument" | "текстовыйдокумент" => Some("ТекстовыйДокумент"),
        "memorystream" | "потоквпамяти" => Some("ПотокВПамяти"),
        "binarydata" | "двоичныеданные" => Some("ДвоичныеДанные"),
        "datawriter" | "записьданных" => Some("ЗаписьДанных"),
        "positioninstream" | "позициявпотоке" => Some("ПозицияВПотоке"),
        "file" | "файл" => Some("Файл"),
        "systeminfo" | "системнаяинформация" => Some("СистемнаяИнформация"),
        "кодировкатекста" => Some("КодировкаТекста"),
        "reflector" | "рефлектор" => Some("Рефлектор"),
        "valuetable" | "таблицазначений" => Some("ТаблицаЗначений"),
        "tablecolumns" | "колонкитаблицызначений" => {
            Some("КолонкиТаблицыЗначений")
        }
        "tablecolumn" | "колонкатаблицызначений" => {
            Some("КолонкаТаблицыЗначений")
        }
        "tablerow" | "строкатаблицызначений" => Some("СтрокаТаблицыЗначений"),
        "tableindices" | "индексытаблицызначений" => {
            Some("ИндексыТаблицыЗначений")
        }
        "tableindex" | "индекстаблицызначений" => {
            Some("ИндексТаблицыЗначений")
        }
        "valuetree" | "деревозначений" => Some("ДеревоЗначений"),
        "treecolumns" | "колонкидеревазначений" => {
            Some("КолонкиДереваЗначений")
        }
        "treecolumn" | "колонкадеревазначений" => {
            Some("КолонкаДереваЗначений")
        }
        "treerow" | "строкадеревазначений" => Some("СтрокаДереваЗначений"),
        "treerows" | "строкидеревазначений" => Some("СтрокиДереваЗначений"),
        "object" | "объект" => Some("Объект"),
        "ref" | "ссылка" => Some("Ссылка"),
        "regex" | "регулярноевыражение" => Some("РегулярноеВыражение"),
        "regexmatchcollection" | "коллекциясовпаденийрегулярноговыражения" => {
            Some("КоллекцияСовпаденийРегулярногоВыражения")
        }
        "regexmatch" | "совпадениерегулярноговыражения" => {
            Some("СовпадениеРегулярногоВыражения")
        }
        "regexgroupcollection" | "коллекциягруппрегулярноговыражения" => {
            Some("КоллекцияГруппРегулярногоВыражения")
        }
        "regexgroup" | "группарегулярноговыражения" => {
            Some("ГруппаРегулярногоВыражения")
        }
        "regexsearchresult"
        | "resultofsearchbyregularexpression"
        | "searchresultbyregularexpression"
        | "результатпоискапорегулярномувыражению" => {
            Some("РезультатПоискаПоРегулярномуВыражению")
        }
        "regexsearchgroup"
        | "resultofsearchbyregularexpressiongroup"
        | "группарезультатапоискапорегулярномувыражению" => {
            Some("ГруппаРезультатаПоискаПоРегулярномуВыражению")
        }
        "httpсоединение" | "httpconnection" => Some("HTTPСоединение"),
        "httpзапрос" | "httprequest" => Some("HTTPЗапрос"),
        "httpответ" | "httpresponse" => Some("HTTPОтвет"),
        "errorinfo" | "информацияобошибке" => Some("ИнформацияОбОшибке"),
        _ => None,
    };
    match canonical {
        Some(canonical) => std::borrow::Cow::Borrowed(canonical),
        None => std::borrow::Cow::Borrowed(name),
    }
}

pub(crate) fn canonical_type_name(name: &str) -> String {
    canonical_type_name_ref(name).into_owned()
}

/// Case-insensitive comparison without allocations (ASCII fast path, Unicode
/// `char::to_lowercase` iterator fallback for Cyrillic names).
/// Returns the lowercase form of an identifier. Lowercase inputs are
/// borrowed; mixed-case names are interned in a small thread-local cache so
/// repeated method/property dispatch avoids a fresh `String` allocation.
pub fn lower_name(name: &str) -> NormalizedName<'_> {
    if name.chars().all(|character| !character.is_uppercase()) {
        return NormalizedName::Borrowed(name);
    }
    // Bounded per-thread cache of normalized name mappings (at most
    // LOWER_CACHE_LIMIT entries, cleared on overflow). Purely an
    // allocation-avoidance cache, not shared runtime state; each thread owns
    // its instance.
    const LOWER_CACHE_LIMIT: usize = 1024;
    thread_local! {
        static LOWER_CACHE: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<str>>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let cached = LOWER_CACHE.with(|cache| cache.borrow().get(name).cloned());
    if let Some(cached) = cached {
        return NormalizedName::Owned(cached);
    }
    let lower: std::rc::Rc<str> = std::rc::Rc::from(name.to_lowercase().as_str());
    LOWER_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= LOWER_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(name.to_string(), lower.clone());
    });
    NormalizedName::Owned(lower)
}

pub enum NormalizedName<'a> {
    Borrowed(&'a str),
    Owned(std::rc::Rc<str>),
}

impl NormalizedName<'_> {
    pub fn as_str(&self) -> &str {
        match self {
            NormalizedName::Borrowed(value) => value,
            NormalizedName::Owned(value) => value.as_ref(),
        }
    }

    pub fn into_owned(self) -> String {
        match self {
            NormalizedName::Borrowed(value) => value.to_string(),
            NormalizedName::Owned(value) => value.to_string(),
        }
    }
}

impl AsRef<str> for NormalizedName<'_> {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::ops::Deref for NormalizedName<'_> {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<str> for NormalizedName<'_> {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for NormalizedName<'_> {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

pub(crate) fn names_equal_ci(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    if left.is_ascii() && right.is_ascii() {
        return left.eq_ignore_ascii_case(right);
    }
    let mut left_chars = left.chars().flat_map(char::to_lowercase);
    let mut right_chars = right.chars().flat_map(char::to_lowercase);
    loop {
        match (left_chars.next(), right_chars.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if a == b => {}
            _ => return false,
        }
    }
}

/// Decoded BSL date literal: all-zero digits decode to an empty date, all
/// other valid literals decode to seconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateLiteral {
    Empty,
    Date(i64),
}

/// Decodes a raw BSL date literal using the shared lexer-compatible rules.
///
/// The lexer ignores separators and words in date literals and only counts
/// ASCII digits; decoding accepts exactly the same forms. Quoted and unquoted
/// forms are both accepted.
pub fn parse_date_literal(raw: &str) -> Result<DateLiteral, String> {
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
        return Err(format!("Некорректный литерал даты: {raw}"));
    }
    if digits.iter().all(|&digit| digit == 0) {
        return Ok(DateLiteral::Empty);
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
    if year == 0
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return Err(format!("Некорректный литерал даты: {raw}"));
    }
    let days = days_from_civil(year, month, day);
    let seconds_of_day = hour * 3_600 + minute * 60 + second;
    let seconds = days
        .checked_mul(86_400)
        .and_then(|value| value.checked_add(seconds_of_day))
        .ok_or_else(|| format!("Некорректный литерал даты: {raw}"))?;
    Ok(DateLiteral::Date(seconds))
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

pub(crate) fn parse_number_text(text: &str) -> Result<ParsedNumber, RuntimeError> {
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

/// Returns the canonical BSL type name of a value.
pub fn type_name(heap: &Heap, value: Value) -> String {
    type_name_cow(heap, value).into_owned()
}

/// Returns a borrowed or static canonical type name, avoiding allocations for
/// all built-in static types and borrowing heap-owned names for host/enum types.
pub fn type_name_cow<'a>(heap: &'a Heap, value: Value) -> std::borrow::Cow<'a, str> {
    if let Some(name) = type_name_static(heap, value) {
        return std::borrow::Cow::Borrowed(name);
    }
    let dynamic = match value.tag() {
        ValueTag::Obj => value.as_obj().and_then(|id| match heap.get(id) {
            Ok(HeapObject::Host { type_name, .. }) => Some(type_name.as_str()),
            Ok(HeapObject::ScriptInstance { type_name, .. }) => Some(type_name.as_str()),
            Ok(HeapObject::EnumType { name, .. }) => Some(name.as_str()),
            Ok(HeapObject::EnumValue { enum_name, .. }) => Some(enum_name.as_str()),
            _ => None,
        }),
        _ => None,
    };
    std::borrow::Cow::Borrowed(dynamic.unwrap_or("Объект"))
}

/// Returns the canonical type name when it is a `'static` string, or `None`
/// when the name is stored in the heap (host objects, scripts, enums).
pub(crate) fn type_name_static(heap: &Heap, value: Value) -> Option<&'static str> {
    match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted => Some("Неопределено"),
        ValueTag::Null => Some("Null"),
        ValueTag::Bool => Some("Булево"),
        ValueTag::Int | ValueTag::Decimal => Some("Число"),
        ValueTag::Str => Some("Строка"),
        ValueTag::Date | ValueTag::EmptyDate => Some("Дата"),
        ValueTag::Ref => Some("Ссылка"),
        ValueTag::Obj => {
            let Some(id) = value.as_obj() else {
                return Some("Объект");
            };
            match heap.get(id) {
                Ok(HeapObject::Array(_)) => Some("Массив"),
                Ok(HeapObject::FixedArray(_)) => Some("ФиксированныйМассив"),
                Ok(HeapObject::Structure(_)) => Some("Структура"),
                Ok(HeapObject::FixedStructure(_)) => Some("ФиксированнаяСтруктура"),
                Ok(HeapObject::Map(_)) => Some("Соответствие"),
                Ok(HeapObject::FixedMap(_)) => Some("ФиксированноеСоответствие"),
                Ok(HeapObject::Host { .. })
                | Ok(HeapObject::ScriptInstance { .. })
                | Ok(HeapObject::EnumType { .. })
                | Ok(HeapObject::EnumValue { .. }) => None,
                Ok(HeapObject::Type { .. }) => Some("Тип"),
                Ok(HeapObject::Script { .. }) => Some("Сценарий"),
                Ok(HeapObject::Uuid { .. }) => Some("УникальныйИдентификатор"),
                Ok(HeapObject::JsonReader(_)) => Some("ЧтениеJSON"),
                Ok(HeapObject::JsonWriter(_)) => Some("ЗаписьJSON"),
                Ok(HeapObject::JsonWriteParams(_)) => Some("ПараметрыЗаписиJSON"),
                Ok(HeapObject::ValueList(_)) => Some("СписокЗначений"),
                Ok(HeapObject::ValueListItem(_)) => Some("ЭлементСпискаЗначений"),
                Ok(HeapObject::TypeDescription(_)) => Some("ОписаниеТипов"),
                Ok(HeapObject::NumberQualifiers(_)) => Some("КвалификаторыЧисла"),
                Ok(HeapObject::StringQualifiers(_)) => Some("КвалификаторыСтроки"),
                Ok(HeapObject::DateQualifiers(_)) => Some("КвалификаторыДаты"),
                Ok(HeapObject::BinaryQualifiers(_)) => Some("КвалификаторыДвоичныхДанных"),
                Ok(HeapObject::XmlWriter(_)) => Some("ЗаписьXML"),
                Ok(HeapObject::XmlReader(_)) => Some("ЧтениеXML"),
                Ok(HeapObject::XmlContext { .. }) => Some("КонтекстПространствИменXML"),
                Ok(HeapObject::Process(_)) => Some("Процесс"),
                Ok(HeapObject::ProcessStream(_)) => Some("Поток"),
                Ok(HeapObject::Console) => Some("Консоль"),
                Ok(HeapObject::ConsoleStream(_)) => Some("Поток"),
                Ok(HeapObject::SystemInfo) => Some("СистемнаяИнформация"),
                Ok(HeapObject::DriveInfo(_)) => Some("ИнформацияОДиске"),
                Ok(HeapObject::InternetProxy(_)) => Some("ИнтернетПрокси"),
                Ok(HeapObject::Action(_)) => Some("Действие"),
                Ok(HeapObject::RandomGenerator(_)) => Some("ГенераторСлучайныхЧисел"),
                Ok(HeapObject::ValueTable(_)) => Some("ТаблицаЗначений"),
                Ok(HeapObject::TableColumns(_)) => Some("КолонкиТаблицыЗначений"),
                Ok(HeapObject::TableColumn(_)) => Some("КолонкаТаблицыЗначений"),
                Ok(HeapObject::TableRow(_)) => Some("СтрокаТаблицыЗначений"),
                Ok(HeapObject::TableIndices(_)) => Some("ИндексыТаблицыЗначений"),
                Ok(HeapObject::TableIndex(_)) => Some("ИндексТаблицыЗначений"),
                Ok(HeapObject::ValueTree(_)) => Some("ДеревоЗначений"),
                Ok(HeapObject::TreeColumns(_)) => Some("КолонкиДереваЗначений"),
                Ok(HeapObject::TreeColumn(_)) => Some("КолонкаДереваЗначений"),
                Ok(HeapObject::TreeRow(_)) => Some("СтрокаДереваЗначений"),
                Ok(HeapObject::TreeRows(_)) => Some("СтрокиДереваЗначений"),
                Ok(HeapObject::Reflector) => Some("Рефлектор"),
                Ok(HeapObject::TextWriter(_)) => Some("ЗаписьТекста"),
                Ok(HeapObject::TextReader(_)) => Some("ЧтениеТекста"),
                Ok(HeapObject::TextDocument(_)) => Some("ТекстовыйДокумент"),
                Ok(HeapObject::File(_)) => Some("Файл"),
                Ok(HeapObject::MemoryStream(_)) => Some("Поток"),
                Ok(HeapObject::FileStream(_)) => Some("Поток"),
                Ok(HeapObject::FileStreams) => Some("ФайловыеПотоки"),
                Ok(HeapObject::DataReader(_)) => Some("ЧтениеДанных"),
                Ok(HeapObject::KeyValue(_)) => Some("КлючИЗначение"),
                Ok(HeapObject::HashingData(_)) => Some("ХешированиеДанных"),
                Ok(HeapObject::BinaryData(_)) => Some("ДвоичныеДанные"),
                Ok(HeapObject::BinaryBuffer(_)) => Some("БуферДвоичныхДанных"),
                Ok(HeapObject::DataWriter(_)) => Some("ЗаписьДанных"),
                Ok(HeapObject::RegexPattern(_)) => Some("РегулярноеВыражение"),
                Ok(HeapObject::RegexMatchCollection(_)) => {
                    Some("КоллекцияСовпаденийРегулярногоВыражения")
                }
                Ok(HeapObject::RegexMatch(_)) => Some("СовпадениеРегулярногоВыражения"),
                Ok(HeapObject::RegexGroupCollection(_)) => {
                    Some("КоллекцияГруппРегулярногоВыражения")
                }
                Ok(HeapObject::RegexGroup(_)) => Some("ГруппаРегулярногоВыражения"),
                Ok(HeapObject::RegexSearchResult(_)) => {
                    Some("РезультатПоискаПоРегулярномуВыражению")
                }
                Ok(HeapObject::RegexSearchGroup(_)) => {
                    Some("ГруппаРезультатаПоискаПоРегулярномуВыражению")
                }
                Ok(HeapObject::HttpConnection(_)) => Some("HTTPСоединение"),
                Ok(HeapObject::HttpRequest(_)) => Some("HTTPЗапрос"),
                Ok(HeapObject::HttpResponse(_)) => Some("HTTPОтвет"),
                Ok(HeapObject::ErrorInfo(_)) => Some("ИнформацияОбОшибке"),
                Ok(HeapObject::Decimal(_))
                | Ok(HeapObject::String(_))
                | Ok(HeapObject::Ref(_))
                | Ok(HeapObject::BoundMethod { .. })
                | Ok(HeapObject::Callable(_))
                | Ok(HeapObject::Iterator(_))
                | Ok(HeapObject::ModuleRef(_)) => Some("Объект"),
                Err(_) => Some("Объект"),
            }
        }
    }
}

fn binary_data_hex_string(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for (index, &byte) in bytes.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0F) as usize] as char);
    }
    out
}

/// Converts a value to its string representation for `Строка` and error
/// messages. Empty date and `Undefined` produce an empty string.
pub fn value_to_string(heap: &Heap, value: Value) -> Result<String, RuntimeError> {
    value_to_string_at(heap, value, 0)
}

fn value_to_string_at(heap: &Heap, value: Value, depth: usize) -> Result<String, RuntimeError> {
    if depth > 64 {
        return Ok("...".to_string());
    }
    match value.tag() {
        ValueTag::Undefined | ValueTag::Omitted => Ok(String::new()),
        ValueTag::Null => Ok("Null".to_string()),
        ValueTag::Bool => Ok(if value.as_bool().unwrap_or(false) {
            "Да".to_string()
        } else {
            "Нет".to_string()
        }),
        ValueTag::Int => Ok(value.as_int().unwrap_or(0).to_string()),
        ValueTag::Decimal => Ok(decimal_from_value(heap, value)?.to_string()),
        ValueTag::Str => decode_string(heap, value),
        ValueTag::Date => {
            let ticks = value.as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
            let parts = datetime::ticks_to_parts(ticks);
            Ok(format!(
                "{:02}.{:02}.{:04} {}:{:02}:{:02}",
                parts.day, parts.month, parts.year, parts.hour, parts.minute, parts.second
            ))
        }
        ValueTag::EmptyDate => Ok(String::new()),
        ValueTag::Obj => {
            let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            match heap.get(id)? {
                HeapObject::Array(_) => Ok("Массив".to_string()),
                HeapObject::FixedArray(_) => Ok("ФиксированныйМассив".to_string()),
                HeapObject::Structure(_) => Ok("Структура".to_string()),
                HeapObject::FixedStructure(_) => Ok("ФиксированнаяСтруктура".to_string()),
                HeapObject::Map(_) => Ok("Соответствие".to_string()),
                HeapObject::FixedMap(_) => Ok("ФиксированноеСоответствие".to_string()),
                HeapObject::Host { type_name, .. } => Ok(type_name.clone()),
                HeapObject::Type { name } => Ok(canonical_type_name(name)),
                HeapObject::Script { .. } => Ok("Сценарий".to_string()),
                HeapObject::Uuid { bytes } => Ok(format_uuid(bytes)),
                HeapObject::JsonReader(_) => Ok("ЧтениеJSON".to_string()),
                HeapObject::JsonWriter(_) => Ok("ЗаписьJSON".to_string()),
                HeapObject::JsonWriteParams(_) => Ok("ПараметрыЗаписиJSON".to_string()),
                HeapObject::ScriptInstance { type_name, .. } => Ok(type_name.clone()),
                HeapObject::ValueList(state) => value_list_to_string(heap, state, depth),
                HeapObject::ValueListItem(item) => value_list_item_to_string(heap, item, depth),
                HeapObject::TypeDescription(_) => Ok("ОписаниеТипов".to_string()),
                HeapObject::NumberQualifiers(_) => Ok("КвалификаторыЧисла".to_string()),
                HeapObject::StringQualifiers(_) => Ok("КвалификаторыСтроки".to_string()),
                HeapObject::DateQualifiers(_) => Ok("КвалификаторыДаты".to_string()),
                HeapObject::BinaryQualifiers(_) => Ok("КвалификаторыДвоичныхДанных".to_string()),
                HeapObject::XmlWriter(_) => Ok("ЗаписьXML".to_string()),
                HeapObject::XmlReader(_) => Ok("ЧтениеXML".to_string()),
                HeapObject::XmlContext { .. } => Ok("КонтекстПространствИменXML".to_string()),
                HeapObject::Process(_) => Ok("Процесс".to_string()),
                HeapObject::ProcessStream(_) => Ok("Поток".to_string()),
                HeapObject::Console => Ok("Консоль".to_string()),
                HeapObject::ConsoleStream(_) => Ok("Поток".to_string()),
                HeapObject::SystemInfo => Ok("СистемнаяИнформация".to_string()),
                HeapObject::DriveInfo(_) => Ok("ИнформацияОДиске".to_string()),
                HeapObject::InternetProxy(_) => Ok("ИнтернетПрокси".to_string()),
                HeapObject::Action(_) => Ok("Действие".to_string()),
                HeapObject::RandomGenerator(_) => Ok("ГенераторСлучайныхЧисел".to_string()),
                HeapObject::ValueTable(_) => Ok("ТаблицаЗначений".to_string()),
                HeapObject::TableColumns(_) => Ok("КолонкиТаблицыЗначений".to_string()),
                HeapObject::TableColumn(_) => Ok("КолонкаТаблицыЗначений".to_string()),
                HeapObject::TableRow(_) => Ok("СтрокаТаблицыЗначений".to_string()),
                HeapObject::TableIndices(_) => Ok("ИндексыТаблицыЗначений".to_string()),
                HeapObject::TableIndex(state) => Ok(state.columns.join(", ")),
                HeapObject::ValueTree(_) => Ok("ДеревоЗначений".to_string()),
                HeapObject::TreeColumns(_) => Ok("КолонкиДереваЗначений".to_string()),
                HeapObject::TreeColumn(_) => Ok("КолонкаДереваЗначений".to_string()),
                HeapObject::TreeRow(_) => Ok("СтрокаДереваЗначений".to_string()),
                HeapObject::TreeRows(_) => Ok("СтрокиДереваЗначений".to_string()),
                HeapObject::EnumType { name, .. } => Ok(name.clone()),
                HeapObject::EnumValue { value_name, .. } => Ok(value_name.clone()),
                HeapObject::Reflector => Ok("Рефлектор".to_string()),
                HeapObject::TextWriter(_) => Ok("ЗаписьТекста".to_string()),
                HeapObject::TextReader(_) => Ok("ЧтениеТекста".to_string()),
                HeapObject::TextDocument(_) => Ok("ТекстовыйДокумент".to_string()),
                HeapObject::File(_) => Ok("Файл".to_string()),
                HeapObject::MemoryStream(_) => Ok("Поток".to_string()),
                HeapObject::FileStream(_) => Ok("Поток".to_string()),
                HeapObject::FileStreams => Ok("ФайловыеПотоки".to_string()),
                HeapObject::DataReader(_) => Ok("ЧтениеДанных".to_string()),
                HeapObject::KeyValue(_) => Ok("КлючИЗначение".to_string()),
                HeapObject::HashingData(_) => Ok("ХешированиеДанных".to_string()),
                HeapObject::BinaryData(state) => Ok(binary_data_hex_string(&state.data)),
                HeapObject::BinaryBuffer(_) => Ok("БуферДвоичныхДанных".to_string()),
                HeapObject::DataWriter(_) => Ok("ЗаписьДанных".to_string()),
                HeapObject::RegexPattern(_) => Ok("РегулярноеВыражение".to_string()),
                HeapObject::RegexMatchCollection(_) => {
                    Ok("КоллекцияСовпаденийРегулярногоВыражения".to_string())
                }
                HeapObject::RegexMatch(_) => Ok("СовпадениеРегулярногоВыражения".to_string()),
                HeapObject::RegexGroupCollection(_) => {
                    Ok("КоллекцияГруппРегулярногоВыражения".to_string())
                }
                HeapObject::RegexGroup(_) => Ok("ГруппаРегулярногоВыражения".to_string()),
                HeapObject::RegexSearchResult(_) => {
                    Ok("РезультатПоискаПоРегулярномуВыражению".to_string())
                }
                HeapObject::RegexSearchGroup(_) => {
                    Ok("ГруппаРезультатаПоискаПоРегулярномуВыражению".to_string())
                }
                HeapObject::HttpConnection(_) => Ok("HTTPСоединение".to_string()),
                HeapObject::HttpRequest(_) => Ok("HTTPЗапрос".to_string()),
                HeapObject::HttpResponse(_) => Ok("HTTPОтвет".to_string()),
                HeapObject::ErrorInfo(state) => Ok(crate::decode_utf16(&state.description)),
                HeapObject::Decimal(_)
                | HeapObject::String(_)
                | HeapObject::Ref(_)
                | HeapObject::BoundMethod { .. }
                | HeapObject::Callable(_)
                | HeapObject::Iterator(_)
                | HeapObject::ModuleRef(_) => Ok("Объект".to_string()),
            }
        }
        ValueTag::Ref => Ok("Ссылка".to_string()),
    }
}

fn value_list_to_string(
    heap: &Heap,
    state: &crate::heap::ValueListState,
    depth: usize,
) -> Result<String, RuntimeError> {
    let mut parts = Vec::with_capacity(state.items.len());
    for handle in &state.items {
        if let Some(id) = handle.as_obj() {
            match heap.get(id)? {
                HeapObject::ValueListItem(item) => {
                    parts.push(value_list_item_to_string(heap, item, depth + 1)?)
                }
                _ => parts.push(value_to_string_at(heap, *handle, depth + 1)?),
            }
        } else {
            parts.push(value_to_string_at(heap, *handle, depth + 1)?);
        }
    }
    Ok(parts.join("; "))
}

fn value_list_item_to_string(
    heap: &Heap,
    item: &crate::heap::ValueListItemState,
    depth: usize,
) -> Result<String, RuntimeError> {
    if let Some(presentation) = presentation_text(heap, item.presentation, depth)? {
        if !presentation.is_empty() {
            return Ok(presentation);
        }
    }
    match item.value.tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
            Ok("<Пустое значение>".to_string())
        }
        _ => value_to_string_at(heap, item.value, depth + 1),
    }
}

fn presentation_text(
    heap: &Heap,
    presentation: Value,
    depth: usize,
) -> Result<Option<String>, RuntimeError> {
    match presentation.tag() {
        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => Ok(None),
        ValueTag::Str => Ok(Some(decode_string(heap, presentation)?)),
        _ => Ok(Some(value_to_string_at(heap, presentation, depth + 1)?)),
    }
}

/// Semantic equality: numeric cross-type comparison, string content, and object
/// identity. Values of unrelated types are not equal rather than an error.
pub fn values_equal(heap: &Heap, a: Value, b: Value) -> Result<bool, RuntimeError> {
    match (a.tag(), b.tag()) {
        (ValueTag::Undefined, ValueTag::Undefined)
        | (ValueTag::Null, ValueTag::Null)
        | (ValueTag::Omitted, ValueTag::Omitted)
        | (ValueTag::EmptyDate, ValueTag::EmptyDate) => Ok(true),
        (ValueTag::Bool, ValueTag::Bool) => Ok(a.as_bool() == b.as_bool()),
        (ValueTag::Int, ValueTag::Int) => Ok(a.as_int() == b.as_int()),
        (ValueTag::Int, ValueTag::Decimal)
        | (ValueTag::Decimal, ValueTag::Int)
        | (ValueTag::Decimal, ValueTag::Decimal) => {
            let left = decimal_from_value(heap, a)?;
            let right = decimal_from_value(heap, b)?;
            Ok(left.cmp(&right) == Ordering::Equal)
        }
        (ValueTag::Str, ValueTag::Str) => Ok(string_units(heap, a)? == string_units(heap, b)?),
        (ValueTag::Date, ValueTag::Date) => Ok(a.as_date_ticks() == b.as_date_ticks()),
        (ValueTag::Obj, ValueTag::Obj) => {
            let (Some(left_id), Some(right_id)) = (a.as_obj(), b.as_obj()) else {
                return Ok(false);
            };
            if left_id == right_id {
                return Ok(true);
            }
            let left_object = heap.get(left_id)?;
            let right_object = heap.get(right_id)?;
            if let (HeapObject::Type { name: left }, HeapObject::Type { name: right }) =
                (left_object, right_object)
            {
                return Ok(names_equal_ci(
                    canonical_type_name_ref(left).as_ref(),
                    canonical_type_name_ref(right).as_ref(),
                ));
            }
            if let (HeapObject::Uuid { bytes: left }, HeapObject::Uuid { bytes: right }) =
                (left_object, right_object)
            {
                return Ok(left == right);
            }
            if let (HeapObject::BinaryData(left), HeapObject::BinaryData(right)) =
                (left_object, right_object)
            {
                return Ok(left.data == right.data);
            }
            if let (HeapObject::NumberQualifiers(left), HeapObject::NumberQualifiers(right)) =
                (left_object, right_object)
            {
                return Ok(left == right);
            }
            if let (HeapObject::StringQualifiers(left), HeapObject::StringQualifiers(right)) =
                (left_object, right_object)
            {
                return Ok(left == right);
            }
            if let (HeapObject::DateQualifiers(left), HeapObject::DateQualifiers(right)) =
                (left_object, right_object)
            {
                return Ok(left == right);
            }
            if let (HeapObject::BinaryQualifiers(left), HeapObject::BinaryQualifiers(right)) =
                (left_object, right_object)
            {
                return Ok(left == right);
            }
            if let (HeapObject::TypeDescription(left), HeapObject::TypeDescription(right)) =
                (left_object, right_object)
            {
                if left.types.len() != right.types.len() {
                    return Ok(false);
                }
                for (left_type, right_type) in left.types.iter().zip(right.types.iter()) {
                    if !names_equal_ci(left_type, right_type) {
                        return Ok(false);
                    }
                }
                return Ok(
                    values_equal(heap, left.number_qualifiers, right.number_qualifiers)?
                        && values_equal(heap, left.string_qualifiers, right.string_qualifiers)?
                        && values_equal(heap, left.date_qualifiers, right.date_qualifiers)?
                        && values_equal(heap, left.binary_qualifiers, right.binary_qualifiers)?,
                );
            }
            if let (
                HeapObject::EnumValue {
                    enum_name: left_enum,
                    value_name: left_value,
                },
                HeapObject::EnumValue {
                    enum_name: right_enum,
                    value_name: right_value,
                },
            ) = (left_object, right_object)
            {
                return Ok(names_equal_ci(left_enum, right_enum)
                    && names_equal_ci(left_value, right_value));
            }
            Ok(false)
        }
        (ValueTag::Ref, ValueTag::Ref) => Ok(a.heap_obj() == b.heap_obj()),
        _ => Ok(false),
    }
}

/// BSL truthiness: `Null`/`Undefined`/empty date/zero/empty string/`false`
/// are false; all objects and references (including empty collections) are
/// true.
pub fn to_bool(heap: &Heap, value: Value) -> Result<bool, RuntimeError> {
    match value.tag() {
        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted | ValueTag::EmptyDate => Ok(false),
        ValueTag::Bool => Ok(value.as_bool().unwrap_or(false)),
        ValueTag::Int => Ok(value.as_int().unwrap_or(0) != 0),
        ValueTag::Decimal => {
            let decimal = decimal_from_value(heap, value)?;
            Ok(!decimal.is_zero())
        }
        ValueTag::Str => {
            let units = string_units(heap, value)?;
            Ok(!units.is_empty())
        }
        ValueTag::Date | ValueTag::Obj | ValueTag::Ref => Ok(true),
    }
}

pub(crate) fn days_in_month(year: i64, month: i64) -> i64 {
    datetime::days_in_month(year, month)
}

pub(crate) fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    datetime::days_from_civil(year, month, day)
}

fn add_type_error(heap: &Heap, left: Value, right: Value) -> RuntimeError {
    let left_allowed = is_numeric(left.tag()) || left.tag() == ValueTag::Str;
    let actual = if left_allowed {
        type_name(heap, right)
    } else {
        type_name(heap, left)
    };
    RuntimeError::TypeMismatch {
        expected: "число или строка",
        actual,
    }
}

fn numeric_type_error(heap: &Heap, left: Value, right: Value) -> RuntimeError {
    let actual = if !is_numeric(left.tag()) {
        type_name(heap, left)
    } else {
        type_name(heap, right)
    };
    RuntimeError::TypeMismatch {
        expected: "Число",
        actual,
    }
}

fn compare_values(heap: &Heap, left: Value, right: Value) -> Result<Ordering, RuntimeError> {
    if left.tag() == ValueTag::Date && right.tag() == ValueTag::Date {
        let left_ticks = left.as_date_ticks().unwrap_or(0);
        let right_ticks = right.as_date_ticks().unwrap_or(0);
        return Ok(left_ticks.cmp(&right_ticks));
    }
    if is_numeric(left.tag()) && is_numeric(right.tag()) {
        if let (Some(l), Some(r)) = (left.as_int(), right.as_int()) {
            return Ok(l.cmp(&r));
        }
        let l = decimal_from_value(heap, left)?;
        let r = decimal_from_value(heap, right)?;
        return Ok(l.cmp(&r));
    }
    if left.tag() == ValueTag::Str && right.tag() == ValueTag::Str {
        let l = string_units(heap, left)?;
        let r = string_units(heap, right)?;
        return Ok(l.cmp(r));
    }
    let left_allowed = is_numeric(left.tag()) || left.tag() == ValueTag::Str;
    let actual = if left_allowed {
        type_name(heap, right)
    } else {
        type_name(heap, left)
    };
    Err(RuntimeError::TypeMismatch {
        expected: "число или строка",
        actual,
    })
}

fn date_delta_ticks(heap: &Heap, value: Value) -> Result<i64, RuntimeError> {
    let decimal = match value.tag() {
        ValueTag::Int => Decimal::from_i64(value.as_int().unwrap_or(0)),
        ValueTag::Decimal => decimal_from_value(heap, value)?,
        _ => {
            return Err(RuntimeError::TypeMismatch {
                expected: "Число",
                actual: type_name(heap, value),
            })
        }
    };
    Ok(datetime::decimal_seconds_to_ticks(&decimal))
}

impl Runtime {
    pub(crate) fn alloc_parsed_number(&mut self, parsed: ParsedNumber) -> Value {
        match parsed {
            ParsedNumber::Int(value) => Value::int(value),
            ParsedNumber::Decimal(decimal) => self.alloc_decimal(decimal),
        }
    }

    pub fn binary(&mut self, op: BinOp, left: Value, right: Value) -> Result<Value, RuntimeError> {
        match op {
            BinOp::Add => self.add_values(left, right),
            BinOp::Sub => self.sub_values(left, right),
            BinOp::Mul => self.mul_values(left, right),
            BinOp::Div => self.div_values(left, right),
            BinOp::Mod => self.mod_values(left, right),
            BinOp::Eq => Ok(Value::bool(values_equal(&self.heap, left, right)?)),
            BinOp::NotEq => Ok(Value::bool(!values_equal(&self.heap, left, right)?)),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let ordering = compare_values(&self.heap, left, right)?;
                let result = match op {
                    BinOp::Lt => ordering == Ordering::Less,
                    BinOp::Le => ordering != Ordering::Greater,
                    BinOp::Gt => ordering == Ordering::Greater,
                    BinOp::Ge => ordering != Ordering::Less,
                    _ => false,
                };
                Ok(Value::bool(result))
            }
            BinOp::And | BinOp::Or => {
                let left_bool = to_bool(&self.heap, left)?;
                let right_bool = to_bool(&self.heap, right)?;
                let result = if op == BinOp::And {
                    left_bool && right_bool
                } else {
                    left_bool || right_bool
                };
                Ok(Value::bool(result))
            }
        }
    }

    pub fn unary(&mut self, op: UnOp, value: Value) -> Result<Value, RuntimeError> {
        match op {
            UnOp::Plus => match value.tag() {
                ValueTag::Int | ValueTag::Decimal => Ok(value),
                ValueTag::Str => {
                    let text = decode_string(&self.heap, value)?;
                    match parse_number_text(text.trim()) {
                        Ok(parsed) => Ok(self.alloc_parsed_number(parsed)),
                        Err(_) => Err(RuntimeError::TypeMismatch {
                            expected: "Число",
                            actual: type_name(&self.heap, value),
                        }),
                    }
                }
                _ => Err(RuntimeError::TypeMismatch {
                    expected: "Число",
                    actual: type_name(&self.heap, value),
                }),
            },
            UnOp::Minus => match value.tag() {
                ValueTag::Int => {
                    let int = value.as_int().unwrap_or(0);
                    if let Some(negated) = int.checked_neg() {
                        Ok(Value::int(negated))
                    } else {
                        let decimal = Decimal::from_i64(int).neg()?;
                        Ok(self.alloc_decimal(decimal))
                    }
                }
                ValueTag::Decimal => {
                    let decimal = decimal_from_value(&self.heap, value)?;
                    let negated = decimal.neg()?;
                    Ok(self.alloc_decimal(negated))
                }
                _ => Err(RuntimeError::TypeMismatch {
                    expected: "Число",
                    actual: type_name(&self.heap, value),
                }),
            },
            UnOp::Not => Ok(Value::bool(!to_bool(&self.heap, value)?)),
        }
    }

    fn add_values(&mut self, left: Value, right: Value) -> Result<Value, RuntimeError> {
        if left.tag() == ValueTag::Date && is_numeric(right.tag()) {
            if let Some(ticks) = left.as_date_ticks() {
                let delta = date_delta_ticks(&self.heap, right)?;
                return Ok(Value::date_ticks(ticks.saturating_add(delta)));
            }
        }
        if right.tag() == ValueTag::Date && is_numeric(left.tag()) {
            if let Some(ticks) = right.as_date_ticks() {
                let delta = date_delta_ticks(&self.heap, left)?;
                return Ok(Value::date_ticks(ticks.saturating_add(delta)));
            }
        }
        if let (Some(l), Some(r)) = (left.as_int(), right.as_int()) {
            if let Some(sum) = l.checked_add(r) {
                return Ok(Value::int(sum));
            }
        }
        if is_numeric(left.tag()) && is_numeric(right.tag()) {
            let l = decimal_from_value(&self.heap, left)?;
            let r = decimal_from_value(&self.heap, right)?;
            let sum = l.add(&r)?;
            return Ok(self.alloc_decimal(sum));
        }
        if left.tag() == ValueTag::Str || right.tag() == ValueTag::Str {
            let mut units = if left.tag() == ValueTag::Str {
                string_units(&self.heap, left)?.to_vec()
            } else {
                let text = value_to_string(&self.heap, left)?;
                crate::encode_utf16(&text)
            };
            if right.tag() == ValueTag::Str {
                units.extend_from_slice(string_units(&self.heap, right)?);
            } else {
                let text = value_to_string(&self.heap, right)?;
                units.extend_from_slice(&crate::encode_utf16(&text));
            }
            return Ok(self.alloc_string_utf16(units));
        }
        Err(add_type_error(&self.heap, left, right))
    }

    fn sub_values(&mut self, left: Value, right: Value) -> Result<Value, RuntimeError> {
        if left.tag() == ValueTag::Date && is_numeric(right.tag()) {
            if let Some(ticks) = left.as_date_ticks() {
                let delta = date_delta_ticks(&self.heap, right)?;
                return Ok(Value::date_ticks(ticks.saturating_sub(delta)));
            }
        }
        if left.tag() == ValueTag::Date && right.tag() == ValueTag::Date {
            if let (Some(l), Some(r)) = (left.as_date_ticks(), right.as_date_ticks()) {
                return Ok(datetime::date_diff_seconds(&mut self.heap, l, r));
            }
        }
        if let (Some(l), Some(r)) = (left.as_int(), right.as_int()) {
            if let Some(difference) = l.checked_sub(r) {
                return Ok(Value::int(difference));
            }
        }
        if is_numeric(left.tag()) && is_numeric(right.tag()) {
            let l = decimal_from_value(&self.heap, left)?;
            let r = decimal_from_value(&self.heap, right)?;
            let difference = l.sub(&r)?;
            return Ok(self.alloc_decimal(difference));
        }
        Err(numeric_type_error(&self.heap, left, right))
    }

    fn mul_values(&mut self, left: Value, right: Value) -> Result<Value, RuntimeError> {
        if let (Some(l), Some(r)) = (left.as_int(), right.as_int()) {
            if let Some(product) = l.checked_mul(r) {
                return Ok(Value::int(product));
            }
        }
        if is_numeric(left.tag()) && is_numeric(right.tag()) {
            let l = decimal_from_value(&self.heap, left)?;
            let r = decimal_from_value(&self.heap, right)?;
            let product = l.mul(&r)?;
            return Ok(self.alloc_decimal(product));
        }
        Err(numeric_type_error(&self.heap, left, right))
    }

    fn div_values(&mut self, left: Value, right: Value) -> Result<Value, RuntimeError> {
        if !is_numeric(left.tag()) || !is_numeric(right.tag()) {
            return Err(numeric_type_error(&self.heap, left, right));
        }
        if let Some(r) = right.as_int() {
            if r == 0 {
                return Err(RuntimeError::DivisionByZero);
            }
        } else {
            let r = decimal_from_value(&self.heap, right)?;
            if r.is_zero() {
                return Err(RuntimeError::DivisionByZero);
            }
        }
        if let (Some(l), Some(r)) = (left.as_int(), right.as_int()) {
            if let Some(quotient) = l.checked_div(r) {
                if l.checked_rem(r) == Some(0) {
                    return Ok(Value::int(quotient));
                }
            }
        }
        let l = decimal_from_value(&self.heap, left)?;
        let r = decimal_from_value(&self.heap, right)?;
        let quotient = l.div(&r)?;
        Ok(self.alloc_decimal(quotient))
    }

    fn mod_values(&mut self, left: Value, right: Value) -> Result<Value, RuntimeError> {
        if !is_numeric(left.tag()) || !is_numeric(right.tag()) {
            return Err(numeric_type_error(&self.heap, left, right));
        }
        if let (Some(l), Some(r)) = (left.as_int(), right.as_int()) {
            if r == 0 {
                return Err(RuntimeError::DivisionByZero);
            }
            let remainder = l.checked_rem(r).unwrap_or(0);
            return Ok(Value::int(remainder));
        }
        // Decimal remainder with C# semantics (the result keeps the sign of
        // the dividend): OneScript computes `5.5 % 2 = 1.5`, `i64::MIN % -1`
        // must not overflow the integer fast path above.
        let l = decimal_from_value(&self.heap, left)?;
        let r = decimal_from_value(&self.heap, right)?;
        let remainder = l.rem(&r)?;
        Ok(self.alloc_decimal(remainder))
    }
}
