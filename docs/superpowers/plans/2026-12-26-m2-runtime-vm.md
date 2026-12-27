# bslco M2 — Runtime, Heap/GC and Register VM Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Execute the register bytecode from M1 on our own clean-room BSL runtime/VM and pass the first reference tests (`values-test.os`, `example-test.os`, `goto.os`) through a `ЮнитТестирование` conformance harness.

**Architecture:** Three new crates: `bsl-runtime` (16-byte tagged `Value`, `ObjId` handles, heap mark-sweep GC with stress mode, minimal Decimal, UTF-16 strings, arrays/structures/maps, host-object trait, semantic ops and builtins), `bsl-vm` (bytecode program metadata, frames/registers/slots, interpreter, by-ref aliases, handler-table exceptions, iterators, default thunks), and `bsl-conformance` (standard `ContextRegistry`, compile pipeline `ModuleLoader → bind_graph → lower_program → optimize → encode`, `UnitTestHost`, test runner). `bsl-cli` gains `bslco test <file-or-dir>...`. Runtime has no dependency on compiler crates; VM depends on runtime + bytecode/metadata crates; conformance depends on all.

**Tech Stack:** Rust 1.101 (edition 2021); cargo; **no external crates** (zero-dependency workspace, hand-written minimal Decimal).

**Spec:** `docs/superpowers/specs/2026-12-25-bsl-native-design.md` — §2 (values/heap/GC/strings/dates/host contexts), §4.3–4.5 (register bytecode/VM/exceptions/dynamic calls), §7.1 (conformance harness), §8.1 M2. Prior milestones M0–M1c merged on `main` (164 tests + parse-all). M1c bytecode types live in `crates/bsl-ir/src/bytecode.rs`.

## Scope split (M2)

- **In M2:** `Value` 16-byte tag/payload + `ObjId` generation handles; heap arena + mark-sweep GC + GC-stress; minimal Decimal (parse/format/compare/add/sub/mul; no full .NET rounding — M3); UTF-16 strings + basic literal decoding; Array/Structure/Map collections with core methods; HostObject trait; semantic unary/binary/truthiness/equality/string conversion; minimal builtins (`ТипЗнч`, `Строка`, `Число`, `СтрДлина`); VM executing **all** `BytecodeInstr` variants needed by the slice: registers/constants/slots/globals, direct/imported/dynamic calls, `New`, member/index access, refs & by-ref slots, branches/jumps/return/raise, exception handler table + stack trace, iterators, default-param thunks (literal thunks evaluated directly); module globals/init; conformance standard registry + compile pipeline + UnitTestHost + test runner + CLI `bslco test`; acceptance tests for the three reference files.
- **Out of M2 (explicit):** full T0 corpus (annotations/Eval/events/constructors/enums/`Выполнить` — `Execute`/`AddHandler`/`RemoveHandler` raise a BSL exception/unsupported in M2; `This` sets `dest = Undefined`, classes out of M2), full T1/T2 stdlib, `.NET` decimal rounding/overflow conformance, binary bytecode serialization, `bsl-abi` 16-byte ABI binding, LLVM/AOT (M4), GC-compaction/generations. `Value` layout is ABI-shaped 16 bytes; raw ABI export is M4.

## Global Constraints

- Repo `C:\w\rust\bslco`; clean-room: never copy code from the OneScript C# repo; reference tests are behavioral oracle only and must not be modified/vendored.
- Rust 1.101, edition 2021; **no external crates**; no runtime/VM/LLVM/LLVM-ABI code beyond M2 scope.
- `bsl-runtime` must NOT depend on `bsl-syntax`/`bsl-semantics`/`bsl-ir`; depend only on `std`. It owns semantic ops via its own `BinOp`/`UnOp` enums. `bsl-vm` depends on `bsl-ir`, `bsl-semantics`, `bsl-syntax`, `bsl-runtime`. `bsl-conformance` depends on syntax/semantics/ir/runtime/vm. `bsl-cli` adds `bsl-conformance`.
- `Value`: exactly 16 bytes (`size_of::<Value>() == 16`, `#[repr(C)]`, tag `ValueTag` + `u64` payload); derives `Clone, Copy, Debug, PartialEq, Eq`; `ValueTag` repr(u8) derives `Clone, Copy, Debug, PartialEq, Eq, Hash`; `ObjId { index: u32, generation: u32 }` derives `Clone, Copy, Debug, PartialEq, Eq, Hash`; heap references only as `ObjId`; stale handles return `RuntimeError::InvalidHandle`; heap marks only from explicit roots. `Value::heap_obj() -> Option<ObjId>` returns Some for `Decimal`/`Str`/`Obj`/`Ref`; `Value::is_heap_ref() -> bool` is true for those four tags.
- GC roots: all active VM frames' `regs`, slot values, alias ref objects, pending/caught exceptions; all module globals; root collection must include containers (Array/Structure/Map), `RefTarget`, `BoundMethod.receiver`, `Iterator.items`; Host objects are GC leaves (must not store heap `Value`s; M2 contract). **GC stress rule:** allocation helpers in `Runtime` never collect; the VM collects only at safepoints (top of each instruction boundary, before fetching the next instruction) when `heap.gc_stress()` is true or every 256 instructions otherwise, with roots collected into an owned `Vec<Value>` from all frames/globals/args; this avoids sweeping an unrooted temporary during an instruction. Add a VM GC-stress test with allocations/loops/strings.
- VM exceptions are BSL values distinct from Rust/internal errors: `VmError::{BslException{message,trace}, Internal(String), UnknownModule{module:String}, UnknownExport{module:String, export:String}}` (derive `Debug, Clone, PartialEq, Eq`; `TraceFrame { module: String, function: String, pc: u32 }` derives same; Display/Error implemented); runtime `RuntimeError` converts to BSL exception at the throwing instruction's `pc` (allocate a `Value::Str` from `err.to_string()`) so handler lookup can catch it. Handler ranges use `BytecodeFunction.handlers` (`start_pc <= pc < end_pc`), entering handler sets `pending_exception`; `CatchException` transfers `pending_exception` to `dest` and pushes onto per-frame `caught_stack: Vec<Value>`; `Raise None` takes `pending_exception` first else pops `caught_stack` (rethrow); `Raise Some` throws the register value; uncaught produces trace (innermost first). `CatchException`/handler/search semantics pinned in Task 4.
- By-ref: `ValueTag::Ref`/`HeapObject::Ref(RefTarget)`; local/global slots use `SlotStorage::{Value(Value), Alias(ObjId)}`; `RefMakeSlot` converts a slot into an alias to a heap `Ref(Cell)`; callee params with `!by_value` bind an incoming `Value::Ref` as `Alias`, otherwise value copy; `SlotGet`/`SlotSet` through an alias read/write ref target (`Cell`/`Member`/`Index`). Literals/expressions degrade to value copy.
- Default params: `BytecodeFunction.params: Vec<AirParam>`; missing/omitted (`Value::omitted()`) optional params evaluate `default_thunk` (literal thunk) or Undefined. `eval_default_thunk` whitelist is exactly `LoadConst`, optional `Unary`, `Return` (M1c thunk body; constants use same decoding as normal constants); any other opcode is `VmError::Internal`. Missing required param / extra args => BSL exception.
- VM uses `BytecodeFunction.entry_pc` for frame start and `register_count` for register allocation (`Vec<Value>` filled with Undefined), `slots` length for local slots. `Branch` conditions always go through `runtime.to_bool` (even though comparisons/iterator-done produce Bool).
- `This { dest }` sets `dest = Value::undefined()` (classes/this out of M2); `GlobalProperty` raises a BSL exception "Свойство не найдено"; `Execute`/`AddHandler`/`RemoveHandler` raise a BSL exception (Unsupported) in M2.
- Module init: `VmProgram::from_linked` maps `LinkedProgram` modules/exports + indexed bytecodes (same ModuleId order); `Vm::call_export` initializes all modules' `$entry` once in ModuleId order (postorder dependencies first) before calling an exported method by name; imported calls/vars resolve via export id → `target_symbol` → function/global map. `VmProgram`/`VmModule`/`VmExport`/`VmBuildError` derive `Debug, Clone, PartialEq, Eq` (where fields allow); all fields public.
- Standard registry builtins (`ТипЗнч`, `Строка`, `Число`, `СтрДлина`) are registered with `ParamInfo::required(...).by_value()` so variable arguments are passed by value (not `Value::Ref`) to builtin dispatch.
- Work only inside `C:\w\rust\bslco`; implementers do not modify spec/plan docs; commit on feature branch; commit `Cargo.lock` if changed. Tests use TDD (fail first, then implement); final workspace + parse-all + conformance reference tests green, warning-free.

## Review Focus

1. **Runtime value/heap/GC correctness** — `Value` is 16 bytes, ObjId generation invalidation, mark/sweep keeps all reachable objects across four container/ref kinds, stress collects and preserves roots, no stale handle reads.
2. **Runtime semantics** — UTF-16 string decode/equality, Int/Decimal numeric equality and arithmetic, Null/Undefined equality and truthiness, Array/Structure/Map methods/indexing, HostObject dispatch, builtins.
3. **VM core correctness** — every bytecode opcode mapped; slot/register/global addressing; direct/imported/dynamic/builtin/host calls; by-ref alias round-trip; module globals/init ordering; branches/goto loops; operand order.
4. **VM exceptions/iterators/default args** — handler range landing, CatchException/Raise None/rethrow, trace, cleanup handlers, iterator next/close, default thunk values, error separation.
5. **Conformance/e2e** — standard registry resolves `Массив`/builtins, compile pipeline diagnostics, UnitTestHost assertion reporting, inline harness pass/fail tests, all three reference files green (`values-test`, `example-test`, `goto`), CLI `bslco test` exit codes, README M2, prior 164 tests + parse-all stay green.

---

### Task 1: `bsl-runtime` foundation — Value, Decimal, strings, Heap/GC

**Files:**
- Create: `crates/bsl-runtime/Cargo.toml`, `src/lib.rs`, `src/error.rs`, `src/value.rs`, `src/decimal.rs`, `src/heap.rs`
- Modify: `Cargo.toml` (workspace member)
- Test: `crates/bsl-runtime/tests/value_heap.rs`

**Interfaces (produced; shared shapes pinned for Tasks 2–4):**
- `pub type HostId = u32;`
- `ObjId`, `ValueTag`, `Value`; `ValueTag` variants: `Undefined=0, Null=1, Bool=2, Int=3, Decimal=4, Str=5, Date=6, EmptyDate=7, Obj=8, Ref=9, Omitted=10` (internal `Omitted` placeholder; ABI wrapper M4). `Value` constructors: `undefined()`, `null()`, `bool(bool)`, `int(i64)`, `decimal(ObjId)`, `string(ObjId)`, `date(i64)`, `empty_date()`, `obj(ObjId)`, `ref_value(ObjId)`, `omitted()`; accessors `tag()`, `as_bool()->Option<bool>`, `as_int()->Option<i64>`, `as_obj()->Option<ObjId>`, `as_date()->Option<i64>`, `heap_obj()->Option<ObjId>` (Decimal/Str/Obj/Ref), `is_heap_ref()->bool` (Decimal/Str/Obj/Ref).
- `Decimal` and `RuntimeError` (in `error.rs`):
```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    DivisionByZero,
    TypeMismatch { expected: &'static str, actual: String },
    InvalidHandle,
    InvalidOperand(String),
    IndexOutOfBounds(String),
    UnknownType(String),
    UnknownMember(String),
    UnknownMethod(String),
    InsufficientArguments(String),
    Unsupported(String),
    Host(String),
}
```
`Decimal` derives `Debug, Clone, Copy` and implements `PartialEq` via numeric comparison: `from_i64(i64)->Decimal`, `from_parts(mantissa:i128, scale:u8)->Result<Decimal,RuntimeError>`, `parse(&str)->Result<Decimal,RuntimeError>` (accepts sign, optional dot, scale ≤28), `to_string(&self)->String` (canonical, strips trailing fractional zeros), `add/sub/mul/div(&self, &Decimal)->Result<Decimal,RuntimeError>` (`div`: quotient with scale target up to 12, truncating toward zero; zero divisor -> `DivisionByZero`; overflow -> `InvalidOperand`), `neg(&self)->Result<Decimal,RuntimeError>`, `cmp(&self, &Decimal)->std::cmp::Ordering`, `is_zero(&self)->bool`, `to_i64_exact(&self)->Option<i64>`.
- Heap object model (exact shapes):
```rust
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
pub struct IteratorState { pub items: Vec<Value>, pub index: usize }
#[derive(Debug, Clone, PartialEq)]
pub enum HeapObject {
    Decimal(Decimal),
    String(Vec<u16>),
    Array(Vec<Value>),
    Structure(Vec<(String, Value)>),
    Map(Vec<(Value, Value)>),
    Ref(RefTarget),
    BoundMethod { receiver: Value, name: String },
    Callable(CallableValue),
    Iterator(IteratorState),
    ModuleRef(u32),
    Host { id: HostId, type_name: String },
}
```
`Heap::alloc(&mut self, object: HeapObject) -> ObjId`; `get(&self, ObjId)->Result<&HeapObject, RuntimeError>`; `get_mut(&mut self, ObjId)->Result<&mut HeapObject, RuntimeError>`; `collect(&mut self, roots: &[Value]) -> usize`; `live_count(&self)->usize`; `set_gc_stress(&mut self, bool)`; `gc_stress(&self)->bool`; `collections(&self)->u64`. `Heap` entries keep `generation`; `Host { id, type_name }` stores the type name captured at `add_host` so `type_name(heap, value)`/`value_to_string` work without the host table; `Runtime::host_type_name(id)` may still consult the host table.
- `decode_string_literal(raw: &str) -> Result<String, RuntimeError>` (explicit quote-state parser: strip segment quotes, `""`→`"`, adjacent string tokens separated by whitespace/comments/newlines joined with `\n`, multiline `|` marker stripped with its newline/indentation per lexer; reject malformed). `encode_utf16(&str)->Vec<u16>`, `decode_utf16(&[u16])->String`.

- [ ] **Step 1: Add crate and write failing tests**

`crates/bsl-runtime/Cargo.toml`:
```toml
[package]
name = "bsl-runtime"
version.workspace = true
edition.workspace = true

[dependencies]
```
Add `"crates/bsl-runtime"` to `Cargo.toml` members.

`crates/bsl-runtime/tests/value_heap.rs` must test:
1. `size_of::<Value>() == 16` and `align_of::<Value>() == 8`; all constructors round-trip tag/payload for primitives and ObjId handle; `ObjId::to_handle/from_handle`.
2. Heap alloc/free GC:
```rust
#[test]
fn gc_keeps_roots_and_invalidates_unreachable_handles() {
    let mut heap = Heap::new();
    let live = heap.alloc(HeapObject::String(encode_utf16("жив")));
    let dead = heap.alloc(HeapObject::Array(vec![Value::int(1)]));
    let root = Value::string(live);
    let array = heap.alloc(HeapObject::Array(vec![Value::obj(live), Value::undefined()]));
    let freed = heap.collect(&[root, Value::obj(array)]);
    assert_eq!(freed, 1);
    assert!(heap.get(live).is_ok());
    assert_eq!(heap.get(dead), Err(RuntimeError::InvalidHandle));
    assert!(matches!(heap.get(array), Ok(HeapObject::Array(_))));
    let freed2 = heap.collect(&[]);
    assert_eq!(freed2, 2);
    assert_eq!(heap.get(array), Err(RuntimeError::InvalidHandle));
}
```
3. Deep tracing: Array → Structure → Map → Ref(Cell/Member/Index) → BoundMethod/Iterator/Host retains children; `collect` frees only unreachable; generation increments/free-list reuse returns new valid ObjId != stale old.
4. GC stress flag: `set_gc_stress(true)`, `gc_stress() == true`; collecting on roots; `collections()` increments.
5. Decimal: parse `"123.45"` -> mantissa/scale, `to_string` roundtrip; `from_i64(-5)`; add/sub/mul/div (including negative, division by zero error, scale/truncation); `cmp`; `Decimal::parse("1.0").unwrap() == Decimal::from_i64(1)`; `to_i64_exact`.
6. String literal decode: `"\"0.1\""` -> `0.1`; `"\"a\"\"b\""` -> `a"b`; adjacent tokens separated by newline `"\"Первая\"\n\"Вторая\""` -> `Первая\nВторая`; comments/multiline `|` case; Russian UTF16 roundtrip; malformed unterminated returns Err.
7. UTF-16: `encode_utf16("Привет").len() == 6`; decode roundtrip.

- [ ] **Step 2: Run tests RED**

Run: `cargo test -p bsl-runtime --test value_heap`
Expected: FAIL (crate/modules missing).

- [ ] **Step 3: Implement foundation**

Implement exact types above. Key requirements:
- `Value` `#[repr(C)]` with `tag: ValueTag` then `payload: u64`; `#[repr(u8)]` tag; constructors use payload 0 for Undefined/Null/EmptyDate/Omitted, bool 0/1, int `i as u64`, date `seconds as u64`, ObjId `id.to_handle()`. `heap_obj` returns Some for Decimal/Str/Obj/Ref.
- `Heap` slots `Vec<Slot>` with `Slot { generation: u32, object: Option<HeapObject>, marked: bool }`, free vector; `alloc` pops free index, increments generation, sets object; new slot generation 0 then object present; on sweep, `object.take()`, generation increment, push free; generation in ObjId must match slot AND object Some else `InvalidHandle`. Mark BFS via `Vec<ObjId>` / `Vec<Value>` using `heap_obj`, checking generation; trace Array items, Structure values, Map keys/values, Ref targets, BoundMethod receiver, Iterator items; leaf Decimal/String/Callable/ModuleRef/Host. `collect` returns freed count, resets marks after sweep (or mark on fresh mark bits reset before marking).
- Decimal: normalize scale (strip trailing fractional zeros? for equality implement custom PartialEq via cmp; `PartialEq` manual). `parse`: optional sign, digits, optional `.digits`; reject invalid/scale>28/overflow; `to_string` with leading zero for <1 fractions, strip trailing zeros? preserve canonical (`1.0`->`1` or keep? comparison works; `to_string` canonical no trailing fractional zeros). `add/sub` align scales using checked pow10 i128; `mul` checked multiply and scale sum (<=28? if >28 drop trailing zeros? simple checked; tests small); `cmp` align scales checked; `neg`; `to_i64_exact` scale0 and in range. Provide `from_parts(mantissa, scale)` for tests if useful.
- String literal decoder: iterate chars/bytes over raw; skip whitespace and comments between `"..."` segments; each segment starts with `"`, ends with unescaped `"` (doubled `""` is escaped quote); inside newline followed by optional spaces/tabs/comments and `|`: skip until after `|`? Keep newline semantics: for multiline `|` continuation, append `\n`? Lexer comment says multiline string; reference likely value line break; for task tests adjacent tokens produce `\n`; implement: between adjacent string tokens append `\n`; inside a token, newline + whitespace + `|` -> append `\n` and skip whitespace + `|` (so lines preserve newline, pipe marker removed); backslash escaping? BSL uses `""` only; percent/`|` not escapes. Reject raw not starting/ending `"` or unclosed.
- Add `pub mod` exports in `lib.rs`.

- [ ] **Step 4: Run tests GREEN + workspace**

Run: `cargo test -p bsl-runtime`, `cargo test --workspace`.
Expected: runtime tests pass; prior 164 pass; warning-free.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/bsl-runtime
git commit -m "feat(runtime): add tagged Value, heap GC, decimal and UTF-16 strings"
```

---

### Task 2: `bsl-runtime` operations, collections, host objects, builtins

**Files:**
- Create: `crates/bsl-runtime/src/runtime.rs`, `src/ops.rs`, `src/collections.rs` (or combine into `runtime.rs` + `ops.rs`; keep files focused)
- Modify: `crates/bsl-runtime/src/lib.rs`
- Test: `crates/bsl-runtime/tests/runtime_ops.rs`

**Interfaces (produced; exact signatures pinned):**
- `BinOp { Add, Sub, Mul, Div, Mod, Eq, NotEq, Lt, Le, Gt, Ge, And, Or }`, `UnOp { Plus, Minus, Not }` (derive `Clone, Copy, Debug, PartialEq, Eq`).
- `HostObject` trait:
```rust
pub trait HostObject {
    fn type_name(&self) -> &str;
    fn get_member(&mut self, heap: &mut Heap, name: &str) -> Option<Value>;
    fn set_member(&mut self, heap: &mut Heap, name: &str, value: Value) -> Result<(), RuntimeError>;
    fn call_method(&mut self, heap: &mut Heap, name: &str, args: &[Value]) -> Result<Value, RuntimeError>;
}
```
- Free helpers in `ops.rs` (all public):
```rust
pub fn values_equal(heap: &Heap, a: Value, b: Value) -> Result<bool, RuntimeError>;
pub fn to_bool(heap: &Heap, value: Value) -> Result<bool, RuntimeError>;
pub fn value_to_string(heap: &Heap, value: Value) -> Result<String, RuntimeError>;
pub fn type_name(heap: &Heap, value: Value) -> String;
```
- `Runtime { pub heap: Heap, hosts: Vec<Box<dyn HostObject>> }` with `Runtime::new()`. All allocating/mutating helpers take `&mut self`; `ref_get` takes `&self`. Exact method names/signatures:
  - `alloc_string(&mut self, s: &str) -> Value`, `alloc_string_utf16(&mut self, units: Vec<u16>) -> Value`, `alloc_decimal(&mut self, value: Decimal) -> Value`, `alloc_array(&mut self, items: Vec<Value>) -> Value`, `alloc_structure(&mut self) -> Value`, `alloc_map(&mut self) -> Value`, `alloc_callable(&mut self, callable: CallableValue) -> Value`, `alloc_module_ref(&mut self, module: u32) -> Value`
  - `add_host(&mut self, host: Box<dyn HostObject>) -> Value` (allocates `HeapObject::Host { id, type_name: host.type_name().to_string() }`; returns `Value::obj(id)`); `host_type_name(&self, id: HostId) -> Option<&str>`
  - `to_bool(&self, value: Value) -> Result<bool, RuntimeError>` (delegates free helper)
  - `binary(&mut self, op: BinOp, left: Value, right: Value) -> Result<Value, RuntimeError>`
  - `unary(&mut self, op: UnOp, value: Value) -> Result<Value, RuntimeError>`
  - `member_get(&mut self, object: Value, name: &str) -> Result<Value, RuntimeError>`
  - `member_set(&mut self, object: Value, name: &str, value: Value) -> Result<(), RuntimeError>`
  - `index_get(&mut self, object: Value, index: Value) -> Result<Value, RuntimeError>`
  - `index_set(&mut self, object: Value, index: Value, value: Value) -> Result<(), RuntimeError>`
  - `call_method(&mut self, receiver: Value, name: &str, args: &[Value]) -> Result<Value, RuntimeError>`
  - `call_builtin(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError>`
  - `make_ref_cell(&mut self, value: Value) -> ObjId`, `make_ref_member(&mut self, object: Value, name: &str) -> ObjId`, `make_ref_index(&mut self, object: Value, index: Value) -> ObjId`
  - `ref_get(&self, reference: Value) -> Result<Value, RuntimeError>` (reference must be `ValueTag::Ref`), `ref_set(&mut self, reference: Value, value: Value) -> Result<(), RuntimeError>`
  - `make_bound_method(&mut self, receiver: Value, name: &str) -> Value`
  - `new_object(&mut self, type_name: &str, args: &[Value]) -> Result<Value, RuntimeError>` (case-insensitive: `массив`/`array`, `структура`/`structure`, `соответствие`/`map`; M2 accepts 0 args or ignores extra args; unknown -> `UnknownType`)
  - `alloc_iterator(&mut self, collection: Value) -> Result<Value, RuntimeError>` (Array snapshot only; other collection -> `Unsupported`), `iterator_next(&mut self, iterator: Value) -> Result<(Value, bool), RuntimeError>` (second bool is `done`, true at exhaustion and value Undefined), `iterator_close(&mut self, iterator: Value) -> Result<(), RuntimeError>` (idempotent; non-iterator -> `TypeMismatch`)
  - `global_property(&self, name: &str) -> Result<Value, RuntimeError>` (none -> `UnknownMember`; optional helper for VM `GlobalProperty`)
- `type_name` labels exactly: `"Неопределено"`, `"Null"`, `"Булево"`, `"Число"`, `"Строка"`, `"Дата"`, `"Массив"`, `"Структура"`, `"Соответствие"`, `"Объект"`, `"Ссылка"`, and `HeapObject::Host { type_name, .. }` returns that string. `type_name`/`value_to_string` for host use the stored `HeapObject::Host.type_name` (no host table access).

- [ ] **Step 1: Write failing runtime ops tests**

`crates/bsl-runtime/tests/runtime_ops.rs` covers:
- Int arithmetic `1+2=3`, `7-2=5`, `6*7=42`, `7/2=3` (integer? BSL `/` returns decimal? For ints reference `/` returns decimal number; in goto tests only `+`, `-`, `*` used; define Div for Int with exact integer? Better `7/2`: implement Decimal result? Tests can assert `binary(Div, int(6), int(2)) == int(3)` and Div by zero error; for non-exact use Decimal maybe; specify Int `/` returns Int when divisible else Decimal? Simpler runtime `Div` on Int uses Decimal division with scale ≤ 28 and returns Decimal; test `6/2` numeric equals 3 via values_equal; `Mod` Int; `1/0` -> DivisionByZero. `Add`/`Sub`/`Mul` overflow promotes Decimal; small Int stays Int.
- String `+` concat; equality `Null == Null`, `Undefined == Undefined`, `Null == Undefined` false, `Int(1) == Decimal(1.0)` true, strings content, Bool; comparisons `<`, `<=`, `>`, `>=` on Int; `And`/`Or` on bool; `Not`.
- Truthiness: Bool false, Null/Undefined false, Int 0 false/1 true, Decimal zero false, strings? (define empty false else true; document), objects true.
- Collections:
  - `alloc_array(vec![int(1),int(2)])`: index_get 1 => int1, index_get 2 => int2, out-of-range error; index_set; `member_get(array,"Добавить")` BoundMethod; `call_method(array,"Добавить",&[int(3)])`; `call_method(array,"Количество",&[])` -> 3; `Найти` finds index1 / Undefined; `Очистить`; `Скопировать` independent.
  - Structure field get/set case-insensitive loose? Test `member_set(struct,"Поле",int(5))`, `member_get(struct,"поле")` returns 5; `member_set` replace; `member_get` missing error.
  - Map insert/get by key semantic equality (string keys), delete, count.
- Host object mock:
```rust
struct TestHost { seen: Vec<String> }
impl HostObject for TestHost { ... get_member returns None; call_method echoes args/records; }
```
`add_host` returns Obj; `member_get(host, "Метод")` yields BoundMethod; `call_method(host_obj, ...)` or VM style BoundMethod call tested (Runtime doesn't expose call bound method directly; assert HeapObject::BoundMethod receiver/name and call `member_get` returns Obj; use heap inspect).
- Refs: `make_ref_cell` -> `Value::ref_value(id)`, ref_get/ref_set; `make_ref_member`/`make_ref_index` get/set reflect underlying array/structure; invalid ref value -> error.
- New objects: `new_object("Массив", &[])` empty array; `"Структура"`; `"Соответствие"`; unknown type error `UnknownType`.
- Builtins: `ТипЗнч` returns exact labels (`"Число"`, `"Строка"`, `"Булево"`, `"Неопределено"`, `"Null"`, `"Массив"`, `"Структура"`, `"Соответствие"`, host.type_name()); `Строка(int(42))=="42"`; `Число("12.5")` Decimal; `СтрДлина("Привет")==6`.
- Iterators: `alloc_iterator(array)` -> `iterator_next` yields values then `(Undefined,true)`; `iterator_close`.
- GC with runtime allocations: after `heap.collect` with roots in array refs survive; strings equality after GC.

- [ ] **Step 2: Run RED** `cargo test -p bsl-runtime --test runtime_ops`.
- [ ] **Step 3: Implement**
  - `ops.rs`: free helpers & `Runtime` binary/unary; numeric handling: `Int`/`Decimal` helpers (`as_decimal`); Int add/sub/mul checked -> `i64::checked_*`, on overflow use Decimal arithmetic; `Div`: rhs zero -> `DivisionByZero`; if both Int and exactly divisible -> Int; otherwise Decimal `div` (scale up to 12 truncating toward zero, tests use `values_equal`); `Mod` Int zero -> `DivisionByZero` (Decimal Mod -> `Unsupported`); `Eq`/`NotEq`: numeric cross-type compare Decimal; bool; null/undefined; strings; Obj/Ref identity (same tag+id); Date compare; mixed types false (not error); `Lt`/`Le`/`Gt`/`Ge` numbers/strings else `TypeMismatch`. `And`/`Or`: `to_bool` both. `Unary Plus`: Int/Decimal returns itself, String parse number else `TypeMismatch`; `Minus`: neg Int (checked i64; overflow decimal) / Decimal; `Not`: `Bool(!to_bool)`. `value_to_string`: Int/Decimal/String/Bool("Истина"/"Ложь")/Null("Null")/Undefined("")/Date/collection labels/host type; `type_name` labels above. Out-of-range array/string index -> `RuntimeError::IndexOutOfBounds`.
  - `collections.rs`: methods dispatch helpers; implement case-insensitive method names/fields; array methods list: `добавить`,`количество`,`очистить`,`скопировать`,`вставить`,`удалить`,`найти`; structure: `вставить`,`удалить`,`свойство`,`количество`; map: `вставить`,`получить`,`удалить`,`количество`,`очистить`; missing args -> `InsufficientArguments`; invalid args -> `TypeMismatch`; `member_get` for collection method names returns BoundMethod allocated via `make_bound_method`; field lookup first for Structure; Host `get_member` then BoundMethod; index access: Array 1-based int (Decimal scale0 accepted; Decimal→int exact), Structure string key, Map semantic key; index_set; iterator over Array snapshot (other collections -> `Unsupported`). When calling hosts/methods, split `Runtime` fields (`let heap = &mut self.heap; let hosts = &mut self.hosts;`) to satisfy the borrow checker; clone `RefTarget`/fields out before mutating heap in `ref_get`/`ref_set`.
  - Builtins as specified; runtime `global_property` not required (VM returns unknown member).
- [ ] **Step 4: GREEN + workspace** tests pass, warning-free.
- [ ] **Step 5: Commit**
```bash
git add crates/bsl-runtime
git commit -m "feat(runtime): add semantic ops, collections, refs, host and builtins"
```

---

### Task 3: `bsl-vm` program metadata and core interpreter

**Files:**
- Create: `crates/bsl-vm/Cargo.toml`, `src/lib.rs`, `src/error.rs`, `src/program.rs`, `src/vm.rs`
- Modify: `Cargo.toml` (workspace member)
- Test: `crates/bsl-vm/tests/vm_core.rs`

**Interfaces (produced):**
- `VmBuildError { pub message: String }` (`Debug, Clone, PartialEq, Eq`, Display/Error); `TraceFrame { pub module: String, pub function: String, pub pc: u32 }` (`Debug, Clone, PartialEq, Eq`); `VmError` (`Debug, Clone, PartialEq, Eq`, Display/Error):
```rust
pub enum VmError {
    BslException { message: String, trace: Vec<TraceFrame> },
    Internal(String),
    UnknownModule { module: String },
    UnknownExport { module: String, export: String },
}
```
- `VmProgram`, `VmModule`, `VmExport`, `VmExportKind` (`Debug, Clone, PartialEq`; `VmExportKind: Debug, Clone, Copy, PartialEq, Eq`); `Vm` with public methods: `Vm::new(program: VmProgram, runtime: Runtime) -> Vm`, `call_export(&mut self, module_name: &str, function_name: &str, args: Vec<Value>) -> Result<Value, VmError>`, `runtime(&self)->&Runtime`, `runtime_mut(&mut self)->&mut Runtime`, `program(&self)->&VmProgram`.
- `VmProgram::from_linked(program: &LinkedProgram, bytecodes: Vec<BytecodeModule>) -> Result<VmProgram, VmBuildError>`; `module(&self, ModuleId)->Option<&VmModule>`; `module_by_name(&self, name)->Option<ModuleId>` (case-insensitive); `export(&self, module, ExportId)->Option<&VmExport>`; `export_by_name(&self, module, name)->Option<&VmExport>` (case-insensitive); `function_for_symbol(&self, module, symbol)->Option<FuncId>`; `entry_function(&self, module)->FuncId`.
  - `pub struct VmModule { pub id: ModuleId, pub name: String, pub bytecode: BytecodeModule, pub exports: Vec<VmExport>, pub symbol_functions: HashMap<SymbolId, FuncId>, pub global_symbols: HashMap<SymbolId, GlobalId> }`.
  - `pub struct VmExport { pub id: ExportId, pub name: String, pub kind: VmExportKind, pub target_symbol: Option<SymbolId> }`; `pub enum VmExportKind { Var, Method }`.
  - `from_linked`: `bytecodes.len() == program.modules.len()`; validate each bytecode via `validate()` (on Err build message listing `code: message`); verify `bytecode.module_id` is `None` or `Some(id)`; module name from `program.module_exports(id).map(|e| e.name)` fallback bytecode.name; exports from `module_exports(id).exports` mapping `ExportKind::{Var,Method}`; symbols maps from bytecode functions (`symbol: Some(s)`) and globals (`symbol`); ensure function/global ids valid; `entry_function` scans functions for name `"$entry"` else id 0 (must exist, error build if missing).
- VM execution for Task 3: `LoadConst`, `LoadSlot`, `StoreSlot`, `This` (dest=Undefined), `ToBool`, `Unary`, `Binary`, `MethodRef`, `GlobalFunctionRef`, `GlobalProperty` (BSL exception "Свойство не найдено"), `ModuleRef` (alloc `HeapObject::ModuleRef`), `ImportedVar`, `ImportedMethodRef`, `MemberGet` (including ModuleRef object export lookup), `MemberSet`, `IndexGet`, `IndexSet`, `Call` (Method/Global/Imported/Dynamic), `New`, `Jump`, `Branch` (through `runtime.to_bool`), `Return`, `Unreachable` (Internal error), plus basic `Raise`/`CatchException`/handler-range landing (single pending exception; Task 4 extends with `caught_stack`, rethrow, cleanup and traces). `RefMake*`/`RefGet`/`RefSet`/`Iterator*` are parsed in the instruction match but return a BSL exception / are completed in Task 4; default-arg thunk evaluation is completed in Task 4. Call `execute_step` on cloned instruction data; never hold a `&Frame`/`&BytecodeInstr` borrow across recursive `call_function` or runtime calls; write results/caller dest back via frame index after calls return. Safepoints happen at the top of each instruction boundary; `Branch` uses `runtime.to_bool`; frames start at `function.entry_pc` and allocate `function.register_count` regs/`function.slots.len()` slots (all `Undefined`).
- Constants conversion: `AirConst` to `Value`:
  - Undefined, Null, Bool, Number (parse i64 if no `.`/`e`/`E` and fits; else `Decimal::parse` + `alloc_decimal`; error -> BSL exception), String (`decode_string_literal` + `alloc_string`; on decode error -> BSL exception), Date (strip surrounding single quotes; accept `YYYYMMDDHHMMSS`, `YYYY-MM-DD`, `YYYY-MM-DD HH:MM:SS` -> civil seconds; failure -> BSL exception; not exercised by first three tests), Omitted -> `Value::omitted()`.
- Constants are decoded on each execution in M2 (no root cache); GC is not run during constant decoding (safepoint only at instruction boundary).
- Calls:
  - Direct Method: map symbol->func via `symbol_functions`; recursive `call_function` wrapper with frames; `Call` writes `dest` if Some.
  - Imported: resolve `module`/export id -> VmExport kind Method -> target_symbol -> function; module globals initialized upfront; call; wrong kind/missing -> BSL exception `UnknownExport` internal? Use BSL exception message.
  - Global: `runtime.call_builtin(name, args)`.
  - Dynamic: callee Value::Obj -> inspect heap (clone data before calling): `HeapObject::BoundMethod { receiver, name }` -> `runtime.call_method(receiver, name, &args)`; `HeapObject::Callable(c)` -> dispatch `ModuleMethod { module, symbol, name }` (resolve symbol in indicated module -> call_function), `ExportMethod { module, export, name }` (resolve export -> call_function), `Builtin { name, .. }` -> `runtime.call_builtin(name, &args)`; `HeapObject::Host` is not directly callable (must be BoundMethod); otherwise BSL exception "Значение не является функцией". Store result in dest if Some.
  - `MethodRef` creates `CallableValue::ModuleMethod { module: current module, symbol, name }`; `GlobalFunctionRef` creates `CallableValue::Builtin { id: id.0, name }`; `ImportedMethodRef` creates `CallableValue::ExportMethod { module, export, name }`. All Callable variants must be implemented in Dynamic dispatch (exhaustive match).
  - `MemberGet`: if object `Value::Obj(id)` and heap object `HeapObject::ModuleRef { module }` -> resolve module export by name: Var -> read exported global (through globals slot storage), Method -> `alloc_callable(ExportMethod {..})`; else error; otherwise `runtime.member_get`. `ModuleRef` allocated by `ModuleRef` instruction via `runtime.alloc_module_ref(module)`.
  - `ImportedVar`: export->target_symbol->global index in target module (`global_symbols`); read global slot; missing -> error; `ImportedMethodRef`: allocate ExportMethod callable; `GlobalProperty`: BSL exception "Свойство не найдено".
  - `New`: resolve type name from `AirNewType::Resolved {name,..}`/`Unresolved {name}`/`Dynamic(reg)` (for Dynamic: `Value::Str` decoded name; other -> BSL exception); `runtime.new_object(name, &args)`; dest.
- Frames/slots/globals:
  - Frame `module`, `func_id`, `pc`, `regs: Vec<Value>` (`register_count`), `slots: Vec<SlotStorage>` (`Value`/`Alias(ObjId)`), `pending_exception: Option<Value>`, `caught_stack: Vec<Value>`; `globals: Vec<Vec<SlotStorage>>` per module (initialized Undefined; roots). `SlotStorage` read/write helpers dispatch `Alias` through `runtime.ref_get`/`ref_set`.
  - `Frame.pc` starts at bytecode function `entry_pc`; `Return` pops frame and returns value; after nested `call_function` returns, write result to caller frame index captured before call (`let fi = self.frames.len()-1; ... self.frames[fi].regs[dest] = result`).
  - Handler lookup: `func.handlers.iter().find(|h| h.start_pc <= pc && pc < h.end_pc).map(|h| h.handler_pc)` (first/disjoint). Runtime errors from executing an instruction at `pc` are converted to BSL throw value `alloc_string(err.to_string())` and go through the same handler lookup at `pc`. `Branch` conditions go through `runtime.to_bool`.
  - `Call` recursive loop: `call_function(&mut self, module, func_id, args) -> Result<Value, StepError>` pushes frame, executes until `Return`/uncaught throw; catches `StepError::Bsl(Throw{value, trace})` at the caller's current `pc` if caller has handler range; otherwise appends `TraceFrame { module: module name, function: function name, pc }`, pops frame, and returns error outward. Returned trace order innermost-first; catch tests in Task 4/6.
- GC safepoint: at top of each instruction in `call_function`, if `self.runtime.heap.gc_stress()` or `instructions_executed % 256 == 0`: build owned roots `Vec<Value>` from all active frames (`regs`, slot `Value`, alias `Value::ref_value`, pending/caught values) and all module globals (same), then `self.runtime.heap.collect(&roots)`. Do not collect inside allocation helpers or while temporary Values are only in Rust locals; GC stress tests validate.
- Module initialization: `ensure_initialized` called at start of `call_export`; for each module id in 0..program.modules.len(): state Uninitialized->Initializing; run entry function (`entry_function(id)`) with no args via `call_function`; on error return; set Initialized. Module IDs are postorder dependencies-first; if module init calls imported function/var in lower-id module it is already initialized; Uninitialized import during init => call `init_module(target)` or error; implement `init_module` lazy helper with Initializing cycle error and call it from `ImportedVar`/imported calls only if needed. Initialization happens before any export invocation; repeating call_export does not rerun `$entry`.
- Error conversion: top-level `call_export` maps `StepError::Internal(msg)` -> `VmError::Internal(msg)`, `StepError::Bsl(Throw{value,trace})` -> `VmError::BslException { message: value_to_string(&self.runtime.heap, value).unwrap_or_else(|_| "Ошибка".into()), trace }`; `Runtime::call_builtin`/member/index errors inside `execute_step` become BSL throws at the current `pc`.
- Internal helper types (private): `enum StepError { Bsl(Throw), Internal(String) }`, `struct Throw { value: Value, trace: Vec<TraceFrame> }`; `Throw` entries carry thrown value plus trace accumulated from inner frames.
- Test helper in `vm_core.rs` (shared with `vm_features.rs`): temp dir files, `ContextRegistry` registering `Массив`, `Структура`, `Соответствие` constructible (plus any builtins a test calls as by-value required params if needed); load files, `bind_graph`, `lower_program`, optimize/encode each module, `VmProgram::from_linked`; helper `run_export(files, module, func, args) -> Result<Value, VmError>` with `Runtime`; inspect via `bsl_runtime::value_to_string(&vm.runtime().heap, value)`. Tests:
  1. arithmetic + if/else + while + return int: `Функция Ф(Знач А) Если А > 1 Тогда Возврат А * 2; Иначе Возврат 1; КонецЕсли; КонецФункции`; call export `Ф` with Int 3 -> Int 6; with 0 -> Int 1. Module file name `main.os`, module name `main`.
  2. procedure/global/helpers: module global updated, function called; returns string equality/value.
  3. cross-module: `lib.os` exports var & function; `main.os` imports `#Использовать lib` and calls `lib.Ф` / reads `lib.Г`; assert; verify `$entry` module initialization order.
  4. New Array + dynamic method + index (block-form BSL):
     `Функция Ф() Экспорт\n    А = Новый Массив;\n    А.Добавить(1);\n    А.Добавить(2);\n    Возврат А[2];\nКонецФункции` -> Int 2 (tests runtime array, bound method, dynamic call, index).
  5. module init `$entry`: top-level global initialization statement e.g. `Перем Г;\nГ = 5;` then export function returns Г; ensure entry ran once (module init runs `$entry` once).
  6. runtime error becomes BSL exception: `Функция Ф() Экспорт\n    Возврат 1 / 0;\nКонецФункции` -> `VmError::BslException` with nonempty message; caught division by zero test is in Task 4.
  7. builtins/global calls: `Функция Ф(Знач Х) Экспорт\n    Возврат Строка(Х);\nКонецФункции` with test registry registering `Строка` as by-value required global; assert "5"; also `ТипЗнч`/`СтрДлина` if runtime Task2 done.
- Commit message `feat(vm): add program metadata and register bytecode interpreter`.

---

### Task 4: VM refs/by-ref, exceptions, iterators, default args and stack traces

**Files:**
- Modify: `crates/bsl-vm/src/vm.rs`, `src/error.rs` as needed
- Test: `crates/bsl-vm/tests/vm_features.rs`

**Interfaces (confirmed/added):**
- Full `BytecodeInstr` coverage (all variants from Task 3 plus Task 4): `RefMakeSlot/Member/Index`, `RefGet`, `RefSet`, `IteratorCreate/Next/Close`, `CatchException`, `Raise`, `GlobalProperty` (BSL exception), `ModuleRef`, `Execute`/`AddHandler`/`RemoveHandler` => BSL exception (Unsupported), `This` => `dest = Undefined`.
- Frame fields: `pending_exception: Option<Value>`, `caught_stack: Vec<Value>`. Arg binding: for each `AirParam` index i:
  - get arg if i < args.len() and arg != `Value::omitted()`; otherwise if param.optional: if `default_thunk` Some -> `eval_default_thunk(module, thunk_id)` (execute the thunk function body; whitelist exactly `LoadConst`, optional `Unary`, `Return`; constants use same decoding; any other opcode -> `StepError::Internal`), else Undefined; if required missing/omitted -> BSL exception `"Недостаточно фактических параметров"`.
  - extra args (`args.len() > func.params.len()`) -> BSL exception `"Слишком много фактических параметров"`.
  - if `!param.by_value` and arg is `Value::Ref` (`arg.tag() == ValueTag::Ref`, `arg.heap_obj()`): bind `SlotStorage::Alias(obj_id)`; otherwise `SlotStorage::Value(arg)` (refs for by-value params deref? by-value args won't be ref; if they are, treat as value).
- `RefMakeSlot`: local/global slot if `SlotStorage::Value(v)`: allocate `runtime.make_ref_cell(v)` -> `ObjId`, set slot = `Alias(obj_id)`, dest = `Value::ref_value(obj_id)`; if already Alias reuse; `RefMakeMember`/`Index`: allocate ref with object/name or object/index; `RefGet`/`RefSet`: `runtime.ref_get/ref_set(reference_reg_value, value)`; `SlotGet`/`SlotSet` through `Alias` call runtime ref methods.
- Default arguments: if `args.len() <= param_index` or arg tag `Omitted`: handle optional/default/required as above. Extra args error. `eval_default_thunk` runs thunk ops directly on a temporary register array; whitelist exactly `LoadConst`, `Unary`, `Return`.
- Exception machinery:
  - `handler_for(func, pc) -> Option<Pc>`: first handler with `start_pc <= pc && pc < end_pc`.
  - On `StepError::Bsl(mut throw)` at current `pc` (including errors from nested calls and runtime error conversion): if handler exists -> `frame.pc = handler_pc; frame.pending_exception = Some(throw.value);` do not append trace (caught); continue. Else append `TraceFrame { module name, function name, pc: pc as u32 }` (once per frame) to `throw.trace`; pop frame; return Err.
  - `CatchException { dest }`: let value = frame.pending_exception.take().or_else(|| frame.caught_stack.pop()).unwrap_or(Undefined); frame.caught_stack.push(value); frame.regs[dest]=value.
  - `Raise { value: Some(reg) }` -> BSL throw with frame.regs[reg]; `Raise { value: None }` -> throw `frame.pending_exception.take().or_else(|| frame.caught_stack.pop()).unwrap_or(Undefined)`; both go through handler lookup at `pc` (cleanup handler ranges from AIR can catch/rethrow).
  - `Vm::call_export`: convert final `Throw{value,trace}` to `VmError::BslException { message: runtime.value_to_string(&self.runtime.heap, value).unwrap_or_else(|_| "Ошибка".to_string()), trace }`; Internal -> `VmError::Internal`. Trace order innermost-first; nested `Попытка` catch test and uncaught trace test both required.
- Stack trace test: nested exported `Ф1 -> Ф2 -> raise` (or division by zero) uncaught trace contains `Ф2` and `Ф1` in innermost-first order; a caught `1/0` inside `Попытка` returns catch value (string containing message) and does not propagate; nested try inside except preserves rethrow via `caught_stack` test.
- IteratorCreate: runtime.alloc_iterator(collection); IteratorNext sets `value_dest` and `done_dest` (`Bool`); IteratorClose runtime.iterator_close; foreach over Array test sums elements; return inside ForEach triggers cleanup ops (handler table) and returns value.
- By-ref tests (valid BSL scripts; helper registry registers `Массив`, `Структура`, `Соответствие`). Slot alias:
```bsl
Функция ТестByRef() Экспорт
    А = 1;
    Увеличить(А);
    Возврат А;
КонецФункции
Процедура Увеличить(Счетчик)
    Счетчик = Счетчик + 1;
КонецПроцедуры
```
Expected `call_export("main","ТестByRef", vec![])` -> Int 2. Index by-ref:
```bsl
Процедура Установить(Х)
    Х = 7;
КонецПроцедуры
Функция ТестIndex() Экспорт
    А = Новый Массив;
    А.Добавить(1);
    Установить(А[1]);
    Возврат А[1];
КонецФункции
```
Expected Int 7. Member/Structure:
```bsl
Функция ТестMember() Экспорт
    С = Новый Структура;
    С.Вставить("Поле", 1);
    С.Поле = 5;
    Возврат С.Поле;
КонецФункции
Функция ТестMemberByRef() Экспорт
    С = Новый Структура;
    С.Вставить("Поле", 1);
    УстановитьПоле(С);
    Возврат С.Поле;
КонецФункции
Процедура УстановитьПоле(С)
    С.Поле = 9;
КонецПроцедуры
```
Expected `ТестMember` -> Int 5, `ТестMemberByRef` -> Int 9.
- Default thunk test:
```bsl
Функция Сумма(Знач А = 7, Б = 1) Экспорт
    Возврат А + Б;
КонецФункции
Функция ТестПропуска() Экспорт
    Возврат Сумма(, 5);
КонецФункции
```
`call_export("main","Сумма", vec![])` -> Int 8; `call_export("main","ТестПропуска", vec![])` -> Int 12; `call_export("main","Сумма", vec![int(2), int(3)])` -> Int 5; missing required `Функция Обязательный(А)` called with empty args -> `VmError::BslException` message nonempty. Nonliteral default compiles with diagnostic (not used in conformance compile).
- Unsupported ops maybe test `Выполнить` yields BSL exception? optional.
- GC stress test: set `runtime.heap.set_gc_stress(true)` before `call_export`; run function allocating arrays/strings in a loop (`Новый Массив`, `.Добавить`, concatenation or assignments) and returning length/value; verifies root collection doesn't drop live objects; use existing runtime registry.
- Commit message `feat(vm): implement refs, handlers, iterators, default args and traces`.

---

### Task 5: `bsl-conformance` compile pipeline + standard registry

**Files:**
- Create: `crates/bsl-conformance/Cargo.toml`, `src/lib.rs`, `src/registry.rs`, `src/compile.rs`
- Modify: `Cargo.toml` (workspace member)
- Test: `crates/bsl-conformance/tests/compile.rs`

**Interfaces (produced):**
- `standard_registry() -> bsl_semantics::ContextRegistry`: register types `Массив`/`Array`, `Структура`/`Structure`, `Соответствие`/`Map` constructible true; register global functions with **by-value params** (critical: `ParamInfo::required(...).by_value()` so binder does not emit `HirArgMode::ByRef`/`Value::Ref` for variable args): `ТипЗнч` (1 param `.by_value()`, function=true), `Строка` (1 param `.by_value()`, function=true), `Число` (1 param `.by_value()`, function=true), `СтрДлина` (1 param `.by_value()`, function=true); return registry. Use `MethodInfo`/`PropertyInfo` only as needed; registration order is stable.
- `CompileError` (`Debug`, Display/Error): `#[derive(Debug)] pub enum CompileError { Io(std::io::Error), Diagnostics { stage: &'static str, diagnostics: Vec<Diagnostic> }, Bytecode(String), Build(String) }`; `compile_file(path: &Path) -> Result<VmProgram, CompileError>`.
- Pipeline:
  - `ModuleLoader::new(Vec::new()).load(path)` -> error `Io`; if `graph.diagnostics` non-empty -> `Diagnostics{stage:"module"}`;
  - `bind_graph(&graph, &standard_registry())`; non-empty diagnostics -> `Diagnostics{stage:"bind"}`;
  - `lower_program(&linked)`; non-empty -> `Diagnostics{stage:"lower"}`;
  - verify `lowered.modules.len() == linked.modules.len()`; for each module in `lowered.modules` (index == ModuleId): `let optimized = optimize_module(module)`; `let bytecode = encode_module(&optimized).map_err(|errs| CompileError::Bytecode(format_air_errors(&errs)))?`; `bytecode.validate().map_err(|errs| CompileError::Bytecode(format_bytecode_errors(&errs)))?`; push. (`format_*_errors` joins `"{}: {}"` code/message; no Display assumed.)
  - `VmProgram::from_linked(&linked, bytecodes).map_err(|e| CompileError::Build(e.message))`.
- Tests `compile.rs`:
  - temp script:
```bsl
Перем Г;
Процедура Тест() Экспорт
    А = Новый Массив;
    А.Добавить("ok");
КонецПроцедуры
```
compile_file succeeds; program has module named file stem; export "Тест" kind Method; registry `find_type("Массив")` Some; global functions `ТипЗнч`/`Строка`/`Число`/`СтрДлина` exist with `params[0].by_value == true`.
  - compile script with variable argument to builtin:
```bsl
Функция Тест(Знач Х) Экспорт
    Возврат Строка(Х);
КонецФункции
```
compiles with no diagnostics and AIR/bytecode call target is Global builtin (no bind `sem.not_callable`/arity error); VM execution of this is tested via Task 6 harness or Task 5 may inspect bytecode.
  - unknown type script `Процедура П() А = Новый НеизвестныйТип; КонецПроцедуры` -> Err Diagnostics stage "bind" with code `sem.unknown_type`.
  - parse error file -> Diagnostics stage "module" with code.
  - missing import `#Использовать nonexistent` -> module diagnostics.
  - compile twice yields equal bytecode/disasm? optional.
- Commit message `feat(conformance): add standard registry and compile pipeline`.

---

### Task 6: `bsl-conformance` harness, reference tests, CLI `test`, README

**Files:**
- Create: `crates/bsl-conformance/src/harness.rs`, `src/report.rs`, `src/lib.rs` (exports), `crates/bsl-conformance/tests/harness.rs`, `crates/bsl-conformance/tests/reference_m2.rs`
- Modify: `crates/bsl-cli/Cargo.toml`, `src/main.rs`, create `crates/bsl-cli/tests/test_cli.rs`, `README.md`
- Test: above tests.

**Interfaces (produced):**
- `#[derive(Debug, Default, Clone)] pub struct UnitTestState { pub checks: usize, pub failures: Vec<String>, pub current_test: Option<String> }`; `pub struct UnitTestHost { pub state: Rc<RefCell<UnitTestState>> }` implements `HostObject`:
  - `type_name() == "ЮнитТестирование"`, `get_member` -> None, `set_member` -> `Err(RuntimeError::UnknownMember(name.to_string()))`.
  - `call_method(heap, name, args)` matches Unicode-lowercased `name.to_lowercase()`:
    - `проверить` / `проверитьистину`: arg0 required, truthy via `bsl_runtime::to_bool(heap, arg0)?`; false -> push failure `"Проверка не пройдена"`.
    - `проверитьложь`: arg0 required; true -> failure `"Ожидалось ложное значение"`.
    - `проверитьравенство`: args[0]=expected, args[1]=actual, optional args[2]=comment (`value_to_string` fallback empty); `values_equal(heap, expected, actual)?`; if false push failure `"{comment}: ожидалось '{expected}', получено '{actual}'"` where comment defaults to `"Проверка равенства"`; use `value_to_string` for values.
    - `проверитьнеравенство`: reverse; if equal push failure with same format label `"Проверка неравенства"`.
    - missing required args -> `Err(RuntimeError::InsufficientArguments(name.to_string()))`; unknown -> `Err(RuntimeError::UnknownMethod(name.to_string()))`.
    - increment `state.checks` on each call; borrow `state` in a narrow scope (do not hold `RefCell` borrow across heap calls/returns).
- `#[derive(Debug, Clone)] pub struct TestFailure { pub test: String, pub message: String }`; `#[derive(Debug, Clone)] pub struct TestReport { pub file: PathBuf, pub module: String, pub total_tests: usize, pub passed_tests: usize, pub failed_tests: usize, pub checks: usize, pub failures: Vec<TestFailure> }` and `pub fn ok(&self) -> bool { self.failed_tests == 0 }`.
- `#[derive(Debug)] pub enum RunError { Compile(CompileError), Vm(VmError), InvalidTestList(String) }` Display/Error (no `Io` variant; `compile_file` wraps IO in `CompileError::Io`).
- `pub fn run_test_file(path: &Path) -> Result<TestReport, RunError>`:
  - `module_name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string()`; `let program = compile_file(path).map_err(RunError::Compile)?;`
  - `let mut runtime = Runtime::new(); let state = Rc::new(RefCell::new(UnitTestState::default())); let host_value = runtime.add_host(Box::new(UnitTestHost { state: state.clone() })); let mut vm = Vm::new(program, runtime);`
  - call `vm.call_export(&module_name, "ПолучитьСписокТестов", vec![host_value]).map_err(RunError::Vm)?`; if module not found, `VmError::UnknownModule` maps to RunError::Vm.
  - `extract_test_names(heap: &Heap, value: Value) -> Result<Vec<String>, RunError>`: require `value.tag() == ValueTag::Obj` -> `heap.get(obj)?` `HeapObject::Array(items)`; each item must be `ValueTag::Str` (`item.heap_obj()` -> `HeapObject::String(units)`; `decode_utf16(units)`); any other tag/object -> `RunError::InvalidTestList(...)`. Add an explicit harness test where list contains strings (valid) and a case with wrong type returns `InvalidTestList`.
  - For each test name: set `state.borrow_mut().current_test = Some(name.clone())`; `let before = state.borrow().failures.len();`; `let call_result = vm.call_export(&module_name, &name, Vec::new());`; then narrow borrows:
    - `Ok(_)`: collect `new_failures = state.failures[before..]` into `TestFailure { test: name.clone(), message }` for each; if nonempty test is failed (add entries, failed_tests += 1) else passed_tests += 1. Do not duplicate.
    - `Err(VmError::BslException { message, trace })`: push one `TestFailure { test: name.clone(), message: format_trace(&message, &trace) }`; also keep any assertion failures from this test (collect new failures first); count test failed once.
    - `Err(other)`: return `Err(RunError::Vm(other))`.
    - clear `current_test = None` after each test.
  - `total_tests = names.len(); failed_tests` = count of test names with at least one failure; `passed_tests = total_tests - failed_tests`; `checks = state.borrow().checks`; `failures` may contain multiple entries per test (each failed assertion and/or exception); `module = module_name`.
- `pub fn run_test_files(files: &[PathBuf]) -> Vec<(PathBuf, Result<TestReport, RunError>)>` (calls `run_test_file` per path).
- CLI `bslco test <file-or-dir>...`: collect `.os` files recursively; run each via `bsl_conformance::run_test_file`; print per file `"<file>: <passed>/<total> passed (<checks> checks)"`, failures `"  FAIL <test>: <message>"`, errors `"ERROR <file>: <error>"`; exit 0 iff all reports `ok()` and no errors, 1 if any test failure/error, 2 if no paths/usage. Update `--help` and unknown-command usage to include `test`. Add `bsl-conformance = { path = "../bsl-conformance" }` to bsl-cli deps.
- CLI tests `test_cli.rs`: temp valid test file (valid BSL):
```bsl
Перем юТест;
Функция ПолучитьСписокТестов(ЮнитТестирование) Экспорт
    юТест = ЮнитТестирование;
    ВсеТесты = Новый Массив;
    ВсеТесты.Добавить("ТестПростой");
    Возврат ВсеТесты;
КонецФункции
Процедура ТестПростой() Экспорт
    юТест.ПроверитьРавенство(1 + 1, 2);
КонецПроцедуры
```
`bslco test <file>` exits 0 and stdout contains `"1/1 passed"` and `"1 checks"`; failing script with `юТест.ПроверитьРавенство(1, 2, "сообщение")` exits 1 and stdout contains failure + `"сообщение"`; usage no args exits 2. Existing check tests remain green.
- Reference integration test `tests/reference_m2.rs`:
```rust
use std::path::Path;
use bsl_conformance::run_test_file;

#[test]
#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at OneScript tests directory"]
fn first_reference_tests_pass_on_vm() {
    let root = std::env::var("BSLCO_REFERENCE_TESTS").expect("BSLCO_REFERENCE_TESTS");
    for (file, expected_tests) in [("values-test.os", 1usize), ("example-test.os", 1), ("goto.os", 10)] {
        let report = run_test_file(&Path::new(&root).join(file)).expect("run test file");
        assert_eq!(report.total_tests, expected_tests, "{file}: {report:?}");
        assert_eq!(report.failed_tests, 0, "{file}: {report:?}");
        assert!(report.ok(), "{file}: {report:?}");
    }
}
```
- Inline harness tests `tests/harness.rs`: temp passing test file (like CLI fixture) report 1/1 and checks; failing assertion report includes message/test name and failed_tests==1; test method that throws BSL exception (`А = 1 / 0;`) reported as failed with message; test with one failed assertion then exception records both failure entries but failed_tests==1; valid `ПолучитьСписокТестов` returning strings works; list of non-string content yields `RunError::InvalidTestList`.
- README M2 status bullet and verification commands for `BSLCO_REFERENCE_TESTS=... cargo test -p bsl-conformance --test reference_m2 -- --ignored --nocapture` and `bslco test`; replace M1c status line.
- Commit message `feat(conformance): add UnitTestHost harness, first reference tests and bslco test`.

**Steps:** [ ] write failing tests for Task 6 files and run `cargo test -p bsl-conformance -p bsl-cli` (RED) → implement harness/report/CLI/README → run focused tests → `cargo test --workspace` + reference ignored tests → commit.

---

## M2 Acceptance Checklist

- [ ] `cargo test --workspace` green (prior 164 + new M2 tests), warning-free; parse-all remains green.
- [ ] First reference tests pass on VM via harness: `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-conformance --test reference_m2 -- --ignored --nocapture` -> values-test 1/1, example-test 1/1, goto 10/10.
- [ ] `rustc` value size 16; GC mark/sweep + stress tests; Decimal/String/collections/host/builtins tests green.
- [ ] VM executes all needed bytecode ops; by-ref alias updates caller; try/catch/raise/rethrow/handler ranges; iterators; default thunk; imported vars/calls; module init; trace tests green.
- [ ] Conformance compile pipeline diagnostics and UnitTestHost reporting; CLI `bslco test` exits 0 on green test file, 1 on failing; README M2.
- [ ] No external crates; `bsl-runtime` has no compiler-crate deps; clean-room; out-of-scope ops explicitly error/unsupported.
