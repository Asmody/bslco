use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::decimal::Decimal;
use crate::error::RuntimeError;
use crate::error_info::ErrorInfoState;
use crate::value::{ObjId, Value};

pub type HostId = u32;

#[derive(Debug, Clone, PartialEq)]
pub enum CallableValue {
    ModuleMethod { module: u32, symbol: u32, name: String },
    ExportMethod { module: u32, export: u32, name: String },
    Builtin { id: u32, name: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum RefTarget {
    Cell(Value),
    Member { object: Value, name: String },
    Index { object: Value, index: Value },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct IteratorState {
    pub items: Vec<Value>,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValueListItemState {
    pub value: Value,
    pub presentation: Value,
    pub mark: bool,
    pub picture: Value,
    pub id: u64,
    pub owner: Option<ObjId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValueListState {
    pub items: Vec<Value>,
    pub next_id: u64,
    pub type_desc: Option<Value>,
    pub available_values: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberQualifiersState {
    pub digits: u32,
    pub fraction: u32,
    pub sign: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StringQualifiersState {
    pub length: u32,
    pub length_mode: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DateQualifiersState {
    pub mode: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8NoBom,
    Utf8,
    Ansi,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TextWriterTarget {
    File(String),
    Stream(MemoryStreamState),
}

/// Shared handle to an open text file. Clones keep the same underlying file.
#[derive(Debug, Clone)]
pub struct SharedFileHandle {
    inner: Rc<RefCell<std::fs::File>>,
}

impl SharedFileHandle {
    pub fn new(file: std::fs::File) -> Self {
        Self {
            inner: Rc::new(RefCell::new(file)),
        }
    }

    pub fn borrow_mut(&self) -> std::cell::RefMut<'_, std::fs::File> {
        self.inner.borrow_mut()
    }
}

impl PartialEq for SharedFileHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextWriterState {
    pub target: Option<TextWriterTarget>,
    pub file: Option<SharedFileHandle>,
    pub closed: bool,
    pub encoding: TextEncoding,
    pub line_delimiter: String,
    pub eol_replacement: String,
    pub bom_pending: bool,
    pub lock_owner: Option<ObjId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileState {
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryStreamInner {
    pub data: Vec<u8>,
    pub pos: usize,
    pub closed: bool,
}

#[derive(Debug, Clone)]
pub struct MemoryStreamState {
    pub inner: Rc<RefCell<MemoryStreamInner>>,
    pub writable: bool,
}

impl PartialEq for MemoryStreamState {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner) && self.writable == other.writable
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BinaryDataState {
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct DataWriterState {
    pub stream: MemoryStreamState,
    pub encoding: Option<String>,
}

impl PartialEq for DataWriterState {
    fn eq(&self, other: &Self) -> bool {
        self.stream == other.stream && self.encoding == other.encoding
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TextReaderSource {
    File(String),
    Stream(MemoryStreamState),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextReaderState {
    pub source: Option<TextReaderSource>,
    pub encoding: Option<TextEncoding>,
    pub line_delimiter: Vec<u16>,
    pub eol_delimiter: Vec<u16>,
    pub eol_delimiter_explicit: bool,
    pub analyze_default_line_feed: bool,
    pub closed: bool,
    pub lock_owner: Option<ObjId>,
    pub content: Option<Vec<u16>>,
    pub cursor: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextDocumentState {
    pub lines: Vec<Vec<u16>>,
    pub used_file_name: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeDescriptionState {
    pub types: Vec<String>,
    pub number_qualifiers: Value,
    pub string_qualifiers: Value,
    pub date_qualifiers: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IndexKey {
    Str(Vec<u16>),
    Int(i64),
    Bool(bool),
    Date(i64),
}

/// Mutable map storage: insertion-ordered entries plus a hash chain index.
///
/// Keys can be arbitrary BSL values (including heap strings/decimals), so the
/// hash is computed by the runtime with [`crate::collections::map_key_hash`];
/// equal hashes are resolved with `values_equal`.
#[derive(Debug, Clone)]
pub struct MapState {
    pub entries: Vec<(Value, Value)>,
    pub(crate) buckets: HashMap<u64, usize>,
    pub(crate) next: Vec<Option<usize>>,
    pub(crate) indexed: bool,
}

impl PartialEq for MapState {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl Default for MapState {
    fn default() -> Self {
        Self::new()
    }
}

impl MapState {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            buckets: HashMap::new(),
            next: Vec::new(),
            indexed: true,
        }
    }

    pub fn unindexed(entries: Vec<(Value, Value)>) -> Self {
        Self {
            entries,
            buckets: HashMap::new(),
            next: Vec::new(),
            indexed: false,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValueTableState {
    pub columns: Vec<Value>,
    pub rows: Vec<Value>,
    pub columns_collection: Option<Value>,
    pub indices_collection: Option<Value>,
    pub indices: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableColumnsState {
    pub table: ObjId,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableColumnState {
    pub name: String,
    pub type_desc: Value,
    pub width: i64,
    pub owner: Option<ObjId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableRowState {
    pub owner: ObjId,
    pub index: usize,
    pub cells: HashMap<ObjId, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegexPatternState {
    pub regex: crate::regex::Regex,
    pub ignore_case: bool,
    pub multiline: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegexMatchCollectionState {
    pub matches: Vec<crate::regex::RegexMatch>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegexMatchState {
    pub mat: crate::regex::RegexMatch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegexGroupCollectionState {
    pub groups: Vec<crate::regex::Capture>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegexGroupState {
    pub group: crate::regex::Capture,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HttpConnectionState {
    pub address: String,
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub password: Option<String>,
    pub proxy: Option<String>,
    pub timeout_seconds: Option<u64>,
    pub allow_redirects: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HttpRequestState {
    pub path: String,
    pub body: Option<Vec<u8>>,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HttpResponseState {
    pub status: i64,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValueTreeState {
    pub columns: Vec<Value>,
    pub rows: Vec<Value>,
    pub all_rows: Vec<Value>,
    pub columns_collection: Option<Value>,
    pub rows_collection: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeColumnsState {
    pub tree: ObjId,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeRowState {
    pub tree: ObjId,
    pub parent: Option<ObjId>,
    pub index: usize,
    pub values: Vec<Value>,
    pub children: Vec<Value>,
    pub rows_collection: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeRowsState {
    pub tree: ObjId,
    pub parent: Option<ObjId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableIndicesState {
    pub table: ObjId,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableIndexState {
    pub table: ObjId,
    pub columns: Vec<String>,
    pub map: Option<HashMap<IndexKey, Vec<Value>>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HeapObject {
    Decimal(Decimal),
    String(Vec<u16>),
    Array(Vec<Value>),
    FixedArray(Vec<Value>),
    Structure(Vec<(String, Value)>),
    FixedStructure(Vec<(String, Value)>),
    Map(MapState),
    FixedMap(Vec<(Value, Value)>),
    Ref(RefTarget),
    BoundMethod { receiver: Value, name: String },
    Callable(CallableValue),
    Iterator(IteratorState),
    ModuleRef(u32),
    Host { id: HostId, type_name: String },
    ErrorInfo(ErrorInfoState),
    Type { name: String },
    Script { source: String },
    Uuid { bytes: [u8; 16] },
    JsonReader { source: Vec<u16>, pos: usize, closed: bool },
    JsonWriter { text: Vec<u16>, closed: bool },
    ScriptInstance {
        module: u32,
        type_name: String,
        fields: Option<Vec<Value>>,
    },
    ValueList(ValueListState),
    ValueListItem(ValueListItemState),
    TypeDescription(TypeDescriptionState),
    NumberQualifiers(NumberQualifiersState),
    StringQualifiers(StringQualifiersState),
    DateQualifiers(DateQualifiersState),
    ValueTable(ValueTableState),
    TableColumns(TableColumnsState),
    TableColumn(TableColumnState),
    TableRow(TableRowState),
    TableIndices(TableIndicesState),
    TableIndex(TableIndexState),
    ValueTree(ValueTreeState),
    TreeColumns(TreeColumnsState),
    TreeColumn(TableColumnState),
    TreeRow(TreeRowState),
    TreeRows(TreeRowsState),
    XmlWriter,
    EnumType { name: String, values: Vec<String> },
    EnumValue { enum_name: String, value_name: String },
    Reflector,
    TextWriter(TextWriterState),
    TextReader(TextReaderState),
    TextDocument(TextDocumentState),
    File(FileState),
    MemoryStream(MemoryStreamState),
    BinaryData(BinaryDataState),
    DataWriter(DataWriterState),
    RegexPattern(RegexPatternState),
    RegexMatchCollection(RegexMatchCollectionState),
    RegexMatch(RegexMatchState),
    RegexGroupCollection(RegexGroupCollectionState),
    RegexGroup(RegexGroupState),
    HttpConnection(HttpConnectionState),
    HttpRequest(HttpRequestState),
    HttpResponse(HttpResponseState),
}

struct Slot {
    generation: u32,
    object: Option<HeapObject>,
    marked: bool,
}

/// Arena of heap objects with generation-checked handles and a mark-sweep
/// collector. Host objects are GC leaves; heap values they retain must be
/// reported through `HostObject::roots`.
pub struct Heap {
    slots: Vec<Slot>,
    free: Vec<u32>,
    gc_stress: bool,
    collections: u64,
    allocs_since_collect: u64,
}

impl Default for Heap {
    fn default() -> Self {
        Self::new()
    }
}

impl Heap {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            gc_stress: false,
            collections: 0,
            // Collect at the first safepoint of a fresh heap so arguments
            // living only in host/VM locals are rooted through initialization.
            allocs_since_collect: u64::MAX / 2,
        }
    }

    pub fn alloc(&mut self, object: HeapObject) -> ObjId {
        self.allocs_since_collect = self.allocs_since_collect.wrapping_add(1);
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            debug_assert!(slot.object.is_none());
            slot.generation = slot.generation.wrapping_add(1);
            slot.object = Some(object);
            slot.marked = false;
            return ObjId {
                index,
                generation: slot.generation,
            };
        }
        let index = self.slots.len() as u32;
        self.slots.push(Slot {
            generation: 0,
            object: Some(object),
            marked: false,
        });
        ObjId {
            index,
            generation: 0,
        }
    }

    pub fn get(&self, id: ObjId) -> Result<&HeapObject, RuntimeError> {
        let slot = self
            .slots
            .get(id.index as usize)
            .ok_or(RuntimeError::InvalidHandle)?;
        if slot.generation != id.generation {
            return Err(RuntimeError::InvalidHandle);
        }
        slot.object.as_ref().ok_or(RuntimeError::InvalidHandle)
    }

    pub fn get_mut(&mut self, id: ObjId) -> Result<&mut HeapObject, RuntimeError> {
        let slot = self
            .slots
            .get_mut(id.index as usize)
            .ok_or(RuntimeError::InvalidHandle)?;
        if slot.generation != id.generation {
            return Err(RuntimeError::InvalidHandle);
        }
        slot.object.as_mut().ok_or(RuntimeError::InvalidHandle)
    }

    /// Marks everything reachable from `roots`, sweeps unreachable entries,
    /// and returns how many objects were freed.
    pub fn collect(&mut self, roots: &[Value]) -> usize {
        self.collections = self.collections.wrapping_add(1);
        for slot in &mut self.slots {
            slot.marked = false;
        }
        let mut worklist: Vec<ObjId> = Vec::new();
        for value in roots {
            if let Some(id) = value.heap_obj() {
                self.mark(id, &mut worklist);
            }
        }
        while let Some(id) = worklist.pop() {
            let mut children = Vec::new();
            if let Ok(object) = self.get(id) {
                collect_children(object, &mut children);
            }
            for child in children {
                self.mark(child, &mut worklist);
            }
        }
        let mut freed = 0usize;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot.object.is_some() && !slot.marked {
                slot.object = None;
                slot.generation = slot.generation.wrapping_add(1);
                slot.marked = false;
                self.free.push(index as u32);
                freed += 1;
            } else {
                slot.marked = false;
            }
        }
        self.allocs_since_collect = 0;
        freed
    }

    /// Returns true when the next GC safepoint should run a collection.
    ///
    /// `BSLCO_GC_STRESS` keeps collecting on every safepoint; normal mode
    /// collects after a number of allocations proportional to the live heap,
    /// which amortizes marking/sweeping to O(1) per allocation.
    pub fn should_collect(&self) -> bool {
        if self.gc_stress {
            return true;
        }
        const MIN_GC_THRESHOLD: u64 = 1024;
        let live = self.slots.len().saturating_sub(self.free.len()) as u64;
        let threshold = live.max(MIN_GC_THRESHOLD);
        self.allocs_since_collect >= threshold
    }

    pub fn live_count(&self) -> usize {
        self.slots.iter().filter(|slot| slot.object.is_some()).count()
    }

    pub fn set_gc_stress(&mut self, enabled: bool) {
        self.gc_stress = enabled;
    }

    pub fn gc_stress(&self) -> bool {
        self.gc_stress
    }

    pub fn collections(&self) -> u64 {
        self.collections
    }

    fn mark(&mut self, id: ObjId, worklist: &mut Vec<ObjId>) {
        if let Some(slot) = self.slots.get_mut(id.index as usize) {
            if slot.generation == id.generation && slot.object.is_some() && !slot.marked {
                slot.marked = true;
                worklist.push(id);
            }
        }
    }
}

fn collect_children(object: &HeapObject, out: &mut Vec<ObjId>) {
    let mut push_value = |value: Value| {
        if let Some(id) = value.heap_obj() {
            out.push(id);
        }
    };
    match object {
        HeapObject::Array(items) => {
            for item in items {
                push_value(*item);
            }
        }
        HeapObject::FixedArray(items) => {
            for item in items {
                push_value(*item);
            }
        }
        HeapObject::Structure(fields) => {
            for (_, value) in fields {
                push_value(*value);
            }
        }
        HeapObject::FixedStructure(fields) => {
            for (_, value) in fields {
                push_value(*value);
            }
        }
        HeapObject::Map(state) => {
            for (key, value) in &state.entries {
                push_value(*key);
                push_value(*value);
            }
        }
        HeapObject::FixedMap(entries) => {
            for (key, value) in entries {
                push_value(*key);
                push_value(*value);
            }
        }
        HeapObject::Ref(target) => match target {
            RefTarget::Cell(value) => push_value(*value),
            RefTarget::Member { object, .. } => push_value(*object),
            RefTarget::Index { object, index } => {
                push_value(*object);
                push_value(*index);
            }
        },
        HeapObject::BoundMethod { receiver, .. } => push_value(*receiver),
        HeapObject::ErrorInfo(state) => {
            if let Some(cause) = state.cause {
                push_value(cause);
            }
        }
        HeapObject::Iterator(state) => {
            for item in &state.items {
                push_value(*item);
            }
        }
        HeapObject::ScriptInstance {
            fields: Some(fields),
            ..
        } => {
            for value in fields {
                push_value(*value);
            }
        }
        HeapObject::ValueList(state) => {
            for item in &state.items {
                push_value(*item);
            }
            if let Some(value) = state.type_desc {
                push_value(value);
            }
            if let Some(value) = state.available_values {
                push_value(value);
            }
        }
        HeapObject::ValueListItem(item) => {
            push_value(item.value);
            push_value(item.presentation);
            push_value(item.picture);
        }
        HeapObject::TypeDescription(state) => {
            push_value(state.number_qualifiers);
            push_value(state.string_qualifiers);
            push_value(state.date_qualifiers);
        }
        HeapObject::ValueTable(state) => {
            for column in &state.columns {
                push_value(*column);
            }
            for row in &state.rows {
                push_value(*row);
            }
            if let Some(value) = state.columns_collection {
                push_value(value);
            }
            if let Some(value) = state.indices_collection {
                push_value(value);
            }
            for index in &state.indices {
                push_value(*index);
            }
        }
        HeapObject::TableColumns(state) => push_value(Value::obj(state.table)),
        HeapObject::TableColumn(state) => {
            push_value(state.type_desc);
            if let Some(owner) = state.owner {
                push_value(Value::obj(owner));
            }
        }
        HeapObject::TableRow(state) => {
            push_value(Value::obj(state.owner));
            for value in state.cells.values() {
                push_value(*value);
            }
        }
        HeapObject::TableIndices(state) => push_value(Value::obj(state.table)),
        HeapObject::TableIndex(state) => {
            push_value(Value::obj(state.table));
            if let Some(map) = &state.map {
                for bucket in map.values() {
                    for row in bucket {
                        push_value(*row);
                    }
                }
            }
        }
        HeapObject::ValueTree(state) => {
            for column in &state.columns {
                push_value(*column);
            }
            for row in &state.rows {
                push_value(*row);
            }
            for row in &state.all_rows {
                push_value(*row);
            }
            if let Some(value) = state.columns_collection {
                push_value(value);
            }
            if let Some(value) = state.rows_collection {
                push_value(value);
            }
        }
        HeapObject::TreeColumns(state) => push_value(Value::obj(state.tree)),
        HeapObject::TreeColumn(state) => {
            push_value(state.type_desc);
            if let Some(owner) = state.owner {
                push_value(Value::obj(owner));
            }
        }
        HeapObject::TreeRow(state) => {
            push_value(Value::obj(state.tree));
            if let Some(parent) = state.parent {
                push_value(Value::obj(parent));
            }
            for value in &state.values {
                push_value(*value);
            }
            for child in &state.children {
                push_value(*child);
            }
            if let Some(value) = state.rows_collection {
                push_value(value);
            }
        }
        HeapObject::TreeRows(state) => {
            push_value(Value::obj(state.tree));
            if let Some(parent) = state.parent {
                push_value(Value::obj(parent));
            }
        }
        HeapObject::Decimal(_)
        | HeapObject::String(_)
        | HeapObject::Callable(_)
        | HeapObject::ModuleRef(_)
        | HeapObject::Host { .. }
        | HeapObject::Type { .. }
        | HeapObject::Script { .. }
        | HeapObject::Uuid { .. }
        | HeapObject::JsonReader { .. }
        | HeapObject::JsonWriter { .. }
        | HeapObject::NumberQualifiers(_)
        | HeapObject::StringQualifiers(_)
        | HeapObject::DateQualifiers(_)
        | HeapObject::XmlWriter
        | HeapObject::EnumType { .. }
        | HeapObject::EnumValue { .. }
        | HeapObject::Reflector
        | HeapObject::TextWriter(_)
        | HeapObject::TextReader(_)
        | HeapObject::TextDocument(_)
        | HeapObject::File(_)
        | HeapObject::MemoryStream(_)
        | HeapObject::BinaryData(_)
        | HeapObject::DataWriter(_)
        | HeapObject::RegexPattern(_)
        | HeapObject::RegexMatchCollection(_)
        | HeapObject::RegexMatch(_)
        | HeapObject::RegexGroupCollection(_)
        | HeapObject::RegexGroup(_)
        | HeapObject::HttpConnection(_)
        | HeapObject::HttpRequest(_)
        | HeapObject::HttpResponse(_)
        | HeapObject::ScriptInstance { fields: None, .. } => {}
    }
}
