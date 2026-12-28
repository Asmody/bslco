use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::collections;
use crate::decimal::Decimal;
use crate::error::RuntimeError;
use crate::error_info::{self, ErrorInfoState, ErrorLocation};
use crate::filesystem;
use crate::heap::{
    CallableValue, FileState, Heap, HeapObject, HostId, IteratorState, RefTarget, TextEncoding,
    TextReaderSource, TextReaderState, TextWriterState, TextWriterTarget,
};
use crate::ops;
use crate::table;
use crate::tree;
use crate::value::{ObjId, Value, ValueTag};

/// Implementation of an object provided by the host (for example, a runtime
/// context or test harness helper). Host objects are GC leaves: heap values
/// they retain across calls are kept alive only when reported through
/// [`HostObject::roots`].
pub trait HostObject {
    fn type_name(&self) -> &str;
    fn get_member(&mut self, heap: &mut Heap, name: &str) -> Option<Value>;
    fn set_member(
        &mut self,
        heap: &mut Heap,
        name: &str,
        value: Value,
    ) -> Result<(), RuntimeError>;
    fn call_method(
        &mut self,
        heap: &mut Heap,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError>;

    /// Heap values retained by this host object that must be kept alive by GC.
    fn roots(&self, _out: &mut Vec<Value>) {}

    /// Returns a new host object spawned by the last method call, if any.
    fn take_spawned_host(&mut self) -> Option<Box<dyn HostObject>> {
        None
    }
}

/// Runtime state shared by the VM and native code: the heap and the host
/// object table. Allocation helpers never collect; GC only runs through
/// explicit [`Heap::collect`] calls at VM safepoints.
pub struct Runtime {
    pub heap: Heap,
    pub(crate) hosts: Vec<Box<dyn HostObject>>,
    pub named_globals: HashMap<String, Value>,
    pub(crate) script_presentations: HashMap<ObjId, String>,
    pub(crate) file_locks: filesystem::FileLocks,
    output: String,
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}

impl Runtime {
    pub fn new() -> Self {
        Self {
            heap: Heap::new(),
            hosts: Vec::new(),
            named_globals: HashMap::new(),
            script_presentations: HashMap::new(),
            file_locks: filesystem::FileLocks::default(),
            output: String::new(),
        }
    }

    /// Returns the output captured by `Сообщить` so far.
    pub fn output(&self) -> &str {
        &self.output
    }

    /// Takes the captured `Сообщить` output, leaving the buffer empty.
    pub fn take_output(&mut self) -> String {
        std::mem::take(&mut self.output)
    }

    /// Clears the captured `Сообщить` output buffer.
    pub fn clear_output(&mut self) {
        self.output.clear();
    }

    pub fn alloc_string(&mut self, s: &str) -> Value {
        self.alloc_string_utf16(crate::encode_utf16(s))
    }

    pub fn alloc_string_utf16(&mut self, units: Vec<u16>) -> Value {
        let id = self.heap.alloc(HeapObject::String(units));
        Value::string(id)
    }

    pub fn alloc_decimal(&mut self, value: Decimal) -> Value {
        let id = self.heap.alloc(HeapObject::Decimal(value));
        Value::decimal(id)
    }

    pub fn alloc_array(&mut self, items: Vec<Value>) -> Value {
        let id = self.heap.alloc(HeapObject::Array(items));
        Value::obj(id)
    }

    pub fn alloc_structure(&mut self) -> Value {
        let id = self.heap.alloc(HeapObject::Structure(Vec::new()));
        Value::obj(id)
    }

    pub fn alloc_structure_with(&mut self, fields: Vec<(String, Value)>) -> Value {
        let id = self.heap.alloc(HeapObject::Structure(fields));
        Value::obj(id)
    }

    /// Builds the `ТекущийСценарий()` metadata structure for a module path.
    ///
    /// Missing paths and missing path components produce empty strings.
    pub fn alloc_current_script(&mut self, path: Option<&Path>) -> Value {
        let (source, catalog, file_name) = match path {
            Some(path) => (
                path.to_string_lossy().to_string(),
                path.parent()
                    .map(|parent| parent.to_string_lossy().to_string())
                    .unwrap_or_default(),
                path.file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default(),
            ),
            None => (String::new(), String::new(), String::new()),
        };
        let source_value = self.alloc_string(&source);
        let catalog_value = self.alloc_string(&catalog);
        let name_value = self.alloc_string(&file_name);
        self.alloc_structure_with(vec![
            ("Источник".to_string(), source_value),
            ("Каталог".to_string(), catalog_value),
            ("Имя".to_string(), name_value),
        ])
    }

    pub fn alloc_script_instance(
        &mut self,
        module: u32,
        type_name: &str,
        fields: Option<Vec<Value>>,
    ) -> Value {
        let id = self.heap.alloc(HeapObject::ScriptInstance {
            module,
            type_name: type_name.to_string(),
            fields,
        });
        Value::obj(id)
    }

    pub fn alloc_map(&mut self) -> Value {
        let id = self.heap.alloc(HeapObject::Map(crate::heap::MapState::new()));
        Value::obj(id)
    }

    pub fn alloc_callable(&mut self, callable: CallableValue) -> Value {
        let id = self.heap.alloc(HeapObject::Callable(callable));
        Value::obj(id)
    }

    pub fn alloc_module_ref(&mut self, module: u32) -> Value {
        let id = self.heap.alloc(HeapObject::ModuleRef(module));
        Value::obj(id)
    }

    pub(crate) fn alloc_enum_type(&mut self, name: &str, values: &[&str]) -> Value {
        let id = self.heap.alloc(HeapObject::EnumType {
            name: name.to_string(),
            values: values.iter().map(|value| value.to_string()).collect(),
        });
        Value::obj(id)
    }

    pub(crate) fn alloc_enum_value(&mut self, enum_name: &str, value_name: &str) -> Value {
        let id = self.heap.alloc(HeapObject::EnumValue {
            enum_name: enum_name.to_string(),
            value_name: value_name.to_string(),
        });
        Value::obj(id)
    }

    pub fn new_type(&mut self, name: &str) -> Value {
        let canonical = ops::canonical_type_name(name);
        let id = self.heap.alloc(HeapObject::Type { name: canonical });
        Value::obj(id)
    }

    pub fn type_of(&mut self, value: Value) -> Value {
        let label = ops::type_name(&self.heap, value);
        self.new_type(&label)
    }

    pub fn alloc_script(&mut self, source: String) -> Value {
        let id = self.heap.alloc(HeapObject::Script { source });
        Value::obj(id)
    }

    pub fn new_uuid(&mut self) -> Value {
        static NEXT_UUID: AtomicU64 = AtomicU64::new(1);
        let sequence = NEXT_UUID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0);
        let seed = nanos ^ ((std::process::id() as u64) << 32);
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&seed.to_be_bytes());
        bytes[8..].copy_from_slice(&sequence.to_be_bytes());
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let id = self.heap.alloc(HeapObject::Uuid { bytes });
        Value::obj(id)
    }

    fn new_uuid_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Ok(self.new_uuid());
        }
        if args.len() > 1 {
            return Err(RuntimeError::Bsl(
                "Слишком много фактических параметров для конструктора УникальныйИдентификатор"
                    .to_string(),
            ));
        }
        let arg = args[0];
        if arg.tag() != ValueTag::Str {
            return Err(RuntimeError::Bsl(format!(
                "Недопустимый тип параметра конструктора УникальныйИдентификатор: {}",
                ops::type_name(&self.heap, arg)
            )));
        }
        let text = ops::decode_string(&self.heap, arg)?;
        let bytes = crate::encoding::parse_uuid(&text)?;
        let id = self.heap.alloc(HeapObject::Uuid { bytes });
        Ok(Value::obj(id))
    }

    pub fn alloc_error_info(&mut self, description: &str) -> Value {
        self.alloc_error_info_state(ErrorInfoState {
            description: crate::encode_utf16(description),
            cause: None,
            location: None,
        })
    }

    pub fn alloc_error_info_state(&mut self, state: ErrorInfoState) -> Value {
        let id = self.heap.alloc(HeapObject::ErrorInfo(state));
        Value::obj(id)
    }

    pub fn alloc_located_error_info(&mut self, description: &str, location: ErrorLocation) -> Value {
        self.alloc_error_info_state(ErrorInfoState {
            description: crate::encode_utf16(description),
            cause: None,
            location: Some(location),
        })
    }

    pub fn set_named_global(&mut self, name: &str, value: Value) {
        self.named_globals.insert(name.to_lowercase(), value);
    }

    pub fn named_global_roots(&self) -> Vec<Value> {
        self.named_globals.values().copied().collect()
    }

    pub fn clear_script_presentations(&mut self) {
        self.script_presentations.clear();
    }

    pub fn set_script_presentation(&mut self, value: Value, text: String) {
        if let Some(id) = value.as_obj() {
            self.script_presentations.insert(id, text);
        }
    }

    pub(crate) fn script_presentation(&self, value: Value) -> Option<&str> {
        let id = value.as_obj()?;
        self.script_presentations.get(&id).map(String::as_str)
    }

    pub fn sort_presentation_values(&self, value: Value, args: &[Value]) -> Option<Vec<Value>> {
        if value.tag() != ValueTag::Obj {
            return None;
        }
        let id = value.as_obj()?;
        match self.heap.get(id) {
            Ok(HeapObject::ValueTable(_)) => {
                table::table_sort_presentation_values(self, id, args).ok()
            }
            Ok(HeapObject::TreeRows(_)) => {
                tree::tree_rows_sort_presentation_values(self, id, args).ok()
            }
            _ => None,
        }
    }

    pub fn install_standard_globals(&mut self) {
        let direction_id = self.heap.alloc(HeapObject::Structure(vec![
            ("СНачала".to_string(), Value::int(0)),
            ("СКонца".to_string(), Value::int(1)),
        ]));
        let direction = Value::obj(direction_id);
        self.set_named_global("НаправлениеПоиска", direction);
        let sort_direction = self.alloc_enum_type("НаправлениеСортировки", &["Возр", "Убыв"]);
        self.set_named_global("НаправлениеСортировки", sort_direction);
        let date_parts_id = self.heap.alloc(HeapObject::Structure(vec![
            ("Дата".to_string(), Value::int(collections::DATE_PART_DATE)),
            (
                "ДатаВремя".to_string(),
                Value::int(collections::DATE_PART_DATETIME),
            ),
            ("Время".to_string(), Value::int(collections::DATE_PART_TIME)),
        ]));
        let date_parts = Value::obj(date_parts_id);
        self.set_named_global("ЧастиДаты", date_parts);
        let line_feed = self.alloc_string("\n");
        let carriage_return = self.alloc_string("\r");
        let tab = self.alloc_string("\t");
        let symbols_id = self.heap.alloc(HeapObject::Structure(vec![
            ("ПС".to_string(), line_feed),
            ("LF".to_string(), line_feed),
            ("ВК".to_string(), carriage_return),
            ("CR".to_string(), carriage_return),
            ("Таб".to_string(), tab),
            ("Tab".to_string(), tab),
        ]));
        let symbols = Value::obj(symbols_id);
        self.set_named_global("Символы", symbols);
        self.set_named_global("Chars", symbols);
        let allowed_sign = self.alloc_enum_type("ДопустимыйЗнак", &["Любой", "Неотрицательный"]);
        self.set_named_global("допустимыйзнак", allowed_sign);
        let allowed_length =
            self.alloc_enum_type("ДопустимаяДлина", &["Переменная", "Фиксированная"]);
        self.set_named_global("ДопустимаяДлина", allowed_length);
        let background_jobs = self.alloc_structure();
        self.set_named_global("ФоновыеЗадания", background_jobs);
        self.set_named_global("BackgroundJobs", background_jobs);
        let string_encoding_mode = self.alloc_enum_type(
            "СпособКодированияСтроки",
            &["КодировкаURL", "URLВКодировкеURL"],
        );
        self.set_named_global("СпособКодированияСтроки", string_encoding_mode);
        let byte_order_mark =
            self.alloc_enum_type("ИспользованиеByteOrderMark", &["Использовать", "НеИспользовать"]);
        self.set_named_global("ИспользованиеByteOrderMark", byte_order_mark);
        let simple_enum =
            self.alloc_enum_type("ПростоПеречисление", &["Элемент1", "Элемент2"]);
        self.set_named_global("простоперечисление", simple_enum);
        let text_encoding =
            self.alloc_enum_type("КодировкаТекста", &["ANSI", "UTF8NoBOM", "UTF8"]);
        self.set_named_global("КодировкаТекста", text_encoding);
        let stream_position =
            self.alloc_enum_type("ПозицияВПотоке", &["Начало", "Конец", "Текущая"]);
        self.set_named_global("ПозицияВПотоке", stream_position);
        let date_format = self.alloc_enum_type("ФорматДатыJSON", &["ISO"]);
        self.set_named_global("ФорматДатыJSON", date_format);
    }

    pub fn host_roots(&self) -> Vec<Value> {
        let mut roots = Vec::new();
        for host in &self.hosts {
            host.roots(&mut roots);
        }
        roots
    }

    pub fn deref_value(&mut self, value: Value) -> Result<Value, RuntimeError> {
        if value.tag() == ValueTag::Ref {
            self.ref_get(value)
        } else {
            Ok(value)
        }
    }

    pub fn deref_args(&mut self, args: &[Value]) -> Result<Vec<Value>, RuntimeError> {
        args.iter().map(|arg| self.deref_value(*arg)).collect()
    }

    pub fn deref_args_cow<'a>(
        &mut self,
        args: &'a [Value],
    ) -> Result<std::borrow::Cow<'a, [Value]>, RuntimeError> {
        if args.iter().all(|arg| arg.tag() != ValueTag::Ref) {
            return Ok(std::borrow::Cow::Borrowed(args));
        }
        let deref = args
            .iter()
            .map(|arg| self.deref_value(*arg))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(std::borrow::Cow::Owned(deref))
    }

    pub fn add_host(&mut self, host: Box<dyn HostObject>) -> Value {
        let host_id = self.hosts.len() as HostId;
        let stored_type_name = host.type_name().to_string();
        self.hosts.push(host);
        let id = self.heap.alloc(HeapObject::Host {
            id: host_id,
            type_name: stored_type_name,
        });
        Value::obj(id)
    }

    pub fn host_type_name(&self, id: HostId) -> Option<&str> {
        self.hosts.get(id as usize).map(|host| host.type_name())
    }

    pub fn to_bool(&self, value: Value) -> Result<bool, RuntimeError> {
        ops::to_bool(&self.heap, value)
    }

    pub fn member_get(&mut self, object: Value, name: &str) -> Result<Value, RuntimeError> {
        let object_id = match object.tag() {
            ValueTag::Obj => object.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, object),
                })
            }
        };
        match classify_object(&self.heap, object_id)? {
            ObjectKind::Array => {
                if collections::is_array_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::FixedArray => {
                if collections::is_fixed_array_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::Structure => {
                if let Some(value) = collections::structure_get_field(&self.heap, object_id, name)? {
                    return Ok(value);
                }
                if collections::is_structure_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::FixedStructure => {
                if let Some(value) =
                    collections::fixed_structure_get_field(&self.heap, object_id, name)?
                {
                    return Ok(value);
                }
                if collections::is_fixed_structure_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::Map => {
                if collections::is_map_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::FixedMap => {
                if collections::is_fixed_map_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::JsonReader => {
                if crate::json::is_reader_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::JsonWriter => {
                if crate::json::is_writer_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::ValueList => {
                if let Some(value) =
                    collections::value_list_get_property(&self.heap, object_id, name)?
                {
                    return Ok(value);
                }
                if collections::is_value_list_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::ValueListItem => {
                if let Some(value) =
                    collections::value_list_item_get_property(&self.heap, object_id, name)?
                {
                    return Ok(value);
                }
                if collections::is_value_list_item_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TypeDescription => {
                if let Some(value) =
                    collections::type_description_get_property(&self.heap, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::NumberQualifiers => {
                if let Some(value) =
                    collections::number_qualifiers_get_property(self, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::StringQualifiers => {
                if let Some(value) =
                    collections::string_qualifiers_get_property(&self.heap, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::DateQualifiers => {
                if let Some(value) =
                    collections::date_qualifiers_get_property(&self.heap, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::ValueTable => {
                if let Some(value) = table::table_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                if table::is_table_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TableColumns => {
                if let Some(value) = table::table_columns_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                if table::is_table_columns_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TableColumn => {
                if let Some(value) = table::table_column_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                if table::is_table_column_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TableRow => {
                if let Some(value) = table::table_row_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                if table::is_table_row_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TableIndices => {
                if let Some(value) = table::table_indices_member_get(self, object_id, name)? {
                    return Ok(value);
                }
                if table::is_table_indices_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TableIndex => {
                if let Some(value) = table::table_index_member_get(self, object_id, name)? {
                    return Ok(value);
                }
                if table::is_table_index_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::ValueTree => {
                if let Some(value) = tree::tree_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                if tree::is_tree_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TreeColumns => {
                if let Some(value) = tree::tree_columns_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                if tree::is_tree_columns_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TreeColumn => {
                if let Some(value) = tree::tree_column_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                if tree::is_tree_column_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TreeRow => {
                if let Some(value) = tree::tree_row_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                if tree::is_tree_row_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TreeRows => {
                if let Some(value) = tree::tree_rows_member_get(self, object_id, name)? {
                    return Ok(value);
                }
                if tree::is_tree_rows_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::EnumType => {
                let key = name.to_lowercase();
                let (enum_name, found) = match self.heap.get(object_id)? {
                    HeapObject::EnumType {
                        name: enum_name,
                        values,
                    } => {
                        let found = values
                            .iter()
                            .find(|value| value.to_lowercase() == key)
                            .cloned();
                        (enum_name.clone(), found)
                    }
                    _ => {
                        return Err(RuntimeError::InvalidOperand(
                            "Ожидалось перечисление".to_string(),
                        ))
                    }
                };
                match found {
                    Some(value_name) => Ok(self.alloc_enum_value(&enum_name, &value_name)),
                    None => Err(RuntimeError::UnknownMember(name.to_string())),
                }
            }
            ObjectKind::EnumValue => Err(RuntimeError::UnknownMember(name.to_string())),
            ObjectKind::Reflector => {
                if is_reflector_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TextWriter => {
                if is_text_writer_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TextReader => {
                if is_text_reader_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::TextDocument => {
                if let Some(value) = crate::text_document::get_property(self, object_id, name)? {
                    Ok(value)
                } else if crate::text_document::is_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::MemoryStream => {
                if crate::streams::is_memory_stream_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::BinaryData => {
                if crate::streams::is_binary_data_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::DataWriter => {
                if crate::streams::is_data_writer_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::File => file_member_get(self, object_id, name),
            ObjectKind::RegexPattern => {
                if let Some(value) = crate::regex::pattern_member_get(self, object_id, name)? {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexMatchCollection => {
                if let Some(value) = crate::regex::match_collection_member_get(self, object_id, name)
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexMatch => {
                if let Some(value) = crate::regex::match_member_get(self, object_id, name)? {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexGroupCollection => {
                if let Some(value) =
                    crate::regex::group_collection_member_get(self, object_id, name)
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexGroup => {
                if let Some(value) = crate::regex::group_member_get(self, object_id, name)? {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::HttpConnection => {
                if let Some(value) = crate::http::connection_member_get(self, object_id, name)? {
                    Ok(value)
                } else if crate::http::is_connection_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::HttpRequest => {
                if let Some(value) = crate::http::request_member_get(self, object_id, name)? {
                    Ok(value)
                } else if crate::http::is_request_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::HttpResponse => {
                if let Some(value) = crate::http::response_member_get(self, object_id, name)? {
                    Ok(value)
                } else if crate::http::is_response_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::Host(host_id) => {
                let found = {
                    let Runtime { heap, hosts, .. } = self;
                    let host = hosts.get_mut(host_id as usize).ok_or_else(|| {
                        RuntimeError::Host(format!("Внешний объект {host_id} не найден"))
                    })?;
                    host.get_member(heap, name)
                };
                if let Some(value) = found {
                    Ok(value)
                } else {
                    Ok(self.make_bound_method(object, name))
                }
            }
            ObjectKind::ErrorInfo => match name.to_lowercase().as_str() {
                "описание" => {
                    let description = match self.heap.get(object_id)? {
                        HeapObject::ErrorInfo(state) => crate::decode_utf16(&state.description),
                        _ => String::new(),
                    };
                    Ok(self.alloc_string(&description))
                }
                "причина" => {
                    let cause = match self.heap.get(object_id)? {
                        HeapObject::ErrorInfo(state) => state.cause,
                        _ => None,
                    };
                    Ok(cause.unwrap_or(Value::undefined()))
                }
                _ => Err(RuntimeError::UnknownMember(name.to_string())),
            },
            ObjectKind::Other => Err(RuntimeError::UnknownMember(name.to_string())),
        }
    }

    pub fn member_set(
        &mut self,
        object: Value,
        name: &str,
        value: Value,
    ) -> Result<(), RuntimeError> {
        let object_id = match object.tag() {
            ValueTag::Obj => object.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, object),
                })
            }
        };
        match classify_object(&self.heap, object_id)? {
            ObjectKind::Structure => {
                collections::structure_set_field(&mut self.heap, object_id, name, value)
            }
            ObjectKind::FixedStructure => Err(collections::read_only_error()),
            ObjectKind::ValueList => {
                collections::value_list_member_set(self, object_id, name, value)
            }
            ObjectKind::ValueListItem => {
                collections::value_list_item_member_set(self, object_id, name, value)
            }
            ObjectKind::ValueTable => table::table_member_set(self, object_id, name, value),
            ObjectKind::TableColumns => {
                table::table_columns_member_set(self, object_id, name, value)
            }
            ObjectKind::TableColumn => {
                table::table_column_member_set(self, object_id, name, value)
            }
            ObjectKind::TableRow => table::table_row_member_set(self, object_id, name, value),
            ObjectKind::TableIndices => {
                table::table_indices_member_set(self, object_id, name, value)
            }
            ObjectKind::TableIndex => {
                table::table_index_member_set(self, object_id, name, value)
            }
            ObjectKind::ValueTree => tree::tree_member_set(self, object_id, name, value),
            ObjectKind::TreeColumns => {
                tree::tree_columns_member_set(self, object_id, name, value)
            }
            ObjectKind::TreeColumn => {
                tree::tree_column_member_set(self, object_id, name, value)
            }
            ObjectKind::TreeRow => tree::tree_row_member_set(self, object_id, name, value),
            ObjectKind::TreeRows => tree::tree_rows_member_set(self, object_id, name, value),
            ObjectKind::RegexPattern => {
                crate::regex::pattern_member_set(self, object_id, name, value)
            }
            ObjectKind::RegexMatchCollection
            | ObjectKind::RegexMatch
            | ObjectKind::RegexGroupCollection
            | ObjectKind::RegexGroup => Err(RuntimeError::UnknownMember(name.to_string())),
            ObjectKind::HttpConnection => {
                crate::http::connection_member_set(self, object_id, name, value)
            }
            ObjectKind::HttpRequest => {
                crate::http::request_member_set(self, object_id, name, value)
            }
            ObjectKind::HttpResponse => Err(RuntimeError::UnknownMember(name.to_string())),
            ObjectKind::Host(host_id) => {
                let Runtime { heap, hosts, .. } = self;
                let host = hosts.get_mut(host_id as usize).ok_or_else(|| {
                    RuntimeError::Host(format!("Внешний объект {host_id} не найден"))
                })?;
                host.set_member(heap, name, value)
            }
            ObjectKind::TextDocument => {
                crate::text_document::set_property(self, object_id, name, value)
            }
            ObjectKind::ErrorInfo => Err(RuntimeError::UnknownMember(name.to_string())),
            ObjectKind::TypeDescription
            | ObjectKind::NumberQualifiers
            | ObjectKind::StringQualifiers
            | ObjectKind::DateQualifiers
            | ObjectKind::EnumType
            | ObjectKind::EnumValue
            | ObjectKind::Reflector
            | ObjectKind::TextWriter
            | ObjectKind::TextReader
            | ObjectKind::MemoryStream
            | ObjectKind::BinaryData
            | ObjectKind::DataWriter
            | ObjectKind::File
            | ObjectKind::Array
            | ObjectKind::FixedArray
            | ObjectKind::Map
            | ObjectKind::FixedMap
            | ObjectKind::JsonReader
            | ObjectKind::JsonWriter
            | ObjectKind::Other => Err(RuntimeError::TypeMismatch {
                expected: "Структура",
                actual: ops::type_name(&self.heap, object),
            }),
        }
    }

    pub fn index_get(&mut self, object: Value, index: Value) -> Result<Value, RuntimeError> {
        match object.tag() {
            ValueTag::Str => {
                let numeric_index = ops::index_to_i64(&self.heap, index)?;
                let unit = {
                    let units = ops::string_units(&self.heap, object)?;
                    let position = ops::one_based_position(numeric_index, units.len())?;
                    units[position]
                };
                Ok(self.alloc_string_utf16(vec![unit]))
            }
            ValueTag::Obj => {
                let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match classify_object(&self.heap, object_id)? {
                    ObjectKind::Array | ObjectKind::FixedArray => {
                        collections::array_index_get(&self.heap, object_id, index)
                    }
                    ObjectKind::Structure => {
                        let key = ops::decode_string(&self.heap, index)?;
                        Ok(collections::structure_get_field(&self.heap, object_id, &key)?
                            .unwrap_or(Value::undefined()))
                    }
                    ObjectKind::FixedStructure => {
                        let key = ops::decode_string(&self.heap, index)?;
                        Ok(
                            collections::fixed_structure_get_field(&self.heap, object_id, &key)?
                                .unwrap_or(Value::undefined()),
                        )
                    }
                    ObjectKind::Map => Ok(collections::map_find(&self.heap, object_id, index)?
                        .unwrap_or(Value::undefined())),
                    ObjectKind::FixedMap => {
                        collections::fixed_map_index_get(&self.heap, object_id, index)
                    }
                    ObjectKind::ValueList => {
                        collections::value_list_index_get(&self.heap, object_id, index)
                    }
                    ObjectKind::ValueTable => {
                        table::table_index_get(self, object_id, index)
                    }
                    ObjectKind::TableColumns => {
                        table::table_columns_index_get(self, object_id, index)
                    }
                    ObjectKind::TableRow => {
                        table::table_row_index_get(self, object_id, index)
                    }
                    ObjectKind::TableIndices => {
                        table::table_indices_index_get(self, object_id, index)
                    }
                    ObjectKind::TableIndex => {
                        table::table_index_index_get(self, object_id, index)
                    }
                    ObjectKind::TreeColumns => {
                        tree::tree_columns_index_get(self, object_id, index)
                    }
                    ObjectKind::TreeRow => {
                        tree::tree_row_index_get(self, object_id, index)
                    }
                    ObjectKind::TreeRows => {
                        tree::tree_rows_index_get(self, object_id, index)
                    }
                    ObjectKind::RegexMatchCollection => {
                        crate::regex::match_collection_index_get(self, object_id, index)
                    }
                    ObjectKind::RegexGroupCollection => {
                        crate::regex::group_collection_index_get(self, object_id, index)
                    }
                    ObjectKind::RegexPattern
                    | ObjectKind::RegexMatch
                    | ObjectKind::RegexGroup
                    | ObjectKind::HttpConnection
                    | ObjectKind::HttpRequest
                    | ObjectKind::HttpResponse
                    | ObjectKind::ValueTree
                    | ObjectKind::TreeColumn
                    | ObjectKind::TableColumn
                    | ObjectKind::ValueListItem
                    | ObjectKind::TypeDescription
                    | ObjectKind::NumberQualifiers
                    | ObjectKind::StringQualifiers
                    | ObjectKind::DateQualifiers
                    | ObjectKind::EnumType
                    | ObjectKind::EnumValue
                    | ObjectKind::Reflector
                    | ObjectKind::TextWriter
                    | ObjectKind::TextReader
                    | ObjectKind::TextDocument
                    | ObjectKind::MemoryStream
                    | ObjectKind::BinaryData
                    | ObjectKind::DataWriter
                    | ObjectKind::File
                    | ObjectKind::JsonReader
                    | ObjectKind::JsonWriter
                    | ObjectKind::ErrorInfo
                    | ObjectKind::Host(_)
                    | ObjectKind::Other => {
                        Err(RuntimeError::TypeMismatch {
                            expected: "Массив, Структура или Соответствие",
                            actual: ops::type_name(&self.heap, object),
                        })
                    }
                }
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Массив или Строка",
                actual: ops::type_name(&self.heap, object),
            }),
        }
    }

    pub fn index_set(
        &mut self,
        object: Value,
        index: Value,
        value: Value,
    ) -> Result<(), RuntimeError> {
        match object.tag() {
            ValueTag::Str => Err(RuntimeError::Unsupported(
                "Изменение строки не поддерживается".to_string(),
            )),
            ValueTag::Obj => {
                let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match classify_object(&self.heap, object_id)? {
                    ObjectKind::Array | ObjectKind::FixedArray => {
                        collections::array_index_set(&mut self.heap, object_id, index, value)
                    }
                    ObjectKind::Structure => {
                        let key = ops::decode_string(&self.heap, index)?;
                        collections::structure_set_field(&mut self.heap, object_id, &key, value)
                    }
                    ObjectKind::FixedStructure => Err(collections::read_only_error()),
                    ObjectKind::Map | ObjectKind::FixedMap => {
                        collections::map_set(&mut self.heap, object_id, index, value)
                    }
                    ObjectKind::ValueList | ObjectKind::ValueListItem => {
                        Err(collections::read_only_error())
                    }
                    ObjectKind::TableRow => {
                        table::table_row_index_set(self, object_id, index, value)
                    }
                    ObjectKind::ValueTable => {
                        table::table_table_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TableColumns => {
                        table::table_columns_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TableColumn => {
                        table::table_column_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TableIndices => {
                        table::table_indices_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TableIndex => {
                        table::table_index_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TreeRow => {
                        tree::tree_row_index_set(self, object_id, index, value)
                    }
                    ObjectKind::RegexMatchCollection | ObjectKind::RegexGroupCollection => {
                        Err(collections::read_only_error())
                    }
                    ObjectKind::RegexPattern
                    | ObjectKind::RegexMatch
                    | ObjectKind::RegexGroup
                    | ObjectKind::HttpConnection
                    | ObjectKind::HttpRequest
                    | ObjectKind::HttpResponse
                    | ObjectKind::ValueTree
                    | ObjectKind::TreeColumns
                    | ObjectKind::TreeColumn
                    | ObjectKind::TreeRows => Err(RuntimeError::TypeMismatch {
                        expected: "Массив, Структура или Соответствие",
                        actual: ops::type_name(&self.heap, object),
                    }),
                    ObjectKind::TypeDescription
                    | ObjectKind::NumberQualifiers
                    | ObjectKind::StringQualifiers
                    | ObjectKind::DateQualifiers
                    | ObjectKind::EnumType
                    | ObjectKind::EnumValue
                    | ObjectKind::Reflector
                    | ObjectKind::TextWriter
                    | ObjectKind::TextReader
                    | ObjectKind::TextDocument
                    | ObjectKind::MemoryStream
                    | ObjectKind::BinaryData
                    | ObjectKind::DataWriter
                    | ObjectKind::File
                    | ObjectKind::JsonReader
                    | ObjectKind::JsonWriter
                    | ObjectKind::ErrorInfo
                    | ObjectKind::Host(_)
                    | ObjectKind::Other => {
                        Err(RuntimeError::TypeMismatch {
                            expected: "Массив, Структура или Соответствие",
                            actual: ops::type_name(&self.heap, object),
                        })
                    }
                }
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Массив, Структура или Соответствие",
                actual: ops::type_name(&self.heap, object),
            }),
        }
    }

    pub fn call_method(
        &mut self,
        receiver: Value,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let object_id = match receiver.tag() {
            ValueTag::Obj => receiver.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, receiver),
                })
            }
        };
        match classify_object(&self.heap, object_id)? {
            ObjectKind::Array => collections::call_array_method(self, object_id, name, args),
            ObjectKind::FixedArray => {
                collections::call_fixed_array_method(self, object_id, name, args)
            }
            ObjectKind::Structure => {
                collections::call_structure_method(self, object_id, name, args)
            }
            ObjectKind::FixedStructure => {
                collections::call_fixed_structure_method(self, object_id, name, args)
            }
            ObjectKind::Map => collections::call_map_method(self, object_id, name, args),
            ObjectKind::FixedMap => {
                collections::call_fixed_map_method(self, object_id, name, args)
            }
            ObjectKind::JsonReader => {
                crate::json::call_reader_method(self, object_id, name, args)
            }
            ObjectKind::JsonWriter => {
                crate::json::call_writer_method(self, object_id, name, args)
            }
            ObjectKind::ValueList => {
                collections::call_value_list_method(self, object_id, name, args)
            }
            ObjectKind::ValueListItem => {
                collections::call_value_list_item_method(self, object_id, name, args)
            }
            ObjectKind::ValueTable => {
                table::call_table_method(self, object_id, name, args)
            }
            ObjectKind::TableColumns => {
                table::call_table_columns_method(self, object_id, name, args)
            }
            ObjectKind::TableColumn => {
                table::call_table_column_method(self, object_id, name, args)
            }
            ObjectKind::TableRow => {
                table::call_table_row_method(self, object_id, name, args)
            }
            ObjectKind::TableIndices => {
                table::call_table_indices_method(self, object_id, name, args)
            }
            ObjectKind::TableIndex => {
                table::call_table_index_method(self, object_id, name, args)
            }
            ObjectKind::ValueTree => tree::call_tree_method(self, object_id, name, args),
            ObjectKind::TreeColumns => {
                tree::call_tree_columns_method(self, object_id, name, args)
            }
            ObjectKind::TreeColumn => {
                tree::call_tree_column_method(self, object_id, name, args)
            }
            ObjectKind::TreeRow => tree::call_tree_row_method(self, object_id, name, args),
            ObjectKind::TreeRows => tree::call_tree_rows_method(self, object_id, name, args),
            ObjectKind::TextWriter => {
                call_text_writer_method(self, object_id, name, args)
            }
            ObjectKind::TextReader => {
                call_text_reader_method(self, object_id, name, args)
            }
            ObjectKind::TextDocument => {
                crate::text_document::call_method(self, object_id, name, args)
            }
            ObjectKind::MemoryStream => {
                crate::streams::call_memory_stream_method(self, object_id, name, args)
            }
            ObjectKind::BinaryData => {
                crate::streams::call_binary_data_method(self, object_id, name, args)
            }
            ObjectKind::DataWriter => {
                crate::streams::call_data_writer_method(self, object_id, name, args)
            }
            ObjectKind::File => call_file_method(self, object_id, name, args),
            ObjectKind::RegexPattern => {
                crate::regex::call_pattern_method(self, object_id, name, args)
            }
            ObjectKind::RegexMatchCollection => {
                crate::regex::call_match_collection_method(self, object_id, name, args)
            }
            ObjectKind::RegexMatch => Err(RuntimeError::UnknownMethod(name.to_string())),
            ObjectKind::RegexGroupCollection => {
                crate::regex::call_group_collection_method(self, object_id, name, args)
            }
            ObjectKind::RegexGroup => Err(RuntimeError::UnknownMethod(name.to_string())),
            ObjectKind::HttpConnection => {
                crate::http::call_connection_method(self, object_id, name, args)
            }
            ObjectKind::HttpRequest => {
                crate::http::call_request_method(self, object_id, name, args)
            }
            ObjectKind::HttpResponse => {
                crate::http::call_response_method(self, object_id, name, args)
            }
            ObjectKind::Host(host_id) => {
                let deref_args = self.deref_args_cow(args)?;
                let (result, spawned) = {
                    let Runtime { heap, hosts, .. } = self;
                    let host = hosts.get_mut(host_id as usize).ok_or_else(|| {
                        RuntimeError::Host(format!("Внешний объект {host_id} не найден"))
                    })?;
                    let result = host.call_method(heap, name, &deref_args)?;
                    let spawned = host.take_spawned_host();
                    (result, spawned)
                };
                if let Some(spawned_host) = spawned {
                    Ok(self.add_host(spawned_host))
                } else {
                    Ok(result)
                }
            }
            ObjectKind::TypeDescription
            | ObjectKind::NumberQualifiers
            | ObjectKind::StringQualifiers
            | ObjectKind::DateQualifiers
            | ObjectKind::EnumType
            | ObjectKind::EnumValue
            | ObjectKind::Reflector
            | ObjectKind::ErrorInfo
            | ObjectKind::Other => Err(RuntimeError::UnknownMethod(name.to_string())),
        }
    }

    pub fn call_builtin(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        let lower = name.to_lowercase();
        self.call_builtin_normalized(&lower, args)
    }

    /// Calls a builtin whose name has already been converted to lowercase.
    pub fn call_builtin_normalized(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let args = self.deref_args_cow(args)?;
        if let Some(result) = crate::bitwise::call_builtin(self, name, &args) {
            return result;
        }
        if let Some(result) = crate::strings::call_builtin(self, name, &args) {
            return result;
        }
        if let Some(result) = crate::math::call_builtin(self, name, &args) {
            return result;
        }
        if let Some(result) = crate::json::call_builtin(self, name, &args) {
            return result;
        }
        if let Some(result) = crate::streams::call_builtin(self, name, &args) {
            return result;
        }
        match name {
            "тип" => {
                let arg = single_builtin_arg(name, &args)?;
                if arg.tag() != ValueTag::Str {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, arg),
                    });
                }
                let type_name = ops::decode_string(&self.heap, arg)?;
                Ok(self.new_type(&type_name))
            }
            "типзнч" => {
                let arg = single_builtin_arg(name, &args)?;
                Ok(self.type_of(arg))
            }
            "строка" => {
                let arg = single_builtin_arg(name, &args)?;
                let rendered = ops::value_to_string(&self.heap, arg)?;
                Ok(self.alloc_string(&rendered))
            }
            "число" => {
                let arg = single_builtin_arg(name, &args)?;
                self.builtin_number(arg)
            }
            "стрдлина" => {
                let arg = single_builtin_arg(name, &args)?;
                let length = {
                    let units = ops::string_units(&self.heap, arg)?;
                    units.len() as i64
                };
                Ok(Value::int(length))
            }
            "сообщить" => {
                if args.is_empty() {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 2 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "от 1 до 2 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let rendered = ops::value_to_string(&self.heap, args[0])?;
                self.output.push_str(&rendered);
                self.output.push('\n');
                Ok(Value::undefined())
            }
            "загрузитьсценарийизстроки" => {
                let arg = single_builtin_arg(name, &args)?;
                if arg.tag() != ValueTag::Str {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, arg),
                    });
                }
                let source = ops::decode_string(&self.heap, arg)?;
                Ok(self.alloc_script(source))
            }
            "описаниеошибки" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(self.alloc_string(""))
            }
            "информацияобошибке" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(self.alloc_error_info(""))
            }
            "заполнитьзначениясвойств" => {
                if args.len() < 2 {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 4 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "от 2 до 4 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                collections::fill_properties(
                    self,
                    args[0],
                    args[1],
                    args.get(2).copied(),
                    args.get(3).copied(),
                )?;
                Ok(Value::undefined())
            }
            "объединитьпути" => {
                if args.len() < 2 {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 4 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "от 2 до 4 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let mut parts = Vec::with_capacity(args.len());
                for arg in args.iter() {
                    if arg.tag() != ValueTag::Str {
                        return Err(RuntimeError::TypeMismatch {
                            expected: "Строка",
                            actual: ops::type_name(&self.heap, *arg),
                        });
                    }
                    parts.push(ops::decode_string(&self.heap, *arg)?);
                }
                Ok(self.alloc_string(&filesystem::join_paths(&parts)))
            }
            "подробноепредставлениеошибки" => {
                let arg = single_builtin_arg(name, &args)?;
                let text = error_info::detailed_description(&self.heap, arg);
                Ok(self.alloc_string(&text))
            }
            "краткоепредставлениеошибки" => {
                let arg = single_builtin_arg(name, &args)?;
                let text = error_info::short_description(&self.heap, arg);
                Ok(self.alloc_string(&text))
            }
            "сокрлп" => {
                let arg = single_builtin_arg(name, &args)?;
                let text = match arg.tag() {
                    ValueTag::Str => ops::decode_string(&self.heap, arg)?,
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => String::new(),
                    _ => ops::value_to_string(&self.heap, arg)?,
                };
                Ok(self.alloc_string(text.trim()))
            }
            "кодсимвола" => {
                if args.is_empty() {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 2 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "1 или 2 аргумента",
                        actual: args.len().to_string(),
                    });
                }
                if args[0].tag() != ValueTag::Str {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, args[0]),
                    });
                }
                let units = ops::string_units(&self.heap, args[0])?.to_vec();
                let position = match args.get(1).copied() {
                    None => 1i64,
                    Some(value) if matches!(value.tag(), ValueTag::Undefined | ValueTag::Omitted) => 1,
                    Some(value) => ops::index_to_i64(&self.heap, value)?,
                };
                if position < 1 || position as usize > units.len() {
                    return Ok(Value::int(-1));
                }
                let index = position as usize - 1;
                let unit = units[index];
                let code = if (0xD800..=0xDBFF).contains(&unit)
                    && index + 1 < units.len()
                    && (0xDC00..=0xDFFF).contains(&units[index + 1])
                {
                    0x10000
                        + ((unit as u32 - 0xD800) << 10)
                        + (units[index + 1] as u32 - 0xDC00)
                } else {
                    unit as u32
                };
                Ok(Value::int(code as i64))
            }
            "формат" => {
                if args.is_empty() {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 2 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "1 или 2 аргумента",
                        actual: args.len().to_string(),
                    });
                }
                let value = args[0];
                let format = if args.len() == 2 {
                    match args[1].tag() {
                        ValueTag::Str => ops::decode_string(&self.heap, args[1])?,
                        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
                            String::new()
                        }
                        _ => {
                            return Err(RuntimeError::TypeMismatch {
                                expected: "Строка",
                                actual: ops::type_name(&self.heap, args[1]),
                            })
                        }
                    }
                } else {
                    String::new()
                };
                crate::format::format_value(self, value, &format)
            }
            "текущаядата" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(Value::date_ticks(crate::datetime::now_local_seconds_ticks()))
            }
            "текущаяуниверсальнаядата" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(Value::date_ticks(crate::datetime::now_utc_seconds_ticks()))
            }
            "местноевремя" => self.builtin_timezone_conversion(name, &args, true),
            "универсальноевремя" => self.builtin_timezone_conversion(name, &args, false),
            "год" => self.builtin_date_component(name, &args, 0),
            "месяц" => self.builtin_date_component(name, &args, 1),
            "день" => self.builtin_date_component(name, &args, 2),
            "час" => self.builtin_date_component(name, &args, 3),
            "минута" => self.builtin_date_component(name, &args, 4),
            "секунда" => self.builtin_date_component(name, &args, 5),
            "цел" => self.builtin_ceil(name, &args),
            "xmlстрока" => crate::xml::xml_string_builtin(self, name, &args),
            "xmlзначение" => crate::xml::xml_value_builtin(self, name, &args),
            "кодироватьстроку" => self.builtin_url_encode(name, &args),
            "раскодироватьстроку" => self.builtin_url_decode(name, &args),
            "дата" | "date" => self.builtin_date(name, &args),
            "текущийкаталог" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let text = filesystem::current_directory()?;
                Ok(self.alloc_string(&text))
            }
            "установитьтекущийкаталог" => {
                if args.is_empty() {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 1 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "1 аргумент",
                        actual: args.len().to_string(),
                    });
                }
                if args[0].tag() != ValueTag::Str {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, args[0]),
                    });
                }
                let raw = ops::decode_string(&self.heap, args[0])?;
                filesystem::set_current_directory(&raw)?;
                Ok(Value::undefined())
            }
            "каталогпрограммы" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let text = filesystem::program_directory()?;
                Ok(self.alloc_string(&text))
            }
            "получитьразделительпути" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let text = filesystem::path_separator();
                Ok(self.alloc_string(&text))
            }
            "этофайл" | "isfile" => self.builtin_path_kind(name, &args, false),
            "этокаталог" | "isdir" => self.builtin_path_kind(name, &args, true),
            "текущаяуниверсальнаядатавмиллисекундах" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                static CLOCK_BASE: OnceLock<(Instant, i64)> = OnceLock::new();
                let (start, base_millis) = CLOCK_BASE.get_or_init(|| {
                    let base = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|duration| duration.as_millis() as i64)
                        .unwrap_or(0);
                    (Instant::now(), base)
                });
                let millis = base_millis.saturating_add(start.elapsed().as_millis() as i64);
                Ok(Value::int(millis))
            }
            "пустаястрока" => {
                let arg = single_builtin_arg(name, &args)?;
                match arg.tag() {
                    ValueTag::Str => {
                        let text = ops::decode_string(&self.heap, arg)?;
                        Ok(Value::bool(text.trim().is_empty()))
                    }
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
                        Ok(Value::bool(true))
                    }
                    _ => Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, arg),
                    }),
                }
            }
            "получитьимявременногофайла" => self.builtin_temp_file_name(name, &args),
            "удалитьфайлы" | "deletefiles" => self.builtin_delete_files(name, &args),
            "каталогвременныхфайлов" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(self.alloc_string(&filesystem::temp_directory()))
            }
            "создатькаталог" => self.builtin_create_directory(name, &args),
            "найтифайлы" | "findfiles" => self.builtin_find_files(name, &args),
            "получитьмаскувсефайлы" | "getallfilesmask" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(self.alloc_string(filesystem::all_files_mask()))
            }
            "копироватьфайл" | "copyfile" => self.builtin_copy_file(name, &args),
            "переместитьфайл" | "movefile" => self.builtin_move_file(name, &args),
            "получитьпеременнуюсреды" | "getenvironmentvariable" => {
                self.builtin_environment_variable(name, &args)
            }
            "значениезаполнено" => {
                let arg = single_builtin_arg(name, &args)?;
                Ok(Value::bool(self.value_is_filled(arg)?))
            }
            "приостановить" => self.builtin_pause(name, &args),
            "подключитьвнешнююкомпоненту" => {
                self.builtin_connect_component(name, &args)
            }
            _ => Err(RuntimeError::UnknownMethod(name.to_string())),
        }
    }

    fn builtin_temp_file_name(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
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
                let raw = ops::decode_string(&self.heap, value)?;
                let cleaned = filesystem::sanitize_path(&raw);
                let trimmed = cleaned.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            }
            Some(value) => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&self.heap, value),
                })
            }
        };
        Ok(self.alloc_string(&filesystem::temp_file_name(extension.as_deref())))
    }

    fn builtin_delete_files(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 2 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 2 аргументов",
                actual: args.len().to_string(),
            });
        }
        let path_arg = args[0];
        if path_arg.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, path_arg),
            });
        }
        let text = ops::decode_string(&self.heap, path_arg)?;
        if args.len() == 2 {
            let mask_arg = args[1];
            let mask = match mask_arg.tag() {
                ValueTag::Str => ops::decode_string(&self.heap, mask_arg)?,
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
                    filesystem::all_files_mask().to_string()
                }
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, mask_arg),
                    })
                }
            };
            filesystem::delete_files_matching(&text, &mask)?;
        } else {
            filesystem::delete_path(&text)?;
        }
        Ok(Value::undefined())
    }

    fn builtin_copy_file(
        &mut self,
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
        for arg in args {
            if arg.tag() != ValueTag::Str {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&self.heap, *arg),
                });
            }
        }
        let source = ops::decode_string(&self.heap, args[0])?;
        let destination = ops::decode_string(&self.heap, args[1])?;
        if crate::http::is_http_url(&source) {
            crate::http::copy_url_to_file(&source, &destination, None)?;
        } else {
            filesystem::copy_file(&source, &destination)?;
        }
        Ok(Value::undefined())
    }

    fn builtin_move_file(
        &mut self,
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
        for arg in args {
            if arg.tag() != ValueTag::Str {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&self.heap, *arg),
                });
            }
        }
        let source = ops::decode_string(&self.heap, args[0])?;
        let destination = ops::decode_string(&self.heap, args[1])?;
        if crate::http::is_http_url(&source) {
            crate::http::move_url_to_file(&source, &destination, None)?;
        } else {
            filesystem::move_file(&source, &destination)?;
        }
        Ok(Value::undefined())
    }

    fn builtin_environment_variable(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let arg = single_builtin_arg(name, args)?;
        if arg.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, arg),
            });
        }
        let variable = ops::decode_string(&self.heap, arg)?;
        match std::env::var_os(&variable) {
            Some(value) => Ok(self.alloc_string(&value.to_string_lossy())),
            None => Ok(Value::undefined()),
        }
    }

    fn builtin_create_directory(
        &mut self,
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
        let arg = args[0];
        if arg.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, arg),
            });
        }
        let text = ops::decode_string(&self.heap, arg)?;
        filesystem::create_directory(&text)?;
        Ok(Value::undefined())
    }

    fn builtin_find_files(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 3 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 3 аргументов",
                actual: args.len().to_string(),
            });
        }
        let path_arg = args[0];
        if path_arg.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, path_arg),
            });
        }
        let path = ops::decode_string(&self.heap, path_arg)?;
        let mask = match args.get(1).copied() {
            None => None,
            Some(value) if matches!(value.tag(), ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null) => None,
            Some(value) if value.tag() == ValueTag::Str => {
                Some(ops::decode_string(&self.heap, value)?)
            }
            Some(value) => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Строка",
                    actual: ops::type_name(&self.heap, value),
                })
            }
        };
        let recursive = match args.get(2).copied() {
            None => false,
            Some(value) if matches!(value.tag(), ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null) => false,
            Some(value) => ops::to_bool(&self.heap, value)?,
        };
        let paths = filesystem::find_files(&path, mask.as_deref(), recursive)?;
        let mut items = Vec::with_capacity(paths.len());
        for path in paths {
            let id = self.heap.alloc(HeapObject::File(FileState { source: path }));
            items.push(Value::obj(id));
        }
        Ok(self.alloc_array(items))
    }

    fn builtin_pause(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "1 аргумент",
                actual: args.len().to_string(),
            });
        }
        let milliseconds = ops::index_to_i64(&self.heap, args[0])?;
        if milliseconds > 0 {
            std::thread::sleep(std::time::Duration::from_millis(milliseconds as u64));
        }
        Ok(Value::undefined())
    }

    fn builtin_date(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 6 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 6 аргументов",
                actual: args.len().to_string(),
            });
        }
        if args.len() == 1 {
            return self.date_from_single_value(args[0]);
        }
        if args.len() == 2 {
            return Err(RuntimeError::Bsl(
                "Неверное количество аргументов для функции Дата: ожидается 1 или от 3 до 6"
                    .to_string(),
            ));
        }
        let mut parts = [0i64; 6];
        for (index, arg) in args.iter().copied().enumerate() {
            if arg.tag() == ValueTag::Omitted {
                continue;
            }
            parts[index] = ops::index_to_i64(&self.heap, arg)?;
        }
        date_value_from_parts(parts)
    }

    fn date_from_single_value(&mut self, value: Value) -> Result<Value, RuntimeError> {
        match value.tag() {
            ValueTag::Date | ValueTag::EmptyDate => Ok(value),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => Ok(Value::empty_date()),
            ValueTag::Str => {
                let text = ops::decode_string(&self.heap, value)?;
                parse_date_function_text(&text)
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Строка или Дата",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    fn builtin_timezone_conversion(
        &self,
        name: &str,
        args: &[Value],
        to_local: bool,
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
        match args[0].tag() {
            ValueTag::Date => {
                let ticks = args[0].as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
                let converted = if to_local {
                    crate::datetime::local_from_utc_ticks(ticks)
                } else {
                    crate::datetime::utc_from_local_ticks(ticks)
                };
                Ok(Value::date_ticks(converted))
            }
            ValueTag::EmptyDate => Ok(Value::empty_date()),
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Дата",
                actual: ops::type_name(&self.heap, args[0]),
            }),
        }
    }

    fn builtin_date_component(
        &self,
        name: &str,
        args: &[Value],
        component: usize,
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
        let parts = match args[0].tag() {
            ValueTag::Date => {
                let ticks = args[0].as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
                crate::datetime::ticks_to_parts(ticks)
            }
            ValueTag::EmptyDate => crate::datetime::DateTimeParts {
                year: 1,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            },
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Дата",
                    actual: ops::type_name(&self.heap, args[0]),
                })
            }
        };
        let value = match component {
            0 => parts.year,
            1 => parts.month,
            2 => parts.day,
            3 => parts.hour,
            4 => parts.minute,
            _ => parts.second,
        };
        Ok(Value::int(value))
    }

    fn builtin_ceil(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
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

    fn parse_url_encoding_mode(
        &self,
        value: Value,
    ) -> Result<crate::encoding::UrlEncodingMode, RuntimeError> {
        let id = match value.tag() {
            ValueTag::Obj => value.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::Bsl(format!(
                    "Ожидалось значение перечисления СпособКодированияСтроки, получен {}",
                    ops::type_name(&self.heap, value)
                )))
            }
        };
        match self.heap.get(id)? {
            HeapObject::EnumValue {
                enum_name,
                value_name,
            } if enum_name.to_lowercase() == "способкодированиястроки" => {
                match value_name.to_lowercase().as_str() {
                    "кодировкаurl" => Ok(crate::encoding::UrlEncodingMode::Standard),
                    "urlвкодировкеurl" => Ok(crate::encoding::UrlEncodingMode::InUrl),
                    _ => Err(RuntimeError::Bsl(format!(
                        "Недопустимое значение перечисления СпособКодированияСтроки: {value_name}"
                    ))),
                }
            }
            _ => Err(RuntimeError::Bsl(format!(
                "Ожидалось значение перечисления СпособКодированияСтроки, получен {}",
                ops::type_name(&self.heap, value)
            ))),
        }
    }

    fn builtin_url_encode(
        &mut self,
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
        if args[0].tag() != ValueTag::Str {
            return Err(RuntimeError::Bsl(format!(
                "Первый аргумент КодироватьСтроку должен быть строкой, получен {}",
                ops::type_name(&self.heap, args[0])
            )));
        }
        let mode = self.parse_url_encoding_mode(args[1])?;
        let source = ops::decode_string(&self.heap, args[0])?;
        let encoded = crate::encoding::url_encode(&source, mode);
        Ok(self.alloc_string(&encoded))
    }

    fn builtin_url_decode(
        &mut self,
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
        let _mode = self.parse_url_encoding_mode(args[1])?;
        let decoded = match args[0].tag() {
            ValueTag::Str => {
                let source = ops::decode_string(&self.heap, args[0])?;
                crate::encoding::url_decode(&source)
            }
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => String::new(),
            _ => {
                return Err(RuntimeError::Bsl(format!(
                    "Первый аргумент РаскодироватьСтроку должен быть строкой, получен {}",
                    ops::type_name(&self.heap, args[0])
                )))
            }
        };
        Ok(self.alloc_string(&decoded))
    }

    fn builtin_path_kind(
        &mut self,
        name: &str,
        args: &[Value],
        directory: bool,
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
        if args[0].tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, args[0]),
            });
        }
        let raw = ops::decode_string(&self.heap, args[0])?;
        Ok(Value::bool(if directory {
            filesystem::is_directory_path(&raw)
        } else {
            filesystem::is_file_path(&raw)
        }))
    }

    fn value_is_filled(&self, value: Value) -> Result<bool, RuntimeError> {
        match value.tag() {
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null | ValueTag::EmptyDate => {
                Ok(false)
            }
            ValueTag::Bool => Ok(true),
            ValueTag::Int => Ok(value.as_int().unwrap_or(0) != 0),
            ValueTag::Decimal => {
                let decimal = ops::decimal_from_value(&self.heap, value)?;
                Ok(!decimal.is_zero())
            }
            ValueTag::Str => {
                let text = ops::decode_string(&self.heap, value)?;
                Ok(!text.trim().is_empty())
            }
            ValueTag::Date => {
                let ticks = value.as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
                Ok(!crate::datetime::is_year_one_date_ticks(ticks))
            }
            ValueTag::Ref => Ok(true),
            ValueTag::Obj => {
                let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match self.heap.get(id)? {
                    HeapObject::Array(items) | HeapObject::FixedArray(items) => {
                        Ok(!items.is_empty())
                    }
                    HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
                        Ok(!fields.is_empty())
                    }
                    HeapObject::Map(state) => Ok(!state.entries.is_empty()),
                    HeapObject::FixedMap(entries) => Ok(!entries.is_empty()),
                    HeapObject::ValueList(state) => Ok(!state.items.is_empty()),
                    HeapObject::ValueTable(state) => Ok(!state.rows.is_empty()),
                    HeapObject::ValueTree(state) => Ok(!state.rows.is_empty()),
                    _ => Ok(true),
                }
            }
        }
    }

    fn builtin_connect_component(
        &mut self,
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
        Ok(Value::undefined())
    }

    fn parse_optional_string_arg(
        &self,
        value: Option<Value>,
    ) -> Result<Option<String>, RuntimeError> {
        match value {
            None => Ok(None),
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null
                ) =>
            {
                Ok(None)
            }
            Some(value) if value.tag() == ValueTag::Str => {
                Ok(Some(ops::decode_string(&self.heap, value)?))
            }
            Some(value) => Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    pub(crate) fn parse_optional_text_encoding(
        &self,
        value: Option<Value>,
    ) -> Result<Option<TextEncoding>, RuntimeError> {
        let Some(value) = value else {
            return Ok(None);
        };
        match value.tag() {
            ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null => Ok(None),
            ValueTag::Str => {
                let raw = ops::decode_string(&self.heap, value)?;
                let normalized = raw.trim().to_lowercase();
                let encoding = match normalized.as_str() {
                    "utf-8" | "utf8" => TextEncoding::Utf8,
                    "utf8nobom" | "utf-8nobom" | "utf_8nobom" => TextEncoding::Utf8NoBom,
                    "ansi" | "windows-1251" | "windows1251" | "cp1251" => TextEncoding::Ansi,
                    _ => {
                        return Err(RuntimeError::Bsl(format!(
                            "Неизвестная кодировка текста: {raw}"
                        )))
                    }
                };
                Ok(Some(encoding))
            }
            ValueTag::Obj => {
                let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                let parsed = match self.heap.get(id)? {
                    HeapObject::EnumValue {
                        enum_name,
                        value_name,
                    } if enum_name.eq_ignore_ascii_case("КодировкаТекста") => {
                        match value_name.to_lowercase().as_str() {
                            "ansi" => Some(TextEncoding::Ansi),
                            "utf8nobom" => Some(TextEncoding::Utf8NoBom),
                            "utf8" => Some(TextEncoding::Utf8),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                match parsed {
                    Some(encoding) => Ok(Some(encoding)),
                    None => Err(RuntimeError::TypeMismatch {
                        expected: "КодировкаТекста или Строка",
                        actual: ops::type_name(&self.heap, value),
                    }),
                }
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "КодировкаТекста или Строка",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    fn parse_optional_bool_arg(
        &self,
        value: Option<Value>,
        default: bool,
    ) -> Result<bool, RuntimeError> {
        match value {
            None => Ok(default),
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null
                ) =>
            {
                Ok(default)
            }
            Some(value) => self.to_bool(value),
        }
    }

    fn writer_target_from_arg(&self, value: Value) -> Result<TextWriterTarget, RuntimeError> {
        match value.tag() {
            ValueTag::Str => {
                let raw = ops::decode_string(&self.heap, value)?;
                let path = filesystem::sanitize_path(&raw);
                if path.is_empty() {
                    return Err(RuntimeError::Bsl(
                        "Недостаточно фактических параметров: не указан путь файла".to_string(),
                    ));
                }
                Ok(TextWriterTarget::File(path))
            }
            ValueTag::Obj => {
                let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match self.heap.get(id)? {
                    HeapObject::MemoryStream(state) => {
                        Ok(TextWriterTarget::Stream(state.clone()))
                    }
                    _ => Err(RuntimeError::TypeMismatch {
                        expected: "Строка или ПотокВПамяти",
                        actual: ops::type_name(&self.heap, value),
                    }),
                }
            }
            ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null => Err(RuntimeError::Bsl(
                "Недостаточно фактических параметров: не указан путь файла".to_string(),
            )),
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Строка или ПотокВПамяти",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    fn parse_text_writer_args(&self, args: &[Value]) -> Result<WriterOpenParams, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::Bsl(
                "Недостаточно фактических параметров: не указан путь файла".to_string(),
            ));
        }
        if args.len() > 5 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 5 аргументов",
                actual: args.len().to_string(),
            });
        }
        let target = self.writer_target_from_arg(args[0])?;
        let parsed_encoding = self.parse_optional_text_encoding(args.get(1).copied())?;
        let line_delimiter = self
            .parse_optional_string_arg(args.get(2).copied())?
            .unwrap_or_else(|| "\n".to_string());
        match target {
            TextWriterTarget::File(path) => {
                let append = self.parse_optional_bool_arg(args.get(3).copied(), false)?;
                let eol_replacement = self
                    .parse_optional_string_arg(args.get(4).copied())?
                    .unwrap_or_else(|| "\r\n".to_string());
                let encoding = parsed_encoding.unwrap_or(TextEncoding::Utf8);
                let write_bom = encoding == TextEncoding::Utf8 && !append;
                Ok(WriterOpenParams {
                    target: TextWriterTarget::File(path),
                    encoding,
                    line_delimiter,
                    eol_replacement,
                    append,
                    write_bom,
                })
            }
            TextWriterTarget::Stream(stream) => {
                let eol_replacement = self
                    .parse_optional_string_arg(args.get(3).copied())?
                    .unwrap_or_else(|| "\r\n".to_string());
                let write_bom = self.parse_optional_bool_arg(args.get(4).copied(), false)?;
                let encoding = parsed_encoding.unwrap_or(TextEncoding::Utf8NoBom);
                let write_bom = write_bom && encoding != TextEncoding::Ansi;
                Ok(WriterOpenParams {
                    target: TextWriterTarget::Stream(stream),
                    encoding,
                    line_delimiter,
                    eol_replacement,
                    append: false,
                    write_bom,
                })
            }
        }
    }

    fn open_text_writer_target(
        &mut self,
        owner: ObjId,
        params: &WriterOpenParams,
    ) -> Result<(), RuntimeError> {
        let file_for_state: Option<crate::heap::SharedFileHandle>;
        let lock_owner = match &params.target {
            TextWriterTarget::File(path) => {
                self.file_locks.acquire(
                    &self.heap,
                    path,
                    owner,
                    filesystem::FileLockKind::Writer,
                )?;
                let initial_bytes: &[u8] = if params.write_bom {
                    &filesystem::UTF8_BOM
                } else {
                    &[]
                };
                let file = match filesystem::open_text_file_for_writer(
                    path,
                    params.append,
                    initial_bytes,
                ) {
                    Ok(file) => file,
                    Err(error) => {
                        self.file_locks.release_owner(owner);
                        return Err(error);
                    }
                };
                file_for_state = Some(crate::heap::SharedFileHandle::new(file));
                Some(owner)
            }
            TextWriterTarget::Stream(_) => {
                file_for_state = None;
                None
            }
        };
        match self.heap.get_mut(owner)? {
            HeapObject::TextWriter(state) => {
                state.target = Some(params.target.clone());
                state.file = file_for_state;
                state.closed = false;
                state.encoding = params.encoding;
                state.line_delimiter = params.line_delimiter.clone();
                state.eol_replacement = params.eol_replacement.clone();
                state.bom_pending = matches!(&params.target, TextWriterTarget::Stream(_))
                    && params.write_bom;
                state.lock_owner = lock_owner;
                Ok(())
            }
            _ => Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЗаписьТекста".to_string(),
            )),
        }
    }

    fn reader_source_from_arg(&self, value: Value) -> Result<TextReaderSource, RuntimeError> {
        match value.tag() {
            ValueTag::Str => {
                let raw = ops::decode_string(&self.heap, value)?;
                Ok(TextReaderSource::File(filesystem::sanitize_path(&raw)))
            }
            ValueTag::Obj => {
                let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                let stream = match self.heap.get(id)? {
                    HeapObject::MemoryStream(state) => Some(state.clone()),
                    _ => None,
                };
                match stream {
                    Some(state) => Ok(TextReaderSource::Stream(state)),
                    None => Err(RuntimeError::TypeMismatch {
                        expected: "Строка или ПотокВПамяти",
                        actual: ops::type_name(&self.heap, value),
                    }),
                }
            }
            ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null => Err(RuntimeError::Bsl(
                "Недостаточно фактических параметров: не указан путь файла".to_string(),
            )),
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Строка или ПотокВПамяти",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }

    fn parse_text_reader_args(&self, args: &[Value]) -> Result<ReaderOpenParams, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::Bsl(
                "Недостаточно фактических параметров: не указан путь файла".to_string(),
            ));
        }
        if args.len() > 5 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 1 до 5 аргументов",
                actual: args.len().to_string(),
            });
        }
        let source = self.reader_source_from_arg(args[0])?;
        let encoding = self.parse_optional_text_encoding(args.get(1).copied())?;
        let line_text = self.parse_optional_string_arg(args.get(2).copied())?;
        let eol_text = self.parse_optional_string_arg(args.get(3).copied())?;
        let exclusive = match args.get(4).copied() {
            None => true,
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null
                ) =>
            {
                true
            }
            Some(value) => self.to_bool(value)?,
        };
        let line_delimiter_explicit = line_text.is_some();
        let eol_delimiter_explicit = eol_text.is_some();
        let line_delimiter = line_text
            .map(|text| crate::encode_utf16(&text))
            .unwrap_or_else(|| vec![10]);
        let eol_delimiter = eol_text
            .map(|text| crate::encode_utf16(&text))
            .unwrap_or_else(|| vec![13, 10]);
        Ok(ReaderOpenParams {
            source,
            encoding,
            line_delimiter,
            line_delimiter_explicit,
            eol_delimiter,
            eol_delimiter_explicit,
            exclusive,
        })
    }

    fn open_text_reader_source(
        &mut self,
        owner: ObjId,
        source: &TextReaderSource,
        exclusive: bool,
    ) -> Result<Option<ObjId>, RuntimeError> {
        match source {
            TextReaderSource::File(path) => {
                if path.is_empty() {
                    return Err(RuntimeError::Bsl("Не указан путь файла".to_string()));
                }
                std::fs::File::open(filesystem::os_path(path)).map_err(|error| {
                    RuntimeError::Bsl(format!("Ошибка чтения файла '{path}': {error}"))
                })?;
                self.file_locks.acquire(
                    &self.heap,
                    path,
                    owner,
                    filesystem::FileLockKind::Reader { exclusive },
                )?;
                Ok(Some(owner))
            }
            TextReaderSource::Stream(_) => Ok(None),
        }
    }

    fn new_text_writer_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        let id = self.heap.alloc(HeapObject::TextWriter(TextWriterState {
            target: None,
            file: None,
            closed: true,
            encoding: TextEncoding::Utf8NoBom,
            line_delimiter: "\n".to_string(),
            eol_replacement: "\r\n".to_string(),
            bom_pending: false,
            lock_owner: None,
        }));
        if args.is_empty() {
            return Ok(Value::obj(id));
        }
        let params = self.parse_text_writer_args(args)?;
        self.open_text_writer_target(id, &params)?;
        Ok(Value::obj(id))
    }

    fn new_text_reader_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            let id = self.heap.alloc(HeapObject::TextReader(TextReaderState {
                source: None,
                encoding: None,
                line_delimiter: vec![10],
                eol_delimiter: vec![13, 10],
                eol_delimiter_explicit: false,
                analyze_default_line_feed: true,
                closed: true,
                lock_owner: None,
                content: None,
                cursor: 0,
            }));
            return Ok(Value::obj(id));
        }
        let params = self.parse_text_reader_args(args)?;
        let analyze_default_line_feed = !params.line_delimiter_explicit;
        let id = self.heap.alloc(HeapObject::TextReader(TextReaderState {
            source: None,
            encoding: None,
            line_delimiter: vec![10],
            eol_delimiter: vec![13, 10],
            eol_delimiter_explicit: false,
            analyze_default_line_feed,
            closed: true,
            lock_owner: None,
            content: None,
            cursor: 0,
        }));
        let lock_owner = self.open_text_reader_source(id, &params.source, params.exclusive)?;
        match self.heap.get_mut(id)? {
            HeapObject::TextReader(state) => {
                state.source = Some(params.source);
                state.encoding = params.encoding;
                state.line_delimiter = params.line_delimiter;
                state.eol_delimiter = params.eol_delimiter;
                state.eol_delimiter_explicit = params.eol_delimiter_explicit;
                state.closed = false;
                state.lock_owner = lock_owner;
                state.content = None;
                state.cursor = 0;
            }
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался объект ЧтениеТекста".to_string(),
                ))
            }
        }
        Ok(Value::obj(id))
    }

    fn new_system_info_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if !args.is_empty() {
            return Err(RuntimeError::Bsl(
                "Слишком много фактических параметров для конструктора СистемнаяИнформация"
                    .to_string(),
            ));
        }
        let os_name = match std::env::consts::OS {
            "windows" => "Windows",
            "linux" => "Linux",
            other => other,
        };
        let version = self.alloc_string(os_name);
        let disks = self.alloc_array(Vec::new());
        let id = self.heap.alloc(HeapObject::Structure(vec![
            ("ВерсияОС".to_string(), version),
            ("ИменаЛогическихДисков".to_string(), disks),
        ]));
        Ok(Value::obj(id))
    }

    pub fn make_ref_cell(&mut self, value: Value) -> ObjId {
        self.heap.alloc(HeapObject::Ref(RefTarget::Cell(value)))
    }

    pub fn make_ref_member(&mut self, object: Value, name: &str) -> ObjId {
        self.heap.alloc(HeapObject::Ref(RefTarget::Member {
            object,
            name: name.to_string(),
        }))
    }

    pub fn make_ref_index(&mut self, object: Value, index: Value) -> ObjId {
        self.heap.alloc(HeapObject::Ref(RefTarget::Index { object, index }))
    }

    pub fn ref_get(&mut self, reference: Value) -> Result<Value, RuntimeError> {
        if reference.tag() != ValueTag::Ref {
            return Err(RuntimeError::TypeMismatch {
                expected: "Ссылка",
                actual: ops::type_name(&self.heap, reference),
            });
        }
        let id = reference.heap_obj().ok_or(RuntimeError::InvalidHandle)?;
        let target = match self.heap.get(id)? {
            HeapObject::Ref(target) => target.clone(),
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Значение не является ссылкой".to_string(),
                ))
            }
        };
        match target {
            RefTarget::Cell(value) => Ok(value),
            RefTarget::Member { object, name } => match object.tag() {
                ValueTag::Obj => {
                    let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                    match classify_object(&self.heap, object_id)? {
                        ObjectKind::Structure => {
                            collections::structure_get_field(&self.heap, object_id, &name)?
                                .ok_or_else(|| RuntimeError::UnknownMember(name.clone()))
                        }
                        ObjectKind::FixedStructure => {
                            collections::fixed_structure_get_field(
                                &self.heap,
                                object_id,
                                &name,
                            )?
                            .ok_or_else(|| RuntimeError::UnknownMember(name.clone()))
                        }
                        ObjectKind::ValueList => collections::value_list_get_property(
                            &self.heap,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::ValueListItem => {
                            collections::value_list_item_get_property(
                                &self.heap,
                                object_id,
                                &name,
                            )?
                            .ok_or_else(|| RuntimeError::UnknownMember(name.clone()))
                        }
                        ObjectKind::TypeDescription => {
                            collections::type_description_get_property(
                                &self.heap,
                                object_id,
                                &name,
                            )?
                            .ok_or_else(|| RuntimeError::UnknownMember(name.clone()))
                        }
                        ObjectKind::NumberQualifiers => {
                            collections::number_qualifiers_get_property(
                                self,
                                object_id,
                                &name,
                            )?
                            .ok_or_else(|| RuntimeError::UnknownMember(name.clone()))
                        }
                        ObjectKind::StringQualifiers => {
                            collections::string_qualifiers_get_property(
                                &self.heap,
                                object_id,
                                &name,
                            )?
                            .ok_or_else(|| RuntimeError::UnknownMember(name.clone()))
                        }
                        ObjectKind::DateQualifiers => {
                            collections::date_qualifiers_get_property(
                                &self.heap,
                                object_id,
                                &name,
                            )?
                            .ok_or_else(|| RuntimeError::UnknownMember(name.clone()))
                        }
                        ObjectKind::ValueTable => table::table_get_property(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::TableColumns => table::table_columns_get_property(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::TableColumn => table::table_column_get_property(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::TableRow => table::table_row_get_property(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::TableIndices => table::table_indices_member_get(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::TableIndex => table::table_index_member_get(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::ValueTree => tree::tree_get_property(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::TreeColumns => tree::tree_columns_get_property(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::TreeColumn => tree::tree_column_get_property(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::TreeRow => tree::tree_row_get_property(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::TreeRows => tree::tree_rows_member_get(
                            self,
                            object_id,
                            &name,
                        )?
                        .ok_or_else(|| RuntimeError::UnknownMember(name.clone())),
                        ObjectKind::Host(_) => Err(RuntimeError::Unsupported(
                            "Чтение свойства внешнего объекта по ссылке не поддерживается"
                                .to_string(),
                        )),
                        ObjectKind::EnumType
                        | ObjectKind::EnumValue
                        | ObjectKind::Reflector
                        | ObjectKind::TextWriter
                        | ObjectKind::TextReader
                        | ObjectKind::TextDocument
                        | ObjectKind::MemoryStream
                        | ObjectKind::BinaryData
                        | ObjectKind::DataWriter
                        | ObjectKind::File
                        | ObjectKind::RegexPattern
                        | ObjectKind::RegexMatchCollection
                        | ObjectKind::RegexMatch
                        | ObjectKind::RegexGroupCollection
                        | ObjectKind::RegexGroup
                        | ObjectKind::HttpConnection
                        | ObjectKind::HttpRequest
                        | ObjectKind::HttpResponse
                        | ObjectKind::ErrorInfo => self.member_get(object, &name),
                        ObjectKind::Array
                        | ObjectKind::FixedArray
                        | ObjectKind::Map
                        | ObjectKind::FixedMap
                        | ObjectKind::JsonReader
                        | ObjectKind::JsonWriter
                        | ObjectKind::Other => {
                            Err(RuntimeError::UnknownMember(name.clone()))
                        }
                    }
                }
                _ => Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, object),
                }),
            },
            RefTarget::Index { object, index } => match object.tag() {
                ValueTag::Obj => {
                    let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                    match classify_object(&self.heap, object_id)? {
                        ObjectKind::Array | ObjectKind::FixedArray => {
                            collections::array_index_get(&self.heap, object_id, index)
                        }
                        ObjectKind::Structure => {
                            let key = ops::decode_string(&self.heap, index)?;
                            Ok(
                                collections::structure_get_field(&self.heap, object_id, &key)?
                                    .unwrap_or(Value::undefined()),
                            )
                        }
                        ObjectKind::FixedStructure => {
                            let key = ops::decode_string(&self.heap, index)?;
                            Ok(collections::fixed_structure_get_field(
                                &self.heap,
                                object_id,
                                &key,
                            )?
                            .unwrap_or(Value::undefined()))
                        }
                        ObjectKind::Map => {
                            Ok(collections::map_find(&self.heap, object_id, index)?
                                .unwrap_or(Value::undefined()))
                        }
                        ObjectKind::FixedMap => {
                            collections::fixed_map_index_get(&self.heap, object_id, index)
                        }
                        ObjectKind::ValueList => {
                            collections::value_list_index_get(&self.heap, object_id, index)
                        }
                        ObjectKind::ValueTable => {
                            table::table_index_get(self, object_id, index)
                        }
                        ObjectKind::TableColumns => {
                            table::table_columns_index_get(self, object_id, index)
                        }
                        ObjectKind::TableRow => {
                            table::table_row_index_get(self, object_id, index)
                        }
                        ObjectKind::TableIndices => {
                            table::table_indices_index_get(self, object_id, index)
                        }
                        ObjectKind::TableIndex => {
                            table::table_index_index_get(self, object_id, index)
                        }
                        ObjectKind::TreeColumns => {
                            tree::tree_columns_index_get(self, object_id, index)
                        }
                        ObjectKind::TreeRow => {
                            tree::tree_row_index_get(self, object_id, index)
                        }
                        ObjectKind::TreeRows => {
                            tree::tree_rows_index_get(self, object_id, index)
                        }
                        ObjectKind::RegexMatchCollection => {
                            crate::regex::match_collection_index_get(self, object_id, index)
                        }
                        ObjectKind::RegexGroupCollection => {
                            crate::regex::group_collection_index_get(self, object_id, index)
                        }
                        ObjectKind::RegexPattern
                        | ObjectKind::RegexMatch
                        | ObjectKind::RegexGroup
                        | ObjectKind::HttpConnection
                        | ObjectKind::HttpRequest
                        | ObjectKind::HttpResponse
                        | ObjectKind::ValueTree
                        | ObjectKind::TreeColumn
                        | ObjectKind::ValueListItem
                        | ObjectKind::TableColumn
                        | ObjectKind::TypeDescription
                        | ObjectKind::NumberQualifiers
                        | ObjectKind::StringQualifiers
                        | ObjectKind::DateQualifiers
                        | ObjectKind::EnumType
                        | ObjectKind::EnumValue
                        | ObjectKind::Reflector
                        | ObjectKind::TextWriter
                        | ObjectKind::TextReader
                        | ObjectKind::TextDocument
                        | ObjectKind::MemoryStream
                        | ObjectKind::BinaryData
                        | ObjectKind::DataWriter
                        | ObjectKind::File
                        | ObjectKind::JsonReader
                        | ObjectKind::JsonWriter
                        | ObjectKind::ErrorInfo
                        | ObjectKind::Host(_)
                        | ObjectKind::Other => {
                            Err(RuntimeError::TypeMismatch {
                                expected: "Массив, Структура или Соответствие",
                                actual: ops::type_name(&self.heap, object),
                            })
                        }
                    }
                }
                ValueTag::Str => Err(RuntimeError::Unsupported(
                    "Чтение элемента строки по ссылке не поддерживается".to_string(),
                )),
                _ => Err(RuntimeError::TypeMismatch {
                    expected: "Массив или Строка",
                    actual: ops::type_name(&self.heap, object),
                }),
            },
        }
    }

    pub fn ref_set(&mut self, reference: Value, value: Value) -> Result<(), RuntimeError> {
        if reference.tag() != ValueTag::Ref {
            return Err(RuntimeError::TypeMismatch {
                expected: "Ссылка",
                actual: ops::type_name(&self.heap, reference),
            });
        }
        let id = reference.heap_obj().ok_or(RuntimeError::InvalidHandle)?;
        let target = match self.heap.get(id)? {
            HeapObject::Ref(target) => target.clone(),
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Значение не является ссылкой".to_string(),
                ))
            }
        };
        match target {
            RefTarget::Cell(_) => match self.heap.get_mut(id)? {
                HeapObject::Ref(target) => {
                    *target = RefTarget::Cell(value);
                    Ok(())
                }
                _ => Err(RuntimeError::InvalidOperand(
                    "Значение не является ссылкой".to_string(),
                )),
            },
            RefTarget::Member { object, name } => self.member_set(object, &name, value),
            RefTarget::Index { object, index } => self.index_set(object, index, value),
        }
    }

    pub fn make_bound_method(&mut self, receiver: Value, name: &str) -> Value {
        let id = self.heap.alloc(HeapObject::BoundMethod {
            receiver,
            name: name.to_string(),
        });
        Value::obj(id)
    }

    pub fn new_object(&mut self, type_name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        let args = self.deref_args(args)?;
        match type_name.to_lowercase().as_str() {
            "массив" | "array" => self.new_array_object(&args),
            "фиксированныймассив" | "fixedarray" => self.new_fixed_array_object(&args),
            "структура" | "structure" => {
                let fields = self.structure_fields_from_args(&args, false)?;
                let id = self.heap.alloc(HeapObject::Structure(fields));
                Ok(Value::obj(id))
            }
            "фиксированнаяструктура" | "fixedstructure" => {
                let fields = self.structure_fields_from_args(&args, true)?;
                let id = self.heap.alloc(HeapObject::FixedStructure(fields));
                Ok(Value::obj(id))
            }
            "соответствие" | "map" => self.new_map_object(&args),
            "фиксированноесоответствие" | "fixedmap" => self.new_fixed_map_object(&args),
            "уникальныйидентификатор" | "uuid" => self.new_uuid_object(&args),
            "чтениеjson" | "jsonreader" => Ok(crate::json::new_reader(self)),
            "записьjson" | "jsonwriter" => crate::json::new_writer(self, &args),
            "списокзначений" | "valuelist" => {
                collections::new_value_list_object(self, &args)
            }
            "элементсписказначений" | "valuelistelement" | "valuelistitem" => {
                collections::new_value_list_item_object(self, &args)
            }
            "описаниетипов" | "typedescription" => {
                collections::new_type_description(self, &args)
            }
            "квалификаторычисла" | "numberqualifiers" => {
                collections::new_number_qualifiers(self, &args)
            }
            "квалификаторыстроки" | "stringqualifiers" => {
                collections::new_string_qualifiers(self, &args)
            }
            "квалификаторыдаты" | "datequalifiers" => {
                collections::new_date_qualifiers(self, &args)
            }
            "записьxml" | "xmlwriter" => {
                let id = self.heap.alloc(HeapObject::XmlWriter);
                Ok(Value::obj(id))
            }
            "рефлектор" | "reflector" => {
                let id = self.heap.alloc(HeapObject::Reflector);
                Ok(Value::obj(id))
            }
            "записьтекста" | "textwriter" => self.new_text_writer_object(&args),
            "чтениетекста" | "textreader" => self.new_text_reader_object(&args),
            "текстовыйдокумент" | "textdocument" => {
                crate::text_document::new_text_document(self, &args)
            }
            "потоквпамяти" | "memorystream" => crate::streams::new_memory_stream(self, &args),
            "двоичныеданные" | "binarydata" => crate::streams::new_binary_data(self, &args),
            "записьданных" | "datawriter" => crate::streams::new_data_writer(self, &args),
            "таблицазначений" | "valuetable" => Ok(table::new_value_table(self)),
            "деревозначений" | "valuetree" => Ok(tree::new_value_tree(self)),
            "файл" | "file" => self.new_file_object(&args),
            "системнаяинформация" | "systeminfo" => self.new_system_info_object(&args),
            "информацияобошибке" | "errorinfo" => self.new_error_info_object(&args),
            "регулярноевыражение" | "regex" => crate::regex::new_pattern_object(self, &args),
            "httpсоединение" | "httpconnection" => {
                crate::http::new_connection_object(self, &args)
            }
            "httpзапрос" | "httprequest" => crate::http::new_request_object(self, &args),
            _ => Err(RuntimeError::UnknownType(type_name.to_string())),
        }
    }

    fn new_error_info_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.len() > 3 {
            return Err(RuntimeError::Bsl(
                "Слишком много фактических параметров для конструктора ИнформацияОбОшибке"
                    .to_string(),
            ));
        }
        let description = match args.first().copied() {
            None => String::new(),
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                ) =>
            {
                String::new()
            }
            Some(value) if value.tag() == ValueTag::Str => {
                ops::decode_string(&self.heap, value)?
            }
            Some(value) => {
                return Err(constructor_type_error(
                    &self.heap,
                    "ИнформацияОбОшибке",
                    value,
                ))
            }
        };
        if let Some(stack) = args.get(1).copied() {
            let valid_stack = match stack.tag() {
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => true,
                ValueTag::Obj => match stack.as_obj().map(|id| self.heap.get(id)) {
                    Some(Ok(HeapObject::Array(_)))
                    | Some(Ok(HeapObject::FixedArray(_))) => true,
                    _ => false,
                },
                _ => false,
            };
            if !valid_stack {
                return Err(constructor_type_error(
                    &self.heap,
                    "ИнформацияОбОшибке",
                    stack,
                ));
            }
        }
        let cause = match args.get(2).copied() {
            None => None,
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                ) =>
            {
                None
            }
            Some(value) if error_info::is_error_info(&self.heap, value) => Some(value),
            Some(value) => {
                return Err(constructor_type_error(
                    &self.heap,
                    "ИнформацияОбОшибке",
                    value,
                ))
            }
        };
        let state = ErrorInfoState {
            description: crate::encode_utf16(&description),
            cause,
            location: None,
        };
        Ok(self.alloc_error_info_state(state))
    }

    fn new_file_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::Bsl(
                "Недостаточно фактических параметров: не указан путь файла".to_string(),
            ));
        }
        if args.len() > 1 {
            return Err(RuntimeError::Bsl(
                "Слишком много фактических параметров для конструктора Файл".to_string(),
            ));
        }
        let arg = args[0];
        if arg.tag() != ValueTag::Str {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, arg),
            });
        }
        let raw_source = ops::decode_string(&self.heap, arg)?;
        let source = filesystem::sanitize_path(&raw_source);
        let id = self.heap.alloc(HeapObject::File(FileState { source }));
        Ok(Value::obj(id))
    }

    fn structure_fields_from_args(
        &self,
        args: &[Value],
        fixed: bool,
    ) -> Result<Vec<(String, Value)>, RuntimeError> {
        if args.is_empty() {
            if fixed {
                return Err(missing_constructor_error("ФиксированнаяСтруктура"));
            }
            return Ok(Vec::new());
        }
        let first = args[0];
        let label = if fixed {
            "ФиксированнойСтруктуры"
        } else {
            "Структуры"
        };
        match first.tag() {
            ValueTag::Str => {
                let text = ops::decode_string(&self.heap, first)?;
                let keys = collections::parse_structure_keys(&text)?;
                let provided = &args[1..];
                let mut fields = Vec::new();
                for (position, key) in keys.into_iter().enumerate() {
                    let value = provided
                        .get(position)
                        .copied()
                        .unwrap_or(Value::undefined());
                    let value = if value.tag() == ValueTag::Omitted {
                        Value::undefined()
                    } else {
                        value
                    };
                    collections::insert_structure_field(&mut fields, &key, value)?;
                }
                Ok(fields)
            }
            ValueTag::Obj => {
                let id = first.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                let snapshot = match self.heap.get(id)? {
                    HeapObject::Structure(fields) if fixed => Some(fields.clone()),
                    HeapObject::FixedStructure(fields) if !fixed => Some(fields.clone()),
                    _ => None,
                };
                match snapshot {
                    Some(fields) => Ok(fields),
                    None => Err(constructor_type_error(&self.heap, label, first)),
                }
            }
            _ => Err(constructor_type_error(&self.heap, label, first)),
        }
    }

    fn new_array_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Ok(self.alloc_array(Vec::new()));
        }
        if args.len() == 1 {
            if let Some(items) = self.array_snapshot(args[0])? {
                return Ok(self.alloc_array(items));
            }
            let dimension = array_dimension(args[0], &self.heap, 0)?;
            if dimension > MAX_ARRAY_ELEMENTS {
                return Err(invalid_array_dimension(0));
            }
            let mut items = Vec::new();
            items
                .try_reserve_exact(dimension)
                .map_err(|_| invalid_array_dimension(0))?;
            items.resize(dimension, Value::undefined());
            return Ok(self.alloc_array(items));
        }
        if args.len() > MAX_ARRAY_DIMENSIONS {
            return Err(invalid_array_dimension(MAX_ARRAY_DIMENSIONS));
        }
        let mut dimensions = Vec::with_capacity(args.len());
        for (index, arg) in args.iter().enumerate() {
            dimensions.push(array_dimension(*arg, &self.heap, index)?);
        }
        let mut total_elements = 0usize;
        let mut level_elements = 1usize;
        for (index, dimension) in dimensions.iter().copied().enumerate() {
            level_elements = level_elements
                .checked_mul(dimension)
                .ok_or_else(|| invalid_array_dimension(index))?;
            total_elements = total_elements
                .checked_add(level_elements)
                .ok_or_else(|| invalid_array_dimension(index))?;
            if total_elements > MAX_ARRAY_ELEMENTS {
                return Err(invalid_array_dimension(index));
            }
        }
        self.alloc_array_dimensions(&dimensions)
    }

    fn new_fixed_array_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(missing_constructor_error("ФиксированныйМассив"));
        }
        if args.len() > 1 {
            return Err(RuntimeError::Bsl(
                "Недопустимое количество аргументов конструктора ФиксированногоМассива"
                    .to_string(),
            ));
        }
        let items = match self.array_snapshot(args[0])? {
            Some(items) => items,
            None => {
                return Err(constructor_type_error(
                    &self.heap,
                    "ФиксированногоМассива",
                    args[0],
                ))
            }
        };
        let id = self.heap.alloc(HeapObject::FixedArray(items));
        Ok(Value::obj(id))
    }

    fn new_map_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Ok(self.alloc_map());
        }
        if args.len() > 1 {
            return Err(RuntimeError::Bsl(
                "Недопустимое количество аргументов конструктора Соответствия".to_string(),
            ));
        }
        let entries = match self.map_snapshot(args[0])? {
            Some(entries) => entries,
            None => {
                return Err(constructor_type_error(
                    &self.heap,
                    "Соответствия",
                    args[0],
                ))
            }
        };
        let state = collections::build_map_state(&self.heap, entries)?;
        let id = self.heap.alloc(HeapObject::Map(state));
        Ok(Value::obj(id))
    }

    fn new_fixed_map_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(missing_constructor_error("ФиксированноеСоответствие"));
        }
        if args.len() > 1 {
            return Err(RuntimeError::Bsl(
                "Недопустимое количество аргументов конструктора ФиксированногоСоответствия"
                    .to_string(),
            ));
        }
        let entries = match self.map_snapshot(args[0])? {
            Some(entries) => entries,
            None => {
                return Err(constructor_type_error(
                    &self.heap,
                    "ФиксированногоСоответствия",
                    args[0],
                ))
            }
        };
        let id = self.heap.alloc(HeapObject::FixedMap(entries));
        Ok(Value::obj(id))
    }

    fn array_snapshot(&self, value: Value) -> Result<Option<Vec<Value>>, RuntimeError> {
        if value.tag() != ValueTag::Obj {
            return Ok(None);
        }
        let Some(id) = value.as_obj() else {
            return Ok(None);
        };
        match self.heap.get(id)? {
            HeapObject::Array(items) | HeapObject::FixedArray(items) => {
                Ok(Some(items.clone()))
            }
            _ => Ok(None),
        }
    }

    fn map_snapshot(&self, value: Value) -> Result<Option<Vec<(Value, Value)>>, RuntimeError> {
        if value.tag() != ValueTag::Obj {
            return Ok(None);
        }
        let Some(id) = value.as_obj() else {
            return Ok(None);
        };
        match self.heap.get(id)? {
            HeapObject::Map(state) => Ok(Some(state.entries.clone())),
            HeapObject::FixedMap(entries) => Ok(Some(entries.clone())),
            _ => Ok(None),
        }
    }

    fn alloc_array_dimensions(&mut self, dimensions: &[usize]) -> Result<Value, RuntimeError> {
        let items = if dimensions.len() == 1 {
            let mut items = Vec::new();
            items
                .try_reserve_exact(dimensions[0])
                .map_err(|_| invalid_array_dimension(0))?;
            items.resize(dimensions[0], Value::undefined());
            items
        } else {
            let mut items = Vec::new();
            items
                .try_reserve_exact(dimensions[0])
                .map_err(|_| invalid_array_dimension(0))?;
            for _ in 0..dimensions[0] {
                items.push(self.alloc_array_dimensions(&dimensions[1..])?);
            }
            items
        };
        Ok(self.alloc_array(items))
    }

    pub fn alloc_iterator(&mut self, collection: Value) -> Result<Value, RuntimeError> {
        let items = match collection.tag() {
            ValueTag::Obj => {
                let object_id = collection.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match self.heap.get(object_id)? {
                    HeapObject::Array(items) | HeapObject::FixedArray(items) => items.clone(),
                    HeapObject::ValueList(state) => state.items.clone(),
                    HeapObject::ValueTable(_) => table::table_row_iterator_items(self, object_id)?,
                    HeapObject::TableIndices(state) => {
                        let table_id = state.table;
                        table::table_index_items(self, table_id)?
                    }
                    HeapObject::TableIndex(state) => {
                        let names = state.columns.clone();
                        names
                            .into_iter()
                            .map(|name| self.alloc_string(&name))
                            .collect()
                    }
                    HeapObject::TreeRows(_) => tree::tree_rows_items(self, object_id)?,
                    HeapObject::RegexMatchCollection(_) => {
                        crate::regex::match_collection_items(self, object_id)?
                    }
                    HeapObject::RegexGroupCollection(_) => {
                        crate::regex::group_collection_items(self, object_id)?
                    }
                    HeapObject::Decimal(_)
                    | HeapObject::String(_)
                    | HeapObject::Structure(_)
                    | HeapObject::FixedStructure(_)
                    | HeapObject::Map(_)
                    | HeapObject::FixedMap(_)
                    | HeapObject::Ref(_)
                    | HeapObject::BoundMethod { .. }
                    | HeapObject::Callable(_)
                    | HeapObject::Iterator(_)
                    | HeapObject::ModuleRef(_)
                    | HeapObject::Host { .. }
                    | HeapObject::Type { .. }
                    | HeapObject::Script { .. }
                    | HeapObject::Uuid { .. }
                    | HeapObject::JsonReader { .. }
                    | HeapObject::JsonWriter { .. }
                    | HeapObject::ValueListItem(_)
                    | HeapObject::TypeDescription(_)
                    | HeapObject::NumberQualifiers(_)
                    | HeapObject::StringQualifiers(_)
                    | HeapObject::DateQualifiers(_)
                    | HeapObject::TableColumns(_)
                    | HeapObject::TableColumn(_)
                    | HeapObject::TableRow(_)
                    | HeapObject::ValueTree(_)
                    | HeapObject::TreeColumns(_)
                    | HeapObject::TreeColumn(_)
                    | HeapObject::TreeRow(_)
                    | HeapObject::XmlWriter
                    | HeapObject::EnumType { .. }
                    | HeapObject::EnumValue { .. }
                    | HeapObject::Reflector
                    | HeapObject::TextWriter(_)
                    | HeapObject::TextReader(_)
                    | HeapObject::TextDocument(_)
                    | HeapObject::MemoryStream(_)
                    | HeapObject::BinaryData(_)
                    | HeapObject::DataWriter(_)
                    | HeapObject::File(_)
                    | HeapObject::RegexPattern(_)
                    | HeapObject::RegexMatch(_)
                    | HeapObject::RegexGroup(_)
                    | HeapObject::HttpConnection(_)
                    | HeapObject::HttpRequest(_)
                    | HeapObject::HttpResponse(_)
                    | HeapObject::ErrorInfo(_)
                    | HeapObject::ScriptInstance { .. } => {
                        return Err(RuntimeError::Unsupported(format!(
                            "Итератор не поддерживается для типа {}",
                            ops::type_name(&self.heap, collection)
                        )))
                    }
                }
            }
            _ => {
                return Err(RuntimeError::Unsupported(format!(
                    "Итератор не поддерживается для типа {}",
                    ops::type_name(&self.heap, collection)
                )))
            }
        };
        let id = self.heap.alloc(HeapObject::Iterator(IteratorState {
            items,
            index: 0,
        }));
        Ok(Value::obj(id))
    }

    pub fn iterator_next(&mut self, iterator: Value) -> Result<(Value, bool), RuntimeError> {
        let id = self.iterator_id(iterator)?;
        let state = match self.heap.get_mut(id)? {
            HeapObject::Iterator(state) => state,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Итератор",
                    actual: "Объект".to_string(),
                })
            }
        };
        if state.index >= state.items.len() {
            Ok((Value::undefined(), true))
        } else {
            let value = state.items[state.index];
            state.index += 1;
            Ok((value, false))
        }
    }

    pub fn iterator_close(&mut self, iterator: Value) -> Result<(), RuntimeError> {
        let id = self.iterator_id(iterator)?;
        let state = match self.heap.get_mut(id)? {
            HeapObject::Iterator(state) => state,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Итератор",
                    actual: "Объект".to_string(),
                })
            }
        };
        state.index = state.items.len();
        Ok(())
    }

    pub fn global_property(&self, name: &str) -> Result<Value, RuntimeError> {
        self.named_globals
            .get(&name.to_lowercase())
            .copied()
            .ok_or_else(|| RuntimeError::UnknownMember(name.to_string()))
    }

    pub fn is_reflector(&self, value: Value) -> bool {
        let Some(id) = value.as_obj() else {
            return false;
        };
        matches!(self.heap.get(id), Ok(HeapObject::Reflector))
    }

    fn iterator_id(&self, iterator: Value) -> Result<ObjId, RuntimeError> {
        if iterator.tag() != ValueTag::Obj {
            return Err(RuntimeError::TypeMismatch {
                expected: "Итератор",
                actual: ops::type_name(&self.heap, iterator),
            });
        }
        let id = iterator.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        match self.heap.get(id)? {
            HeapObject::Iterator(_) => Ok(id),
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Итератор",
                actual: ops::type_name(&self.heap, iterator),
            }),
        }
    }

    fn builtin_number(&mut self, value: Value) -> Result<Value, RuntimeError> {
        match value.tag() {
            ValueTag::Int | ValueTag::Decimal => Ok(value),
            ValueTag::Bool => Ok(Value::int(if value.as_bool().unwrap_or(false) {
                1
            } else {
                0
            })),
            ValueTag::Str => {
                let text = ops::decode_string(&self.heap, value)?;
                let parsed = ops::parse_number_text(text.trim())?;
                Ok(self.alloc_parsed_number(parsed))
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Число или Строка",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }
}

fn is_reflector_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "получитьтаблицуметодов" | "получитьтаблицусвойств"
    )
}

struct WriterOpenParams {
    target: TextWriterTarget,
    encoding: TextEncoding,
    line_delimiter: String,
    eol_replacement: String,
    append: bool,
    write_bom: bool,
}

struct ReaderOpenParams {
    source: TextReaderSource,
    encoding: Option<TextEncoding>,
    line_delimiter: Vec<u16>,
    line_delimiter_explicit: bool,
    eol_delimiter: Vec<u16>,
    eol_delimiter_explicit: bool,
    exclusive: bool,
}

fn text_writer_state(runtime: &Runtime, id: ObjId) -> Result<TextWriterState, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::TextWriter(state) => Ok(state.clone()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ЗаписьТекста".to_string(),
        )),
    }
}

fn is_text_writer_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "записать" | "write" | "записатьстроку" | "writeline" | "открыть" | "open"
            | "закрыть" | "close"
    )
}

fn translate_line_feeds<'a>(text: &'a str, replacement: &str) -> std::borrow::Cow<'a, str> {
    if replacement == "\n" || !text.contains('\n') {
        return std::borrow::Cow::Borrowed(text);
    }
    std::borrow::Cow::Owned(text.replace('\n', replacement))
}

fn call_text_writer_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    match name.to_lowercase().as_str() {
        "записать" | "write" | "записатьстроку" | "writeline" => {
            if args.is_empty() {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            }
            if args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "1 аргумент",
                    actual: args.len().to_string(),
                });
            }
            let snapshot = text_writer_state(runtime, id)?;
            if snapshot.closed {
                return Err(RuntimeError::Bsl("Файл не открыт".to_string()));
            }
            let Some(target) = snapshot.target else {
                return Err(RuntimeError::Bsl("Файл не открыт".to_string()));
            };
            let mut text = ops::value_to_string(&runtime.heap, args[0])?;
            if matches!(
                name.to_lowercase().as_str(),
                "записатьстроку" | "writeline"
            ) {
                text.push_str(&snapshot.line_delimiter);
            }
            let translated = translate_line_feeds(&text, &snapshot.eol_replacement);
            let bytes = filesystem::encode_text(&translated, snapshot.encoding);
            match target {
                TextWriterTarget::File(path) => {
                    let Some(handle) = &snapshot.file else {
                        return Err(RuntimeError::Bsl("Файл не открыт".to_string()));
                    };
                    let result = {
                        use std::io::Write;
                        handle.borrow_mut().write_all(&bytes)
                    };
                    result.map_err(|error| {
                        RuntimeError::Bsl(format!("Ошибка записи в файл '{path}': {error}"))
                    })?;
                }
                TextWriterTarget::Stream(stream) => {
                    if snapshot.bom_pending {
                        crate::streams::write_bytes(&stream, &filesystem::UTF8_BOM)?;
                        match runtime.heap.get_mut(id)? {
                            HeapObject::TextWriter(state) => {
                                state.bom_pending = false;
                            }
                            _ => {
                                return Err(RuntimeError::InvalidOperand(
                                    "Ожидался объект ЗаписьТекста".to_string(),
                                ))
                            }
                        }
                    }
                    crate::streams::write_bytes(&stream, &bytes)?;
                }
            }
            Ok(Value::undefined())
        }
        "открыть" | "open" => {
            let params = runtime.parse_text_writer_args(&args)?;
            let snapshot = text_writer_state(runtime, id)?;
            let old_lock_owner = snapshot.lock_owner;
            drop(snapshot);
            if let Some(owner) = old_lock_owner {
                runtime.file_locks.release_owner(owner);
            }
            match runtime.heap.get_mut(id)? {
                HeapObject::TextWriter(state) => {
                    state.target = None;
                    state.file = None;
                    state.closed = true;
                    state.bom_pending = false;
                    state.lock_owner = None;
                }
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался объект ЗаписьТекста".to_string(),
                    ))
                }
            }
            runtime.open_text_writer_target(id, &params)?;
            Ok(Value::undefined())
        }
        "закрыть" | "close" => {
            if !args.is_empty() {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 аргументов",
                    actual: args.len().to_string(),
                });
            }
            let snapshot = text_writer_state(runtime, id)?;
            let old_lock_owner = snapshot.lock_owner;
            drop(snapshot);
            if let Some(owner) = old_lock_owner {
                runtime.file_locks.release_owner(owner);
            }
            match runtime.heap.get_mut(id)? {
                HeapObject::TextWriter(state) => {
                    state.target = None;
                    state.file = None;
                    state.closed = true;
                    state.bom_pending = false;
                    state.lock_owner = None;
                }
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался объект ЗаписьТекста".to_string(),
                    ))
                }
            }
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn is_text_reader_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "прочитать" | "read" | "прочитатьстроку" | "readline" | "открыть" | "open"
            | "закрыть" | "close"
    )
}

fn replace_units(haystack: &[u16], needle: &[u16], replacement: &[u16]) -> Vec<u16> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return haystack.to_vec();
    }
    let mut result = Vec::with_capacity(haystack.len());
    let mut index = 0;
    while index < haystack.len() {
        if index + needle.len() <= haystack.len()
            && &haystack[index..index + needle.len()] == needle
        {
            result.extend_from_slice(replacement);
            index += needle.len();
        } else {
            result.push(haystack[index]);
            index += 1;
        }
    }
    result
}

fn find_units(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() || from > haystack.len() {
        return None;
    }
    let last = haystack.len() - needle.len();
    (from..=last).find(|&index| &haystack[index..index + needle.len()] == needle)
}

struct ReaderLoadMeta {
    source: TextReaderSource,
    encoding: Option<TextEncoding>,
    analyze_default_line_feed: bool,
    eol_delimiter: Vec<u16>,
    eol_delimiter_explicit: bool,
}

fn ensure_reader_content(runtime: &mut Runtime, id: ObjId) -> Result<(), RuntimeError> {
    let meta = {
        let state = match runtime.heap.get(id)? {
            HeapObject::TextReader(state) => state,
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался объект ЧтениеТекста".to_string(),
                ))
            }
        };
        if state.closed {
            return Err(RuntimeError::Bsl("Файл не открыт".to_string()));
        }
        if state.content.is_some() {
            return Ok(());
        }
        let Some(source) = state.source.clone() else {
            return Err(RuntimeError::Bsl("Файл не открыт".to_string()));
        };
        ReaderLoadMeta {
            source,
            encoding: state.encoding,
            analyze_default_line_feed: state.analyze_default_line_feed,
            eol_delimiter: state.eol_delimiter.clone(),
            eol_delimiter_explicit: state.eol_delimiter_explicit,
        }
    };
    let bytes = match meta.source {
        TextReaderSource::File(path) => {
            std::fs::read(filesystem::os_path(&path)).map_err(|error| {
                RuntimeError::Bsl(format!("Ошибка чтения файла '{path}': {error}"))
            })?
        }
        TextReaderSource::Stream(stream) => crate::streams::read_bytes(&stream, None)?,
    };
    let decoded = filesystem::decode_text(&bytes, meta.encoding);
    let mut units = crate::encode_utf16(&decoded);
    if meta.analyze_default_line_feed {
        units = replace_units(&units, &[13, 10], &[10]);
        for unit in &mut units {
            if *unit == 13 {
                *unit = 10;
            }
        }
    }
    if meta.eol_delimiter_explicit && !meta.eol_delimiter.is_empty() {
        units = replace_units(&units, &meta.eol_delimiter, &[10]);
    }
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.content = Some(units);
            state.cursor = 0;
        }
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    }
    Ok(())
}

fn reset_consumed_stream_reader(runtime: &mut Runtime, id: ObjId) -> Result<(), RuntimeError> {
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.content = None;
            state.cursor = 0;
            Ok(())
        }
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект ЧтениеТекста".to_string(),
        )),
    }
}

fn reader_read(
    runtime: &mut Runtime,
    id: ObjId,
    limit: Option<i64>,
) -> Result<Value, RuntimeError> {
    if let Some(limit) = limit {
        if limit < 0 {
            return Err(RuntimeError::Bsl(
                "Недопустимое количество символов для чтения".to_string(),
            ));
        }
    }
    ensure_reader_content(runtime, id)?;
    let (chunk, reset_stream) = {
        let state = match runtime.heap.get_mut(id)? {
            HeapObject::TextReader(state) => state,
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался объект ЧтениеТекста".to_string(),
                ))
            }
        };
        let is_stream = matches!(state.source, Some(TextReaderSource::Stream(_)));
        let content_len = state.content.as_ref().map_or(0, Vec::len);
        if state.cursor >= content_len {
            (None, is_stream)
        } else {
            let end = match limit {
                Some(limit) => state
                    .cursor
                    .saturating_add(usize::try_from(limit).unwrap_or(usize::MAX))
                    .min(content_len),
                None => content_len,
            };
            let chunk = state.content.as_ref().expect("reader content loaded")
                [state.cursor..end]
                .to_vec();
            state.cursor = end;
            (Some(chunk), is_stream && end >= content_len)
        }
    };
    if reset_stream {
        reset_consumed_stream_reader(runtime, id)?;
    }
    match chunk {
        Some(chunk) => Ok(runtime.alloc_string_utf16(chunk)),
        None => Ok(Value::undefined()),
    }
}

fn reader_read_line(runtime: &mut Runtime, id: ObjId) -> Result<Value, RuntimeError> {
    ensure_reader_content(runtime, id)?;
    let (chunk, reset_stream) = {
        let state = match runtime.heap.get_mut(id)? {
            HeapObject::TextReader(state) => state,
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался объект ЧтениеТекста".to_string(),
                ))
            }
        };
        let is_stream = matches!(state.source, Some(TextReaderSource::Stream(_)));
        let content_len = state.content.as_ref().map_or(0, Vec::len);
        if state.cursor >= content_len {
            (None, is_stream)
        } else {
            let cursor = state.cursor;
            let (chunk, next_cursor) = {
                let content = state.content.as_ref().expect("reader content loaded");
                if state.line_delimiter.is_empty() {
                    (content[cursor..].to_vec(), content_len)
                } else if let Some(position) =
                    find_units(content, &state.line_delimiter, cursor)
                {
                    (
                        content[cursor..position].to_vec(),
                        position + state.line_delimiter.len(),
                    )
                } else {
                    (content[cursor..].to_vec(), content_len)
                }
            };
            state.cursor = next_cursor;
            (Some(chunk), is_stream && next_cursor >= content_len)
        }
    };
    if reset_stream {
        reset_consumed_stream_reader(runtime, id)?;
    }
    match chunk {
        Some(chunk) => Ok(runtime.alloc_string_utf16(chunk)),
        None => Ok(Value::undefined()),
    }
}

fn open_text_reader(
    runtime: &mut Runtime,
    id: ObjId,
    args: &[Value],
) -> Result<(), RuntimeError> {
    let params = runtime.parse_text_reader_args(args)?;
    let old_owner = match runtime.heap.get(id)? {
        HeapObject::TextReader(state) => state.lock_owner,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    };
    if let Some(owner) = old_owner {
        runtime.file_locks.release_owner(owner);
    }
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.source = None;
            state.closed = true;
            state.lock_owner = None;
            state.content = None;
            state.cursor = 0;
        }
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    }
    let lock_owner = runtime.open_text_reader_source(id, &params.source, params.exclusive)?;
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.source = Some(params.source);
            state.encoding = params.encoding;
            state.line_delimiter = params.line_delimiter;
            state.eol_delimiter = params.eol_delimiter;
            state.eol_delimiter_explicit = params.eol_delimiter_explicit;
            state.closed = false;
            state.lock_owner = lock_owner;
            state.content = None;
            state.cursor = 0;
        }
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    }
    Ok(())
}

fn close_text_reader(runtime: &mut Runtime, id: ObjId) -> Result<(), RuntimeError> {
    let old_owner = match runtime.heap.get(id)? {
        HeapObject::TextReader(state) => state.lock_owner,
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    };
    if let Some(owner) = old_owner {
        runtime.file_locks.release_owner(owner);
    }
    match runtime.heap.get_mut(id)? {
        HeapObject::TextReader(state) => {
            state.source = None;
            state.closed = true;
            state.lock_owner = None;
            state.content = None;
            state.cursor = 0;
        }
        _ => {
            return Err(RuntimeError::InvalidOperand(
                "Ожидался объект ЧтениеТекста".to_string(),
            ))
        }
    }
    Ok(())
}

fn call_text_reader_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    match name.to_lowercase().as_str() {
        "прочитать" | "read" => {
            if args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "от 0 до 1 аргументов",
                    actual: args.len().to_string(),
                });
            }
            let limit = match args.first().copied() {
                None => None,
                Some(value)
                    if matches!(
                        value.tag(),
                        ValueTag::Omitted | ValueTag::Undefined | ValueTag::Null
                    ) =>
                {
                    None
                }
                Some(value) => Some(ops::index_to_i64(&runtime.heap, value)?),
            };
            reader_read(runtime, id, limit)
        }
        "прочитатьстроку" | "readline" => {
            if !args.is_empty() {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 аргументов",
                    actual: args.len().to_string(),
                });
            }
            reader_read_line(runtime, id)
        }
        "открыть" | "open" => {
            open_text_reader(runtime, id, &args)?;
            Ok(Value::undefined())
        }
        "закрыть" | "close" => {
            if !args.is_empty() {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 аргументов",
                    actual: args.len().to_string(),
                });
            }
            close_text_reader(runtime, id)?;
            Ok(Value::undefined())
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

fn is_file_method(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "существует"
            | "exists"
            | "размер"
            | "size"
            | "этофайл"
            | "isfile"
            | "этокаталог"
            | "isdir"
            | "получитьвремясоздания"
            | "getcreationtime"
            | "получитьвремяизменения"
            | "getlastwritetime"
    )
}

fn file_source(runtime: &Runtime, id: ObjId) -> Result<String, RuntimeError> {
    match runtime.heap.get(id)? {
        HeapObject::File(state) => Ok(state.source.clone()),
        _ => Err(RuntimeError::InvalidOperand(
            "Ожидался объект Файл".to_string(),
        )),
    }
}

fn file_member_get(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
) -> Result<Value, RuntimeError> {
    if is_file_method(name) {
        return Ok(runtime.make_bound_method(Value::obj(id), name));
    }
    let source = file_source(runtime, id)?;
    let parts = filesystem::path_parts(&source);
    let value = match name.to_lowercase().as_str() {
        "источник" => source,
        "полноеимя" => source.clone(),
        "путь" => parts.parent_trailing,
        "каталог" => parts.parent_plain,
        "имя" => parts.name,
        "имябезрасширения" => parts.stem,
        "расширение" => parts.extension,
        _ => return Err(RuntimeError::UnknownMember(name.to_string())),
    };
    Ok(runtime.alloc_string(&value))
}

fn call_file_method(
    runtime: &mut Runtime,
    id: ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = runtime.deref_args(args)?;
    if !args.is_empty() {
        return Err(RuntimeError::TypeMismatch {
            expected: "0 аргументов",
            actual: args.len().to_string(),
        });
    }
    let source = file_source(runtime, id)?;
    match name.to_lowercase().as_str() {
        "существует" | "exists" => Ok(Value::bool(filesystem::exists(&source))),
        "размер" | "size" => Ok(Value::int(filesystem::file_size(&source))),
        "этофайл" | "isfile" => {
            let metadata = filesystem::metadata_kind(&source)?;
            Ok(Value::bool(metadata.is_file()))
        }
        "этокаталог" | "isdir" => {
            let metadata = filesystem::metadata_kind(&source)?;
            Ok(Value::bool(metadata.is_dir()))
        }
        "получитьвремясоздания" | "getcreationtime" => {
            match filesystem::created_time(&source) {
                Some(ticks) => Ok(Value::date_ticks(ticks)),
                None => Ok(Value::undefined()),
            }
        }
        "получитьвремяизменения" | "getlastwritetime" => {
            match filesystem::modified_time(&source) {
                Some(ticks) => Ok(Value::date_ticks(ticks)),
                None => Ok(Value::undefined()),
            }
        }
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

#[derive(Clone, Copy)]
enum ObjectKind {
    Array,
    FixedArray,
    Structure,
    FixedStructure,
    Map,
    FixedMap,
    JsonReader,
    JsonWriter,
    ValueList,
    ValueListItem,
    ValueTable,
    TableColumns,
    TableColumn,
    TableRow,
    TableIndices,
    TableIndex,
    ValueTree,
    TreeColumns,
    TreeColumn,
    TreeRow,
    TreeRows,
    TypeDescription,
    NumberQualifiers,
    StringQualifiers,
    DateQualifiers,
    EnumType,
    EnumValue,
    Reflector,
    TextWriter,
    TextReader,
    TextDocument,
    MemoryStream,
    BinaryData,
    DataWriter,
    File,
    RegexPattern,
    RegexMatchCollection,
    RegexMatch,
    RegexGroupCollection,
    RegexGroup,
    HttpConnection,
    HttpRequest,
    HttpResponse,
    ErrorInfo,
    Host(HostId),
    Other,
}

fn classify_object(heap: &Heap, id: ObjId) -> Result<ObjectKind, RuntimeError> {
    Ok(match heap.get(id)? {
        HeapObject::Array(_) => ObjectKind::Array,
        HeapObject::FixedArray(_) => ObjectKind::FixedArray,
        HeapObject::Structure(_) => ObjectKind::Structure,
        HeapObject::FixedStructure(_) => ObjectKind::FixedStructure,
        HeapObject::Map(_) => ObjectKind::Map,
        HeapObject::FixedMap(_) => ObjectKind::FixedMap,
        HeapObject::JsonReader { .. } => ObjectKind::JsonReader,
        HeapObject::JsonWriter { .. } => ObjectKind::JsonWriter,
        HeapObject::ValueList(_) => ObjectKind::ValueList,
        HeapObject::ValueListItem(_) => ObjectKind::ValueListItem,
        HeapObject::ValueTable(_) => ObjectKind::ValueTable,
        HeapObject::TableColumns(_) => ObjectKind::TableColumns,
        HeapObject::TableColumn(_) => ObjectKind::TableColumn,
        HeapObject::TableRow(_) => ObjectKind::TableRow,
        HeapObject::TableIndices(_) => ObjectKind::TableIndices,
        HeapObject::TableIndex(_) => ObjectKind::TableIndex,
        HeapObject::ValueTree(_) => ObjectKind::ValueTree,
        HeapObject::TreeColumns(_) => ObjectKind::TreeColumns,
        HeapObject::TreeColumn(_) => ObjectKind::TreeColumn,
        HeapObject::TreeRow(_) => ObjectKind::TreeRow,
        HeapObject::TreeRows(_) => ObjectKind::TreeRows,
        HeapObject::TypeDescription(_) => ObjectKind::TypeDescription,
        HeapObject::NumberQualifiers(_) => ObjectKind::NumberQualifiers,
        HeapObject::StringQualifiers(_) => ObjectKind::StringQualifiers,
        HeapObject::DateQualifiers(_) => ObjectKind::DateQualifiers,
        HeapObject::EnumType { .. } => ObjectKind::EnumType,
        HeapObject::EnumValue { .. } => ObjectKind::EnumValue,
        HeapObject::Reflector => ObjectKind::Reflector,
        HeapObject::TextWriter(_) => ObjectKind::TextWriter,
        HeapObject::TextReader(_) => ObjectKind::TextReader,
        HeapObject::TextDocument(_) => ObjectKind::TextDocument,
        HeapObject::MemoryStream(_) => ObjectKind::MemoryStream,
        HeapObject::BinaryData(_) => ObjectKind::BinaryData,
        HeapObject::DataWriter(_) => ObjectKind::DataWriter,
        HeapObject::File(_) => ObjectKind::File,
        HeapObject::RegexPattern(_) => ObjectKind::RegexPattern,
        HeapObject::RegexMatchCollection(_) => ObjectKind::RegexMatchCollection,
        HeapObject::RegexMatch(_) => ObjectKind::RegexMatch,
        HeapObject::RegexGroupCollection(_) => ObjectKind::RegexGroupCollection,
        HeapObject::RegexGroup(_) => ObjectKind::RegexGroup,
        HeapObject::HttpConnection(_) => ObjectKind::HttpConnection,
        HeapObject::HttpRequest(_) => ObjectKind::HttpRequest,
        HeapObject::HttpResponse(_) => ObjectKind::HttpResponse,
        HeapObject::ErrorInfo(_) => ObjectKind::ErrorInfo,
        HeapObject::Host { id, .. } => ObjectKind::Host(*id),
        HeapObject::Decimal(_)
        | HeapObject::String(_)
        | HeapObject::Ref(_)
        | HeapObject::BoundMethod { .. }
        | HeapObject::Callable(_)
        | HeapObject::Iterator(_)
        | HeapObject::ModuleRef(_)
        | HeapObject::Type { .. }
        | HeapObject::Script { .. }
        | HeapObject::Uuid { .. }
        | HeapObject::XmlWriter
        | HeapObject::ScriptInstance { .. } => ObjectKind::Other,
    })
}

fn constructor_type_error(heap: &Heap, label: &str, value: Value) -> RuntimeError {
    RuntimeError::Bsl(format!(
        "Недопустимый тип параметра конструктора {label}: {}",
        ops::type_name(heap, value)
    ))
}

fn missing_constructor_error(type_name: &str) -> RuntimeError {
    RuntimeError::Bsl(format!("Конструктор не найден ({type_name})"))
}

fn single_builtin_arg(name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > 1 {
        return Err(RuntimeError::TypeMismatch {
            expected: "1 аргумент",
            actual: args.len().to_string(),
        });
    }
    Ok(args[0])
}

fn parse_date_function_text(text: &str) -> Result<Value, RuntimeError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Value::empty_date());
    }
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
        return Err(RuntimeError::Bsl(format!("Некорректная дата: {text}")));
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
    date_value_from_parts([year, month, day, hour, minute, second])
}

fn date_value_from_parts(parts: [i64; 6]) -> Result<Value, RuntimeError> {
    let [year, month, day, hour, minute, second] = parts;
    if parts.iter().all(|&part| part == 0) {
        return Ok(Value::empty_date());
    }
    if year == 0
        || !(1..=12).contains(&month)
        || day < 1
        || day > ops::days_in_month(year, month)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return Err(RuntimeError::Bsl(format!(
            "Некорректная дата: {year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
        )));
    }
    let days = ops::days_from_civil(year, month, day);
    let seconds = days
        .checked_mul(86_400)
        .and_then(|value| value.checked_add(hour * 3_600 + minute * 60 + second))
        .ok_or_else(|| RuntimeError::Bsl("Дата вне допустимого диапазона".to_string()))?;
    Ok(Value::date(seconds))
}

const MAX_ARRAY_DIMENSIONS: usize = 32;
const MAX_ARRAY_ELEMENTS: usize = 1_000_000;

fn invalid_array_dimension(index: usize) -> RuntimeError {
    RuntimeError::Bsl(format!("Неверное значение аргумента номер {}", index + 1))
}

fn array_dimension(value: Value, heap: &Heap, index: usize) -> Result<usize, RuntimeError> {
    let invalid = || invalid_array_dimension(index);
    match value.tag() {
        ValueTag::Int => {
            let number = value.as_int().unwrap_or(0);
            if number <= 0 {
                return Err(invalid());
            }
            usize::try_from(number).map_err(|_| invalid())
        }
        ValueTag::Decimal => {
            let decimal = ops::decimal_from_value(heap, value).map_err(|_| invalid())?;
            match decimal.to_i64_exact() {
                Some(number) if number > 0 => usize::try_from(number).map_err(|_| invalid()),
                _ => Err(invalid()),
            }
        }
        _ => Err(invalid()),
    }
}
