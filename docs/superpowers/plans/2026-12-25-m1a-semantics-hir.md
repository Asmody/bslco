# bslco M1a — Semantics, HIR, Module Graph and T2 Audit Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Implement the compiler-facing semantic layer of `bslco` (M1a): `bsl-semantics` with `ContextRegistry`, symbol tables, HIR (bound AST), a binder resolving names/calls/local-vs-module semantics with diagnostics, a file-based module graph loader, and the T2 test audit document.

**Architecture:** New crate `crates/bsl-semantics` depends only on `bsl-syntax` (no runtime/VM/LLVM). It owns the pure metadata model `ContextRegistry`, HIR types, `bind_module(&Module, &ContextRegistry) -> BindResult`, and `ModuleLoader::load(&Path) -> io::Result<ModuleGraph>`. Module graph loading parses modules, resolves `#Использовать` paths against importer dir + configured search paths, detects cycles, and records diagnostics; per-module binding is independent. M1b (separate plan) will add `bsl-ir` AIR/bytecode lowering on top of HIR.

**Tech Stack:** Rust 1.101 (edition 2021); cargo; no external crates.

**Spec:** `docs/superpowers/specs/2026-12-25-bsl-native-design.md` — §3.1–3.6 (frontend/semantics), §1.2–1.3 (crate boundaries), §8.1 (M1 semantics + IR; this plan is the semantics/HIR/module-graph/T2-audit half — M1b adds AIR + bytecode lowering).

## Scope split

- **This plan (M1a):** `bsl-semantics` crate: `ContextRegistry`, `SymbolTable`, HIR types, binder (declarations, implicit locals, expressions, statements, calls, types, arity checks, diagnostics), `ModuleLoader`/`ModuleGraph` for `#Использовать`, HIR snapshots, T2 test audit.
- **Not in this plan (M1b, separate plan):** `bsl-ir` AIR types/instructions, HIR→AIR lowering, AIR validation/optimizations (const folding, DCE), register bytecode encoding.
- **Not in this plan (M2):** runtime values/GC, VM, stdlib contexts, host `ЮнитТестирование` harness.

## Global Constraints

- Repo: `C:\w\rust\bslco`; clean-room: do not copy code from the OneScript C# repo (behavior/tests are the oracle only).
- Rust 1.101, edition 2021; no external crates.
- `bsl-semantics` depends only on `bsl-syntax`; no runtime/VM/AIR/LLVM code; `bsl-syntax` existing APIs/tests must remain green.
- Diagnostics: `bsl_syntax::Diagnostic` (`Severity`, `code: &'static str`, Russian message, byte `Span`), codes in `sem.*` / `mod.*` namespaces.
- BSL semantics: identifiers case-insensitive (Unicode lowercasing, Cyrillic + Latin); module vars require `Перем`; method-local variables may be implicit (created on assignment/loop target) unless the name resolves to a param, module var, or module method; module vars are mutable from methods; `ЭтотОбъект` is an implicit fallback binding unless explicitly declared.
- Only build on the existing M0 AST (`bsl_syntax::{Module, MethodDecl, Stmt, Expr, ...}`), including `Expr::Omitted` and `Stmt::Raise.value: Option<Expr>`.
- Commit `Cargo.lock` whenever workspace members change; commit after each task; do not touch spec/plan docs.

## Review Focus

1. **Implicit locals vs module variables** — assignments inside methods must bind to existing module vars rather than creating shadowing locals; nested branch/loop assignments must still make the local visible later in the method (Task 2/3 tests).
2. **Case-insensitive names and `ЭтотОбъект`** — Cyrillic/Latin lookups, alias registry lookup, explicit `Перем ЭтотОбъект` overriding the implicit fallback (Tasks 1–3 tests).
3. **Call resolution and arity** — module method vs global registry function vs dynamic member call vs method-reference value (handlers); argument-count checks use min/max from params/defaults; non-callable callees are diagnosed (Task 2 tests).
4. **Module loader paths/cycles** — `#Использовать` resolution order (importer dir then search paths; `.os` / package-loader candidates), missing import diagnostics, cycle detection without infinite recursion, dependency-first load order, parse diagnostics aggregated with correct source ids (Task 5 tests).
5. **Error diagnostics without panics** — duplicate vars/methods/params, required param after optional, unknown identifier/type, invalid assignment target, wrong arg count; binder/module loader must not panic on malformed AST or missing files (Tasks 2, 3, 5 tests).

---

### Task 1: `bsl-semantics` crate, symbols, registry and HIR model

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/bsl-semantics/Cargo.toml`
- Create: `crates/bsl-semantics/src/lib.rs`
- Create: `crates/bsl-semantics/src/symbols.rs`
- Create: `crates/bsl-semantics/src/registry.rs`
- Create: `crates/bsl-semantics/src/hir.rs`
- Test: `crates/bsl-semantics/tests/registry.rs`

**Interfaces:**
- Consumes: `bsl_syntax::{Span, MethodKind, UnaryOp, BinaryOp}`.
- Produces: `ParamInfo { name, by_value, optional }` with `required`/`optional`/`by_value` builders; `SymbolId`, `SymbolKind::{Param, LocalVar, ModuleVar, ModuleMethod}`, `Symbol`, `SymbolTable::{add,get,try_get,len,is_empty,iter}`; `TypeId`, `GlobalFunctionId`, `GlobalPropertyId`, `MethodInfo`, `PropertyInfo`, `TypeInfo`, `GlobalFunctionInfo`, `GlobalPropertyInfo`, `ContextRegistry::{new,register_type,register_type_method,register_global_function,register_global_property,find_type,find_global_function,find_global_property,types,global_functions,global_properties}`; HIR types `HirModule`, `HirImport`, `HirVar`, `HirParam`, `HirMethod`, `HirStmt`, `HirExpr`, `HirCallTarget`, `HirNewType`.

- [ ] **Step 1: Write the failing registry/symbol tests**

Create `crates/bsl-semantics/tests/registry.rs`:

```rust
use bsl_semantics::{
    ContextRegistry, ParamInfo, SymbolKind, SymbolTable,
};
use bsl_syntax::{SourceId, Span};

fn span() -> Span {
    Span::new(SourceId(0), 0, 1)
}

#[test]
fn registry_finds_types_and_globals_case_insensitively_by_name_and_alias() {
    let mut registry = ContextRegistry::new();
    let array = registry.register_type("Массив", &["Array"], true);
    registry.register_type_method(
        array,
        bsl_semantics::MethodInfo::new(
            "Добавить",
            vec![ParamInfo::required("Значение")],
            false,
        )
        .alias("Add"),
    );
    registry.register_global_function(
        "Pow",
        &["Степень"],
        vec![ParamInfo::required("Число"), ParamInfo::required("Степень")],
        true,
    );
    registry.register_global_property("СтатусСообщения", &["MessageStatus"]);

    assert_eq!(registry.find_type("массив").unwrap().id, array);
    assert_eq!(registry.find_type("ARRAY").unwrap().id, array);
    assert!(registry.find_type("НетТакого").is_none());

    assert_eq!(registry.find_global_function("pow").unwrap().params.len(), 2);
    assert_eq!(registry.find_global_function("СТЕПЕНЬ").unwrap().id.0, 0);
    assert!(registry.find_global_property("статуссообщения").is_some());
    assert!(registry.find_global_property("MESSAGESTATUS").is_some());
    assert!(registry.find_global_property("Нет").is_none());

    let ty = registry.find_type("Массив").unwrap();
    assert_eq!(ty.methods.len(), 1);
    assert_eq!(ty.methods[0].name, "Добавить");
    assert!(ty.methods[0].aliases.contains(&"Add".to_string()));
    assert!(ty.constructible);
}

#[test]
fn symbols_keep_declaration_order_and_metadata() {
    let mut table = SymbolTable::default();
    assert!(table.is_empty());
    let a = table.add("А", SymbolKind::ModuleVar, true, span(), None);
    let b = table.add("Ф", SymbolKind::ModuleMethod, false, span(), Some(vec![ParamInfo::optional("Х")]));
    assert_eq!((a, b), (0, 1));
    assert_eq!(table.len(), 2);
    assert_eq!(table.get(a).kind, SymbolKind::ModuleVar);
    assert_eq!(table.get(b).params.as_ref().unwrap()[0].name, "Х");
    assert!(table.try_get(99).is_none());
    assert_eq!(table.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["А", "Ф"]);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-semantics --test registry`
Expected: FAIL — package/crate `bsl-semantics` does not exist yet.

- [ ] **Step 3: Create crate and models**

`Cargo.toml` (workspace):

```toml
[workspace]
resolver = "2"
members = ["crates/bsl-syntax", "crates/bsl-cli", "crates/bsl-semantics"]

[workspace.package]
version = "0.1.0"
edition = "2021"
```

`crates/bsl-semantics/Cargo.toml`:

```toml
[package]
name = "bsl-semantics"
version.workspace = true
edition.workspace = true

[dependencies]
bsl-syntax = { path = "../bsl-syntax" }
```

`crates/bsl-semantics/src/symbols.rs`:

```rust
use bsl_syntax::Span;

pub type SymbolId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    Param,
    LocalVar,
    ModuleVar,
    ModuleMethod,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamInfo {
    pub name: String,
    pub by_value: bool,
    pub optional: bool,
}

impl ParamInfo {
    pub fn required(name: &str) -> Self {
        Self { name: name.to_string(), by_value: false, optional: false }
    }

    pub fn optional(name: &str) -> Self {
        Self { name: name.to_string(), by_value: false, optional: true }
    }

    pub fn by_value(mut self) -> Self {
        self.by_value = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub id: SymbolId,
    pub name: String,
    pub kind: SymbolKind,
    pub export: bool,
    pub span: Span,
    pub params: Option<Vec<ParamInfo>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SymbolTable {
    symbols: Vec<Symbol>,
}

impl SymbolTable {
    pub fn add(
        &mut self,
        name: &str,
        kind: SymbolKind,
        export: bool,
        span: Span,
        params: Option<Vec<ParamInfo>>,
    ) -> SymbolId {
        let id = self.symbols.len() as SymbolId;
        self.symbols.push(Symbol {
            id,
            name: name.to_string(),
            kind,
            export,
            span,
            params,
        });
        id
    }

    pub fn get(&self, id: SymbolId) -> &Symbol {
        &self.symbols[id as usize]
    }

    pub fn try_get(&self, id: SymbolId) -> Option<&Symbol> {
        self.symbols.get(id as usize)
    }

    pub fn len(&self) -> usize {
        self.symbols.len()
    }

    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Symbol> {
        self.symbols.iter()
    }
}
```

`crates/bsl-semantics/src/registry.rs`:

```rust
use crate::symbols::ParamInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlobalFunctionId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlobalPropertyId(pub u32);

fn names_equal(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodInfo {
    pub name: String,
    pub aliases: Vec<String>,
    pub params: Vec<ParamInfo>,
    pub is_function: bool,
}

impl MethodInfo {
    pub fn new(name: &str, params: Vec<ParamInfo>, is_function: bool) -> Self {
        Self {
            name: name.to_string(),
            aliases: Vec::new(),
            params,
            is_function,
        }
    }

    pub fn alias(mut self, alias: &str) -> Self {
        self.aliases.push(alias.to_string());
        self
    }

    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyInfo {
    pub name: String,
    pub aliases: Vec<String>,
}

impl PropertyInfo {
    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeInfo {
    pub id: TypeId,
    pub name: String,
    pub aliases: Vec<String>,
    pub constructible: bool,
    pub methods: Vec<MethodInfo>,
    pub properties: Vec<PropertyInfo>,
}

impl TypeInfo {
    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalFunctionInfo {
    pub id: GlobalFunctionId,
    pub name: String,
    pub aliases: Vec<String>,
    pub params: Vec<ParamInfo>,
    pub is_function: bool,
}

impl GlobalFunctionInfo {
    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalPropertyInfo {
    pub id: GlobalPropertyId,
    pub name: String,
    pub aliases: Vec<String>,
}

impl GlobalPropertyInfo {
    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextRegistry {
    types: Vec<TypeInfo>,
    global_functions: Vec<GlobalFunctionInfo>,
    global_properties: Vec<GlobalPropertyInfo>,
}

impl ContextRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_type(&mut self, name: &str, aliases: &[&str], constructible: bool) -> TypeId {
        let id = TypeId(self.types.len() as u32);
        self.types.push(TypeInfo {
            id,
            name: name.to_string(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
            constructible,
            methods: Vec::new(),
            properties: Vec::new(),
        });
        id
    }

    pub fn register_type_method(&mut self, type_id: TypeId, method: MethodInfo) {
        self.types[type_id.0 as usize].methods.push(method);
    }

    pub fn register_global_function(
        &mut self,
        name: &str,
        aliases: &[&str],
        params: Vec<ParamInfo>,
        is_function: bool,
    ) -> GlobalFunctionId {
        let id = GlobalFunctionId(self.global_functions.len() as u32);
        self.global_functions.push(GlobalFunctionInfo {
            id,
            name: name.to_string(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
            params,
            is_function,
        });
        id
    }

    pub fn register_global_property(&mut self, name: &str, aliases: &[&str]) -> GlobalPropertyId {
        let id = GlobalPropertyId(self.global_properties.len() as u32);
        self.global_properties.push(GlobalPropertyInfo {
            id,
            name: name.to_string(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
        });
        id
    }

    pub fn find_type(&self, name: &str) -> Option<&TypeInfo> {
        self.types.iter().find(|t| t.matches_name(name))
    }

    pub fn find_global_function(&self, name: &str) -> Option<&GlobalFunctionInfo> {
        self.global_functions.iter().find(|f| f.matches_name(name))
    }

    pub fn find_global_property(&self, name: &str) -> Option<&GlobalPropertyInfo> {
        self.global_properties.iter().find(|p| p.matches_name(name))
    }

    pub fn types(&self) -> &[TypeInfo] {
        &self.types
    }

    pub fn global_functions(&self) -> &[GlobalFunctionInfo] {
        &self.global_functions
    }

    pub fn global_properties(&self) -> &[GlobalPropertyInfo] {
        &self.global_properties
    }
}
```

`crates/bsl-semantics/src/hir.rs`:

```rust
use bsl_syntax::{BinaryOp, MethodKind, Span, UnaryOp};
use crate::registry::{GlobalFunctionId, GlobalPropertyId, TypeId};
use crate::symbols::{SymbolId, SymbolTable};

#[derive(Debug, Clone, PartialEq)]
pub struct HirModule {
    pub imports: Vec<HirImport>,
    pub vars: Vec<HirVar>,
    pub methods: Vec<HirMethod>,
    pub body: Vec<HirStmt>,
    pub symbols: SymbolTable,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirImport {
    pub path: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirVar {
    pub symbol: SymbolId,
    pub name: String,
    pub export: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirParam {
    pub symbol: SymbolId,
    pub name: String,
    pub by_value: bool,
    pub default: Option<HirExpr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirMethod {
    pub symbol: SymbolId,
    pub name: String,
    pub kind: MethodKind,
    pub params: Vec<HirParam>,
    pub export: bool,
    pub body: Vec<HirStmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirStmt {
    VarDecl { symbols: Vec<SymbolId>, span: Span },
    Assign { target: HirExpr, value: HirExpr, span: Span },
    Expr { expr: HirExpr, span: Span },
    If {
        branches: Vec<(HirExpr, Vec<HirStmt>)>,
        else_branch: Option<Vec<HirStmt>>,
        span: Span,
    },
    While { condition: HirExpr, body: Vec<HirStmt>, span: Span },
    For { counter: HirExpr, from: HirExpr, to: HirExpr, body: Vec<HirStmt>, span: Span },
    ForEach { var: HirExpr, collection: HirExpr, body: Vec<HirStmt>, span: Span },
    Try { body: Vec<HirStmt>, except_body: Vec<HirStmt>, span: Span },
    Raise { value: Option<HirExpr>, span: Span },
    Return { value: Option<HirExpr>, span: Span },
    Break { span: Span },
    Continue { span: Span },
    Goto { label: String, span: Span },
    Label { name: String, span: Span },
    Execute { code: HirExpr, span: Span },
    AddHandler { event: HirExpr, handler: HirExpr, span: Span },
    RemoveHandler { event: HirExpr, handler: HirExpr, span: Span },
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
            | HirStmt::RemoveHandler { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirExpr {
    Number { raw: String, span: Span },
    String { raw: String, span: Span },
    Date { raw: String, span: Span },
    Bool { value: bool, span: Span },
    Undefined { span: Span },
    Null { span: Span },
    Omitted { span: Span },
    Var { symbol: SymbolId, name: String, span: Span },
    This { span: Span },
    MethodRef { symbol: SymbolId, name: String, span: Span },
    GlobalFunctionRef { id: GlobalFunctionId, name: String, span: Span },
    GlobalProperty { id: GlobalPropertyId, name: String, span: Span },
    Member { object: Box<HirExpr>, name: String, span: Span },
    Index { object: Box<HirExpr>, index: Box<HirExpr>, span: Span },
    Call { target: HirCallTarget, args: Vec<HirExpr>, span: Span },
    New { type_ref: HirNewType, args: Vec<HirExpr>, span: Span },
    Ternary { condition: Box<HirExpr>, when_true: Box<HirExpr>, when_false: Box<HirExpr>, span: Span },
    Unary { op: UnaryOp, operand: Box<HirExpr>, span: Span },
    Binary { op: BinaryOp, left: Box<HirExpr>, right: Box<HirExpr>, span: Span },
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
            | HirExpr::Index { span, .. }
            | HirExpr::Call { span, .. }
            | HirExpr::New { span, .. }
            | HirExpr::Ternary { span, .. }
            | HirExpr::Unary { span, .. }
            | HirExpr::Binary { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirCallTarget {
    Method { symbol: SymbolId, name: String },
    GlobalFunction { id: GlobalFunctionId, name: String },
    Dynamic(Box<HirExpr>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirNewType {
    Resolved { id: TypeId, name: String },
    Dynamic(Box<HirExpr>),
    Unresolved { name: String, span: Span },
}
```

`crates/bsl-semantics/src/lib.rs`:

```rust
pub mod hir;
pub mod registry;
pub mod symbols;

pub use hir::*;
pub use registry::{
    ContextRegistry, GlobalFunctionId, GlobalFunctionInfo, GlobalPropertyId, GlobalPropertyInfo,
    MethodInfo, PropertyInfo, TypeId, TypeInfo,
};
pub use symbols::{ParamInfo, Symbol, SymbolId, SymbolKind, SymbolTable};
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-semantics --test registry`
Expected: PASS (2 tests). Then `cargo test --workspace` — all 68 M0 tests plus 2 new pass.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/bsl-semantics
git commit -m "feat(semantics): add crate with symbols, registry and HIR model"
```

---

### Task 2: Binder — declarations, local scopes, expressions, calls and simple statements

**Files:**
- Create: `crates/bsl-semantics/src/binder.rs`
- Modify: `crates/bsl-semantics/src/lib.rs`
- Test: `crates/bsl-semantics/tests/binder_expr.rs`

**Interfaces:**
- Consumes: `bsl_syntax::{Module, MethodDecl, MethodKind, Stmt, Expr, Ident, UnaryOp, BinaryOp, Span, Diagnostic, DiagnosticBag}`; Task 1 models.
- Produces: `BindResult { module: HirModule, diagnostics: Vec<Diagnostic> }`, `bind_module(&Module, &ContextRegistry) -> BindResult`; binder resolves module vars/methods/params/implicit locals, expressions, direct module-method/global-function calls with arity checks, dynamic member/index calls, `Новый` type resolution (Resolved/Dynamic/Unresolved), and simple statements (`Var`, `Assign`, `Expr`, `Return`, `Raise`, `Break`, `Continue`, `Execute`, `AddHandler`, `RemoveHandler`). Control-flow statements are bound in Task 3.

- [ ] **Step 1: Write the failing binder tests**

Create `crates/bsl-semantics/tests/binder_expr.rs`:

```rust
use bsl_semantics::{
    bind_module, BindResult, ContextRegistry, HirCallTarget, HirExpr, HirNewType, HirStmt,
    ParamInfo, SymbolKind,
};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn registry() -> ContextRegistry {
    let mut r = ContextRegistry::new();
    r.register_type("Массив", &["Array"], true);
    r.register_global_function(
        "Pow",
        &[],
        vec![ParamInfo::required("Число"), ParamInfo::required("Степень")],
        true,
    );
    r.register_global_function(
        "СтрПолучитьСтроку",
        &[],
        vec![ParamInfo::required("Строка"), ParamInfo::required("НомерСтроки")],
        true,
    );
    r.register_global_property("СтатусСообщения", &["MessageStatus"]);
    r
}

fn bind(src: &str) -> BindResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse diagnostics: {:?}",
        parsed.diagnostics
    );
    bind_module(&parsed.module, &registry())
}

fn error_codes(result: &BindResult) -> Vec<&'static str> {
    result.diagnostics.iter().map(|d| d.code).collect()
}

fn method_body(result: &BindResult, index: usize) -> &[HirStmt] {
    &result.module.methods[index].body
}

#[test]
fn module_and_method_declarations_build_symbols() {
    let result = bind(
        "Перем А, Б Экспорт;\n\
         Функция Ф(П, Знач К = 1) Экспорт\n\
             Возврат П;\n\
         КонецФункции",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.module.vars.len(), 2);
    assert!(result.module.vars[0].export);
    assert_eq!(result.module.methods.len(), 1);
    let method = &result.module.methods[0];
    assert_eq!(method.name, "Ф");
    assert!(method.export);
    assert_eq!(method.params.len(), 2);
    assert!(!method.params[0].by_value);
    assert!(method.params[1].by_value);
    assert!(matches!(method.params[1].default, Some(HirExpr::Number { ref raw, .. }) if raw == "1"));

    let kinds: Vec<_> = result.module.symbols.iter().map(|s| (s.name.as_str(), s.kind)).collect();
    assert_eq!(
        kinds,
        vec![
            ("А", SymbolKind::ModuleVar),
            ("Б", SymbolKind::ModuleVar),
            ("Ф", SymbolKind::ModuleMethod),
            ("П", SymbolKind::Param),
            ("К", SymbolKind::Param),
        ]
    );
    assert!(matches!(method_body(&result, 0)[0], HirStmt::Return { value: Some(HirExpr::Var { .. }), .. }));
}

#[test]
fn implicit_locals_are_created_and_resolved() {
    let result = bind(
        "Процедура П()\n\
             А = 1;\n\
             Б = А + 2;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let locals: Vec<_> = result
        .module
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::LocalVar)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(locals, vec!["А", "Б"]);
    match &method_body(&result, 0)[1] {
        HirStmt::Assign { value: HirExpr::Binary { left, right, .. }, .. } => {
            assert!(matches!(**left, HirExpr::Var { symbol: 1, .. }));
            assert!(matches!(**right, HirExpr::Number { ref raw, .. } if raw == "2"));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn module_variable_mutated_in_method_is_not_shadowed_by_local() {
    let result = bind(
        "Перем Счетчик;\n\
         Процедура П()\n\
             Счетчик = Счетчик + 1;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        result.module.symbols.iter().filter(|s| s.name == "Счетчик").count(),
        1
    );
    match &method_body(&result, 0)[0] {
        HirStmt::Assign { target: HirExpr::Var { symbol, .. }, value: HirExpr::Binary { left, .. }, .. } => {
            assert_eq!(result.module.symbols.get(*symbol).kind, SymbolKind::ModuleVar);
            assert!(matches!(**left, HirExpr::Var { symbol: left_sym, .. } if left_sym == *symbol));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn params_shadow_module_vars_and_this_is_a_fallback() {
    let result = bind(
        "Перем Х;\n\
         Функция Ф(Х)\n\
             Возврат Х + 1;\n\
         КонецФункции\n\
         Функция Г()\n\
             Возврат ЭтотОбъект;\n\
         КонецФункции",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let func_f = &result.module.methods[0];
    match &func_f.body[0] {
        HirStmt::Return { value: Some(HirExpr::Binary { left, .. }), .. } => {
            match **left {
                HirExpr::Var { symbol, .. } => {
                    assert_eq!(result.module.symbols.get(symbol).kind, SymbolKind::Param);
                }
                ref other => panic!("unexpected expr: {other:?}"),
            }
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    assert!(matches!(
        &result.module.methods[1].body[0],
        HirStmt::Return { value: Some(HirExpr::This { .. }), .. }
    ));

    let declared_this = bind("Перем ЭтотОбъект Экспорт;\nФункция Г()\n Возврат ЭтотОбъект;\nКонецФункции");
    assert!(matches!(
        &declared_this.module.methods[0].body[0],
        HirStmt::Return { value: Some(HirExpr::Var { symbol, .. }), .. }
            if declared_this.module.symbols.get(*symbol).kind == SymbolKind::ModuleVar
    ));
}

#[test]
fn duplicate_and_ordering_diagnostics() {
    let result = bind(
        "Перем А, А;\n\
         Процедура П(Х, Х, Знач Y = 1, Z)\n\
         КонецПроцедуры\n\
         Процедура П()\n\
         КонецПроцедуры",
    );
    let codes = error_codes(&result);
    assert!(codes.contains(&"sem.duplicate_variable"), "{codes:?}");
    assert!(codes.contains(&"sem.duplicate_param"), "{codes:?}");
    assert!(codes.contains(&"sem.required_param_after_optional"), "{codes:?}");
    assert!(codes.contains(&"sem.duplicate_method"), "{codes:?}");

    let conflict = bind("Перем Имя;\nПроцедура Имя()\nКонецПроцедуры");
    assert!(error_codes(&conflict).contains(&"sem.name_conflict"));
}

#[test]
fn unknown_names_types_calls_and_arity_are_diagnosed() {
    let result = bind(
        "Процедура П()\n\
             А = Неизвестная;\n\
             Б = Новый НеизвестныйТип;\n\
             НетФункции(1);\n\
             В = 1;\n\
             В();\n\
             Pow(1);\n\
             Pow(1, 2, 3);\n\
         КонецПроцедуры",
    );
    let codes = error_codes(&result);
    assert_eq!(codes.iter().filter(|c| **c == "sem.unknown_identifier").count(), 2, "{codes:?}");
    assert!(codes.contains(&"sem.unknown_type"), "{codes:?}");
    assert!(codes.contains(&"sem.not_callable"), "{codes:?}");
    assert_eq!(codes.iter().filter(|c| **c == "sem.wrong_arg_count").count(), 2, "{codes:?}");
    assert!(result.diagnostics.iter().all(|d| !d.message.is_empty()));
}

#[test]
fn calls_types_operators_and_simple_statements_bind() {
    let result = bind(
        "Перем Событие;\n\
         Функция Удвоить(А, Б = 1)\n\
             Возврат А * 2;\n\
         КонецФункции\n\
         Процедура Обработчик()\n\
         КонецПроцедуры\n\
         Процедура П(Имя)\n\
             М = Новый Массив(2);\n\
             Д = Новый (Имя);\n\
             В = ?(М = Д, 1, 2);\n\
             У = Pow(2, 3);\n\
             Ф = Удвоить;\n\
             Р = Удвоить(2);\n\
             ДобавитьОбработчик Событие, Обработчик;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let proc = &result.module.methods[2];
    let body = &proc.body;
    assert!(matches!(&body[0], HirStmt::Assign { value: HirExpr::New { type_ref: HirNewType::Resolved { .. }, .. }, .. }));
    assert!(matches!(&body[1], HirStmt::Assign { value: HirExpr::New { type_ref: HirNewType::Dynamic(_), .. }, .. }));
    assert!(matches!(&body[2], HirStmt::Assign { value: HirExpr::Ternary { .. }, .. }));
    match &body[3] {
        HirStmt::Assign { value: HirExpr::Call { target: HirCallTarget::GlobalFunction { name, .. }, .. }, .. } => {
            assert_eq!(name, "Pow");
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    assert!(matches!(&body[4], HirStmt::Assign { value: HirExpr::MethodRef { .. }, .. }));
    match &body[5] {
        HirStmt::Assign { value: HirExpr::Call { target: HirCallTarget::Method { name, .. }, .. }, .. } => {
            assert_eq!(name, "Удвоить");
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &body[6] {
        HirStmt::AddHandler { event, handler, .. } => {
            assert!(matches!(event, HirExpr::Var { .. }));
            assert!(matches!(handler, HirExpr::MethodRef { .. }));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn module_body_unknown_identifier_is_an_error() {
    let result = bind("Неизвестно = 1;");
    assert!(error_codes(&result).contains(&"sem.unknown_identifier"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-semantics --test binder_expr`
Expected: FAIL — `bind_module` not exported.

- [ ] **Step 3: Implement binder**

Create `crates/bsl-semantics/src/binder.rs`:

```rust
use std::collections::HashMap;

use bsl_syntax::{
    Diagnostic, DiagnosticBag, Expr, Ident, MethodDecl, Module, Span, Stmt,
};

use crate::hir::*;
use crate::registry::{ContextRegistry, GlobalFunctionId, GlobalPropertyId};
use crate::symbols::{ParamInfo, SymbolId, SymbolKind, SymbolTable};

pub struct BindResult {
    pub module: HirModule,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn bind_module(ast: &Module, registry: &ContextRegistry) -> BindResult {
    let mut binder = Binder::new(ast, registry);
    let module = binder.bind();
    BindResult {
        module,
        diagnostics: binder.diagnostics.into_vec(),
    }
}

enum NameBinding {
    Symbol(SymbolId, SymbolKind),
    This,
    GlobalFunction(GlobalFunctionId, String),
    GlobalProperty(GlobalPropertyId, String),
}

struct MethodPredecl {
    symbol: SymbolId,
    params: Vec<ParamInfo>,
}

struct Binder<'a> {
    ast: &'a Module,
    registry: &'a ContextRegistry,
    symbols: SymbolTable,
    diagnostics: DiagnosticBag,
    module_vars: HashMap<String, SymbolId>,
    module_methods: HashMap<String, SymbolId>,
}

impl<'a> Binder<'a> {
    fn new(ast: &'a Module, registry: &'a ContextRegistry) -> Self {
        Self {
            ast,
            registry,
            symbols: SymbolTable::default(),
            diagnostics: DiagnosticBag::default(),
            module_vars: HashMap::new(),
            module_methods: HashMap::new(),
        }
    }

    fn diag(&mut self, span: Span, code: &'static str, message: impl Into<String>) {
        self.diagnostics.error(span, code, message);
    }

    fn bind(&mut self) -> HirModule {
        let ast = self.ast;
        let vars = self.predeclare_vars(ast);
        let predecls = self.predeclare_methods(ast);
        let mut methods = Vec::new();
        for (decl, predecl) in ast.methods.iter().zip(predecls.iter()) {
            methods.push(self.bind_method(decl, predecl));
        }
        let module_scope = HashMap::new();
        let body = self.bind_statements(&ast.body, &module_scope);
        let imports = ast
            .imports
            .iter()
            .map(|i| HirImport {
                path: i.path.clone(),
                span: i.span,
            })
            .collect();
        HirModule {
            imports,
            vars,
            methods,
            body,
            symbols: std::mem::take(&mut self.symbols),
            span: ast.span,
        }
    }

    fn predeclare_vars(&mut self, ast: &Module) -> Vec<HirVar> {
        let mut vars = Vec::new();
        for decl in &ast.vars {
            for name in &decl.names {
                let key = name.name.to_lowercase();
                if self.module_vars.contains_key(&key) {
                    self.diag(
                        name.span,
                        "sem.duplicate_variable",
                        format!("Переменная '{}' уже объявлена", name.name),
                    );
                    continue;
                }
                let id = self.symbols.add(
                    &name.name,
                    SymbolKind::ModuleVar,
                    decl.export,
                    name.span,
                    None,
                );
                self.module_vars.insert(key, id);
                vars.push(HirVar {
                    symbol: id,
                    name: name.name.clone(),
                    export: decl.export,
                    span: name.span,
                });
            }
        }
        vars
    }

    fn predeclare_methods(&mut self, ast: &Module) -> Vec<MethodPredecl> {
        let mut predecls = Vec::new();
        for decl in &ast.methods {
            let mut params = Vec::new();
            let mut seen_params = HashMap::new();
            let mut seen_optional = false;
            for param in &decl.params {
                let key = param.name.name.to_lowercase();
                if seen_params.insert(key, ()).is_some() {
                    self.diag(
                        param.name.span,
                        "sem.duplicate_param",
                        format!("Параметр '{}' уже объявлен", param.name.name),
                    );
                }
                let optional = param.default.is_some();
                if optional {
                    seen_optional = true;
                } else if seen_optional {
                    self.diag(
                        param.name.span,
                        "sem.required_param_after_optional",
                        format!("Обязательный параметр '{}' после необязательного", param.name.name),
                    );
                }
                params.push(ParamInfo {
                    name: param.name.name.clone(),
                    by_value: param.by_value,
                    optional,
                });
            }

            let key = decl.name.name.to_lowercase();
            if self.module_vars.contains_key(&key) {
                self.diag(
                    decl.name.span,
                    "sem.name_conflict",
                    format!("Имя '{}' уже используется переменной модуля", decl.name.name),
                );
            } else if self.module_methods.contains_key(&key) {
                self.diag(
                    decl.name.span,
                    "sem.duplicate_method",
                    format!("Метод '{}' уже объявлен", decl.name.name),
                );
            }
            let symbol = self.symbols.add(
                &decl.name.name,
                SymbolKind::ModuleMethod,
                decl.export,
                decl.name.span,
                Some(params.clone()),
            );
            if !self.module_vars.contains_key(&key) && !self.module_methods.contains_key(&key) {
                self.module_methods.insert(key, symbol);
            }
            predecls.push(MethodPredecl { symbol, params });
        }
        predecls
    }

    fn bind_method(&mut self, decl: &MethodDecl, predecl: &MethodPredecl) -> HirMethod {
        let mut locals: HashMap<String, SymbolId> = HashMap::new();
        let mut param_symbols = Vec::new();
        for param in &decl.params {
            let key = param.name.name.to_lowercase();
            let id = self.symbols.add(
                &param.name.name,
                SymbolKind::Param,
                false,
                param.name.span,
                None,
            );
            if !locals.contains_key(&key) {
                locals.insert(key, id);
            }
            param_symbols.push(id);
        }

        let mut params = Vec::new();
        for ((param, symbol), info) in decl
            .params
            .iter()
            .zip(param_symbols.iter())
            .zip(predecl.params.iter())
        {
            let default = param.default.as_ref().map(|e| self.bind_expr(e, &locals));
            params.push(HirParam {
                symbol: *symbol,
                name: param.name.name.clone(),
                by_value: info.by_value,
                default,
                span: param.span,
            });
        }

        self.collect_locals(&decl.body, &mut locals);
        let body = self.bind_statements(&decl.body, &locals);
        HirMethod {
            symbol: predecl.symbol,
            name: decl.name.name.clone(),
            kind: decl.kind,
            params,
            export: decl.export,
            body,
            span: decl.span,
        }
    }

    fn collect_locals(&mut self, stmts: &[Stmt], locals: &mut HashMap<String, SymbolId>) {
        for stmt in stmts {
            self.collect_locals_stmt(stmt, locals);
        }
    }

    fn collect_locals_stmt(&mut self, stmt: &Stmt, locals: &mut HashMap<String, SymbolId>) {
        match stmt {
            Stmt::Var(decl) => {
                for name in &decl.names {
                    let key = name.name.to_lowercase();
                    if locals.contains_key(&key) {
                        self.diag(
                            name.span,
                            "sem.duplicate_local",
                            format!("Локальная переменная '{}' уже объявлена", name.name),
                        );
                    } else {
                        let id = self.symbols.add(
                            &name.name,
                            SymbolKind::LocalVar,
                            false,
                            name.span,
                            None,
                        );
                        locals.insert(key, id);
                    }
                }
            }
            Stmt::Assign { target: Expr::Ident(name), .. } => {
                self.ensure_implicit_local(name, locals);
            }
            Stmt::For { counter: Expr::Ident(name), body, .. } => {
                self.ensure_implicit_local(name, locals);
                self.collect_locals(body, locals);
            }
            Stmt::ForEach { var, body, .. } => {
                self.ensure_implicit_local(var, locals);
                self.collect_locals(body, locals);
            }
            Stmt::If { branches, else_branch, .. } => {
                for (_, body) in branches {
                    self.collect_locals(body, locals);
                }
                if let Some(body) = else_branch {
                    self.collect_locals(body, locals);
                }
            }
            Stmt::While { body, .. } => self.collect_locals(body, locals),
            Stmt::Try { body, except_body, .. } => {
                self.collect_locals(body, locals);
                self.collect_locals(except_body, locals);
            }
            _ => {}
        }
    }

    fn ensure_implicit_local(&mut self, ident: &Ident, locals: &mut HashMap<String, SymbolId>) {
        let key = ident.name.to_lowercase();
        if locals.contains_key(&key)
            || self.module_vars.contains_key(&key)
            || self.module_methods.contains_key(&key)
            || key == "этотобъект"
        {
            return;
        }
        let id = self.symbols.add(&ident.name, SymbolKind::LocalVar, false, ident.span, None);
        locals.insert(key, id);
    }

    fn resolve_name(
        &self,
        name: &str,
        locals: &HashMap<String, SymbolId>,
    ) -> Option<NameBinding> {
        let key = name.to_lowercase();
        if let Some(&symbol) = locals.get(&key) {
            let kind = self.symbols.get(symbol).kind;
            return Some(NameBinding::Symbol(symbol, kind));
        }
        if let Some(&symbol) = self.module_vars.get(&key) {
            return Some(NameBinding::Symbol(symbol, SymbolKind::ModuleVar));
        }
        if let Some(&symbol) = self.module_methods.get(&key) {
            return Some(NameBinding::Symbol(symbol, SymbolKind::ModuleMethod));
        }
        if key == "этотобъект" {
            return Some(NameBinding::This);
        }
        if let Some(function) = self.registry.find_global_function(name) {
            return Some(NameBinding::GlobalFunction(function.id, function.name.clone()));
        }
        if let Some(property) = self.registry.find_global_property(name) {
            return Some(NameBinding::GlobalProperty(property.id, property.name.clone()));
        }
        None
    }

    fn bind_ident(&mut self, ident: &Ident, locals: &HashMap<String, SymbolId>) -> HirExpr {
        let Some(binding) = self.resolve_name(&ident.name, locals) else {
            self.diag(
                ident.span,
                "sem.unknown_identifier",
                format!("Неизвестный идентификатор '{}'", ident.name),
            );
            return HirExpr::Undefined { span: ident.span };
        };
        match binding {
            NameBinding::Symbol(symbol, SymbolKind::ModuleMethod) => HirExpr::MethodRef {
                symbol,
                name: ident.name.clone(),
                span: ident.span,
            },
            NameBinding::Symbol(symbol, _) => HirExpr::Var {
                symbol,
                name: ident.name.clone(),
                span: ident.span,
            },
            NameBinding::This => HirExpr::This { span: ident.span },
            NameBinding::GlobalFunction(id, name) => HirExpr::GlobalFunctionRef {
                id,
                name,
                span: ident.span,
            },
            NameBinding::GlobalProperty(id, name) => HirExpr::GlobalProperty {
                id,
                name,
                span: ident.span,
            },
        }
    }

    fn bind_expr(&mut self, expr: &Expr, locals: &HashMap<String, SymbolId>) -> HirExpr {
        match expr {
            Expr::Number { raw, span } => HirExpr::Number { raw: raw.clone(), span: *span },
            Expr::String { raw, span } => HirExpr::String { raw: raw.clone(), span: *span },
            Expr::Date { raw, span } => HirExpr::Date { raw: raw.clone(), span: *span },
            Expr::Bool { value, span } => HirExpr::Bool { value: *value, span: *span },
            Expr::Undefined { span } => HirExpr::Undefined { span: *span },
            Expr::Null { span } => HirExpr::Null { span: *span },
            Expr::Omitted { span } => HirExpr::Omitted { span: *span },
            Expr::Ident(ident) => self.bind_ident(ident, locals),
            Expr::Member { object, name, span } => HirExpr::Member {
                object: Box::new(self.bind_expr(object, locals)),
                name: name.name.clone(),
                span: *span,
            },
            Expr::Index { object, index, span } => HirExpr::Index {
                object: Box::new(self.bind_expr(object, locals)),
                index: Box::new(self.bind_expr(index, locals)),
                span: *span,
            },
            Expr::Call { callee, args, span } => self.bind_call(callee, args, *span, locals),
            Expr::New { type_expr, args, span } => self.bind_new(type_expr, args, *span, locals),
            Expr::Ternary { condition, when_true, when_false, span } => HirExpr::Ternary {
                condition: Box::new(self.bind_expr(condition, locals)),
                when_true: Box::new(self.bind_expr(when_true, locals)),
                when_false: Box::new(self.bind_expr(when_false, locals)),
                span: *span,
            },
            Expr::Unary { op, operand, span } => HirExpr::Unary {
                op: *op,
                operand: Box::new(self.bind_expr(operand, locals)),
                span: *span,
            },
            Expr::Binary { op, left, right, span } => HirExpr::Binary {
                op: *op,
                left: Box::new(self.bind_expr(left, locals)),
                right: Box::new(self.bind_expr(right, locals)),
                span: *span,
            },
        }
    }

    fn bind_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        span: Span,
        locals: &HashMap<String, SymbolId>,
    ) -> HirExpr {
        let target = if let Expr::Ident(ident) = callee {
            match self.resolve_name(&ident.name, locals) {
                Some(NameBinding::Symbol(symbol, SymbolKind::ModuleMethod)) => {
                    let params = self.symbols.get(symbol).params.clone().unwrap_or_default();
                    self.check_arity(span, &ident.name, &params, args.len());
                    HirCallTarget::Method { symbol, name: ident.name.clone() }
                }
                Some(NameBinding::GlobalFunction(id, name)) => {
                    let params = self
                        .registry
                        .find_global_function(&name)
                        .map(|f| f.params.clone())
                        .unwrap_or_default();
                    self.check_arity(span, &ident.name, &params, args.len());
                    HirCallTarget::GlobalFunction { id, name }
                }
                Some(_) => {
                    self.diag(
                        ident.span,
                        "sem.not_callable",
                        format!("'{}' не является вызываемой функцией", ident.name),
                    );
                    HirCallTarget::Dynamic(Box::new(self.bind_ident(ident, locals)))
                }
                None => {
                    self.diag(
                        ident.span,
                        "sem.unknown_identifier",
                        format!("Неизвестный идентификатор '{}'", ident.name),
                    );
                    HirCallTarget::Dynamic(Box::new(HirExpr::Undefined { span: ident.span }))
                }
            }
        } else {
            HirCallTarget::Dynamic(Box::new(self.bind_expr(callee, locals)))
        };
        let bound_args = args.iter().map(|a| self.bind_expr(a, locals)).collect();
        HirExpr::Call {
            target,
            args: bound_args,
            span,
        }
    }

    fn check_arity(&mut self, span: Span, name: &str, params: &[ParamInfo], argc: usize) {
        let min = params.iter().filter(|p| !p.optional).count();
        let max = params.len();
        if argc < min || argc > max {
            self.diag(
                span,
                "sem.wrong_arg_count",
                format!(
                    "Неверное число аргументов вызова '{}': передано {}, ожидается от {} до {}",
                    name, argc, min, max
                ),
            );
        }
    }

    fn bind_new(
        &mut self,
        type_expr: &Expr,
        args: &[Expr],
        span: Span,
        locals: &HashMap<String, SymbolId>,
    ) -> HirExpr {
        let type_ref = match type_expr {
            Expr::Ident(ident) => match self.registry.find_type(&ident.name) {
                Some(info) => HirNewType::Resolved {
                    id: info.id,
                    name: info.name.clone(),
                },
                None => {
                    // `Новый (Имя)` (dynamic type from variable) loses its parens in the
                    // AST; distinguish it from an unknown static type name by trying to
                    // resolve the identifier as a value binding.
                    match self.resolve_name(&ident.name, locals) {
                        Some(NameBinding::Symbol(_, _))
                        | Some(NameBinding::This)
                        | Some(NameBinding::GlobalProperty(_, _)) => {
                            HirNewType::Dynamic(Box::new(self.bind_ident(ident, locals)))
                        }
                        _ => {
                            self.diag(
                                ident.span,
                                "sem.unknown_type",
                                format!("Неизвестный тип '{}'", ident.name),
                            );
                            HirNewType::Unresolved {
                                name: ident.name.clone(),
                                span: ident.span,
                            }
                        }
                    }
                }
            },
            other => HirNewType::Dynamic(Box::new(self.bind_expr(other, locals))),
        };
        let bound_args = args.iter().map(|a| self.bind_expr(a, locals)).collect();
        HirExpr::New {
            type_ref,
            args: bound_args,
            span,
        }
    }

    fn bind_lvalue(&mut self, expr: &Expr, locals: &HashMap<String, SymbolId>) -> HirExpr {
        let bound = self.bind_expr(expr, locals);
        match (&bound, expr) {
            (HirExpr::Undefined { .. }, _) => bound,
            (HirExpr::Var { .. }, _) | (HirExpr::Member { .. }, _) | (HirExpr::Index { .. }, _) => bound,
            _ => {
                self.diag(
                    expr.span(),
                    "sem.invalid_assignment_target",
                    "Недопустимая цель присваивания",
                );
                bound
            }
        }
    }

    fn bind_statements(
        &mut self,
        stmts: &[Stmt],
        locals: &HashMap<String, SymbolId>,
    ) -> Vec<HirStmt> {
        stmts
            .iter()
            .filter_map(|stmt| self.bind_stmt(stmt, locals))
            .collect()
    }

    fn bind_stmt(
        &mut self,
        stmt: &Stmt,
        locals: &HashMap<String, SymbolId>,
    ) -> Option<HirStmt> {
        match stmt {
            Stmt::Var(decl) => {
                let mut symbols = Vec::new();
                for name in &decl.names {
                    let key = name.name.to_lowercase();
                    if let Some(&symbol) = locals.get(&key) {
                        symbols.push(symbol);
                    } else if let Some(&symbol) = self.module_vars.get(&key) {
                        symbols.push(symbol);
                    }
                }
                Some(HirStmt::VarDecl { symbols, span: decl.span })
            }
            Stmt::Assign { target, value, span } => Some(HirStmt::Assign {
                target: self.bind_lvalue(target, locals),
                value: self.bind_expr(value, locals),
                span: *span,
            }),
            Stmt::Expr { expr, span } => Some(HirStmt::Expr {
                expr: self.bind_expr(expr, locals),
                span: *span,
            }),
            Stmt::Return { value, span } => Some(HirStmt::Return {
                value: value.as_ref().map(|e| self.bind_expr(e, locals)),
                span: *span,
            }),
            Stmt::Raise { value, span } => Some(HirStmt::Raise {
                value: value.as_ref().map(|e| self.bind_expr(e, locals)),
                span: *span,
            }),
            Stmt::Break { span } => Some(HirStmt::Break { span: *span }),
            Stmt::Continue { span } => Some(HirStmt::Continue { span: *span }),
            Stmt::Execute { code, span } => Some(HirStmt::Execute {
                code: self.bind_expr(code, locals),
                span: *span,
            }),
            Stmt::AddHandler { event, handler, span } => Some(HirStmt::AddHandler {
                event: self.bind_expr(event, locals),
                handler: self.bind_expr(handler, locals),
                span: *span,
            }),
            Stmt::RemoveHandler { event, handler, span } => Some(HirStmt::RemoveHandler {
                event: self.bind_expr(event, locals),
                handler: self.bind_expr(handler, locals),
                span: *span,
            }),
            _ => None,
        }
    }
}
```

Update `crates/bsl-semantics/src/lib.rs`:

```rust
pub mod binder;
pub mod hir;
pub mod registry;
pub mod symbols;

pub use binder::{bind_module, BindResult};
pub use hir::*;
pub use registry::{
    ContextRegistry, GlobalFunctionId, GlobalFunctionInfo, GlobalPropertyId, GlobalPropertyInfo,
    MethodInfo, PropertyInfo, TypeId, TypeInfo,
};
pub use symbols::{ParamInfo, Symbol, SymbolId, SymbolKind, SymbolTable};
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-semantics --test binder_expr`
Expected: PASS (8 tests). If the duplicate-param test emits `sem.duplicate_param` only once, verify `error_codes` contains it; do not double-report it in `bind_method` (predeclare owns that diagnostic). Then `cargo test --workspace` passes (M0 + registry + binder tests).

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/bsl-semantics
git commit -m "feat(semantics): bind declarations, expressions and calls to HIR"
```

---

### Task 3: Binder — control-flow statements and invalid assignment targets

**Files:**
- Modify: `crates/bsl-semantics/src/binder.rs`
- Test: `crates/bsl-semantics/tests/binder_stmt.rs`

**Interfaces:**
- Consumes: Task 2 `bind_module`, `HirStmt`, `HirExpr`.
- Produces: control-flow arms in `bind_stmt` for `If`, `While`, `For`, `ForEach`, `Try`, `Goto`, `Label`; diagnosis of invalid assignment/loop targets; all statements in methods and module body bound.

- [ ] **Step 1: Write the failing control-flow tests**

Create `crates/bsl-semantics/tests/binder_stmt.rs`:

```rust
use bsl_semantics::{
    bind_module, BindResult, ContextRegistry, HirExpr, HirStmt, SymbolKind,
};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn bind(src: &str) -> BindResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "parse: {:?}", parsed.diagnostics);
    bind_module(&parsed.module, &ContextRegistry::new())
}

#[test]
fn if_while_for_foreach_bind_nested_bodies() {
    let result = bind(
        "Перем Массив;\n\
         Процедура П()\n\
             Если А Тогда\n\
                 Б = 1;\n\
             ИначеЕсли В Тогда\n\
                 Б = 2;\n\
             Иначе\n\
                 Б = 3;\n\
             КонецЕсли;\n\
             Пока Б > 0 Цикл\n\
                 Б = Б - 1;\n\
             КонецЦикла;\n\
             Для Индекс = 1 По 3 Цикл\n\
                 Б = Индекс;\n\
             КонецЦикла;\n\
             Для Каждого Элемент Из Массив Цикл\n\
                 Б = Элемент;\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let body = &result.module.methods[0].body;
    match &body[0] {
        HirStmt::If { branches, else_branch, .. } => {
            assert_eq!(branches.len(), 2);
            assert!(branches[0].1.len() == 1);
            assert!(branches[1].1.len() == 1);
            assert_eq!(else_branch.as_ref().unwrap().len(), 1);
        }
        other => panic!("expected If, got {other:?}"),
    }
    assert!(matches!(body[1], HirStmt::While { .. }));
    assert!(matches!(body[2], HirStmt::For { .. }));
    assert!(matches!(body[3], HirStmt::ForEach { .. }));

    for name in ["Индекс", "Элемент"] {
        let sym = result
            .module
            .symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("missing symbol {name}"));
        assert_eq!(sym.kind, SymbolKind::LocalVar);
    }
}

#[test]
fn implicit_local_from_nested_branch_is_visible_after_branch() {
    let result = bind(
        "Процедура П(Условие)\n\
             Если Условие Тогда\n\
                 А = 1;\n\
             КонецЕсли;\n\
             Возврат А;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let symbols: Vec<_> = result
        .module
        .symbols
        .iter()
        .filter(|s| s.name == "А")
        .map(|s| s.kind)
        .collect();
    assert_eq!(symbols, vec![SymbolKind::LocalVar]);
    assert!(matches!(
        &result.module.methods[0].body[1],
        HirStmt::Return { value: Some(HirExpr::Var { .. }), .. }
    ));
}

#[test]
fn try_raise_flow_control_and_goto_bind() {
    let result = bind(
        "Процедура П()\n\
             Попытка\n\
                 А = 1;\n\
             Исключение\n\
                 Б = 2;\n\
             КонецПопытки;\n\
             ВызватьИсключение \"ошибка\";\n\
             ВызватьИсключение;\n\
             Возврат;\n\
             Продолжить;\n\
             Прервать;\n\
             Перейти ~Метка;\n\
             ~Метка:\n\
             Выполнить \"А = 1\";\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let body = &result.module.methods[0].body;
    assert!(matches!(body[0], HirStmt::Try { .. }));
    assert!(matches!(body[1], HirStmt::Raise { value: Some(_), .. }));
    assert!(matches!(body[2], HirStmt::Raise { value: None, .. }));
    assert!(matches!(body[3], HirStmt::Return { value: None, .. }));
    assert!(matches!(body[4], HirStmt::Continue { .. }));
    assert!(matches!(body[5], HirStmt::Break { .. }));
    assert!(matches!(body[6], HirStmt::Goto { ref label, .. } if label == "Метка"));
    assert!(matches!(body[7], HirStmt::Label { ref name, .. } if name == "Метка"));
    assert!(matches!(body[8], HirStmt::Execute { .. }));
}

#[test]
fn invalid_assignment_targets_are_diagnosed() {
    let result = bind(
        "Процедура П()\n\
             1 = 2;\n\
             (1 + 2) = 3;\n\
         КонецПроцедуры",
    );
    let codes: Vec<_> = result.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(
        codes.iter().filter(|c| **c == "sem.invalid_assignment_target").count(),
        2,
        "{codes:?}"
    );
}

#[test]
fn module_body_control_flow_binds_with_module_scope() {
    let result = bind(
        "Перем Флаг;\n\
         Если Флаг Тогда\n\
             Начать();\n\
         КонецЕсли;",
    );
    // Начать is unknown → diagnostic, but control flow itself binds.
    assert!(result.diagnostics.iter().any(|d| d.code == "sem.unknown_identifier"));
    assert!(matches!(result.module.body[0], HirStmt::If { .. }));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-semantics --test binder_stmt`
Expected: FAIL — `If`/`While`/`For`/`ForEach`/`Try`/`Goto`/`Label` statements are dropped (`body` empty or missing elements).

- [ ] **Step 3: Implement control-flow binding**

In `crates/bsl-semantics/src/binder.rs`, add the following arms to `Binder::bind_stmt` (before the final `_ => None`):

```rust
            Stmt::If { branches, else_branch, span } => {
                let bound_branches = branches
                    .iter()
                    .map(|(condition, body)| {
                        (
                            self.bind_expr(condition, locals),
                            self.bind_statements(body, locals),
                        )
                    })
                    .collect();
                let bound_else = else_branch
                    .as_ref()
                    .map(|body| self.bind_statements(body, locals));
                Some(HirStmt::If {
                    branches: bound_branches,
                    else_branch: bound_else,
                    span: *span,
                })
            }
            Stmt::While { condition, body, span } => Some(HirStmt::While {
                condition: self.bind_expr(condition, locals),
                body: self.bind_statements(body, locals),
                span: *span,
            }),
            Stmt::For { counter, from, to, body, span } => Some(HirStmt::For {
                counter: self.bind_lvalue(counter, locals),
                from: self.bind_expr(from, locals),
                to: self.bind_expr(to, locals),
                body: self.bind_statements(body, locals),
                span: *span,
            }),
            Stmt::ForEach { var, collection, body, span } => Some(HirStmt::ForEach {
                var: self.bind_ident(var, locals),
                collection: self.bind_expr(collection, locals),
                body: self.bind_statements(body, locals),
                span: *span,
            }),
            Stmt::Try { body, except_body, span } => Some(HirStmt::Try {
                body: self.bind_statements(body, locals),
                except_body: self.bind_statements(except_body, locals),
                span: *span,
            }),
            Stmt::Goto { label, span } => Some(HirStmt::Goto {
                label: label.name.clone(),
                span: *span,
            }),
            Stmt::Label { name, span } => Some(HirStmt::Label {
                name: name.name.clone(),
                span: *span,
            }),
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-semantics --test binder_stmt`
Expected: PASS (5 tests). Then `cargo test --workspace` passes (all prior M0 + M1a tests).

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-semantics
git commit -m "feat(semantics): bind control-flow statements and diagnose invalid targets"
```

---

### Task 4: HIR snapshot tests

**Files:**
- Test: `crates/bsl-semantics/tests/hir_snapshot.rs`

**Interfaces:**
- Consumes: Task 2/3 `bind_module`, HIR types.
- Produces: deterministic textual HIR snapshots (test helper `render_module`) for two representative modules, proving symbol ids, resolution and statement structure stay stable.

- [ ] **Step 1: Write the failing snapshot test**

Create `crates/bsl-semantics/tests/hir_snapshot.rs`:

```rust
use bsl_semantics::{
    bind_module, ContextRegistry, HirCallTarget, HirExpr, HirModule, HirNewType, HirStmt,
};
use bsl_syntax::{parse_module, BinaryOp, SourceId, SourceText, UnaryOp};

fn bind(src: &str) -> HirModule {
    let text = SourceText::new(SourceId(0), "snapshot.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "parse: {:?}", parsed.diagnostics);
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    let result = bind_module(&parsed.module, &registry);
    assert!(result.diagnostics.is_empty(), "bind: {:?}", result.diagnostics);
    result.module
}

fn render_expr(expr: &HirExpr) -> String {
    match expr {
        HirExpr::Number { raw, .. } => raw.clone(),
        HirExpr::String { raw, .. } => raw.clone(),
        HirExpr::Date { raw, .. } => raw.clone(),
        HirExpr::Bool { value, .. } => if *value { "Истина" } else { "Ложь" }.to_string(),
        HirExpr::Undefined { .. } => "Неопределено".to_string(),
        HirExpr::Null { .. } => "Null".to_string(),
        HirExpr::Omitted { .. } => "<omitted>".to_string(),
        HirExpr::Var { symbol, name, .. } => format!("var#{symbol}:{name}"),
        HirExpr::This { .. } => "this".to_string(),
        HirExpr::MethodRef { symbol, name, .. } => format!("method-ref#{symbol}:{name}"),
        HirExpr::GlobalFunctionRef { name, .. } => format!("global:{name}"),
        HirExpr::GlobalProperty { name, .. } => format!("global-prop:{name}"),
        HirExpr::Member { object, name, .. } => format!("{}.{name}", render_expr(object)),
        HirExpr::Index { object, index, .. } => {
            format!("{}[{}]", render_expr(object), render_expr(index))
        }
        HirExpr::Call { target, args, .. } => {
            let callee = match target {
                HirCallTarget::Method { name, .. } => format!("method:{name}"),
                HirCallTarget::GlobalFunction { name, .. } => format!("global:{name}"),
                HirCallTarget::Dynamic(callee) => render_expr(callee),
            };
            let args: Vec<_> = args.iter().map(render_expr).collect();
            format!("{callee}({})", args.join(", "))
        }
        HirExpr::New { type_ref, args, .. } => {
            let ty = match type_ref {
                HirNewType::Resolved { name, .. } => format!("type:{name}"),
                HirNewType::Dynamic(expr) => format!("dyn:{}", render_expr(expr)),
                HirNewType::Unresolved { name, .. } => format!("?{name}"),
            };
            let args: Vec<_> = args.iter().map(render_expr).collect();
            format!("Новый {ty}({})", args.join(", "))
        }
        HirExpr::Ternary { condition, when_true, when_false, .. } => format!(
            "?({}, {}, {})",
            render_expr(condition),
            render_expr(when_true),
            render_expr(when_false)
        ),
        HirExpr::Unary { op, operand, .. } => {
            let op = match op {
                UnaryOp::Plus => "+",
                UnaryOp::Minus => "-",
                UnaryOp::Not => "Не",
            };
            format!("({op} {})", render_expr(operand))
        }
        HirExpr::Binary { op, left, right, .. } => {
            let op = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::Eq => "=",
                BinaryOp::NotEq => "<>",
                BinaryOp::Lt => "<",
                BinaryOp::Le => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Ge => ">=",
                BinaryOp::And => "И",
                BinaryOp::Or => "ИЛИ",
            };
            format!("({} {op} {})", render_expr(left), render_expr(right))
        }
    }
}

fn render_stmts(stmts: &[HirStmt], indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    for stmt in stmts {
        match stmt {
            HirStmt::VarDecl { symbols, .. } => {
                out.push_str(&format!("{pad}var-decl {symbols:?}\n"));
            }
            HirStmt::Assign { target, value, .. } => {
                out.push_str(&format!("{pad}assign {} = {}\n", render_expr(target), render_expr(value)));
            }
            HirStmt::Expr { expr, .. } => {
                out.push_str(&format!("{pad}expr {}\n", render_expr(expr)));
            }
            HirStmt::Return { value, .. } => {
                let value = value.as_ref().map(render_expr).unwrap_or_else(|| "<void>".to_string());
                out.push_str(&format!("{pad}return {value}\n"));
            }
            HirStmt::If { branches, else_branch, .. } => {
                out.push_str(&format!("{pad}if\n"));
                for (cond, body) in branches {
                    out.push_str(&format!("{pad}  when {}\n", render_expr(cond)));
                    render_stmts(body, indent + 4, out);
                }
                if let Some(body) = else_branch {
                    out.push_str(&format!("{pad}  else\n"));
                    render_stmts(body, indent + 4, out);
                }
            }
            HirStmt::While { condition, body, .. } => {
                out.push_str(&format!("{pad}while {}\n", render_expr(condition)));
                render_stmts(body, indent + 2, out);
            }
            HirStmt::For { counter, from, to, body, .. } => {
                out.push_str(&format!(
                    "{pad}for {} from {} to {}\n",
                    render_expr(counter),
                    render_expr(from),
                    render_expr(to)
                ));
                render_stmts(body, indent + 2, out);
            }
            HirStmt::ForEach { var, collection, body, .. } => {
                out.push_str(&format!("{pad}foreach {} in {}\n", render_expr(var), render_expr(collection)));
                render_stmts(body, indent + 2, out);
            }
            HirStmt::Try { body, except_body, .. } => {
                out.push_str(&format!("{pad}try\n"));
                render_stmts(body, indent + 2, out);
                out.push_str(&format!("{pad}except\n"));
                render_stmts(except_body, indent + 2, out);
            }
            HirStmt::Raise { value, .. } => {
                let value = value.as_ref().map(render_expr).unwrap_or_else(|| "<void>".to_string());
                out.push_str(&format!("{pad}raise {value}\n"));
            }
            HirStmt::Break { .. } => out.push_str(&format!("{pad}break\n")),
            HirStmt::Continue { .. } => out.push_str(&format!("{pad}continue\n")),
            HirStmt::Goto { label, .. } => out.push_str(&format!("{pad}goto {label}\n")),
            HirStmt::Label { name, .. } => out.push_str(&format!("{pad}label {name}\n")),
            HirStmt::Execute { code, .. } => {
                out.push_str(&format!("{pad}execute {}\n", render_expr(code)));
            }
            HirStmt::AddHandler { event, handler, .. } => {
                out.push_str(&format!("{pad}add-handler {}, {}\n", render_expr(event), render_expr(handler)));
            }
            HirStmt::RemoveHandler { event, handler, .. } => {
                out.push_str(&format!("{pad}remove-handler {}, {}\n", render_expr(event), render_expr(handler)));
            }
        }
    }
}

fn render_module(module: &HirModule) -> String {
    let mut out = String::new();
    out.push_str("symbols:\n");
    for symbol in module.symbols.iter() {
        out.push_str(&format!(
            "  #{} {:?} {} export={}\n",
            symbol.id, symbol.kind, symbol.name, symbol.export
        ));
    }
    out.push_str("vars:\n");
    for var in &module.vars {
        out.push_str(&format!("  #{} {} export={}\n", var.symbol, var.name, var.export));
    }
    out.push_str("methods:\n");
    for method in &module.methods {
        let params: Vec<_> = method
            .params
            .iter()
            .map(|p| {
                let default = p
                    .default
                    .as_ref()
                    .map(|d| format!("={}", render_expr(d)))
                    .unwrap_or_default();
                format!("#{}{}{}{}", p.symbol, p.name, if p.by_value { ":val" } else { "" }, default)
            })
            .collect();
        out.push_str(&format!(
            "  #{} {:?} {}({}) export={}\n",
            method.symbol,
            method.kind,
            method.name,
            params.join(", "),
            method.export
        ));
        render_stmts(&method.body, 4, &mut out);
    }
    if !module.body.is_empty() {
        out.push_str("body:\n");
        render_stmts(&module.body, 2, &mut out);
    }
    out
}

#[test]
fn snapshot_simple_function() {
    let module = bind(
        "Перем Счетчик Экспорт;\n\
         Функция Удвоить(Знач Х)\n\
             Возврат Х * 2;\n\
         КонецФункции",
    );
    let expected = "\
symbols:
  #0 ModuleVar Счетчик export=true
  #1 ModuleMethod Удвоить export=false
  #2 Param Х export=false
vars:
  #0 Счетчик export=true
methods:
  #1 Function Удвоить(#2Х:val) export=false
    return (var#2:Х * 2)
";
    assert_eq!(render_module(&module), expected);
}

#[test]
fn snapshot_implicit_locals_and_control_flow() {
    let module = bind(
        "Процедура Тест()\n\
             А = 1;\n\
             Если А = 1 Тогда\n\
                 Б = 2;\n\
             КонецЕсли;\n\
         КонецПроцедуры",
    );
    let expected = "\
symbols:
  #0 ModuleMethod Тест export=false
  #1 LocalVar А export=false
  #2 LocalVar Б export=false
vars:
methods:
  #0 Procedure Тест() export=false
    assign var#1:А = 1
    if
      when (var#1:А = 1)
        assign var#2:Б = 2
";
    assert_eq!(render_module(&module), expected);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-semantics --test hir_snapshot`
Expected: FAIL only if binder output differs or test file doesn't compile; if it compiles and passes immediately, that is acceptable for a snapshot characterization test — proceed to Step 3 to confirm no incidental issues.

- [ ] **Step 3: Run all semantics tests and fix any mismatches**

Run: `cargo test -p bsl-semantics`
Expected: all tests pass. If a snapshot differs, inspect whether the binder or the expected text is wrong; fix the binder for real semantic bugs, or adjust only formatting in the test helper (never mask wrong symbol ids/resolution). Note: in the expected output, unused imports of `Span`, `SymbolKind`, `ContextRegistry` etc. must be removed or used so the test compiles warning-free.

- [ ] **Step 4: Commit**

```bash
git add crates/bsl-semantics
git commit -m "test(semantics): add HIR snapshot tests"
```

---

### Task 5: Module graph loader (`#Использовать` resolution, cycles, load order)

**Files:**
- Create: `crates/bsl-semantics/src/module_graph.rs`
- Modify: `crates/bsl-semantics/src/lib.rs`
- Test: `crates/bsl-semantics/tests/module_graph.rs`

**Interfaces:**
- Consumes: `bsl_syntax::{parse_module, SourceText, SourceId, Diagnostic, Span}`.
- Produces: `ModuleId(u32)`, `ResolvedImport { path, target: Option<ModuleId>, span }`, `LoadedModule { id, path, source, ast, imports }`, `ModuleGraph { modules, order, diagnostics }`, `ModuleLoader::{new, load}`; resolution candidate order: importer dir then search paths; for each base: `<path>.os`, `<path>` (file), `<path>/package-loader.os` (and if import ends with `.os`, only `<path>`); missing/cycle/read errors produce `mod.*` diagnostics; parse diagnostics aggregated with unique `SourceId`s; `order` lists dependencies before dependents.

- [ ] **Step 1: Write the failing module graph tests**

Create `crates/bsl-semantics/tests/module_graph.rs`:

```rust
use std::fs;
use std::path::PathBuf;

use bsl_semantics::{ModuleGraph, ModuleLoader};
use bsl_syntax::Severity;

fn temp_dir(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_m1a_graph_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write(dir: &PathBuf, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, content).unwrap();
    path
}

fn errors(graph: &ModuleGraph) -> Vec<&'static str> {
    graph
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.code)
        .collect()
}

#[test]
fn loads_single_module_without_imports() {
    let dir = temp_dir("single");
    let entry = write(&dir, "main.os", "Перем А;\nА = 1;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 1);
    assert_eq!(graph.order, vec![graph.modules[0].id]);
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules[0].ast.vars.len(), 1);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn loads_imports_before_importer_and_resolves_same_dir_path() {
    let dir = temp_dir("imports");
    let entry = write(&dir, "main.os", "#Использовать lib\nПроцедура П()\nКонецПроцедуры");
    let lib = write(&dir, "lib.os", "Перем Х Экспорт;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules.len(), 2);
    let lib_id = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "lib.os")
        .unwrap()
        .id;
    let main = graph
        .modules
        .iter()
        .find(|m| m.path.file_name().unwrap() == "main.os")
        .unwrap();
    assert_eq!(main.imports.len(), 1);
    assert_eq!(main.imports[0].target, Some(lib_id));
    assert_eq!(graph.order, vec![lib_id, main.id]);
    assert!(graph.modules.iter().any(|m| m.path == lib.canonicalize().unwrap()));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn resolves_search_path_and_package_loader_directory() {
    let dir = temp_dir("search");
    let libs = dir.join("libs");
    let entry = write(&dir, "main.os", "#Использовать mylib");
    write(&libs, "mylib/package-loader.os", "Перем Модуль Экспорт;");
    let graph = ModuleLoader::new(vec![libs.clone()]).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    assert_eq!(graph.modules.len(), 2);
    assert_eq!(graph.modules[1].imports[0].target, Some(graph.modules[0].id));
    assert!(graph.modules[0]
        .path
        .ends_with(std::path::Path::new("mylib").join("package-loader.os")));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn missing_import_reports_diagnostic_and_keeps_module() {
    let dir = temp_dir("missing");
    let entry = write(&dir, "main.os", "#Использовать nope\nПерем А;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 1);
    assert!(errors(&graph).contains(&"mod.import_not_found"));
    assert!(graph.modules[0].imports[0].target.is_none());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn import_cycle_is_detected_without_infinite_recursion() {
    let dir = temp_dir("cycle");
    let entry = write(&dir, "a.os", "#Использовать b\nПерем А;");
    write(&dir, "b.os", "#Использовать a\nПерем Б;");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 2);
    assert!(errors(&graph).contains(&"mod.import_cycle"));
    assert_eq!(graph.order.len(), 2);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn parse_diagnostics_from_imported_modules_are_aggregated_with_source_ids() {
    let dir = temp_dir("parse_error");
    let entry = write(&dir, "main.os", "#Использовать bad");
    write(&dir, "bad.os", "Если А Тогда\n");
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert_eq!(graph.modules.len(), 2);
    assert!(graph.diagnostics.iter().any(|d| d.code == "parse.expected_endif"));
    let source_ids: std::collections::HashSet<_> = graph
        .diagnostics
        .iter()
        .map(|d| d.span.source)
        .collect();
    assert!(!source_ids.is_empty());
    assert!(graph.modules.iter().any(|m| m.source.text.contains("Если А Тогда")));
    let _ = fs::remove_dir_all(dir);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-semantics --test module_graph`
Expected: FAIL — `ModuleLoader`/`ModuleGraph` missing.

- [ ] **Step 3: Implement module graph loader**

Create `crates/bsl-semantics/src/module_graph.rs`:

```rust
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsl_syntax::{parse_module, Diagnostic, Module, SourceId, SourceText, Span};

pub type ModuleId = u32;

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedImport {
    pub path: String,
    pub target: Option<ModuleId>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LoadedModule {
    pub id: ModuleId,
    pub path: PathBuf,
    pub source: SourceText,
    pub ast: Module,
    pub imports: Vec<ResolvedImport>,
}

#[derive(Debug, Clone, Default)]
pub struct ModuleGraph {
    pub modules: Vec<LoadedModule>,
    pub order: Vec<ModuleId>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Default)]
pub struct ModuleLoader {
    search_paths: Vec<PathBuf>,
}

impl ModuleLoader {
    pub fn new(search_paths: Vec<PathBuf>) -> Self {
        Self { search_paths }
    }

    pub fn load(&self, entry: &Path) -> io::Result<ModuleGraph> {
        let canonical = canonical_or_normalized(entry);
        let text = fs::read_to_string(&canonical)?;
        let mut state = LoadState {
            loader: self,
            modules: Vec::new(),
            by_path: HashMap::new(),
            visiting: HashSet::new(),
            order: Vec::new(),
            diagnostics: Vec::new(),
            next_source_id: 0,
        };
        state.load_text(canonical, text);
        Ok(ModuleGraph {
            modules: state.modules,
            order: state.order,
            diagnostics: state.diagnostics,
        })
    }
}

struct LoadState<'a> {
    loader: &'a ModuleLoader,
    modules: Vec<LoadedModule>,
    by_path: HashMap<PathBuf, ModuleId>,
    visiting: HashSet<PathBuf>,
    order: Vec<ModuleId>,
    diagnostics: Vec<Diagnostic>,
    next_source_id: u32,
}

impl<'a> LoadState<'a> {
    fn load_text(&mut self, path: PathBuf, text: String) -> ModuleId {
        if let Some(&id) = self.by_path.get(&path) {
            return id;
        }
        self.visiting.insert(path.clone());
        let source_id = SourceId(self.next_source_id);
        self.next_source_id += 1;
        let source = SourceText::new(source_id, path.display().to_string(), text);
        let parsed = parse_module(&source);
        self.diagnostics.extend(parsed.diagnostics.iter().cloned());
        let ast = parsed.module;
        let imports_ast = ast.imports.clone();
        let mut imports = Vec::new();

        for import in imports_ast {
            let resolved_path = self.resolve_import_path(&path, &import.path);
            let target = match resolved_path {
                Some(candidate) => {
                    if self.visiting.contains(&candidate) {
                        self.diagnostics.push(Diagnostic::error(
                            import.span,
                            "mod.import_cycle",
                            format!("Циклическая зависимость модуля: '{}'", import.path),
                        ));
                        None
                    } else if let Some(&id) = self.by_path.get(&candidate) {
                        Some(id)
                    } else {
                        match fs::read_to_string(&candidate) {
                            Ok(text) => Some(self.load_text(candidate, text)),
                            Err(error) => {
                                self.diagnostics.push(Diagnostic::error(
                                    import.span,
                                    "mod.import_read_error",
                                    format!("Не удалось прочитать модуль '{}': {error}", import.path),
                                ));
                                None
                            }
                        }
                    }
                }
                None => {
                    self.diagnostics.push(Diagnostic::error(
                        import.span,
                        "mod.import_not_found",
                        format!("Не найден модуль '{}'", import.path),
                    ));
                    None
                }
            };
            imports.push(ResolvedImport {
                path: import.path,
                target,
                span: import.span,
            });
        }

        self.visiting.remove(&path);
        let id = self.modules.len() as ModuleId;
        self.modules.push(LoadedModule {
            id,
            path: path.clone(),
            source,
            ast,
            imports,
        });
        self.by_path.insert(path, id);
        self.order.push(id);
        id
    }

    fn resolve_import_path(&self, importer: &Path, import: &str) -> Option<PathBuf> {
        let mut bases = Vec::new();
        if let Some(dir) = importer.parent() {
            bases.push(dir.to_path_buf());
        }
        bases.extend(self.loader.search_paths.iter().cloned());

        let import_path = Path::new(import);
        let has_os_ext = import_path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("os"))
            .unwrap_or(false);

        for base in bases {
            let mut candidates = Vec::new();
            if has_os_ext {
                candidates.push(base.join(import_path));
            } else {
                candidates.push(base.join(format!("{import}.os")));
                candidates.push(base.join(import_path));
                candidates.push(base.join(import_path).join("package-loader.os"));
            }
            for candidate in candidates {
                if candidate.is_file() {
                    return Some(canonical_or_normalized(&candidate));
                }
            }
        }
        None
    }
}

fn canonical_or_normalized(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
```

Update `crates/bsl-semantics/src/lib.rs`:

```rust
pub mod binder;
pub mod hir;
pub mod module_graph;
pub mod registry;
pub mod symbols;

pub use binder::{bind_module, BindResult};
pub use hir::*;
pub use module_graph::{LoadedModule, ModuleGraph, ModuleId, ModuleLoader, ResolvedImport};
pub use registry::{
    ContextRegistry, GlobalFunctionId, GlobalFunctionInfo, GlobalPropertyId, GlobalPropertyInfo,
    MethodInfo, PropertyInfo, TypeId, TypeInfo,
};
pub use symbols::{ParamInfo, Symbol, SymbolId, SymbolKind, SymbolTable};
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-semantics --test module_graph`
Expected: PASS (6 tests). Then `cargo test --workspace`.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-semantics
git commit -m "feat(semantics): add module graph loader with imports, cycles and diagnostics"
```

---

### Task 6: T2 audit document and README status

**Files:**
- Create: `docs/m1-t2-audit.md`
- Modify: `README.md`
- Test: `crates/bsl-cli/tests/m1a_docs.rs`

**Interfaces:**
- Consumes: M0 frontend + reference corpus files under `C:/w/onescript/OneScript/tests`.
- Produces: `docs/m1-t2-audit.md` with the required audit table and selected T2 list; README updated to M1a status; a small integration test that validates the audit file has the required sections and the selected list is non-empty.

- [ ] **Step 1: Write the failing docs test**

Create `crates/bsl-cli/tests/m1a_docs.rs`:

```rust
#[test]
fn t2_audit_document_has_required_sections() {
    let path = format!("{}/../../docs/m1-t2-audit.md", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
    assert!(text.starts_with("# T2 audit"), "title heading missing");
    for required in ["## Аудит", "## Выбранный список T2 для v1"] {
        assert!(text.contains(required), "missing section: {required}");
    }
    for file in [
        "file-object.os",
        "text-read.os",
        "text-write.os",
        "encodings.os",
        "temp-files.os",
        "global-json.os",
        "regex.os",
    ] {
        assert!(text.contains(file), "audit missing {file}");
    }
    let selected = text
        .split("## Выбранный список T2 для v1")
        .nth(1)
        .unwrap();
    assert!(selected.lines().filter(|l| l.trim_start().starts_with("- ")).count() >= 1);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-cli --test m1a_docs`
Expected: FAIL — `docs/m1-t2-audit.md` does not exist.

- [ ] **Step 3: Produce the audit document**

Inspect each T2 test group in the reference corpus (`C:/w/onescript/OneScript/tests/`):
- `file-object.os`, `text-read.os`, `text-write.os`, `encodings.os`, `temp-files.os`, `global-json.os`, `regex.os`, and every `json/*.os` file.
- For each file: count test methods (`ВсеТесты.Добавить` / test procedures), list contexts constructed via `Новый X`, list global functions/contexts referenced by distinctive names (`Файл`, `ЗаписьТекста`, `ЧтениеТекста`, `КодировкаТекста`, `JSON`, `РегулярноеВыражение`, `НайтиФайлы`, `ПолучитьИмяВременногоФайла`, `УдалитьФайлы`, `ЗаписьJSON`, `ЧтениеJSON` etc.), and external dependencies (temp files, filesystem, encodings, JSON serialization, regex).
- Produce `docs/m1-t2-audit.md` starting with `# T2 audit` and containing:
  1. `## Аудит` — a markdown table with columns `Тест | Что проверяет | Контексты/функции | Внешние зависимости | В v1 T2? | Примечания`, one row per audited file (including each `json/*.os`), based on real inspection (not guesses). Then a short paragraph on major blockers (filesystem semantics, encodings, JSON formatting, regex dialect).
  2. `## Выбранный список T2 для v1` — bullet list of selected T2 scripts/files and a sentence stating the criterion (subset that exercises files/text/JSON/regex with minimal host-specific behavior; excluded files listed in a short `### Исключено` subsection with reasons).
- Do not copy test code into the document; only names and dependency summaries. Do not vendor the corpus.
- Suggested discovery commands (run from repo root, Git Bash):

```bash
cd /c/w/onescript/OneScript
grep -c "ВсеТесты.Добавить" tests/file-object.os tests/text-read.os tests/text-write.os tests/encodings.os tests/temp-files.os tests/global-json.os tests/regex.os tests/json/*.os
grep -ohE "Новый +[А-Яа-яA-Za-z0-9_]+" tests/file-object.os tests/text-read.os tests/text-write.os tests/encodings.os tests/temp-files.os tests/global-json.os tests/regex.os tests/json/*.os | sort | uniq -c | sort -rn
```

- [ ] **Step 4: Update README status and verify**

Replace the status bullet in `README.md`:

```markdown
- Статус: **M0 — frontend skeleton** (лексер, препроцессор, парсер, `bslco check`).
```

with:

```markdown
- Статус: **M1a — semantics/HIR skeleton** (`bsl-semantics`: `ContextRegistry`, HIR, binder, module graph; M1b AIR/bytecode — следующий план).
```

Then run:

Run: `cargo test -p bsl-cli --test m1a_docs`
Expected: PASS (1 test). Also `cargo test --workspace` passes.

- [ ] **Step 5: Commit**

```bash
git add docs/m1-t2-audit.md README.md crates/bsl-cli/tests/m1a_docs.rs
git commit -m "docs: add T2 audit and update M1a status"
```

---

## M1a Acceptance Checklist

- [ ] `cargo test --workspace` passes with pristine output (M0 tests + registry/symbols, binder expr, binder stmt, HIR snapshots, module graph, docs test).
- [ ] `cargo test -p bsl-semantics` covers: case-insensitive registry lookup; implicit locals; module var mutation not shadowed; `ЭтотОбъект` fallback/override; duplicate/ordering/unknown/call diagnostics; arity; calls/method refs/new/ternary; control flow; invalid targets; HIR snapshots; module loader import resolution/search paths/cycles/missing imports/parse-diagnostic aggregation.
- [ ] `docs/m1-t2-audit.md` exists with the audit table and selected T2 list; README updated.
- [ ] No runtime/VM/AIR/LLVM code added; no external crates; clean-room.
