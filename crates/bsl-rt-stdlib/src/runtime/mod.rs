//! Runtime core: shared heap/host state, allocation helpers, standard globals,
//! and dispatch entry points for members, builtins, and object constructors.

mod arithmetic;
mod builtin_dispatch;
mod members;
mod objects;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::decimal::Decimal;
use crate::error::RuntimeError;
use crate::error_info::{ErrorInfoState, ErrorLocation};
use crate::filesystem;
use crate::heap::{CallableValue, Heap, HeapObject, HostId};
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
    fn set_member(&mut self, heap: &mut Heap, name: &str, value: Value)
        -> Result<(), RuntimeError>;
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
    named_globals: HashMap<String, Value>,
    pub(crate) script_presentations: HashMap<ObjId, String>,
    pub(crate) file_locks: filesystem::FileLocks,
    pub(crate) console_input_encoding: crate::heap::TextEncoding,
    pub(crate) console_output_encoding: crate::heap::TextEncoding,
    pub(crate) start_script_path: Option<String>,
    pub(crate) event_subscriptions: HashMap<(ObjId, String), Vec<Value>>,
    /// Interned `Type` objects keyed by canonical name; cached handles are GC
    /// roots returned by [`Runtime::type_cache_roots`].
    type_cache: HashMap<String, ObjId>,
    output: String,
    streaming_output: bool,
    command_line_args: Vec<String>,
    pub(crate) exit_code: Option<i32>,
    pub(crate) test_mode: bool,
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
            console_input_encoding: crate::heap::TextEncoding::Utf8NoBom,
            console_output_encoding: crate::heap::TextEncoding::Utf8NoBom,
            start_script_path: None,
            event_subscriptions: HashMap::new(),
            type_cache: HashMap::new(),
            output: String::new(),
            command_line_args: Vec::new(),
            exit_code: None,
            test_mode: false,
            streaming_output: false,
        }
    }

    /// Enables streaming `Сообщить`/`Консоль` output to stdout as it is
    /// produced. The buffer keeps a copy, so captured-output consumers are
    /// unaffected; callers that print the buffer themselves must skip it when
    /// streaming is on (see `ScriptRun::streamed`).
    pub fn set_streaming_output(&mut self, enabled: bool) {
        self.streaming_output = enabled;
    }

    pub fn streaming_output(&self) -> bool {
        self.streaming_output
    }

    /// Sets the command-line arguments exposed as `АргументыКоманднойСтроки`.
    pub fn set_command_line_args(&mut self, args: Vec<String>) {
        self.command_line_args = args;
        let args = self.command_line_args.clone();
        let values = args
            .iter()
            .map(|arg| self.alloc_string(arg))
            .collect::<Vec<_>>();
        let id = self.heap.alloc(HeapObject::FixedArray(values));
        self.set_named_global("АргументыКоманднойСтроки", Value::obj(id));
    }

    pub fn command_line_args(&self) -> &[String] {
        &self.command_line_args
    }

    pub fn set_test_mode(&mut self, enabled: bool) {
        self.test_mode = enabled;
    }

    pub fn set_start_script_path_string(&mut self, path: Option<String>) {
        self.start_script_path = path;
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }

    pub fn request_exit(&mut self, code: i32) {
        self.exit_code = Some(code);
    }

    /// Returns the output captured by `Сообщить` so far.
    pub fn output(&self) -> &str {
        &self.output
    }

    /// Appends text to the captured standard output buffer. When streaming
    /// is enabled the text is also flushed to stdout immediately, so
    /// interactive runs and timed-out runs keep their progress visible.
    pub fn write_output(&mut self, text: &str) {
        self.output.push_str(text);
        if self.streaming_output {
            use std::io::Write;
            let mut stdout = std::io::stdout();
            let _ = stdout.write_all(text.as_bytes());
            let _ = stdout.flush();
        }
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
            fields: fields.map(Box::new),
        });
        Value::obj(id)
    }

    pub fn alloc_map(&mut self) -> Value {
        let id = self.heap.alloc(HeapObject::Map(Box::default()));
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
        if let Some(id) = self.valid_cached_type(name) {
            return Value::obj(id);
        }
        let canonical = ops::canonical_type_name_ref(name);
        if let Some(id) = self.valid_cached_type(canonical.as_ref()) {
            return Value::obj(id);
        }
        let canonical = canonical.into_owned();
        let id = self.heap.alloc(HeapObject::Type {
            name: canonical.clone(),
        });
        self.type_cache.insert(canonical, id);
        Value::obj(id)
    }

    fn valid_cached_type(&mut self, key: &str) -> Option<ObjId> {
        let id = self.type_cache.get(key).copied()?;
        if matches!(self.heap.get(id), Ok(HeapObject::Type { .. })) {
            Some(id)
        } else {
            self.type_cache.remove(key);
            None
        }
    }

    /// GC roots for interned type objects.
    pub fn type_cache_roots(&self) -> Vec<Value> {
        self.type_cache.values().map(|id| Value::obj(*id)).collect()
    }

    pub fn type_of(&mut self, value: Value) -> Value {
        if let Some(label) = ops::type_name_static(&self.heap, value) {
            return self.new_type(label);
        }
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
            parameters: None,
        })
    }

    pub fn alloc_error_info_state(&mut self, state: ErrorInfoState) -> Value {
        let id = self.heap.alloc(HeapObject::ErrorInfo(Box::new(state)));
        Value::obj(id)
    }

    pub fn alloc_located_error_info(
        &mut self,
        description: &str,
        location: ErrorLocation,
    ) -> Value {
        self.alloc_error_info_state(ErrorInfoState {
            description: crate::encode_utf16(description),
            cause: None,
            location: Some(location),
            parameters: None,
        })
    }

    pub fn set_named_global(&mut self, name: &str, value: Value) {
        self.named_globals
            .insert(crate::ops::lower_name(name).into_owned(), value);
    }

    pub fn named_global(&self, name: &str) -> Option<Value> {
        let key = crate::ops::lower_name(name);
        self.named_globals.get(key.as_str()).copied()
    }

    pub fn remove_named_global(&mut self, name: &str) -> Option<Value> {
        let key = crate::ops::lower_name(name);
        self.named_globals.remove(key.as_str())
    }

    pub fn named_globals_snapshot(&self) -> Vec<(String, Value)> {
        let mut entries: Vec<(String, Value)> = self
            .named_globals
            .iter()
            .map(|(key, value)| (key.clone(), *value))
            .collect();
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        entries
    }

    pub fn named_global_roots(&self) -> Vec<Value> {
        self.named_globals.values().copied().collect()
    }

    pub fn event_roots(&self) -> Vec<Value> {
        crate::events::event_roots(self)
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

    fn install_enum_global(&mut self, name: &str, values: &[&str]) {
        let value = self.alloc_enum_type(name, values);
        self.set_named_global(name, value);
    }

    fn install_standard_enums(&mut self) {
        self.install_enum_global("НаправлениеСортировки", &["Возр", "Убыв"]);
        self.install_enum_global("ДопустимыйЗнак", &["Любой", "Неотрицательный"]);
        self.install_enum_global("ДопустимаяДлина", &["Переменная", "Фиксированная"]);
        self.install_enum_global(
            "СпособКодированияСтроки",
            &["КодировкаURL", "URLВКодировкеURL"],
        );
        self.install_enum_global(
            "ИспользованиеByteOrderMark",
            &["Использовать", "НеИспользовать"],
        );
        self.install_enum_global("ПростоПеречисление", &["Элемент1", "Элемент2"]);
        self.install_enum_global(
            "КодировкаТекста",
            &["ANSI", "OEM", "UTF8NoBOM", "UTF8", "UTF16"],
        );
        self.install_enum_global("ПорядокБайтов", &["LittleEndian", "BigEndian"]);
        self.install_enum_global("ПозицияВПотоке", &["Начало", "Конец", "Текущая"]);
        self.install_enum_global("ФорматДатыJSON", &["ISO", "JavaScript", "Microsoft"]);
        self.install_enum_global(
            "РасположениеПеременнойСреды",
            &["Процесс", "Пользователь", "Машина"],
        );
        self.install_enum_global(
            "СтатусСообщения",
            &[
                "БезСтатуса",
                "Обычное",
                "Информация",
                "Внимание",
                "Важное",
                "ОченьВажное",
            ],
        );
        self.install_enum_global(
            "ТипУзлаXML",
            &[
                "Атрибут",
                "Комментарий",
                "ИнструкцияОбработки",
                "НачалоЭлемента",
                "КонецЭлемента",
                "Текст",
                "СекцияCDATA",
                "СсылкаНаСущность",
                "ОбъявлениеXML",
                "ОпределениеТипаДокумента",
                "ПробельныеСимволы",
                "Ничего",
            ],
        );
        self.install_enum_global("ПробельныеСимволыXML", &["ПоУмолчанию", "Сохранять"]);
        self.install_enum_global("ТипПроверкиXML", &["НетПроверки", "СхемаXML"]);
        self.install_enum_global(
            "РежимОткрытияФайла",
            &["Открыть", "Создать", "ОткрытьИлиСоздать", "Обрезать"],
        );
        self.install_enum_global("ДоступКФайлу", &["Чтение", "Запись", "ЧтениеИЗапись"]);
        self.install_enum_global(
            "ХешФункция",
            &["MD5", "SHA1", "SHA256", "SHA384", "SHA512", "CRC32"],
        );
        self.install_enum_global(
            "ВариантЗаписиДатыJSON",
            &[
                "ЛокальнаяДата",
                "ЛокальнаяДатаСоСмещением",
                "УниверсальнаяДата",
            ],
        );
        self.install_enum_global("ПереносСтрокJSON", &["Авто", "Windows", "Unix", "Нет"]);
        self.install_enum_global(
            "ЭкранированиеСимволовJSON",
            &["Нет", "СимволыВнеASCII", "СимволыВнеBMP"],
        );
        self.install_enum_global(
            "ТипЗначенияJSON",
            &[
                "Null",
                "Комментарий",
                "ИмяСвойства",
                "КонецМассива",
                "КонецОбъекта",
                "НачалоМассива",
                "НачалоОбъекта",
                "Ничего",
                "Строка",
                "Число",
                "Булево",
            ],
        );
        self.install_enum_global(
            "ЦветКонсоли",
            &[
                "Черный",
                "ТемноСиний",
                "ТемноЗеленый",
                "ТемноБирюзовый",
                "ТемноКрасный",
                "ТемноМалиновый",
                "ТемноЖелтый",
                "Серый",
                "ТемноСерый",
                "Синий",
                "Зеленый",
                "Бирюзовый",
                "Красный",
                "Малиновый",
                "Желтый",
                "Белый",
            ],
        );
        self.install_enum_global(
            "ТипПлатформы",
            &["Windows_x86", "Windows_x86_64", "Linux_x86", "Linux_x86_64"],
        );
        self.install_enum_global(
            "СпециальнаяПапка",
            &[
                "МоиДокументы",
                "ДанныеПриложений",
                "ЛокальныйКаталогДанныхПриложений",
                "РабочийСтол",
                "КаталогРабочийСтол",
                "МояМузыка",
                "МоиРисунки",
                "Шаблоны",
                "МоиВидеозаписи",
                "ОбщиеШаблоны",
                "ПрофильПользователя",
                "ОбщийКаталогДанныхПриложений",
                "ОбщийКаталогДанныхПриложения",
            ],
        );
    }

    pub fn install_standard_globals(&mut self) {
        self.install_standard_enums();
        let direction_id = self.heap.alloc(HeapObject::Structure(vec![
            ("СНачала".to_string(), Value::int(0)),
            ("СКонца".to_string(), Value::int(1)),
        ]));
        let direction = Value::obj(direction_id);
        self.set_named_global("НаправлениеПоиска", direction);
        let date_parts_id = self.heap.alloc(HeapObject::Structure(vec![
            (
                "Дата".to_string(),
                Value::int(crate::datetime::DATE_PART_DATE),
            ),
            (
                "ДатаВремя".to_string(),
                Value::int(crate::datetime::DATE_PART_DATETIME),
            ),
            (
                "Время".to_string(),
                Value::int(crate::datetime::DATE_PART_TIME),
            ),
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
        let background_jobs = self.alloc_structure();
        self.set_named_global("ФоновыеЗадания", background_jobs);
        self.set_named_global("BackgroundJobs", background_jobs);
        let empty_args = self.heap.alloc(HeapObject::FixedArray(Vec::new()));
        self.set_named_global("АргументыКоманднойСтроки", Value::obj(empty_args));
        let file_streams = crate::streams::new_file_streams_object(self);
        self.set_named_global("ФайловыеПотоки", file_streams);
        let console_id = self.heap.alloc(HeapObject::Console);
        self.set_named_global("Консоль", Value::obj(console_id));
        self.set_named_global("Console", Value::obj(console_id));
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
}
