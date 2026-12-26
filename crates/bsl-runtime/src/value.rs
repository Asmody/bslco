/// Handle to a heap object: an index into the heap arena plus the slot generation
/// captured at allocation time. A handle whose generation does not match the slot
/// (or whose slot has been freed) is stale and resolves to
/// [`RuntimeError::InvalidHandle`](crate::error::RuntimeError::InvalidHandle).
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

/// ABI-shaped tagged value: exactly 16 bytes (`tag: u8`, padding, `payload: u64`).
/// Heap references are stored only as [`ObjId`] handles.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Value {
    tag: ValueTag,
    payload: u64,
}

impl Value {
    pub const fn undefined() -> Self {
        Self { tag: ValueTag::Undefined, payload: 0 }
    }

    pub const fn null() -> Self {
        Self { tag: ValueTag::Null, payload: 0 }
    }

    pub const fn bool(value: bool) -> Self {
        Self {
            tag: ValueTag::Bool,
            payload: if value { 1 } else { 0 },
        }
    }

    pub const fn int(value: i64) -> Self {
        Self { tag: ValueTag::Int, payload: value as u64 }
    }

    pub const fn decimal(id: ObjId) -> Self {
        Self { tag: ValueTag::Decimal, payload: id.to_handle() }
    }

    pub const fn string(id: ObjId) -> Self {
        Self { tag: ValueTag::Str, payload: id.to_handle() }
    }

    pub const fn date(seconds: i64) -> Self {
        Self { tag: ValueTag::Date, payload: seconds as u64 }
    }

    pub const fn empty_date() -> Self {
        Self { tag: ValueTag::EmptyDate, payload: 0 }
    }

    pub const fn obj(id: ObjId) -> Self {
        Self { tag: ValueTag::Obj, payload: id.to_handle() }
    }

    pub const fn ref_value(id: ObjId) -> Self {
        Self { tag: ValueTag::Ref, payload: id.to_handle() }
    }

    pub const fn omitted() -> Self {
        Self { tag: ValueTag::Omitted, payload: 0 }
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

    pub const fn as_date(self) -> Option<i64> {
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
