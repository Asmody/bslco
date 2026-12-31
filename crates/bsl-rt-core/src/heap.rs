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
    ModuleMethod {
        module: u32,
        symbol: u32,
        name: String,
    },
    ExportMethod {
        module: u32,
        export: u32,
        name: String,
    },
    Builtin {
        id: u32,
        name: String,
    },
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
    /// Immutable source collection referenced by the iterator (e.g. FixedArray).
    pub source: Option<Value>,
    /// Element count captured at iterator creation for `source` iterators.
    pub length: usize,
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

#[derive(Debug, Clone)]
pub struct ValueListState {
    pub items: Vec<Value>,
    pub next_id: u64,
    pub type_desc: Option<Value>,
    pub available_values: Option<Value>,
    /// Parsed immutable view of `type_desc`, invalidated when it changes.
    pub type_desc_cache: Option<Rc<TypeDescriptionData>>,
}

impl PartialEq for ValueListState {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
            && self.next_id == other.next_id
            && self.type_desc == other.type_desc
            && self.available_values == other.available_values
    }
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BinaryQualifiersState {
    pub length: u32,
    pub length_mode: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8NoBom,
    Utf8,
    Ansi,
    Oem,
    Utf16,
    Utf16Be,
    Utf32,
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
pub struct RandomGeneratorState {
    pub state: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionState {
    pub receiver: Value,
    pub method_name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyValueState {
    pub key: Value,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsonWriteParamsState {
    pub newline: u8,
    pub indent: String,
    pub double_quotes: bool,
    pub escape_mode: u8,
    pub escape_angle: bool,
    pub escape_line_sep: bool,
    pub escape_ampersand: bool,
    pub escape_single_quote: bool,
    pub escape_slash: bool,
}

impl Default for JsonWriteParamsState {
    fn default() -> Self {
        Self {
            newline: 0,
            indent: String::new(),
            double_quotes: true,
            escape_mode: 0,
            escape_angle: false,
            escape_line_sep: true,
            escape_ampersand: false,
            escape_single_quote: false,
            escape_slash: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum JsonWriteTargetState {
    None,
    Stream(MemoryStreamState),
    File(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JsonWriteFrameState {
    pub is_object: bool,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsonWriterState {
    pub text: Vec<u16>,
    pub params: JsonWriteParamsState,
    pub target: JsonWriteTargetState,
    pub closed: bool,
    pub stack: Vec<JsonWriteFrameState>,
    pub awaiting_value: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JsonReaderFrameState {
    pub is_object: bool,
    pub expect_key: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsonReaderState {
    pub source: Vec<u16>,
    pub pos: usize,
    pub closed: bool,
    pub current_type: u8,
    pub current_value: Value,
    pub frames: Vec<JsonReaderFrameState>,
    pub token_valid: bool,
    pub started: bool,
}

/// JSON token type reported when no token is current (`ТипЗначенияJSON.Ничего`).
pub const JSON_TYPE_NOTHING: u8 = 7;

impl JsonWriterState {
    pub fn reset_for_target(&mut self, target: JsonWriteTargetState) {
        self.target = target;
        self.text.clear();
        self.closed = false;
        self.stack.clear();
        self.awaiting_value = false;
    }
}

impl JsonReaderState {
    pub fn reset(&mut self, source: Vec<u16>, closed: bool) {
        self.source = source;
        self.pos = 0;
        self.closed = closed;
        self.current_type = JSON_TYPE_NOTHING;
        self.current_value = Value::undefined();
        self.frames.clear();
        self.token_valid = false;
        self.started = false;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BinaryDataState {
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub struct FileStreamState {
    pub path: String,
    pub file: Option<std::fs::File>,
    pub readable: bool,
    pub writable: bool,
    pub closed: bool,
}

impl Clone for FileStreamState {
    fn clone(&self) -> Self {
        Self {
            path: self.path.clone(),
            file: self.file.as_ref().and_then(|file| file.try_clone().ok()),
            readable: self.readable,
            writable: self.writable,
            closed: self.closed,
        }
    }
}

impl PartialEq for FileStreamState {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.readable == other.readable
            && self.writable == other.writable
            && self.closed == other.closed
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HashingDataState {
    pub algorithm: crate::hashing::HashAlgorithm,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DataReaderState {
    pub data: Vec<u8>,
    pub pos: usize,
    pub closed: bool,
}

#[derive(Debug, Clone)]
pub struct BinaryBufferState {
    pub storage: Rc<RefCell<Vec<u8>>>,
    pub start: usize,
    pub len: usize,
    pub read_only: bool,
}

impl PartialEq for BinaryBufferState {
    fn eq(&self, other: &Self) -> bool {
        self.start == other.start
            && self.len == other.len
            && self.read_only == other.read_only
            && *self.storage.borrow() == *other.storage.borrow()
    }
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
    pub file: Option<SharedFileHandle>,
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
    pub types: Rc<Vec<String>>,
    pub number_qualifiers: Value,
    pub string_qualifiers: Value,
    pub date_qualifiers: Value,
    pub binary_qualifiers: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IndexKey {
    Str(Vec<u16>),
    Int(i64),
    Decimal(i128, u8),
    Bool(bool),
    Date(i64),
}

/// Mutable map storage: insertion-ordered entries plus a hash chain index.
///
/// Keys can be arbitrary BSL values (including heap strings/decimals), so the
/// hash is computed by the runtime with `map_key_hash`;
/// equal hashes are resolved with `values_equal`.
#[derive(Debug, Clone)]
pub struct MapState {
    /// Append-only storage with tombstones (`alive[i] == false`). Deleting an
    /// entry unlinks its bucket chain in O(1) and marks the slot dead; the
    /// vector is compacted amortized when tombstones dominate.
    pub entries: Vec<(Value, Value)>,
    pub alive: Vec<bool>,
    pub hashes: Vec<u64>,
    pub buckets: HashMap<u64, usize>,
    pub next: Vec<Option<usize>>,
    pub len: usize,
}

impl PartialEq for MapState {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.live_entries().eq(other.live_entries())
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
            alive: Vec::new(),
            hashes: Vec::new(),
            buckets: HashMap::new(),
            next: Vec::new(),
            len: 0,
        }
    }

    /// Iterates live entries in insertion order, skipping tombstones.
    pub fn live_entries(&self) -> impl Iterator<Item = &(Value, Value)> + '_ {
        self.entries
            .iter()
            .zip(self.alive.iter())
            .filter_map(|(entry, alive)| alive.then_some(entry))
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn push_new(&mut self, key: Value, value: Value, hash: u64) {
        let index = self.entries.len();
        self.entries.push((key, value));
        self.alive.push(true);
        self.hashes.push(hash);
        let previous = self.buckets.insert(hash, index);
        self.next.push(previous);
        self.len += 1;
    }

    pub fn remove_slot(&mut self, slot: usize) {
        let hash = self.hashes[slot];
        let head = self.buckets.get(&hash).copied();
        if head == Some(slot) {
            match self.next[slot] {
                Some(next) => {
                    self.buckets.insert(hash, next);
                }
                None => {
                    self.buckets.remove(&hash);
                }
            }
        } else {
            let mut cursor = head;
            while let Some(index) = cursor {
                if self.next[index] == Some(slot) {
                    self.next[index] = self.next[slot];
                    break;
                }
                cursor = self.next[index];
            }
        }
        self.alive[slot] = false;
        self.hashes[slot] = 0;
        self.next[slot] = None;
        self.len -= 1;
        if self.len == 0 {
            self.entries.clear();
            self.alive.clear();
            self.hashes.clear();
            self.buckets.clear();
            self.next.clear();
        } else if self.entries.len() >= self.len.saturating_mul(2).saturating_add(16) {
            self.compact();
        }
    }

    fn compact(&mut self) {
        let mut entries = Vec::with_capacity(self.len);
        let mut alive = Vec::with_capacity(self.len);
        let mut hashes = Vec::with_capacity(self.len);
        let mut buckets = HashMap::with_capacity(self.len);
        let mut next = Vec::with_capacity(self.len);
        for (slot, entry) in self.entries.iter().enumerate() {
            if !self.alive[slot] {
                continue;
            }
            let new_index = entries.len();
            entries.push(*entry);
            alive.push(true);
            let hash = self.hashes[slot];
            hashes.push(hash);
            next.push(buckets.insert(hash, new_index));
        }
        self.entries = entries;
        self.alive = alive;
        self.hashes = hashes;
        self.buckets = buckets;
        self.next = next;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValueTableState {
    pub columns: Vec<Value>,
    pub rows: Vec<Value>,
    /// All rows ever created for the table (including detached rows), used to
    /// keep row cell vectors aligned when columns are inserted/removed/moved.
    /// Not a GC root: detached unreachable rows can still be collected.
    pub all_rows: Vec<Value>,
    pub columns_collection: Option<Value>,
    pub indices_collection: Option<Value>,
    pub indices: Vec<Value>,
    /// Lower-case column name -> index cache; invalidated on column mutations.
    pub column_name_cache: RefCell<Option<HashMap<String, usize>>>,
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
    /// Cell values aligned with the owning table's `columns` vector.
    pub cells: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegexSearchResultState {
    /// `None` represents a 1C "not found" result (StartIndex/Length are 0).
    pub mat: Option<crate::regex::RegexMatch>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegexSearchGroupState {
    pub group: crate::regex::Capture,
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
    pub body: Option<MemoryStreamState>,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProxyEntryState {
    pub server: String,
    pub port: u16,
    pub user: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InternetProxyState {
    pub use_default: bool,
    pub entries: HashMap<String, ProxyEntryState>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HttpResponseState {
    pub status: i64,
    pub headers: Vec<(String, String)>,
    pub body: Rc<[u8]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValueTreeState {
    pub columns: Vec<Value>,
    pub rows: Vec<Value>,
    pub all_rows: Vec<Value>,
    pub columns_collection: Option<Value>,
    pub rows_collection: Option<Value>,
    /// Lower-case column name -> index cache; invalidated on column mutations.
    pub column_name_cache: RefCell<Option<HashMap<String, usize>>>,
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
    Map(Box<MapState>),
    FixedMap(Vec<(Value, Value)>),
    Ref(RefTarget),
    BoundMethod {
        receiver: Value,
        name: String,
    },
    Callable(CallableValue),
    Iterator(IteratorState),
    ModuleRef(u32),
    Host {
        id: HostId,
        type_name: String,
    },
    ErrorInfo(Box<ErrorInfoState>),
    Type {
        name: String,
    },
    Script {
        source: String,
    },
    Uuid {
        bytes: [u8; 16],
    },
    KeyValue(Box<KeyValueState>),
    RandomGenerator(Box<RandomGeneratorState>),
    Action(Box<ActionState>),
    JsonReader(Box<JsonReaderState>),
    JsonWriter(Box<JsonWriterState>),
    JsonWriteParams(Box<JsonWriteParamsState>),
    ScriptInstance {
        module: u32,
        type_name: String,
        fields: Option<Box<Vec<Value>>>,
    },
    ValueList(Box<ValueListState>),
    ValueListItem(Box<ValueListItemState>),
    TypeDescription(Box<TypeDescriptionState>),
    NumberQualifiers(NumberQualifiersState),
    StringQualifiers(StringQualifiersState),
    DateQualifiers(DateQualifiersState),
    BinaryQualifiers(BinaryQualifiersState),
    ValueTable(Box<ValueTableState>),
    TableColumns(TableColumnsState),
    TableColumn(Box<TableColumnState>),
    TableRow(Box<TableRowState>),
    TableIndices(TableIndicesState),
    TableIndex(Box<TableIndexState>),
    ValueTree(Box<ValueTreeState>),
    TreeColumns(TreeColumnsState),
    TreeColumn(Box<TableColumnState>),
    TreeRow(Box<TreeRowState>),
    TreeRows(TreeRowsState),
    XmlWriter(Box<crate::xml_stream::XmlWriterState>),
    XmlReader(Box<crate::xml_stream::XmlReaderState>),
    XmlContext {
        owner: ObjId,
        reader: bool,
    },
    EnumType {
        name: String,
        values: Vec<String>,
    },
    EnumValue {
        enum_name: String,
        value_name: String,
    },
    Reflector,
    TextWriter(Box<TextWriterState>),
    TextReader(Box<TextReaderState>),
    TextDocument(TextDocumentState),
    File(FileState),
    MemoryStream(MemoryStreamState),
    BinaryData(BinaryDataState),
    BinaryBuffer(BinaryBufferState),
    DataWriter(DataWriterState),
    FileStream(FileStreamState),
    FileStreams,
    DataReader(DataReaderState),
    HashingData(HashingDataState),
    Process(Box<crate::process::ProcessState>),
    ProcessStream(Box<crate::process::ProcessStreamState>),
    Console,
    ConsoleStream(crate::process::ConsoleStreamState),
    SystemInfo,
    DriveInfo(crate::drive_info::DriveInfoState),
    RegexPattern(Box<RegexPatternState>),
    RegexMatchCollection(RegexMatchCollectionState),
    RegexMatch(Box<RegexMatchState>),
    RegexGroupCollection(RegexGroupCollectionState),
    RegexGroup(Box<RegexGroupState>),
    RegexSearchResult(Box<RegexSearchResultState>),
    RegexSearchGroup(Box<RegexSearchGroupState>),
    HttpConnection(Box<HttpConnectionState>),
    HttpRequest(Box<HttpRequestState>),
    HttpResponse(HttpResponseState),
    InternetProxy(Box<InternetProxyState>),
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
    /// Live-object snapshot taken at the end of the last collection. The
    /// object-count threshold compares against this snapshot, not the
    /// current live count: comparing against current live made the
    /// inequality unsatisfiable while the heap grew, so GC never ran during
    /// growth phases (independent audits of 2026-12-29/30).
    gc_threshold: u64,
    /// Approximate payload bytes allocated since the last collection.
    bytes_since_collect: u64,
    /// Byte threshold: twice the live payload at the last collection. Defends
    /// against heaps with few but large objects (few-count threshold alone
    /// would let multi-megabyte strings accumulate unchecked).
    gc_bytes_threshold: u64,
}

/// Minimum object count between collections.
const MIN_GC_THRESHOLD: u64 = 1024;
/// Minimum payload bytes between collections (~2 MiB).
const MIN_GC_BYTES: u64 = 1 << 21;

/// Approximate heap payload of one object for the byte-based GC threshold.
/// Precision is not required: the threshold only needs the order of magnitude
/// of live data, and large strings dominate real heaps.
fn object_payload_bytes(object: &HeapObject) -> u64 {
    const BASE: u64 = 64;
    match object {
        HeapObject::String(data) => BASE + 2 * data.len() as u64,
        HeapObject::Array(items) | HeapObject::FixedArray(items) => BASE + 16 * items.len() as u64,
        HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
            BASE + fields
                .iter()
                .map(|(key, _)| 24 + key.len() as u64 + 16)
                .sum::<u64>()
        }
        HeapObject::FixedMap(entries) => BASE + 32 * entries.len() as u64,
        HeapObject::Script { source } => BASE + source.len() as u64,
        HeapObject::Type { name }
        | HeapObject::Host {
            type_name: name, ..
        }
        | HeapObject::BoundMethod { name, .. } => BASE + name.len() as u64,
        _ => BASE,
    }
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
            gc_threshold: MIN_GC_THRESHOLD,
            bytes_since_collect: 0,
            gc_bytes_threshold: MIN_GC_BYTES,
        }
    }

    pub fn alloc(&mut self, object: HeapObject) -> ObjId {
        self.allocs_since_collect = self.allocs_since_collect.wrapping_add(1);
        self.bytes_since_collect += object_payload_bytes(&object);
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
        let mut children: Vec<ObjId> = Vec::new();
        while let Some(id) = worklist.pop() {
            children.clear();
            if let Ok(object) = self.get(id) {
                collect_children(object, &mut children);
            }
            for &child in &children {
                self.mark(child, &mut worklist);
            }
        }
        let mut freed = 0usize;
        let mut live_after = 0u64;
        let mut live_bytes_after = 0u64;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot.object.is_some() && !slot.marked {
                slot.object = None;
                slot.generation = slot.generation.wrapping_add(1);
                slot.marked = false;
                self.free.push(index as u32);
                freed += 1;
            } else {
                slot.marked = false;
                if let Some(object) = &slot.object {
                    live_after += 1;
                    live_bytes_after += object_payload_bytes(object);
                }
            }
        }
        self.allocs_since_collect = 0;
        self.bytes_since_collect = 0;
        self.gc_threshold = live_after.max(MIN_GC_THRESHOLD);
        self.gc_bytes_threshold = (2 * live_bytes_after).max(MIN_GC_BYTES);
        freed
    }

    /// Returns true when the next GC safepoint should run a collection.
    ///
    /// `BSLCO_GC_STRESS` keeps collecting on every safepoint; normal mode
    /// collects when allocations since the last collection exceed either the
    /// live-object snapshot taken at that collection or twice its live
    /// payload bytes, which amortizes marking/sweeping to O(1) per
    /// allocation while guaranteeing collection during heap growth.
    pub fn should_collect(&self) -> bool {
        if self.gc_stress {
            return true;
        }
        if self.allocs_since_collect >= self.gc_threshold.max(MIN_GC_THRESHOLD) {
            return true;
        }
        self.bytes_since_collect >= self.gc_bytes_threshold.max(MIN_GC_BYTES)
    }

    pub fn live_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.object.is_some())
            .count()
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
            for (key, value) in state.live_entries() {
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
            if let Some(source) = state.source {
                push_value(source);
            }
        }
        HeapObject::ScriptInstance {
            fields: Some(fields),
            ..
        } => {
            for value in fields.iter() {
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
            push_value(state.binary_qualifiers);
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
            for value in &state.cells {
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
            // `all_rows` also tracks detached rows for column alignment but
            // does not keep them alive: live rows are reachable through
            // `rows` and `children`, so deleted subtrees can be collected.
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
        HeapObject::JsonReader(state) => {
            if state.token_valid {
                push_value(state.current_value);
            }
        }
        HeapObject::KeyValue(state) => {
            push_value(state.key);
            push_value(state.value);
        }
        HeapObject::Action(state) => push_value(state.receiver),
        HeapObject::RandomGenerator(_) => {}
        HeapObject::JsonWriter(_) | HeapObject::JsonWriteParams(_) => {}
        HeapObject::XmlWriter(_) | HeapObject::XmlReader(_) | HeapObject::XmlContext { .. } => {}
        HeapObject::Decimal(_)
        | HeapObject::String(_)
        | HeapObject::Callable(_)
        | HeapObject::ModuleRef(_)
        | HeapObject::Host { .. }
        | HeapObject::Type { .. }
        | HeapObject::Script { .. }
        | HeapObject::Uuid { .. }
        | HeapObject::NumberQualifiers(_)
        | HeapObject::StringQualifiers(_)
        | HeapObject::DateQualifiers(_)
        | HeapObject::BinaryQualifiers(_)
        | HeapObject::EnumType { .. }
        | HeapObject::EnumValue { .. }
        | HeapObject::Reflector
        | HeapObject::TextWriter(_)
        | HeapObject::TextReader(_)
        | HeapObject::TextDocument(_)
        | HeapObject::File(_)
        | HeapObject::MemoryStream(_)
        | HeapObject::BinaryData(_)
        | HeapObject::BinaryBuffer(_)
        | HeapObject::DataWriter(_)
        | HeapObject::FileStream(_)
        | HeapObject::FileStreams
        | HeapObject::DataReader(_)
        | HeapObject::HashingData(_)
        | HeapObject::Process(_)
        | HeapObject::ProcessStream(_)
        | HeapObject::Console
        | HeapObject::ConsoleStream(_)
        | HeapObject::SystemInfo
        | HeapObject::DriveInfo(_)
        | HeapObject::RegexPattern(_)
        | HeapObject::RegexMatchCollection(_)
        | HeapObject::RegexMatch(_)
        | HeapObject::RegexGroupCollection(_)
        | HeapObject::RegexGroup(_)
        | HeapObject::RegexSearchResult(_)
        | HeapObject::RegexSearchGroup(_)
        | HeapObject::HttpConnection(_)
        | HeapObject::HttpRequest(_)
        | HeapObject::HttpResponse(_)
        | HeapObject::InternetProxy(_)
        | HeapObject::ScriptInstance { fields: None, .. } => {}
    }
}

/// Resolved qualification data for number values in a type description.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberQualifiersData {
    pub digits: u32,
    pub fraction: u32,
    pub allow_negative: bool,
}

/// Resolved qualification data for string values in a type description.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StringQualifiersData {
    pub length: u32,
    pub fixed: bool,
}

/// Resolved qualification data for date values in a type description.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DateQualifiersData {
    pub mode: i64,
}

/// Resolved type-description data cached on a `СписокЗначений` object.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeDescriptionData {
    pub types: std::rc::Rc<Vec<String>>,
    pub number: NumberQualifiersData,
    pub string: StringQualifiersData,
    pub date: DateQualifiersData,
}

impl Default for NumberQualifiersData {
    fn default() -> Self {
        Self {
            digits: 0,
            fraction: 0,
            allow_negative: true,
        }
    }
}

impl Default for DateQualifiersData {
    fn default() -> Self {
        Self {
            mode: crate::datetime::DATE_PART_DATETIME,
        }
    }
}
