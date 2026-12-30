//! Shared C ABI contract between BSL native code and the runtime.
//!
//! This crate is dependency-free and owns the single source of truth for the
//! native-to-runtime contract: [`Value`], [`ObjId`], [`ValueTag`], [`Status`],
//! [`FrameDesc`], the opaque [`Rt`] handle, AOT operation discriminants, and
//! the manifest of runtime helper symbols in [`helpers`] / [`HELPERS`].
//!
//! # Layout
//!
//! [`Value`] is exactly 16 bytes with 8-byte alignment: `tag: ValueTag` (`u8`)
//! at byte offset 0, 7 bytes of padding, and `payload: u64` at byte offset 8.
//! Its fields are private so the runtime and native code cannot depend on
//! anything beyond the tagged constructors and accessors.
//!
//! # Calling convention
//!
//! * Every runtime helper is an `extern "C"`-compatible symbol named `bsl_*`.
//!   On the Rust side helpers use `C-unwind` so an internal panic can propagate
//!   through generated native frames to the guarded runtime boundary
//!   (`bsl_ensure_module` / `bsl_run_test_module`), which records
//!   [`STATUS_INTERNAL`]; BSL-visible failures map to [`STATUS_BSL`].
//! * `Value` values cross the boundary only through pointers: `*const Value`
//!   for inputs, `*mut Value` for outputs. No Rust layout or `Result` crosses
//!   the boundary.
//! * Strings are UTF-8 byte sequences passed as `(*const u8, u32)` without a
//!   terminating NUL. A byte pointer may be null only when its length is 0 and
//!   is then treated as an empty string.
//! * Counts, lengths, indices, and operation codes are `u32`; boolean out flags
//!   are `i32` (0 or 1); statuses are [`Status`] (`i32`).
//! * An `args_ptr` may be null when `argc == 0`. Other pointers required by a
//!   helper must be non-null; a null required pointer produces
//!   [`STATUS_INTERNAL`] from a status-returning helper and is a no-op for a
//!   void-returning helper.
//! * Helper declarations are centralized in [`HELPERS`] so the runtime and the
//!   LLVM emitter cannot drift apart.

/// Handle to a heap object: an index into the heap arena plus the slot
/// generation captured at allocation time. A handle whose generation does not
/// match the slot (or whose slot has been freed) is stale and rejected by the
/// runtime as an invalid handle.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObjId {
    pub index: u32,
    pub generation: u32,
}

impl ObjId {
    /// Packs the handle into the 64-bit payload of a [`Value`].
    pub const fn to_handle(self) -> u64 {
        ((self.generation as u64) << 32) | self.index as u64
    }

    /// Unpacks a handle previously stored by [`ObjId::to_handle`].
    pub const fn from_handle(handle: u64) -> Self {
        Self {
            index: handle as u32,
            generation: (handle >> 32) as u32,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueTag {
    Undefined = 0,
    Null = 1,
    Bool = 2,
    Int = 3,
    Decimal = 4,
    Str = 5,
    Date = 6,
    EmptyDate = 7,
    Obj = 8,
    Ref = 9,
    Omitted = 10,
}

/// Date-time resolution shared by BSL date values: one tick is 0.0001 s, so a
/// whole second is [`DATE_TICKS_PER_SECOND`] ticks.
pub const DATE_TICKS_PER_SECOND: i64 = 10_000;

/// ABI-shaped tagged value: exactly 16 bytes (`tag: u8`, padding, `payload: u64`).
/// Heap references are stored only as [`ObjId`] handles.
///
/// `Date` payloads store signed epoch ticks at 0.0001-second resolution (see
/// [`DATE_TICKS_PER_SECOND`]) rather than whole seconds. [`Value::date`]
/// accepts whole seconds and clamps them to the representable whole-second
/// range before converting to ticks so extreme inputs never overflow;
/// [`Value::date_ticks`] stores an exact tick payload. [`Value::as_date`]
/// returns the whole seconds via `ticks.div_euclid(DATE_TICKS_PER_SECOND)`,
/// while [`Value::as_date_ticks`] exposes the exact tick payload.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Value {
    tag: ValueTag,
    payload: u64,
}

impl Value {
    pub const fn undefined() -> Self {
        Self {
            tag: ValueTag::Undefined,
            payload: 0,
        }
    }

    pub const fn null() -> Self {
        Self {
            tag: ValueTag::Null,
            payload: 0,
        }
    }

    pub const fn bool(value: bool) -> Self {
        Self {
            tag: ValueTag::Bool,
            payload: if value { 1 } else { 0 },
        }
    }

    pub const fn int(value: i64) -> Self {
        Self {
            tag: ValueTag::Int,
            payload: value as u64,
        }
    }

    pub const fn decimal(id: ObjId) -> Self {
        Self {
            tag: ValueTag::Decimal,
            payload: id.to_handle(),
        }
    }

    pub const fn string(id: ObjId) -> Self {
        Self {
            tag: ValueTag::Str,
            payload: id.to_handle(),
        }
    }

    /// Creates a `Date` value from whole epoch seconds.
    ///
    /// Seconds are clamped to the representable whole-second tick range
    /// (`i64::MIN / DATE_TICKS_PER_SECOND ..= i64::MAX / DATE_TICKS_PER_SECOND`)
    /// before multiplying by [`DATE_TICKS_PER_SECOND`]; the bounds use
    /// const-safe integer division so the multiplication itself cannot overflow.
    pub const fn date(seconds: i64) -> Self {
        let min_seconds = i64::MIN / DATE_TICKS_PER_SECOND;
        let max_seconds = i64::MAX / DATE_TICKS_PER_SECOND;
        let clamped = if seconds < min_seconds {
            min_seconds
        } else if seconds > max_seconds {
            max_seconds
        } else {
            seconds
        };
        Self {
            tag: ValueTag::Date,
            payload: (clamped * DATE_TICKS_PER_SECOND) as u64,
        }
    }

    /// Creates a `Date` value from an exact signed tick payload.
    pub const fn date_ticks(ticks: i64) -> Self {
        Self {
            tag: ValueTag::Date,
            payload: ticks as u64,
        }
    }

    pub const fn empty_date() -> Self {
        Self {
            tag: ValueTag::EmptyDate,
            payload: 0,
        }
    }

    pub const fn obj(id: ObjId) -> Self {
        Self {
            tag: ValueTag::Obj,
            payload: id.to_handle(),
        }
    }

    pub const fn ref_value(id: ObjId) -> Self {
        Self {
            tag: ValueTag::Ref,
            payload: id.to_handle(),
        }
    }

    pub const fn omitted() -> Self {
        Self {
            tag: ValueTag::Omitted,
            payload: 0,
        }
    }

    pub const fn tag(self) -> ValueTag {
        self.tag
    }

    pub const fn as_bool(self) -> Option<bool> {
        match self.tag {
            ValueTag::Bool => Some(self.payload != 0),
            _ => None,
        }
    }

    pub const fn as_int(self) -> Option<i64> {
        match self.tag {
            ValueTag::Int => Some(self.payload as i64),
            _ => None,
        }
    }

    pub const fn as_obj(self) -> Option<ObjId> {
        match self.tag {
            ValueTag::Obj => Some(ObjId::from_handle(self.payload)),
            _ => None,
        }
    }

    /// Returns whole seconds for a `Date` value, truncating fractional ticks
    /// with Euclidean division so pre-epoch timestamps floor consistently.
    pub const fn as_date(self) -> Option<i64> {
        match self.tag {
            ValueTag::Date => Some((self.payload as i64).div_euclid(DATE_TICKS_PER_SECOND)),
            _ => None,
        }
    }

    /// Returns the exact tick payload of a `Date` value.
    pub const fn as_date_ticks(self) -> Option<i64> {
        match self.tag {
            ValueTag::Date => Some(self.payload as i64),
            _ => None,
        }
    }

    /// Returns the heap handle for value kinds stored on the heap:
    /// `Decimal`, `Str`, `Obj`, and `Ref`.
    pub const fn heap_obj(self) -> Option<ObjId> {
        match self.tag {
            ValueTag::Decimal | ValueTag::Str | ValueTag::Obj | ValueTag::Ref => {
                Some(ObjId::from_handle(self.payload))
            }
            _ => None,
        }
    }

    pub const fn is_heap_ref(self) -> bool {
        matches!(
            self.tag,
            ValueTag::Decimal | ValueTag::Str | ValueTag::Obj | ValueTag::Ref
        )
    }
}

/// Status code returned by status-returning ABI helpers.
///
/// This is a C `int` (`i32`). `0` is success, `1` is a catchable BSL exception
/// stored in the runtime, and `2` is an internal/AOT-unsupported failure that
/// must never be routed through BSL exception handlers.
pub type Status = i32;

/// Success status.
pub const STATUS_OK: Status = 0;
/// A BSL exception is pending in the runtime's current-exception state.
pub const STATUS_BSL: Status = 1;
/// Internal runtime error or AOT-unsupported operation; never catchable in BSL.
pub const STATUS_INTERNAL: Status = 2;

/// Default bound on BSL call depth, shared by the VM and the AOT runtime for
/// VM/AOT parity. Both honor `BSLCO_MAX_CALL_DEPTH` (clamped to
/// `32..=1_048_576`); reading the environment stays in the runtime crates,
/// because this layer must not touch OS services.
pub const DEFAULT_MAX_CALL_DEPTH: usize = 1024;

/// Describes the `Value` slots of a native shadow frame.
///
/// `slots_offset` is reserved for embedding metadata; M4a emitters always pass
/// `0`, and the runtime treats the `slots` pointer given to
/// `bsl_frame_push` as the base of the `slot_count`-element array.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameDesc {
    pub slot_count: u32,
    pub slots_offset: u32,
}

/// Opaque runtime handle passed to native code as `*mut Rt`.
#[repr(C)]
pub struct Rt {
    _private: [u8; 0],
}

/// ABI signature of a compiled BSL module entry point (`C-unwind` so runtime
/// panics can unwind through generated native frames to the guarded runtime
/// boundary; the binary calling convention is the platform C ABI).
///
/// `args` may be null when `argc == 0`; the result is written through `out`
/// when non-null, and the return value is a [`Status`].
pub type NativeEntry = extern "C-unwind" fn(*mut Rt, *const Value, u32, *mut Value) -> Status;

/// One exported module method in a native export table.
///
/// `name_ptr`/`name_len` point at UTF-8 bytes without a terminating NUL.
/// `reserved` is zero; `function` is the compiled module entry point.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NativeExport {
    pub name_ptr: *const u8,
    pub name_len: u32,
    pub reserved: u32,
    pub function: NativeEntry,
}

/// AOT unary-operation discriminator; discriminants match
/// `bsl_syntax::UnaryOp` declaration order.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AotUnaryOp {
    Plus = 0,
    Minus = 1,
    Not = 2,
}

/// AOT binary-operation discriminator; discriminants match
/// `bsl_syntax::BinaryOp` declaration order.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AotBinaryOp {
    Add = 0,
    Sub = 1,
    Mul = 2,
    Div = 3,
    Mod = 4,
    Eq = 5,
    NotEq = 6,
    Lt = 7,
    Le = 8,
    Gt = 9,
    Ge = 10,
    And = 11,
    Or = 12,
}

/// C-level parameter/return type used by the helper manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbiType {
    /// C `void`.
    Void,
    /// C `int32_t` status (`Status`).
    Status,
    /// Unsigned 32-bit integer (counts, lengths, indices, op codes).
    U32,
    /// `*mut Rt`.
    PtrMutRt,
    /// `*const Value`.
    PtrConstValue,
    /// `*mut Value`.
    PtrMutValue,
    /// `*const u8` pointing at UTF-8 bytes (not NUL-terminated).
    PtrConstU8,
    /// `*mut i32` boolean output flag.
    PtrMutI32,
    /// `*const FrameDesc`.
    PtrConstFrameDesc,
    /// `*const NativeExport` table pointer.
    PtrConstNativeExport,
    /// Pointer to a `C-unwind` module entry function (platform C ABI).
    NativeEntry,
}

/// One named parameter in a [`HelperSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelperParam {
    /// Parameter name as documented in the ABI.
    pub name: &'static str,
    /// C-level parameter type.
    pub ty: AbiType,
}

impl HelperParam {
    pub const fn new(name: &'static str, ty: AbiType) -> Self {
        Self { name, ty }
    }
}

/// Name and C signature of one runtime ABI helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelperSpec {
    /// Exported C symbol name (`bsl_*`).
    pub name: &'static str,
    /// Parameters in call order.
    pub params: &'static [HelperParam],
    /// Return type.
    pub ret: AbiType,
}

/// Names and C signatures of all runtime ABI helpers.
///
/// No helper implementations live in this crate; `bsl-runtime` exports the
/// matching `C-unwind` functions (platform C ABI symbols) and `bsl-llvm` emits
/// declarations from this manifest.
pub mod helpers {
    use super::{AbiType, HelperParam, HelperSpec};

    /// `bsl_rt_new(module_count: u32) -> *mut Rt`.
    /// Allocates a runtime, installs standard globals, and applies `BSLCO_GC_STRESS=1`.
    pub const RT_NEW: HelperSpec = HelperSpec {
        name: "bsl_rt_new",
        params: &[HelperParam::new("module_count", AbiType::U32)],
        ret: AbiType::PtrMutRt,
    };

    /// `bsl_rt_free(rt)`.
    /// Releases a runtime created by `bsl_rt_new`; null is a no-op.
    pub const RT_FREE: HelperSpec = HelperSpec {
        name: "bsl_rt_free",
        params: &[HelperParam::new("rt", AbiType::PtrMutRt)],
        ret: AbiType::Void,
    };

    /// `bsl_rt_register_module(rt, module_id, global_count, entry) -> Status`.
    /// Registers a module's global count and native entry pointer.
    pub const RT_REGISTER_MODULE: HelperSpec = HelperSpec {
        name: "bsl_rt_register_module",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("module_id", AbiType::U32),
            HelperParam::new("global_count", AbiType::U32),
            HelperParam::new("entry", AbiType::NativeEntry),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_ensure_module(rt, module_id) -> Status`.
    /// Runs module initialization at most once, in dependency order.
    pub const ENSURE_MODULE: HelperSpec = HelperSpec {
        name: "bsl_ensure_module",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("module_id", AbiType::U32),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_rt_flush_output(rt)`.
    /// Writes the captured `Сообщить` output buffer to stdout and clears it.
    pub const RT_FLUSH_OUTPUT: HelperSpec = HelperSpec {
        name: "bsl_rt_flush_output",
        params: &[HelperParam::new("rt", AbiType::PtrMutRt)],
        ret: AbiType::Void,
    };

    /// `bsl_rt_print_exception(rt)`.
    /// Writes the current exception or internal-error description to stderr.
    pub const RT_PRINT_EXCEPTION: HelperSpec = HelperSpec {
        name: "bsl_rt_print_exception",
        params: &[HelperParam::new("rt", AbiType::PtrMutRt)],
        ret: AbiType::Void,
    };

    /// `bsl_rt_set_script_path(rt, path_ptr, path_len) -> Status`.
    /// Stores UTF-8 script path metadata for `ТекущийСценарий()`.
    pub const RT_SET_SCRIPT_PATH: HelperSpec = HelperSpec {
        name: "bsl_rt_set_script_path",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("path_ptr", AbiType::PtrConstU8),
            HelperParam::new("path_len", AbiType::U32),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_run_test_module(rt, exports_ptr, exports_len) -> Status`.
    /// Runs `ПолучитьСписокТестов` and every exported test method, emitting
    /// `AOT-FAIL`/`AOT-REPORT` lines.
    pub const RUN_TEST_MODULE: HelperSpec = HelperSpec {
        name: "bsl_run_test_module",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("exports_ptr", AbiType::PtrConstNativeExport),
            HelperParam::new("exports_len", AbiType::U32),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_frame_push(rt, slots, desc)`.
    /// Registers a shadow frame covering `desc.slot_count` values at `slots`
    /// and counts the BSL call depth: returns [`STATUS_BSL`] with a
    /// "превышена максимальная глубина вызовов" exception past the limit, so
    /// unbounded recursion raises a catchable BSL exception instead of
    /// overflowing the native stack. A null `slots` pointer is allowed when
    /// `slot_count == 0`.
    pub const FRAME_PUSH: HelperSpec = HelperSpec {
        name: "bsl_frame_push",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("slots", AbiType::PtrMutValue),
            HelperParam::new("desc", AbiType::PtrConstFrameDesc),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_frame_pop(rt)`.
    /// Removes the most recently pushed shadow frame.
    pub const FRAME_POP: HelperSpec = HelperSpec {
        name: "bsl_frame_pop",
        params: &[HelperParam::new("rt", AbiType::PtrMutRt)],
        ret: AbiType::Void,
    };

    /// `bsl_safepoint(rt)`.
    /// GC safepoint; collects on GC stress or periodic threshold.
    pub const SAFEPOINT: HelperSpec = HelperSpec {
        name: "bsl_safepoint",
        params: &[HelperParam::new("rt", AbiType::PtrMutRt)],
        ret: AbiType::Void,
    };

    /// `bsl_local_get(rt, slots_base, slot_index, out) -> Status`.
    /// Reads a named local slot, dereferencing alias `Ref` values.
    pub const LOCAL_GET: HelperSpec = HelperSpec {
        name: "bsl_local_get",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("slots_base", AbiType::PtrMutValue),
            HelperParam::new("slot_index", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_local_set(rt, slots_base, slot_index, value) -> Status`.
    /// Writes a named local slot, dereferencing alias `Ref` values.
    pub const LOCAL_SET: HelperSpec = HelperSpec {
        name: "bsl_local_set",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("slots_base", AbiType::PtrMutValue),
            HelperParam::new("slot_index", AbiType::U32),
            HelperParam::new("value", AbiType::PtrConstValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_global_get(rt, module_id, global_index, out) -> Status`.
    /// Reads a module global, dereferencing alias `Ref` values.
    pub const GLOBAL_GET: HelperSpec = HelperSpec {
        name: "bsl_global_get",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("module_id", AbiType::U32),
            HelperParam::new("global_index", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_global_set(rt, module_id, global_index, value) -> Status`.
    /// Writes a module global, dereferencing alias `Ref` values.
    pub const GLOBAL_SET: HelperSpec = HelperSpec {
        name: "bsl_global_set",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("module_id", AbiType::U32),
            HelperParam::new("global_index", AbiType::U32),
            HelperParam::new("value", AbiType::PtrConstValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_ref_make_local(rt, slots_base, slot_index, out) -> Status`.
    /// Returns an existing alias or wraps the slot value in a new ref cell.
    pub const REF_MAKE_LOCAL: HelperSpec = HelperSpec {
        name: "bsl_ref_make_local",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("slots_base", AbiType::PtrMutValue),
            HelperParam::new("slot_index", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_ref_make_global(rt, module_id, global_index, out) -> Status`.
    /// Returns an existing alias or wraps the global value in a new ref cell.
    pub const REF_MAKE_GLOBAL: HelperSpec = HelperSpec {
        name: "bsl_ref_make_global",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("module_id", AbiType::U32),
            HelperParam::new("global_index", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_ref_make_member(rt, object, name_ptr, name_len, out) -> Status`.
    /// Creates a reference value targeting a named member.
    pub const REF_MAKE_MEMBER: HelperSpec = HelperSpec {
        name: "bsl_ref_make_member",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("object", AbiType::PtrConstValue),
            HelperParam::new("name_ptr", AbiType::PtrConstU8),
            HelperParam::new("name_len", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_ref_make_index(rt, object, index, out) -> Status`.
    /// Creates a reference value targeting an index.
    pub const REF_MAKE_INDEX: HelperSpec = HelperSpec {
        name: "bsl_ref_make_index",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("object", AbiType::PtrConstValue),
            HelperParam::new("index", AbiType::PtrConstValue),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_ref_get(rt, reference, out) -> Status`.
    /// Dereferences a reference value into `out`.
    pub const REF_GET: HelperSpec = HelperSpec {
        name: "bsl_ref_get",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("reference", AbiType::PtrConstValue),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_ref_set(rt, reference, value) -> Status`.
    /// Assigns through a reference value.
    pub const REF_SET: HelperSpec = HelperSpec {
        name: "bsl_ref_set",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("reference", AbiType::PtrConstValue),
            HelperParam::new("value", AbiType::PtrConstValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_const_string(rt, raw_ptr, raw_len, out) -> Status`.
    /// Decodes a raw string literal using the shared BSL literal rules.
    pub const CONST_STRING: HelperSpec = HelperSpec {
        name: "bsl_const_string",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("raw_ptr", AbiType::PtrConstU8),
            HelperParam::new("raw_len", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_const_number(rt, raw_ptr, raw_len, out) -> Status`.
    /// Decodes a number literal using the shared integer/decimal rules.
    pub const CONST_NUMBER: HelperSpec = HelperSpec {
        name: "bsl_const_number",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("raw_ptr", AbiType::PtrConstU8),
            HelperParam::new("raw_len", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_const_date(rt, raw_ptr, raw_len, out) -> Status`.
    /// Decodes a date literal using the shared date rules.
    pub const CONST_DATE: HelperSpec = HelperSpec {
        name: "bsl_const_date",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("raw_ptr", AbiType::PtrConstU8),
            HelperParam::new("raw_len", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_unary(rt, op, operand, out) -> Status`.
    /// Applies an [`super::AotUnaryOp`] discriminator.
    pub const UNARY: HelperSpec = HelperSpec {
        name: "bsl_unary",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("op", AbiType::U32),
            HelperParam::new("operand", AbiType::PtrConstValue),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_binary(rt, op, left, right, out) -> Status`.
    /// Applies an [`super::AotBinaryOp`] discriminator.
    pub const BINARY: HelperSpec = HelperSpec {
        name: "bsl_binary",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("op", AbiType::U32),
            HelperParam::new("left", AbiType::PtrConstValue),
            HelperParam::new("right", AbiType::PtrConstValue),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_to_bool(rt, value, out_flag) -> Status`.
    /// Converts a `Value` to BSL truthiness, writing 0 or 1 to `out_flag`.
    pub const TO_BOOL: HelperSpec = HelperSpec {
        name: "bsl_to_bool",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("value", AbiType::PtrConstValue),
            HelperParam::new("out_flag", AbiType::PtrMutI32),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_condition(rt, value, out_flag) -> Status`.
    /// Evaluates any value as a BSL condition, writing 0 or 1 to `out_flag`.
    pub const CONDITION: HelperSpec = HelperSpec {
        name: "bsl_condition",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("value", AbiType::PtrConstValue),
            HelperParam::new("out_flag", AbiType::PtrMutI32),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_new(rt, type_ptr, type_len, args_ptr, argc, out) -> Status`.
    /// Constructs a runtime type by UTF-8 name with arguments.
    pub const NEW: HelperSpec = HelperSpec {
        name: "bsl_new",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("type_ptr", AbiType::PtrConstU8),
            HelperParam::new("type_len", AbiType::U32),
            HelperParam::new("args_ptr", AbiType::PtrConstValue),
            HelperParam::new("argc", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_member_get(rt, object, name_ptr, name_len, out) -> Status`.
    /// Reads a named member from an object value.
    pub const MEMBER_GET: HelperSpec = HelperSpec {
        name: "bsl_member_get",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("object", AbiType::PtrConstValue),
            HelperParam::new("name_ptr", AbiType::PtrConstU8),
            HelperParam::new("name_len", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_member_set(rt, object, name_ptr, name_len, value) -> Status`.
    /// Writes a named member on an object value.
    pub const MEMBER_SET: HelperSpec = HelperSpec {
        name: "bsl_member_set",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("object", AbiType::PtrConstValue),
            HelperParam::new("name_ptr", AbiType::PtrConstU8),
            HelperParam::new("name_len", AbiType::U32),
            HelperParam::new("value", AbiType::PtrConstValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_index_get(rt, object, index, out) -> Status`.
    /// Reads an indexed element from an object value.
    pub const INDEX_GET: HelperSpec = HelperSpec {
        name: "bsl_index_get",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("object", AbiType::PtrConstValue),
            HelperParam::new("index", AbiType::PtrConstValue),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_index_set(rt, object, index, value) -> Status`.
    /// Writes an indexed element on an object value.
    pub const INDEX_SET: HelperSpec = HelperSpec {
        name: "bsl_index_set",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("object", AbiType::PtrConstValue),
            HelperParam::new("index", AbiType::PtrConstValue),
            HelperParam::new("value", AbiType::PtrConstValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_iterator_create(rt, collection, out) -> Status`.
    /// Creates an iterator value for a collection.
    pub const ITERATOR_CREATE: HelperSpec = HelperSpec {
        name: "bsl_iterator_create",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("collection", AbiType::PtrConstValue),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_iterator_next(rt, iterator, out_value, out_done) -> Status`.
    /// Advances an iterator; writes the element to `out_value` and a bool
    /// `Value` to `out_done`.
    pub const ITERATOR_NEXT: HelperSpec = HelperSpec {
        name: "bsl_iterator_next",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("iterator", AbiType::PtrConstValue),
            HelperParam::new("out_value", AbiType::PtrMutValue),
            HelperParam::new("out_done", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_iterator_close(rt, iterator) -> Status`.
    /// Closes an iterator and releases its resources.
    pub const ITERATOR_CLOSE: HelperSpec = HelperSpec {
        name: "bsl_iterator_close",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("iterator", AbiType::PtrConstValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_global_property(rt, name_ptr, name_len, out) -> Status`.
    /// Reads a global runtime property by UTF-8 name.
    pub const GLOBAL_PROPERTY: HelperSpec = HelperSpec {
        name: "bsl_global_property",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("name_ptr", AbiType::PtrConstU8),
            HelperParam::new("name_len", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_call_builtin(rt, name_ptr, name_len, args_ptr, argc, out) -> Status`.
    /// Invokes a global builtin by UTF-8 name; VM-only builtins return
    /// `STATUS_INTERNAL`.
    pub const CALL_BUILTIN: HelperSpec = HelperSpec {
        name: "bsl_call_builtin",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("name_ptr", AbiType::PtrConstU8),
            HelperParam::new("name_len", AbiType::U32),
            HelperParam::new("args_ptr", AbiType::PtrConstValue),
            HelperParam::new("argc", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_call_dynamic(rt, callee, args_ptr, argc, out) -> Status`.
    /// Invokes a dynamic callable value; unsupported callables return
    /// `STATUS_INTERNAL`.
    pub const CALL_DYNAMIC: HelperSpec = HelperSpec {
        name: "bsl_call_dynamic",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("callee", AbiType::PtrConstValue),
            HelperParam::new("args_ptr", AbiType::PtrConstValue),
            HelperParam::new("argc", AbiType::U32),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_raise_value(rt, value) -> Status`.
    /// Raises a value as the current BSL exception and returns `STATUS_BSL`.
    pub const RAISE_VALUE: HelperSpec = HelperSpec {
        name: "bsl_raise_value",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("value", AbiType::PtrConstValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_raise_value_at(rt, value, module_ptr, module_len, line, source_ptr, source_len) -> Status`.
    /// Raises an explicit BSL value as a located ErrorInfo and returns `STATUS_BSL`.
    pub const RAISE_VALUE_AT: HelperSpec = HelperSpec {
        name: "bsl_raise_value_at",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("value", AbiType::PtrConstValue),
            HelperParam::new("module_ptr", AbiType::PtrConstU8),
            HelperParam::new("module_len", AbiType::U32),
            HelperParam::new("line", AbiType::U32),
            HelperParam::new("source_ptr", AbiType::PtrConstU8),
            HelperParam::new("source_len", AbiType::U32),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_raise_message(rt, msg_ptr, msg_len) -> Status`.
    /// Raises a string exception from UTF-8 text and returns `STATUS_BSL`.
    pub const RAISE_MESSAGE: HelperSpec = HelperSpec {
        name: "bsl_raise_message",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("msg_ptr", AbiType::PtrConstU8),
            HelperParam::new("msg_len", AbiType::U32),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_raise_current(rt) -> Status`.
    /// Re-raises the current exception or top caught exception without popping it.
    pub const RAISE_CURRENT: HelperSpec = HelperSpec {
        name: "bsl_raise_current",
        params: &[HelperParam::new("rt", AbiType::PtrMutRt)],
        ret: AbiType::Status,
    };

    /// `bsl_catch_exception(rt, out) -> Status`.
    /// Pushes the pending/current exception onto the caught stack and returns it.
    pub const CATCH_EXCEPTION: HelperSpec = HelperSpec {
        name: "bsl_catch_exception",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Status,
    };

    /// `bsl_end_try(rt)`.
    /// Pops one caught-exception scope at normal exit from a handler.
    pub const END_TRY: HelperSpec = HelperSpec {
        name: "bsl_end_try",
        params: &[HelperParam::new("rt", AbiType::PtrMutRt)],
        ret: AbiType::Void,
    };

    /// `bsl_current_exception_value(rt, out)`.
    /// Writes the top caught exception, else the current exception, to `out`.
    pub const CURRENT_EXCEPTION_VALUE: HelperSpec = HelperSpec {
        name: "bsl_current_exception_value",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("out", AbiType::PtrMutValue),
        ],
        ret: AbiType::Void,
    };

    /// `bsl_fail_internal(rt, msg_ptr, msg_len) -> Status`.
    /// Records a deterministic internal-error message and returns `STATUS_INTERNAL`.
    pub const FAIL_INTERNAL: HelperSpec = HelperSpec {
        name: "bsl_fail_internal",
        params: &[
            HelperParam::new("rt", AbiType::PtrMutRt),
            HelperParam::new("msg_ptr", AbiType::PtrConstU8),
            HelperParam::new("msg_len", AbiType::U32),
        ],
        ret: AbiType::Status,
    };

    /// All runtime ABI helpers in canonical declaration order.
    pub const ALL: &[HelperSpec] = &[
        RT_NEW,
        RT_FREE,
        RT_REGISTER_MODULE,
        ENSURE_MODULE,
        RT_FLUSH_OUTPUT,
        RT_PRINT_EXCEPTION,
        RT_SET_SCRIPT_PATH,
        RUN_TEST_MODULE,
        FRAME_PUSH,
        FRAME_POP,
        SAFEPOINT,
        LOCAL_GET,
        LOCAL_SET,
        GLOBAL_GET,
        GLOBAL_SET,
        REF_MAKE_LOCAL,
        REF_MAKE_GLOBAL,
        REF_MAKE_MEMBER,
        REF_MAKE_INDEX,
        REF_GET,
        REF_SET,
        CONST_STRING,
        CONST_NUMBER,
        CONST_DATE,
        UNARY,
        BINARY,
        TO_BOOL,
        CONDITION,
        NEW,
        MEMBER_GET,
        MEMBER_SET,
        INDEX_GET,
        INDEX_SET,
        ITERATOR_CREATE,
        ITERATOR_NEXT,
        ITERATOR_CLOSE,
        GLOBAL_PROPERTY,
        CALL_BUILTIN,
        CALL_DYNAMIC,
        RAISE_VALUE,
        RAISE_VALUE_AT,
        RAISE_MESSAGE,
        RAISE_CURRENT,
        CATCH_EXCEPTION,
        END_TRY,
        CURRENT_EXCEPTION_VALUE,
        FAIL_INTERNAL,
    ];
}

pub use helpers::ALL as HELPERS;

/// Looks up a runtime helper by its exact C symbol name.
pub fn find_helper(name: &str) -> Option<&'static HelperSpec> {
    HELPERS.iter().find(|spec| spec.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of, size_of};

    fn type_name(ty: AbiType) -> &'static str {
        match ty {
            AbiType::Void => "void",
            AbiType::Status => "Status",
            AbiType::U32 => "u32",
            AbiType::PtrMutRt => "*mut Rt",
            AbiType::PtrConstValue => "*const Value",
            AbiType::PtrMutValue => "*mut Value",
            AbiType::PtrConstU8 => "*const u8",
            AbiType::PtrMutI32 => "*mut i32",
            AbiType::PtrConstFrameDesc => "*const FrameDesc",
            AbiType::PtrConstNativeExport => "*const NativeExport",
            AbiType::NativeEntry => "NativeEntry",
        }
    }

    fn render(spec: &HelperSpec) -> String {
        let params = spec
            .params
            .iter()
            .map(|param| format!("{} {}", type_name(param.ty), param.name))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{}({params}) -> {}", spec.name, type_name(spec.ret))
    }

    #[test]
    fn value_layout_is_pinned_to_16_bytes() {
        assert_eq!(size_of::<Value>(), 16);
        assert_eq!(align_of::<Value>(), 8);
        assert_eq!(offset_of!(Value, tag), 0);
        assert_eq!(offset_of!(Value, payload), 8);
        assert_eq!(size_of::<ValueTag>(), 1);
        assert_eq!(align_of::<ValueTag>(), 1);
    }

    #[test]
    fn value_tag_discriminants_are_stable() {
        assert_eq!(ValueTag::Undefined as u8, 0);
        assert_eq!(ValueTag::Null as u8, 1);
        assert_eq!(ValueTag::Bool as u8, 2);
        assert_eq!(ValueTag::Int as u8, 3);
        assert_eq!(ValueTag::Decimal as u8, 4);
        assert_eq!(ValueTag::Str as u8, 5);
        assert_eq!(ValueTag::Date as u8, 6);
        assert_eq!(ValueTag::EmptyDate as u8, 7);
        assert_eq!(ValueTag::Obj as u8, 8);
        assert_eq!(ValueTag::Ref as u8, 9);
        assert_eq!(ValueTag::Omitted as u8, 10);
    }

    #[test]
    fn obj_id_layout_and_handle_round_trip() {
        assert_eq!(size_of::<ObjId>(), 8);
        assert_eq!(align_of::<ObjId>(), 4);
        assert_eq!(offset_of!(ObjId, index), 0);
        assert_eq!(offset_of!(ObjId, generation), 4);

        for id in [
            ObjId {
                index: 0,
                generation: 0,
            },
            ObjId {
                index: 7,
                generation: 3,
            },
            ObjId {
                index: u32::MAX,
                generation: u32::MAX,
            },
            ObjId {
                index: 0xDEAD_BEEF,
                generation: 0x1234_5678,
            },
        ] {
            assert_eq!(ObjId::from_handle(id.to_handle()), id);
        }
        assert_eq!(
            ObjId {
                index: 2,
                generation: 5
            }
            .to_handle(),
            (5u64 << 32) | 2u64
        );
        assert_eq!(
            ObjId::from_handle((9u64 << 32) | 4u64),
            ObjId {
                index: 4,
                generation: 9
            }
        );
    }

    #[test]
    fn value_constructors_and_accessors_round_trip() {
        let undefined = Value::undefined();
        assert_eq!(undefined.tag(), ValueTag::Undefined);
        assert_eq!(undefined.as_bool(), None);
        assert_eq!(undefined.as_int(), None);
        assert_eq!(undefined.as_obj(), None);
        assert_eq!(undefined.as_date(), None);
        assert_eq!(undefined.heap_obj(), None);
        assert!(!undefined.is_heap_ref());

        let null = Value::null();
        assert_eq!(null.tag(), ValueTag::Null);
        assert_eq!(null.heap_obj(), None);

        assert_eq!(Value::bool(true).as_bool(), Some(true));
        assert_eq!(Value::bool(false).as_bool(), Some(false));
        assert_eq!(Value::bool(true).as_int(), None);

        for int in [0, 1, -1, i64::MIN, i64::MAX] {
            let value = Value::int(int);
            assert_eq!(value.tag(), ValueTag::Int);
            assert_eq!(value.as_int(), Some(int));
            assert_eq!(value.as_obj(), None);
            assert_eq!(value.heap_obj(), None);
            assert!(!value.is_heap_ref());
        }

        for seconds in [0, 1, -5, i64::MIN, i64::MAX] {
            let value = Value::date(seconds);
            let clamped = seconds.clamp(
                i64::MIN / DATE_TICKS_PER_SECOND,
                i64::MAX / DATE_TICKS_PER_SECOND,
            );
            assert_eq!(value.tag(), ValueTag::Date);
            assert_eq!(value.as_date(), Some(clamped));
            assert_eq!(value.as_date_ticks(), Some(clamped * DATE_TICKS_PER_SECOND));
            assert_eq!(value.as_int(), None);
            assert_eq!(value.heap_obj(), None);
        }

        let empty_date = Value::empty_date();
        assert_eq!(empty_date.tag(), ValueTag::EmptyDate);
        assert_eq!(empty_date.as_date(), None);
        assert_eq!(empty_date.heap_obj(), None);

        let omitted = Value::omitted();
        assert_eq!(omitted.tag(), ValueTag::Omitted);
        assert_eq!(omitted.heap_obj(), None);
        assert!(!omitted.is_heap_ref());

        let id = ObjId {
            index: 7,
            generation: 3,
        };
        for (value, tag) in [
            (Value::decimal(id), ValueTag::Decimal),
            (Value::string(id), ValueTag::Str),
            (Value::obj(id), ValueTag::Obj),
            (Value::ref_value(id), ValueTag::Ref),
        ] {
            assert_eq!(value.tag(), tag);
            assert_eq!(value.heap_obj(), Some(id));
            assert!(value.is_heap_ref());
        }
        assert_eq!(Value::decimal(id).as_obj(), None);
        assert_eq!(Value::string(id).as_obj(), None);
        assert_eq!(Value::obj(id).as_obj(), Some(id));
        assert_eq!(Value::ref_value(id).as_obj(), None);

        let copy = Value::obj(id);
        assert_eq!(copy, Value::obj(id));
        assert_ne!(Value::obj(id), Value::int(id.index as i64));
        assert_ne!(Value::int(1), Value::int(2));
    }

    #[test]
    fn date_ticks_round_trip_and_clamp_without_overflow() {
        assert_eq!(DATE_TICKS_PER_SECOND, 10_000);

        let max_seconds = i64::MAX / DATE_TICKS_PER_SECOND;
        let min_seconds = i64::MIN / DATE_TICKS_PER_SECOND;
        assert_eq!(
            Value::date(i64::MAX).as_date_ticks(),
            Some(max_seconds * DATE_TICKS_PER_SECOND)
        );
        assert_eq!(
            Value::date(i64::MIN).as_date_ticks(),
            Some(min_seconds * DATE_TICKS_PER_SECOND)
        );
        assert_eq!(Value::date(max_seconds + 1).as_date(), Some(max_seconds));
        assert_eq!(Value::date(min_seconds - 1).as_date(), Some(min_seconds));

        for ticks in [
            0,
            1,
            -1,
            9_999,
            -9_999,
            10_000,
            -10_000,
            12_345,
            -12_345,
            i64::MIN,
            i64::MAX,
        ] {
            let value = Value::date_ticks(ticks);
            assert_eq!(value.tag(), ValueTag::Date);
            assert_eq!(value.as_date_ticks(), Some(ticks));
            assert_eq!(
                value.as_date(),
                Some(ticks.div_euclid(DATE_TICKS_PER_SECOND))
            );
            assert_eq!(value.heap_obj(), None);
        }
        assert_eq!(Value::empty_date().as_date_ticks(), None);
        assert_eq!(Value::int(1).as_date_ticks(), None);
    }

    #[test]
    fn status_constants_and_type_are_i32() {
        assert_eq!(size_of::<Status>(), 4);
        assert_eq!(align_of::<Status>(), 4);
        let ok: Status = STATUS_OK;
        let bsl: Status = STATUS_BSL;
        let internal: Status = STATUS_INTERNAL;
        assert_eq!(ok, 0);
        assert_eq!(bsl, 1);
        assert_eq!(internal, 2);
    }

    #[test]
    fn native_export_layout_is_pinned() {
        assert_eq!(size_of::<NativeExport>(), 24);
        assert_eq!(align_of::<NativeExport>(), 8);
        assert_eq!(offset_of!(NativeExport, name_ptr), 0);
        assert_eq!(offset_of!(NativeExport, name_len), 8);
        assert_eq!(offset_of!(NativeExport, reserved), 12);
        assert_eq!(offset_of!(NativeExport, function), 16);
        assert_eq!(size_of::<NativeEntry>(), size_of::<*const u8>());
    }

    #[test]
    fn frame_desc_layout_is_pinned() {
        assert_eq!(size_of::<FrameDesc>(), 8);
        assert_eq!(align_of::<FrameDesc>(), 4);
        assert_eq!(offset_of!(FrameDesc, slot_count), 0);
        assert_eq!(offset_of!(FrameDesc, slots_offset), 4);
        let desc = FrameDesc {
            slot_count: 12,
            slots_offset: 16,
        };
        assert_eq!(desc.slot_count, 12);
        assert_eq!(desc.slots_offset, 16);
        assert_eq!(
            desc,
            FrameDesc {
                slot_count: 12,
                slots_offset: 16
            }
        );
    }

    #[test]
    fn rt_is_opaque_zero_sized_handle() {
        assert_eq!(size_of::<Rt>(), 0);
        assert_eq!(align_of::<Rt>(), 1);
        assert_eq!(size_of::<*mut Rt>(), size_of::<*const u8>());
    }

    #[test]
    fn aot_operation_discriminants_are_stable() {
        assert_eq!(size_of::<AotUnaryOp>(), 4);
        assert_eq!(align_of::<AotUnaryOp>(), 4);
        assert_eq!(AotUnaryOp::Plus as u32, 0);
        assert_eq!(AotUnaryOp::Minus as u32, 1);
        assert_eq!(AotUnaryOp::Not as u32, 2);

        assert_eq!(size_of::<AotBinaryOp>(), 4);
        assert_eq!(align_of::<AotBinaryOp>(), 4);
        assert_eq!(AotBinaryOp::Add as u32, 0);
        assert_eq!(AotBinaryOp::Sub as u32, 1);
        assert_eq!(AotBinaryOp::Mul as u32, 2);
        assert_eq!(AotBinaryOp::Div as u32, 3);
        assert_eq!(AotBinaryOp::Mod as u32, 4);
        assert_eq!(AotBinaryOp::Eq as u32, 5);
        assert_eq!(AotBinaryOp::NotEq as u32, 6);
        assert_eq!(AotBinaryOp::Lt as u32, 7);
        assert_eq!(AotBinaryOp::Le as u32, 8);
        assert_eq!(AotBinaryOp::Gt as u32, 9);
        assert_eq!(AotBinaryOp::Ge as u32, 10);
        assert_eq!(AotBinaryOp::And as u32, 11);
        assert_eq!(AotBinaryOp::Or as u32, 12);
    }

    #[test]
    fn helper_manifest_signatures_are_pinned() {
        let expected = [
            "bsl_rt_new(u32 module_count) -> *mut Rt",
            "bsl_rt_free(*mut Rt rt) -> void",
            "bsl_rt_register_module(*mut Rt rt, u32 module_id, u32 global_count, NativeEntry entry) -> Status",
            "bsl_ensure_module(*mut Rt rt, u32 module_id) -> Status",
            "bsl_rt_flush_output(*mut Rt rt) -> void",
            "bsl_rt_print_exception(*mut Rt rt) -> void",
            "bsl_rt_set_script_path(*mut Rt rt, *const u8 path_ptr, u32 path_len) -> Status",
            "bsl_run_test_module(*mut Rt rt, *const NativeExport exports_ptr, u32 exports_len) -> Status",
            "bsl_frame_push(*mut Rt rt, *mut Value slots, *const FrameDesc desc) -> Status",
            "bsl_frame_pop(*mut Rt rt) -> void",
            "bsl_safepoint(*mut Rt rt) -> void",
            "bsl_local_get(*mut Rt rt, *mut Value slots_base, u32 slot_index, *mut Value out) -> Status",
            "bsl_local_set(*mut Rt rt, *mut Value slots_base, u32 slot_index, *const Value value) -> Status",
            "bsl_global_get(*mut Rt rt, u32 module_id, u32 global_index, *mut Value out) -> Status",
            "bsl_global_set(*mut Rt rt, u32 module_id, u32 global_index, *const Value value) -> Status",
            "bsl_ref_make_local(*mut Rt rt, *mut Value slots_base, u32 slot_index, *mut Value out) -> Status",
            "bsl_ref_make_global(*mut Rt rt, u32 module_id, u32 global_index, *mut Value out) -> Status",
            "bsl_ref_make_member(*mut Rt rt, *const Value object, *const u8 name_ptr, u32 name_len, *mut Value out) -> Status",
            "bsl_ref_make_index(*mut Rt rt, *const Value object, *const Value index, *mut Value out) -> Status",
            "bsl_ref_get(*mut Rt rt, *const Value reference, *mut Value out) -> Status",
            "bsl_ref_set(*mut Rt rt, *const Value reference, *const Value value) -> Status",
            "bsl_const_string(*mut Rt rt, *const u8 raw_ptr, u32 raw_len, *mut Value out) -> Status",
            "bsl_const_number(*mut Rt rt, *const u8 raw_ptr, u32 raw_len, *mut Value out) -> Status",
            "bsl_const_date(*mut Rt rt, *const u8 raw_ptr, u32 raw_len, *mut Value out) -> Status",
            "bsl_unary(*mut Rt rt, u32 op, *const Value operand, *mut Value out) -> Status",
            "bsl_binary(*mut Rt rt, u32 op, *const Value left, *const Value right, *mut Value out) -> Status",
            "bsl_to_bool(*mut Rt rt, *const Value value, *mut i32 out_flag) -> Status",
            "bsl_condition(*mut Rt rt, *const Value value, *mut i32 out_flag) -> Status",
            "bsl_new(*mut Rt rt, *const u8 type_ptr, u32 type_len, *const Value args_ptr, u32 argc, *mut Value out) -> Status",
            "bsl_member_get(*mut Rt rt, *const Value object, *const u8 name_ptr, u32 name_len, *mut Value out) -> Status",
            "bsl_member_set(*mut Rt rt, *const Value object, *const u8 name_ptr, u32 name_len, *const Value value) -> Status",
            "bsl_index_get(*mut Rt rt, *const Value object, *const Value index, *mut Value out) -> Status",
            "bsl_index_set(*mut Rt rt, *const Value object, *const Value index, *const Value value) -> Status",
            "bsl_iterator_create(*mut Rt rt, *const Value collection, *mut Value out) -> Status",
            "bsl_iterator_next(*mut Rt rt, *const Value iterator, *mut Value out_value, *mut Value out_done) -> Status",
            "bsl_iterator_close(*mut Rt rt, *const Value iterator) -> Status",
            "bsl_global_property(*mut Rt rt, *const u8 name_ptr, u32 name_len, *mut Value out) -> Status",
            "bsl_call_builtin(*mut Rt rt, *const u8 name_ptr, u32 name_len, *const Value args_ptr, u32 argc, *mut Value out) -> Status",
            "bsl_call_dynamic(*mut Rt rt, *const Value callee, *const Value args_ptr, u32 argc, *mut Value out) -> Status",
            "bsl_raise_value(*mut Rt rt, *const Value value) -> Status",
            "bsl_raise_value_at(*mut Rt rt, *const Value value, *const u8 module_ptr, u32 module_len, u32 line, *const u8 source_ptr, u32 source_len) -> Status",
            "bsl_raise_message(*mut Rt rt, *const u8 msg_ptr, u32 msg_len) -> Status",
            "bsl_raise_current(*mut Rt rt) -> Status",
            "bsl_catch_exception(*mut Rt rt, *mut Value out) -> Status",
            "bsl_end_try(*mut Rt rt) -> void",
            "bsl_current_exception_value(*mut Rt rt, *mut Value out) -> void",
            "bsl_fail_internal(*mut Rt rt, *const u8 msg_ptr, u32 msg_len) -> Status",
        ];
        let actual: Vec<String> = HELPERS.iter().map(render).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn helper_manifest_entries_are_well_formed_and_retrievable() {
        assert_eq!(HELPERS.len(), 47);
        let mut seen = std::collections::BTreeSet::new();
        for spec in HELPERS {
            assert!(spec.name.starts_with("bsl_"), "{}", spec.name);
            assert!(seen.insert(spec.name), "duplicate helper {}", spec.name);
            assert_eq!(find_helper(spec.name), Some(spec));
            let mut param_names = std::collections::BTreeSet::new();
            for param in spec.params {
                assert!(
                    !param.name.is_empty(),
                    "{} has unnamed parameter",
                    spec.name
                );
                assert_ne!(param.ty, AbiType::Void, "{} has void parameter", spec.name);
                assert!(
                    param_names.insert(param.name),
                    "{} has duplicate parameter {}",
                    spec.name,
                    param.name
                );
            }
        }
        assert_eq!(find_helper("bsl_missing"), None);

        // A native module entry uses the exact C signature from the manifest.
        extern "C-unwind" fn entry(
            _rt: *mut Rt,
            _args: *const Value,
            _argc: u32,
            _out: *mut Value,
        ) -> Status {
            STATUS_OK
        }
        let native: NativeEntry = entry;
        assert_eq!(
            native(
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                std::ptr::null_mut()
            ),
            STATUS_OK
        );
    }
}
