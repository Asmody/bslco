use crate::collections;
use crate::error::RuntimeError;
use crate::error_info::{self, ErrorInfoState};
use crate::filesystem;
use crate::heap::{FileState, Heap, HeapObject, IteratorState, RefTarget};
use crate::ops;
use crate::table;
use crate::tree;
use crate::value::{ObjId, Value, ValueTag};

use super::Runtime;

impl Runtime {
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
        self.heap
            .alloc(HeapObject::Ref(RefTarget::Index { object, index }))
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
            HeapObject::Ref(RefTarget::Cell(value)) => return Ok(*value),
            HeapObject::Ref(target) => target.clone(),
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Значение не является ссылкой".to_string(),
                ))
            }
        };
        match target {
            RefTarget::Cell(value) => Ok(value),
            RefTarget::Member { object, name } => self.member_get(object, &name),
            RefTarget::Index { object, index } => self.index_get(object, index),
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
        if let HeapObject::Ref(RefTarget::Cell(slot)) = self.heap.get_mut(id)? {
            *slot = value;
            return Ok(());
        }
        let target = match self.heap.get(id)? {
            HeapObject::Ref(target) => target.clone(),
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Значение не является ссылкой".to_string(),
                ))
            }
        };
        match target {
            RefTarget::Cell(old_value) => {
                // Kept only for a concurrently replaced cell; the fast path
                // above handles ordinary cell writes.
                let _ = old_value;
                match self.heap.get_mut(id)? {
                    HeapObject::Ref(target) => {
                        *target = RefTarget::Cell(value);
                        Ok(())
                    }
                    _ => Err(RuntimeError::InvalidOperand(
                        "Значение не является ссылкой".to_string(),
                    )),
                }
            }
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
        match crate::ops::lower_name(type_name).as_str() {
            "массив" | "array" => self.new_array_object(&args),
            "фиксированныймассив" | "fixedarray" => {
                self.new_fixed_array_object(&args)
            }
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
            "фиксированноесоответствие" | "fixedmap" => {
                self.new_fixed_map_object(&args)
            }
            "уникальныйидентификатор" | "uuid" => {
                self.new_uuid_object(&args)
            }
            "чтениеjson" | "jsonreader" => Ok(crate::json::new_reader(self)),
            "записьjson" | "jsonwriter" => crate::json::new_writer(self, &args),
            "параметрызаписиjson" | "jsonwriteparams" => {
                crate::json::new_write_params(self, &args)
            }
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
            "квалификаторыдвоичныхданных" | "binaryqualifiers" => {
                collections::new_binary_qualifiers(self, &args)
            }
            "записьxml" | "xmlwriter" => crate::xml_stream::new_xml_writer(self, &args),
            "чтениеxml" | "xmlreader" => crate::xml_stream::new_xml_reader(self, &args),
            "параметрычтенияxml" | "xmlreaderparams" => {
                crate::xml_stream::new_read_params(self, &args)
            }
            "параметрызаписиxml" | "xmlwriterparams" => {
                crate::xml_stream::new_write_params(self, &args)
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
            "потоквпамяти" | "memorystream" => {
                crate::streams::new_memory_stream(self, &args)
            }
            "файловыйпоток" | "filestream" => {
                crate::streams::new_file_stream(self, &args)
            }
            "чтениеданных" | "datareader" => {
                crate::streams::new_data_reader(self, &args)
            }
            "хешированиеданных" | "hashingdata" => {
                crate::hashing::new_hashing_data(self, &args)
            }
            "двоичныеданные" | "binarydata" => {
                crate::streams::new_binary_data(self, &args)
            }
            "буфердвоичныхданных" | "binarybuffer" => {
                crate::binary_buffer::new_buffer(self, &args)
            }
            "генераторслучайныхчисел" | "randomnumbergenerator" | "randomgenerator" => {
                self.new_random_generator_object(&args)
            }
            "действие" | "action" => self.new_action_object(&args),
            "записьданных" | "datawriter" => {
                crate::streams::new_data_writer(self, &args)
            }
            "таблицазначений" | "valuetable" => Ok(table::new_value_table(self)),
            "деревозначений" | "valuetree" => Ok(tree::new_value_tree(self)),
            "файл" | "file" => self.new_file_object(&args),
            "системнаяинформация" | "systeminfo" => {
                crate::system_info::new_system_info_object(self, &args)
            }
            "информацияодиске" | "driveinfo" => {
                crate::drive_info::new_drive_info_object(self, &args)
            }
            "информацияобошибке" | "errorinfo" => {
                self.new_error_info_object(&args)
            }
            "регулярноевыражение" | "regex" => {
                crate::regex::new_pattern_object(self, &args)
            }
            "интернетпрокси" | "internetproxy" => {
                crate::http::new_proxy_object(self, &args)
            }
            "httpсоединение" | "httpconnection" => {
                crate::http::new_connection_object(self, &args)
            }
            "httpзапрос" | "httprequest" => crate::http::new_request_object(self, &args),
            _ => Err(RuntimeError::UnknownType(type_name.to_string())),
        }
    }

    fn new_random_generator_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.len() > 1 {
            return Err(RuntimeError::Bsl(
                "Слишком много фактических параметров для конструктора ГенераторСлучайныхЧисел"
                    .to_string(),
            ));
        }
        let seed_bytes: [u8; 16] = if let Some(arg) = args.first().copied() {
            match arg.tag() {
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => [0u8; 16],
                ValueTag::Int | ValueTag::Decimal => {
                    let decimal = ops::decimal_from_value(&self.heap, arg)?;
                    let (mantissa, scale) = decimal.normalized_parts();
                    let mut bytes = [0u8; 16];
                    bytes[..8].copy_from_slice(&(mantissa as u128 as u64).to_le_bytes());
                    bytes[8..].copy_from_slice(
                        &(((mantissa as u128) >> 64) as u64 ^ (scale as u64)).to_le_bytes(),
                    );
                    bytes
                }
                ValueTag::Str => {
                    let text = ops::decode_string(&self.heap, arg)?;
                    let mut bytes = [0u8; 16];
                    for (index, ch) in text.chars().take(16).enumerate() {
                        bytes[index] = ch as u8;
                    }
                    bytes
                }
                _ => {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Число",
                        actual: ops::type_name(&self.heap, arg),
                    })
                }
            }
        } else {
            [
                0x4f, 0x53, 0x2e, 0x52, 0x61, 0x6e, 0x64, 0x21, 0, 0, 0, 0, 0, 0, 0, 0,
            ]
        };
        let mut state = 0u64;
        for chunk in seed_bytes.chunks_exact(8) {
            let value = u64::from_le_bytes(chunk.try_into().unwrap_or([0u8; 8]));
            state = state.rotate_left(13) ^ value;
            state = state
                .wrapping_mul(0x9E3779B97F4A7C15)
                .wrapping_add(0xBF58476D1CE4E5B9);
        }
        // SplitMix64 finalizer to mix all seed bits.
        let mut z = state.wrapping_add(0x9E3779B97F4A7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^= z >> 31;
        if z == 0 {
            z = 0x9E3779B97F4A7C15;
        }
        let id = self.heap.alloc(HeapObject::RandomGenerator(Box::new(
            crate::heap::RandomGeneratorState { state: z },
        )));
        Ok(Value::obj(id))
    }

    fn new_action_object(&mut self, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.len() != 2 {
            return Err(RuntimeError::Bsl(
                "Конструктор Действие ожидает 2 аргумента".to_string(),
            ));
        }
        let receiver = args[0];
        if receiver.tag() != ValueTag::Obj {
            return Err(RuntimeError::TypeMismatch {
                expected: "Объект",
                actual: ops::type_name(&self.heap, receiver),
            });
        }
        let method_name = if args[1].tag() == ValueTag::Str {
            ops::decode_string(&self.heap, args[1])?
        } else {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, args[1]),
            });
        };
        if method_name.is_empty() {
            return Err(RuntimeError::Bsl(
                "Имя метода действия не должно быть пустым".to_string(),
            ));
        }
        let id = self
            .heap
            .alloc(HeapObject::Action(Box::new(crate::heap::ActionState {
                receiver,
                method_name,
            })));
        Ok(Value::obj(id))
    }

    pub(super) fn call_random_generator_method(
        &mut self,
        id: ObjId,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let lower = ops::lower_name(name);
        if !matches!(
            lower.as_str(),
            "случайноечисло" | "случайноечисел" | "randomnumber" | "nextrandom" | "random"
        ) {
            return Err(RuntimeError::UnknownMethod(name.to_string()));
        }
        let args = self.deref_args(args)?;
        let (min, max) = match args.as_slice() {
            [] => (0i64, 4_294_967_295i64),
            [min, max] => {
                let min = ops::index_to_i64(&self.heap, *min)?;
                let max = ops::index_to_i64(&self.heap, *max)?;
                (min, max)
            }
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 или 2 аргумента",
                    actual: args.len().to_string(),
                })
            }
        };
        if min < 0 || max > 4_294_967_295 || min > max {
            return Err(RuntimeError::Bsl(
                "Недопустимые границы диапазона случайного числа".to_string(),
            ));
        }
        let mut state = match self.heap.get(id)? {
            HeapObject::RandomGenerator(state) => state.state,
            _ => {
                return Err(RuntimeError::Bsl(
                    "Ожидался генератор случайных чисел".to_string(),
                ))
            }
        };
        // SplitMix64 generator.
        state = state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^= z >> 31;
        if let HeapObject::RandomGenerator(slot) = self.heap.get_mut(id)? {
            slot.state = state;
        }
        let span = (max - min + 1) as u64;
        let value = min + (z % span) as i64;
        Ok(Value::int(value))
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
            Some(value) if value.tag() == ValueTag::Str => ops::decode_string(&self.heap, value)?,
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
                    Some(Ok(HeapObject::Array(_))) | Some(Ok(HeapObject::FixedArray(_))) => true,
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
                "Недопустимое количество аргументов конструктора ФиксированногоМассива".to_string(),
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
            None => return Err(constructor_type_error(&self.heap, "Соответствия", args[0])),
        };
        let state = collections::build_map_state(&self.heap, entries)?;
        let id = self.heap.alloc(HeapObject::Map(Box::new(state)));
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
            HeapObject::Array(items) | HeapObject::FixedArray(items) => Ok(Some(items.clone())),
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
            HeapObject::Map(state) => Ok(Some(state.live_entries().cloned().collect())),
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
        if collection.tag() == ValueTag::Obj {
            let Some(object_id) = collection.as_obj() else {
                return Err(RuntimeError::InvalidHandle);
            };
            if let HeapObject::FixedArray(items) = self.heap.get(object_id)? {
                let length = items.len();
                let id = self.heap.alloc(HeapObject::Iterator(IteratorState {
                    items: Vec::new(),
                    index: 0,
                    source: Some(collection),
                    length,
                }));
                return Ok(Value::obj(id));
            }
        }
        let items = match collection.tag() {
            ValueTag::Obj => {
                let object_id = collection.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match self.heap.get(object_id)? {
                    HeapObject::Array(items) | HeapObject::FixedArray(items) => items.clone(),
                    HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
                        let fields = fields.clone();
                        let mut pairs = Vec::with_capacity(fields.len());
                        for (key, value) in fields {
                            let key_value = self.alloc_string(&key);
                            let id = self.heap.alloc(HeapObject::KeyValue(Box::new(
                                crate::heap::KeyValueState {
                                    key: key_value,
                                    value,
                                },
                            )));
                            pairs.push(Value::obj(id));
                        }
                        pairs
                    }
                    HeapObject::Map(map) => {
                        let entries: Vec<(Value, Value)> = map
                            .live_entries()
                            .map(|(key, value)| (*key, *value))
                            .collect();
                        let mut pairs = Vec::with_capacity(entries.len());
                        for (key, value) in entries {
                            let id = self.heap.alloc(HeapObject::KeyValue(Box::new(
                                crate::heap::KeyValueState { key, value },
                            )));
                            pairs.push(Value::obj(id));
                        }
                        pairs
                    }
                    HeapObject::FixedMap(entries) => {
                        let entries = entries.clone();
                        let mut pairs = Vec::with_capacity(entries.len());
                        for (key, value) in entries {
                            let id = self.heap.alloc(HeapObject::KeyValue(Box::new(
                                crate::heap::KeyValueState { key, value },
                            )));
                            pairs.push(Value::obj(id));
                        }
                        pairs
                    }
                    HeapObject::EnumType { name, values } => {
                        let name = name.clone();
                        let values = values.clone();
                        values
                            .into_iter()
                            .map(|value| self.alloc_enum_value(&name, &value))
                            .collect()
                    }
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
                    | HeapObject::Ref(_)
                    | HeapObject::BoundMethod { .. }
                    | HeapObject::Callable(_)
                    | HeapObject::Iterator(_)
                    | HeapObject::ModuleRef(_)
                    | HeapObject::Host { .. }
                    | HeapObject::Type { .. }
                    | HeapObject::Script { .. }
                    | HeapObject::Uuid { .. }
                    | HeapObject::KeyValue(_)
                    | HeapObject::RandomGenerator(_)
                    | HeapObject::Action(_)
                    | HeapObject::Process(_)
                    | HeapObject::ProcessStream(_)
                    | HeapObject::Console
                    | HeapObject::ConsoleStream(_)
                    | HeapObject::SystemInfo
                    | HeapObject::DriveInfo(_)
                    | HeapObject::JsonReader(_)
                    | HeapObject::JsonWriter(_)
                    | HeapObject::JsonWriteParams(_)
                    | HeapObject::ValueListItem(_)
                    | HeapObject::TypeDescription(_)
                    | HeapObject::NumberQualifiers(_)
                    | HeapObject::StringQualifiers(_)
                    | HeapObject::DateQualifiers(_)
                    | HeapObject::BinaryQualifiers(_)
                    | HeapObject::TableColumns(_)
                    | HeapObject::TableColumn(_)
                    | HeapObject::TableRow(_)
                    | HeapObject::ValueTree(_)
                    | HeapObject::TreeColumns(_)
                    | HeapObject::TreeColumn(_)
                    | HeapObject::TreeRow(_)
                    | HeapObject::XmlWriter(_)
                    | HeapObject::XmlReader(_)
                    | HeapObject::XmlContext { .. }
                    | HeapObject::EnumValue { .. }
                    | HeapObject::Reflector
                    | HeapObject::TextWriter(_)
                    | HeapObject::TextReader(_)
                    | HeapObject::TextDocument(_)
                    | HeapObject::MemoryStream(_)
                    | HeapObject::FileStream(_)
                    | HeapObject::FileStreams
                    | HeapObject::DataReader(_)
                    | HeapObject::HashingData(_)
                    | HeapObject::BinaryData(_)
                    | HeapObject::BinaryBuffer(_)
                    | HeapObject::DataWriter(_)
                    | HeapObject::File(_)
                    | HeapObject::RegexPattern(_)
                    | HeapObject::RegexMatch(_)
                    | HeapObject::RegexGroup(_)
                    | HeapObject::RegexSearchResult(_)
                    | HeapObject::RegexSearchGroup(_)
                    | HeapObject::HttpConnection(_)
                    | HeapObject::HttpRequest(_)
                    | HeapObject::HttpResponse(_)
                    | HeapObject::InternetProxy(_)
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
            source: None,
            length: 0,
        }));
        Ok(Value::obj(id))
    }

    pub fn iterator_next(&mut self, iterator: Value) -> Result<(Value, bool), RuntimeError> {
        let id = self.iterator_id(iterator)?;
        let (index, source, length) = match self.heap.get(id)? {
            HeapObject::Iterator(state) => (state.index, state.source, state.length),
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Итератор",
                    actual: "Объект".to_string(),
                })
            }
        };
        if let Some(source) = source {
            if index >= length {
                return Ok((Value::undefined(), true));
            }
            let source_id = source.as_obj().ok_or(RuntimeError::InvalidHandle)?;
            let value = match self.heap.get(source_id)? {
                HeapObject::FixedArray(items) => {
                    items.get(index).copied().unwrap_or(Value::undefined())
                }
                _ => return Ok((Value::undefined(), true)),
            };
            if let HeapObject::Iterator(state) = self.heap.get_mut(id)? {
                state.index = index + 1;
            }
            return Ok((value, false));
        }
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
        state.index = if state.source.is_some() {
            state.length
        } else {
            state.items.len()
        };
        Ok(())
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
