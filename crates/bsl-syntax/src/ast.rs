use crate::source::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub module_directives: Vec<ModuleDirective>,
    pub imports: Vec<Import>,
    pub vars: Vec<VarDecl>,
    pub methods: Vec<MethodDecl>,
    pub body: Vec<Stmt>,
    pub regions: Vec<Region>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModuleDirective {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub path: String,
    /// `true` for `#Использовать "..."`: OneScript resolves quoted imports
    /// relative to the importer's directory instead of searching libraries.
    pub quoted: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub name: String,
    pub start: Span,
    pub end: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub name: Ident,
    pub params: Vec<AnnotationParam>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnnotationParam {
    pub name: Option<Ident>,
    pub value: Option<AnnotationValue>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnnotationValue {
    Expr(Expr),
    Annotation(Box<Annotation>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    pub annotations: Vec<Annotation>,
    pub names: Vec<Ident>,
    pub export: bool,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodKind {
    Procedure,
    Function,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub annotations: Vec<Annotation>,
    pub by_value: bool,
    pub name: Ident,
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MethodDecl {
    pub annotations: Vec<Annotation>,
    pub kind: MethodKind,
    pub name: Ident,
    pub params: Vec<Param>,
    pub export: bool,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Var(VarDecl),
    Assign {
        target: Expr,
        value: Expr,
        span: Span,
    },
    Expr {
        expr: Expr,
        span: Span,
    },
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        else_branch: Option<Vec<Stmt>>,
        span: Span,
    },
    While {
        condition: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    For {
        counter: Expr,
        from: Expr,
        to: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    ForEach {
        var: Ident,
        collection: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    Try {
        body: Vec<Stmt>,
        except_body: Vec<Stmt>,
        span: Span,
    },
    Raise {
        value: Option<Expr>,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    Goto {
        label: Ident,
        span: Span,
    },
    Label {
        name: Ident,
        span: Span,
    },
    Execute {
        code: Expr,
        span: Span,
    },
    AddHandler {
        event: Expr,
        handler: Expr,
        span: Span,
    },
    RemoveHandler {
        event: Expr,
        handler: Expr,
        span: Span,
    },
}

impl Stmt {
    pub fn span(&self) -> Span {
        match self {
            Stmt::Var(v) => v.span,
            Stmt::Assign { span, .. }
            | Stmt::Expr { span, .. }
            | Stmt::If { span, .. }
            | Stmt::While { span, .. }
            | Stmt::For { span, .. }
            | Stmt::ForEach { span, .. }
            | Stmt::Try { span, .. }
            | Stmt::Raise { span, .. }
            | Stmt::Return { span, .. }
            | Stmt::Break { span }
            | Stmt::Continue { span }
            | Stmt::Goto { span, .. }
            | Stmt::Label { span, .. }
            | Stmt::Execute { span, .. }
            | Stmt::AddHandler { span, .. }
            | Stmt::RemoveHandler { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Plus,
    Minus,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArrayItem {
    pub spread: bool,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructKey {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructField {
    pub key: StructKey,
    pub spread: bool,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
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
    Ident(Ident),
    Member {
        object: Box<Expr>,
        name: Ident,
        span: Span,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
        span: Span,
    },
    New {
        type_expr: Box<Expr>,
        parenthesized_type: bool,
        args: Vec<Expr>,
        span: Span,
    },
    Ternary {
        condition: Box<Expr>,
        when_true: Box<Expr>,
        when_false: Box<Expr>,
        span: Span,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
        span: Span,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
        span: Span,
    },
    ArrayLiteral {
        items: Vec<ArrayItem>,
        span: Span,
    },
    StructLiteral {
        fields: Vec<StructField>,
        span: Span,
    },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Number { span, .. }
            | Expr::String { span, .. }
            | Expr::Date { span, .. }
            | Expr::Bool { span, .. }
            | Expr::Undefined { span }
            | Expr::Null { span }
            | Expr::Omitted { span }
            | Expr::Member { span, .. }
            | Expr::Index { span, .. }
            | Expr::Call { span, .. }
            | Expr::New { span, .. }
            | Expr::Ternary { span, .. }
            | Expr::Unary { span, .. }
            | Expr::Binary { span, .. }
            | Expr::ArrayLiteral { span, .. }
            | Expr::StructLiteral { span, .. } => *span,
            Expr::Ident(id) => id.span,
        }
    }
}
