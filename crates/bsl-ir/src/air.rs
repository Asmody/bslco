use bsl_semantics::{ExportId, GlobalFunctionId, ModuleId, SymbolId, TypeId};
use bsl_syntax::{BinaryOp, Span, UnaryOp};

pub type FuncId = u32;
pub type BlockId = u32;
pub type ValueId = u32;
pub type SlotId = u32;
pub type GlobalId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AirType {
    Any,
    Bool,
    Number,
    String,
    Date,
}

#[derive(Debug, Clone, PartialEq)]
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
    pub ty: AirType,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirGlobal {
    pub name: String,
    pub symbol: SymbolId,
    pub ty: AirType,
    pub export: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirParam {
    pub slot: SlotId,
    pub name: String,
    pub by_value: bool,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirFunction {
    pub id: FuncId,
    pub name: String,
    pub symbol: Option<SymbolId>,
    pub params: Vec<AirParam>,
    pub slots: Vec<AirSlot>,
    pub value_count: u32,
    pub entry: BlockId,
    pub blocks: Vec<AirBlock>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirBlock {
    pub id: BlockId,
    pub ops: Vec<AirOp>,
    pub terminator: AirTerminator,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirOp {
    pub instr: AirInstr,
    pub unwind: Option<BlockId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotRef {
    Local(SlotId),
    Global(GlobalId),
}

#[derive(Debug, Clone, PartialEq)]
pub enum AirInstr {
    Const { dest: ValueId, value: AirConst },
    SlotGet { dest: ValueId, slot: SlotRef },
    SlotSet { slot: SlotRef, value: ValueId },
    This { dest: ValueId },
    ToBool { dest: ValueId, value: ValueId },
    Unary { dest: ValueId, op: UnaryOp, operand: ValueId },
    Binary { dest: ValueId, op: BinaryOp, left: ValueId, right: ValueId },
    MethodRef { dest: ValueId, symbol: SymbolId, name: String },
    GlobalFunctionRef { dest: ValueId, id: GlobalFunctionId, name: String },
    GlobalProperty { dest: ValueId, id: bsl_semantics::GlobalPropertyId, name: String },
    ModuleRef { dest: ValueId, module: ModuleId, name: String },
    ImportedVar { dest: ValueId, module: ModuleId, export: ExportId, name: String },
    ImportedMethodRef { dest: ValueId, module: ModuleId, export: ExportId, name: String },
    MemberGet { dest: ValueId, object: ValueId, name: String },
    MemberSet { object: ValueId, name: String, value: ValueId },
    IndexGet { dest: ValueId, object: ValueId, index: ValueId },
    IndexSet { object: ValueId, index: ValueId, value: ValueId },
    Call { dest: Option<ValueId>, target: AirCallTarget, args: Vec<ValueId> },
    New { dest: ValueId, type_ref: AirNewType, args: Vec<ValueId> },
    Execute { code: ValueId },
    AddHandler { event: ValueId, handler: ValueId },
    RemoveHandler { event: ValueId, handler: ValueId },
    IteratorCreate { dest: ValueId, collection: ValueId },
    IteratorNext { value_dest: ValueId, done_dest: ValueId, iterator: ValueId },
    IteratorClose { iterator: ValueId },
    CatchException { dest: ValueId },
}

#[derive(Debug, Clone, PartialEq)]
pub enum AirCallTarget {
    Method { symbol: SymbolId, name: String },
    Global { id: GlobalFunctionId, name: String },
    Imported { module: ModuleId, export: ExportId, name: String },
    Dynamic(ValueId),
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
    Branch { condition: ValueId, then_block: BlockId, else_block: BlockId },
    Return { value: Option<ValueId> },
    Raise { value: Option<ValueId>, unwind: Option<BlockId> },
    Unreachable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AirModule {
    pub name: String,
    pub span: Span,
    pub globals: Vec<AirGlobal>,
    pub functions: Vec<AirFunction>,
}
