use std::collections::HashMap;

use crate::module_graph::ModuleId;
use crate::registry::{GlobalFunctionId, GlobalPropertyId, TypeId};
use crate::symbols::{SymbolId, SymbolTable};
use bsl_syntax::{BinaryOp, MethodKind, Span, UnaryOp};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExportId(pub u32);

#[derive(Debug, Clone, PartialEq)]
pub struct HirModule {
    pub imports: Vec<HirImport>,
    pub module_objects: HashMap<String, ModuleId>,
    pub vars: Vec<HirVar>,
    pub methods: Vec<HirMethod>,
    pub body: Vec<HirStmt>,
    pub symbols: SymbolTable,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirImport {
    pub path: String,
    pub target: Option<ModuleId>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirVar {
    pub symbol: SymbolId,
    pub name: String,
    pub annotations: Vec<bsl_syntax::Annotation>,
    pub export: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirParam {
    pub symbol: SymbolId,
    pub name: String,
    pub annotations: Vec<bsl_syntax::Annotation>,
    pub by_value: bool,
    pub default: Option<HirExpr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirMethod {
    pub symbol: SymbolId,
    pub name: String,
    pub annotations: Vec<bsl_syntax::Annotation>,
    pub kind: MethodKind,
    pub params: Vec<HirParam>,
    pub export: bool,
    pub body: Vec<HirStmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirStmt {
    VarDecl {
        symbols: Vec<SymbolId>,
        span: Span,
    },
    Assign {
        target: HirExpr,
        value: HirExpr,
        span: Span,
    },
    Expr {
        expr: HirExpr,
        span: Span,
    },
    If {
        branches: Vec<(HirExpr, Vec<HirStmt>)>,
        else_branch: Option<Vec<HirStmt>>,
        span: Span,
    },
    While {
        condition: HirExpr,
        body: Vec<HirStmt>,
        span: Span,
    },
    For {
        counter: HirExpr,
        from: HirExpr,
        to: HirExpr,
        body: Vec<HirStmt>,
        span: Span,
    },
    ForEach {
        var: HirExpr,
        collection: HirExpr,
        body: Vec<HirStmt>,
        span: Span,
    },
    Try {
        body: Vec<HirStmt>,
        except_body: Vec<HirStmt>,
        span: Span,
    },
    Raise {
        value: Option<HirExpr>,
        span: Span,
    },
    Return {
        value: Option<HirExpr>,
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    Goto {
        label: String,
        span: Span,
    },
    Label {
        name: String,
        span: Span,
    },
    Execute {
        code: HirExpr,
        span: Span,
    },
    AddHandler {
        event: HirExpr,
        handler: HirExpr,
        span: Span,
    },
    RemoveHandler {
        event: HirExpr,
        handler: HirExpr,
        span: Span,
    },
    /// `Перем` inside a dynamic snippet: names are resolved at runtime.
    EvalDeclare {
        names: Vec<String>,
        span: Span,
    },
}

impl HirStmt {
    pub fn span(&self) -> Span {
        match self {
            HirStmt::VarDecl { span, .. }
            | HirStmt::Assign { span, .. }
            | HirStmt::Expr { span, .. }
            | HirStmt::If { span, .. }
            | HirStmt::While { span, .. }
            | HirStmt::For { span, .. }
            | HirStmt::ForEach { span, .. }
            | HirStmt::Try { span, .. }
            | HirStmt::Raise { span, .. }
            | HirStmt::Return { span, .. }
            | HirStmt::Break { span }
            | HirStmt::Continue { span }
            | HirStmt::Goto { span, .. }
            | HirStmt::Label { span, .. }
            | HirStmt::Execute { span, .. }
            | HirStmt::AddHandler { span, .. }
            | HirStmt::RemoveHandler { span, .. }
            | HirStmt::EvalDeclare { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HirArgMode {
    Value,
    ByRef,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirArrayItem {
    pub spread: bool,
    pub value: HirExpr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirStructField {
    pub key: String,
    pub spread: bool,
    pub value: HirExpr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirExpr {
    Number {
        raw: String,
        span: Span,
    },
    String {
        raw: String,
        span: Span,
    },
    Date {
        raw: String,
        span: Span,
    },
    Bool {
        value: bool,
        span: Span,
    },
    Undefined {
        span: Span,
    },
    Null {
        span: Span,
    },
    Omitted {
        span: Span,
    },
    Var {
        symbol: SymbolId,
        name: String,
        span: Span,
    },
    This {
        span: Span,
    },
    MethodRef {
        symbol: SymbolId,
        name: String,
        span: Span,
    },
    GlobalFunctionRef {
        id: GlobalFunctionId,
        name: String,
        span: Span,
    },
    GlobalProperty {
        id: GlobalPropertyId,
        name: String,
        span: Span,
    },
    Member {
        object: Box<HirExpr>,
        name: String,
        span: Span,
    },
    ModuleRef {
        module: ModuleId,
        name: String,
        span: Span,
    },
    ImportedVar {
        module: ModuleId,
        export: ExportId,
        name: String,
        span: Span,
    },
    ImportedMethodRef {
        module: ModuleId,
        export: ExportId,
        name: String,
        span: Span,
    },
    Index {
        object: Box<HirExpr>,
        index: Box<HirExpr>,
        span: Span,
    },
    Call {
        target: HirCallTarget,
        args: Vec<HirExpr>,
        arg_modes: Vec<HirArgMode>,
        span: Span,
    },
    New {
        type_ref: HirNewType,
        args: Vec<HirExpr>,
        span: Span,
    },
    Ternary {
        condition: Box<HirExpr>,
        when_true: Box<HirExpr>,
        when_false: Box<HirExpr>,
        span: Span,
    },
    Unary {
        op: UnaryOp,
        operand: Box<HirExpr>,
        span: Span,
    },
    Binary {
        op: BinaryOp,
        left: Box<HirExpr>,
        right: Box<HirExpr>,
        span: Span,
    },
    ArrayLiteral {
        array_type: TypeId,
        items: Vec<HirArrayItem>,
        span: Span,
    },
    StructLiteral {
        struct_type: TypeId,
        fields: Vec<HirStructField>,
        span: Span,
    },
    /// Identifier in a dynamic snippet: resolved through the runtime
    /// snippet/caller frame environment.
    EvalName {
        name: String,
        span: Span,
    },
}

impl HirExpr {
    pub fn span(&self) -> Span {
        match self {
            HirExpr::Number { span, .. }
            | HirExpr::String { span, .. }
            | HirExpr::Date { span, .. }
            | HirExpr::Bool { span, .. }
            | HirExpr::Undefined { span }
            | HirExpr::Null { span }
            | HirExpr::Omitted { span }
            | HirExpr::Var { span, .. }
            | HirExpr::This { span }
            | HirExpr::MethodRef { span, .. }
            | HirExpr::GlobalFunctionRef { span, .. }
            | HirExpr::GlobalProperty { span, .. }
            | HirExpr::Member { span, .. }
            | HirExpr::ModuleRef { span, .. }
            | HirExpr::ImportedVar { span, .. }
            | HirExpr::ImportedMethodRef { span, .. }
            | HirExpr::Index { span, .. }
            | HirExpr::Call { span, .. }
            | HirExpr::New { span, .. }
            | HirExpr::Ternary { span, .. }
            | HirExpr::Unary { span, .. }
            | HirExpr::Binary { span, .. }
            | HirExpr::ArrayLiteral { span, .. }
            | HirExpr::StructLiteral { span, .. }
            | HirExpr::EvalName { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirCallTarget {
    Method {
        symbol: SymbolId,
        name: String,
    },
    GlobalFunction {
        id: GlobalFunctionId,
        name: String,
    },
    ImportedMethod {
        module: ModuleId,
        export: ExportId,
        name: String,
    },
    Dynamic(Box<HirExpr>),
    /// Call by identifier inside a dynamic snippet.
    EvalName {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirNewType {
    Resolved { id: TypeId, name: String },
    Dynamic(Box<HirExpr>),
    Unresolved { name: String, span: Span },
}
