use bsl_semantics::{ExportId, GlobalFunctionId, ModuleId, SymbolId, TypeId};
use bsl_syntax::{Annotation, BinaryOp, Span, UnaryOp};

pub type FuncId = u32;
pub type BlockId = u32;
pub type ValueId = u32;
pub type SlotId = u32;
pub type GlobalId = u32;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AirConst {
    Undefined,
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Date(String),
    Omitted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirSlot {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirGlobal {
    pub name: String,
    pub symbol: SymbolId,
    pub annotations: Vec<Annotation>,
    pub export: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirParam {
    pub slot: SlotId,
    pub name: String,
    pub annotations: Vec<Annotation>,
    pub by_value: bool,
    pub optional: bool,
    /// ID of the zero-argument literal thunk function for an optional default value.
    /// `None` for required params and optional params without a literal default.
    pub default_thunk: Option<FuncId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirFunction {
    pub id: FuncId,
    pub name: String,
    pub symbol: Option<SymbolId>,
    pub annotations: Vec<Annotation>,
    /// `true` for `Функция` declarations (`false` for `Процедура` and
    /// internal entry/thunk functions).
    pub is_function: bool,
    pub params: Vec<AirParam>,
    pub slots: Vec<AirSlot>,
    pub value_count: u32,
    pub entry: BlockId,
    pub blocks: Vec<AirBlock>,
    pub span: Span,
}

/// A basic block. `handler` is true only for exception-handler blocks: `Try`
/// catch blocks (starting with `CatchException`) and iterator cleanup blocks
/// (starting with `IteratorClose` and re-raising). Every `unwind` target must
/// refer to a handler block.
#[derive(Debug, Clone, PartialEq)]
pub struct AirBlock {
    pub id: BlockId,
    pub handler: bool,
    pub ops: Vec<AirOp>,
    pub terminator: AirTerminator,
    pub span: Span,
}

/// A single AIR instruction with its source span.
///
/// `unwind` is set for every instruction that may throw (see `lower::can_throw`),
/// including literal decoding (`Const`), slot access through by-reference
/// aliases (`SlotGet`/`SlotSet`), conversions (`ToBool`), reference/member/index
/// lookups and calls. Instructions not covered by that predicate are strictly
/// non-throwing and always carry `unwind: None`.
#[derive(Debug, Clone, PartialEq)]
pub struct AirOp {
    pub instr: AirInstr,
    pub unwind: Option<BlockId>,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotRef {
    Local(SlotId),
    Global(GlobalId),
}

#[derive(Debug, Clone, PartialEq)]
pub enum AirInstr {
    Const {
        dest: ValueId,
        value: AirConst,
    },
    SlotGet {
        dest: ValueId,
        slot: SlotRef,
    },
    SlotSet {
        slot: SlotRef,
        value: ValueId,
    },
    /// By-reference argument operations. Callee slot binding and copy-in/out are
    /// runtime (M2) responsibilities driven by `AirParam::by_value` together with
    /// reference values; `RefGet`/`RefSet` are provided for the runtime/backend.
    RefMakeSlot {
        dest: ValueId,
        slot: SlotRef,
    },
    RefMakeMember {
        dest: ValueId,
        object: ValueId,
        name: String,
    },
    RefMakeIndex {
        dest: ValueId,
        object: ValueId,
        index: ValueId,
    },
    RefGet {
        dest: ValueId,
        reference: ValueId,
    },
    RefSet {
        reference: ValueId,
        value: ValueId,
    },
    This {
        dest: ValueId,
    },
    ToBool {
        dest: ValueId,
        value: ValueId,
    },
    Unary {
        dest: ValueId,
        op: UnaryOp,
        operand: ValueId,
    },
    Binary {
        dest: ValueId,
        op: BinaryOp,
        left: ValueId,
        right: ValueId,
    },
    MethodRef {
        dest: ValueId,
        symbol: SymbolId,
        name: String,
    },
    GlobalFunctionRef {
        dest: ValueId,
        id: GlobalFunctionId,
        name: String,
    },
    GlobalProperty {
        dest: ValueId,
        id: bsl_semantics::GlobalPropertyId,
        name: String,
    },
    ModuleRef {
        dest: ValueId,
        module: ModuleId,
        name: String,
    },
    ImportedVar {
        dest: ValueId,
        module: ModuleId,
        export: ExportId,
        name: String,
    },
    ImportedMethodRef {
        dest: ValueId,
        module: ModuleId,
        export: ExportId,
        name: String,
    },
    MemberGet {
        dest: ValueId,
        object: ValueId,
        name: String,
    },
    MemberSet {
        object: ValueId,
        name: String,
        value: ValueId,
    },
    IndexGet {
        dest: ValueId,
        object: ValueId,
        index: ValueId,
    },
    IndexSet {
        object: ValueId,
        index: ValueId,
        value: ValueId,
    },
    Call {
        dest: Option<ValueId>,
        target: AirCallTarget,
        args: Vec<ValueId>,
    },
    New {
        dest: ValueId,
        type_ref: AirNewType,
        args: Vec<ValueId>,
    },
    Execute {
        code: ValueId,
    },
    EvalNameGet {
        dest: ValueId,
        name: String,
    },
    EvalNameSet {
        name: String,
        value: ValueId,
    },
    EvalNameRef {
        dest: ValueId,
        name: String,
    },
    EvalNameDeclare {
        name: String,
    },
    AddHandler {
        event: ValueId,
        handler: ValueId,
    },
    RemoveHandler {
        event: ValueId,
        handler: ValueId,
    },
    IteratorCreate {
        dest: ValueId,
        collection: ValueId,
    },
    IteratorNext {
        value_dest: ValueId,
        done_dest: ValueId,
        iterator: ValueId,
    },
    IteratorClose {
        iterator: ValueId,
    },
    CatchException {
        dest: ValueId,
    },
    /// Normal exit from a `Попытка ... Исключение` handler: clears the
    /// current caught exception.
    EndTry,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AirCallTarget {
    Method {
        symbol: SymbolId,
        name: String,
    },
    Global {
        id: GlobalFunctionId,
        name: String,
    },
    Imported {
        module: ModuleId,
        export: ExportId,
        name: String,
    },
    Dynamic(ValueId),
    EvalName {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum AirNewType {
    Resolved { id: TypeId, name: String },
    Dynamic(ValueId),
    Unresolved { name: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum AirTerminator {
    Jump(BlockId),
    Branch {
        condition: ValueId,
        then_block: BlockId,
        else_block: BlockId,
    },
    Return {
        value: Option<ValueId>,
    },
    Raise {
        value: Option<ValueId>,
        unwind: Option<BlockId>,
        span: Span,
    },
    Unreachable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirModule {
    pub name: String,
    /// `None` for standalone `lower_module`; set to the graph `ModuleId` by `lower_program`.
    pub module_id: Option<ModuleId>,
    pub span: Span,
    pub globals: Vec<AirGlobal>,
    pub functions: Vec<AirFunction>,
}
