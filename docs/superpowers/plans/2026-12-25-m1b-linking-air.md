# bslco M1b — Cross-module Linking and AIR Lowering Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Complete the semantic front end of `bslco` for the M1 milestone: cross-module `#Использовать` linking in `bsl-semantics`, new `bsl-ir` crate with the target-neutral AIR model and validator, and full HIR→AIR lowering (expressions, statements, control flow, iterators, exceptions, handlers).

**Architecture:** `bsl-semantics::link` builds export tables from `ModuleGraph` and binds each module with import-aware name resolution (`HirImport.target`, `ModuleRef`, imported vars/methods). New crate `crates/bsl-ir` (depends on `bsl-semantics` + `bsl-syntax`) owns `AirModule` (globals + functions), blocks/ops with explicit `unwind` edges, slots (`SlotRef::{Local,Global}`), SSA-style `ValueId` temporaries, validator, and `lower_module(&HirModule, name) -> LowerResult`. Optimizations (const fold/DCE) and register bytecode encoding are the separate follow-up plan M1c (rest of spec §8.1 M1).

**Tech Stack:** Rust 1.101 (edition 2021); cargo; no external crates.

**Spec:** `docs/superpowers/specs/2026-12-25-bsl-native-design.md` — §3.5–3.6 (module graph/name resolution with imports), §4.1–4.2 (AIR, explicit exception edges, slots/SSA, metadata), §8.1 (M1; M1b covers linking + AIR; M1c covers optimizations + bytecode). Prior M1a plan/readme status at `docs/superpowers/plans/2026-12-25-m1a-semantics-hir.md`.

## Scope split

- **This plan (M1b):** cross-module linking; `bsl-ir` AIR model + validation; HIR→AIR lowering for all M1a HIR expressions/statements (including control flow, iterators, try/except, labels/goto, handlers, dynamic execute); AIR snapshots.
- **Follow-up M1c:** AIR const folding/DCE, register bytecode encoding/decoding/disassembler, default-parameter thunks/call ABI metadata.
- **Not in this plan (M2):** runtime values/GC, VM execution, stdlib contexts, host harness.

## Global Constraints

- Repo `C:\w\rust\bslco`; clean-room: do not copy code from the OneScript C# repo (behavior/tests only).
- Rust 1.101, edition 2021; no external crates; commit `Cargo.lock` when workspace members change.
- `bsl-semantics` depends only on `bsl-syntax`; `bsl-ir` depends on `bsl-semantics` + `bsl-syntax`; no runtime/VM/LLVM code.
- BSL semantics from M1a rulings: variables/callables separate namespaces; required params after optional legal; implicit locals shadow methods; `этотобъект` implicit write invalid; annotations preserved in HIR.
- Diagnostics: `bsl_syntax::Diagnostic` with `sem.*`, `mod.*`, `air.*` codes, Russian messages, byte `Span`s.
- AIR target-neutral: no pointers/handle/GC/native layout assumptions; explicit `unwind` edges for potentially throwing operations; no external crates.
- `HirImport.target` links; direct file module object name = imported module file stem (`lib.os` → `lib`, `ОбщиеФункции.os` → `ОбщиеФункции`); directory imports whose target is `<dir>/package-loader.os` do not expose a module object in M1b (custom `ДобавитьМодуль`/`ДобавитьКласс` aliases are runtime type-registry protocol for M2; see Task 1).
- Work only inside `C:\w\rust\bslco`; spec/plan docs not modified by implementers.

## Review Focus

1. **Import linking and namespace** — import module objects resolve after module vars/methods, before implicit This/globals; only `Экспорт` vars/methods visible; non-export member gets `sem.unknown_module_member`; arity of imported methods checked from export metadata; direct `bind_module` API stays compatible (Task 1 tests).
2. **AIR invariants** — validator rejects out-of-range block/unwind/slot/global/value/function ids; valid lowered modules validate; every potentially throwing op inside `Попытка` carries an `unwind` edge and handler begins with `CatchException`; `Raise` has unwind to current handler or propagates (Task 2/3/4 tests).
3. **Lowering semantics** — globals use `SlotRef::Global`, params/locals use `SlotRef::Local`; short-circuit `И`/`ИЛИ` and ternary produce branch CFG; loops and `Для Каждого` use iterator ops and break/continue targets; labels/goto resolve predeclared label blocks (Task 3 tests).
4. **Error paths** — unresolved `Новый` type, unknown/duplicate labels, break/continue outside loop, invalid assignment target from erroneous HIR produce `air.*` diagnostics without panics (Task 3 tests).
5. **Snapshots/hygiene** — AIR snapshots are deterministic; README updated to M1b status; all prior 104 tests stay green; parse-all stays green (Task 4 + acceptance).

---

### Task 1: Cross-module linking in `bsl-semantics`

**Files:**
- Modify: `crates/bsl-semantics/src/hir.rs`
- Modify: `crates/bsl-semantics/src/binder.rs`
- Create: `crates/bsl-semantics/src/link.rs`
- Modify: `crates/bsl-semantics/src/lib.rs`
- Modify: `crates/bsl-semantics/tests/hir_snapshot.rs` (exhaustive HIR renderer needs new variants)
- Test: `crates/bsl-semantics/tests/link.rs`

**Interfaces:**
- Consumes: `ModuleGraph`, `LoadedModule`, `ModuleId`, `ResolvedImport` (module_graph.rs); `ContextRegistry`, `ParamInfo`; `Module`, `MethodKind`, `Diagnostic`, `DiagnosticBag`, `Span`.
- Produces: HIR additions `ExportId`, `HirImport.target: Option<ModuleId>`, `HirExpr::{ModuleRef, ImportedVar, ImportedMethodRef}`, `HirCallTarget::ImportedMethod`; `link.rs::{ExportKind, ExportInfo, ModuleExports, LinkedProgram, bind_graph, bind_module_linked}`; `HirModule` from `bind_graph` indexed by `ModuleId`.

- [ ] **Step 1: Write the failing linking tests**

Create `crates/bsl-semantics/tests/link.rs`:

```rust
use std::fs;
use std::path::PathBuf;

use bsl_semantics::{
    bind_graph, ContextRegistry, HirCallTarget, HirExpr, HirModule, LinkedProgram,
};
use bsl_semantics::module_graph::ModuleLoader;

fn temp_dir(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("bslco_m1b_link_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn write(dir: &PathBuf, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

fn bind_two(dir: &PathBuf, main_src: &str, lib_src: &str) -> LinkedProgram {
    let entry = write(dir, "main.os", main_src);
    write(dir, "lib.os", lib_src);
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    bind_graph(&graph, &ContextRegistry::new())
}

fn error_codes(program: &LinkedProgram) -> Vec<&'static str> {
    program.diagnostics.iter().map(|d| d.code).collect()
}

fn main_module(program: &LinkedProgram) -> &HirModule {
    // The importer is loaded after the dependency in postorder.
    program.modules.last().expect("main module")
}

#[test]
fn import_target_and_exported_vars_and_methods_are_linked() {
    let dir = temp_dir("imports");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             А = lib.Один();\n\
             Б = lib.Значение;\n\
             lib.Скажи(1);\n\
             lib.Скажи(1, 2);\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Функция Один() Экспорт\n\
             Возврат 1;\n\
         КонецФункции\n\
         Процедура Скажи(А, Б = 2) Экспорт\n\
         КонецПроцедуры\n\
         Перем Скрытая;\n\
         Функция Тайна()\n\
             Возврат 2;\n\
         КонецФункции",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main = main_module(&program);
    assert_eq!(main.imports.len(), 1);
    let lib_id = main.imports[0].target.expect("import target linked");
    assert_eq!(program.exports[lib_id as usize].name, "lib");
    let exports: Vec<_> = program.exports[lib_id as usize]
        .exports
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(exports, vec!["Значение", "Один", "Скажи"]);

    let body = &main.methods[0].body;
    match &body[0] {
        bsl_semantics::HirStmt::Assign { value: HirExpr::Call { target: HirCallTarget::ImportedMethod { module, export, name }, .. }, .. } => {
            assert_eq!(*module, lib_id);
            assert_eq!(name, "Один");
            assert_eq!(program.exports[lib_id as usize].exports.iter().find(|e| e.id == *export).unwrap().name, "Один");
        }
        other => panic!("expected imported call, got {other:?}"),
    }
    assert!(matches!(
        &body[1],
        bsl_semantics::HirStmt::Assign { value: HirExpr::ImportedVar { module, name, .. }, .. }
            if *module == lib_id && name == "Значение"
    ));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn imported_method_arity_and_non_export_members_are_diagnosed() {
    let dir = temp_dir("errors");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Процедура П()\n\
             lib.Скажи();\n\
             lib.Скрытая = 1;\n\
             lib.Тайна();\n\
         КонецПроцедуры",
        "Перем Значение Экспорт;\n\
         Процедура Скажи(А, Б = 2) Экспорт\n\
         КонецПроцедуры\n\
         Перем Скрытая;\n\
         Функция Тайна()\n\
             Возврат 2;\n\
         КонецФункции",
    );
    let codes = error_codes(&program);
    assert!(codes.contains(&"sem.wrong_arg_count"), "{codes:?}");
    assert!(codes.contains(&"sem.unknown_module_member"), "{codes:?}");
    let main = main_module(&program);
    assert!(matches!(
        &main.methods[0].body[0],
        bsl_semantics::HirStmt::Assign { value: HirExpr::Call { target: HirCallTarget::ImportedMethod { name, .. }, .. }, .. }
            if name == "Скажи"
    ));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn local_and_module_variables_win_over_import_module_object_name() {
    let dir = temp_dir("shadow");
    let program = bind_two(
        &dir,
        "#Использовать lib\n\
         Перем lib;\n\
         Процедура П()\n\
             Возврат lib;\n\
         КонецПроцедуры",
        "Функция Один() Экспорт\n\
             Возврат 1;\n\
         КонецФункции",
    );
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let main = main_module(&program);
    assert!(matches!(
        &main.methods[0].body[0],
        bsl_semantics::HirStmt::Return { value: Some(HirExpr::Var { name, .. }), .. }
            if name == "lib"
    ));
    let _ = fs::remove_dir_all(dir);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-semantics --test link`
Expected: FAIL — `bind_graph`, `LinkedProgram`, `linked` HIR types missing.

- [ ] **Step 3: Extend HIR and implement linker**

In `crates/bsl-semantics/src/hir.rs` add:

```rust
use crate::module_graph::ModuleId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExportId(pub u32);
```

Change `HirImport`:

```rust
pub struct HirImport {
    pub path: String,
    pub target: Option<ModuleId>,
    pub span: Span,
}
```

Add to `HirExpr`:

```rust
    ModuleRef { module: ModuleId, name: String, span: Span },
    ImportedVar { module: ModuleId, export: ExportId, name: String, span: Span },
    ImportedMethodRef { module: ModuleId, export: ExportId, name: String, span: Span },
```

Include them in `HirExpr::span()`. Add to `HirCallTarget`:

```rust
    ImportedMethod { module: ModuleId, export: ExportId, name: String },
```

Update the exhaustive renderer in `crates/bsl-semantics/tests/hir_snapshot.rs` (otherwise it fails to compile): in `render_expr` add

```rust
        HirExpr::ModuleRef { name, .. } => format!("module:{name}"),
        HirExpr::ImportedVar { name, .. } => format!("imported-var:{name}"),
        HirExpr::ImportedMethodRef { name, .. } => format!("imported-method:{name}"),
```

and in the `HirCallTarget` match inside `HirExpr::Call` add

```rust
                HirCallTarget::ImportedMethod { name, .. } => format!("imported:{name}"),
```

Create `crates/bsl-semantics/src/link.rs`:

```rust
use std::collections::HashMap;

use bsl_syntax::{Diagnostic, DiagnosticBag, MethodKind, Module};

use crate::binder::{bind_module_with_imports, BindContext};
use crate::hir::*;
use crate::module_graph::{ModuleGraph, ModuleId};
use crate::registry::ContextRegistry;
use crate::symbols::ParamInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExportKind {
    Var,
    Method,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportInfo {
    pub id: ExportId,
    pub module: ModuleId,
    pub name: String,
    pub kind: ExportKind,
    pub params: Vec<ParamInfo>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModuleExports {
    pub module: ModuleId,
    pub name: String,
    pub exports: Vec<ExportInfo>,
}

#[derive(Debug, Clone)]
pub struct LinkedProgram {
    pub modules: Vec<HirModule>,
    pub exports: Vec<ModuleExports>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn bind_graph(graph: &ModuleGraph, registry: &ContextRegistry) -> LinkedProgram {
    let mut exports = Vec::with_capacity(graph.modules.len());
    let mut next_export = 0u32;
    for loaded in &graph.modules {
        let module_name = loaded
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("module_{}", loaded.id));
        let mut infos = Vec::new();
        collect_exports(&loaded.ast, loaded.id, &mut next_export, &mut infos);
        exports.push(ModuleExports {
            module: loaded.id,
            name: module_name,
            exports: infos,
        });
    }

    let mut diagnostics = DiagnosticBag::default();
    diagnostics.extend(graph.diagnostics.iter().cloned());
    let exports_by_id: HashMap<ModuleId, &ModuleExports> =
        exports.iter().map(|e| (e.module, e)).collect();
    let mut modules = Vec::with_capacity(graph.modules.len());
    for loaded in &graph.modules {
        let mut import_objects = HashMap::new();
        let mut hir_imports = Vec::new();
        for (index, import) in loaded.ast.imports.iter().enumerate() {
            let resolved = loaded.imports.get(index);
            let target = resolved.and_then(|r| r.target);
            hir_imports.push(HirImport {
                path: import.path.clone(),
                target,
                span: import.span,
            });
            if let Some(module_id) = target {
                if let Some(export_module) = exports_by_id.get(&module_id) {
                    if export_module.name != "package-loader" {
                        import_objects.insert(export_module.name.to_lowercase(), module_id);
                    }
                }
            }
        }
        let context = BindContext {
            imports: hir_imports,
            module_objects: import_objects,
            exports: &exports,
        };
        let result = bind_module_with_imports(&loaded.ast, registry, &context);
        diagnostics.extend(result.diagnostics);
        modules.push(result.module);
    }
    let mut items = diagnostics.into_vec();
    items.sort_by_key(|d| (d.span.source.0, d.span.start, d.span.end));
    LinkedProgram {
        modules,
        exports,
        diagnostics: items,
    }
}

fn collect_exports(
    module: &Module,
    module_id: ModuleId,
    next_export: &mut u32,
    out: &mut Vec<ExportInfo>,
) {
    let mut push = |name: &str, kind: ExportKind, params: Vec<ParamInfo>| {
        let id = ExportId(*next_export);
        *next_export += 1;
        out.push(ExportInfo {
            id,
            module: module_id,
            name: name.to_string(),
            kind,
            params,
        });
    };
    for var in &module.vars {
        if !var.export {
            continue;
        }
        for name in &var.names {
            push(&name.name, ExportKind::Var, Vec::new());
        }
    }
    for method in &module.methods {
        if !method.export {
            continue;
        }
        let params = method
            .params
            .iter()
            .map(|p| ParamInfo {
                name: p.name.name.clone(),
                by_value: p.by_value,
                optional: p.default.is_some(),
            })
            .collect();
        let kind = match method.kind {
            MethodKind::Procedure | MethodKind::Function => ExportKind::Method,
        };
        push(&method.name.name, kind, params);
    }
}

```

In `binder.rs` add import-related context and resolution. Add near `BindResult`:

```rust
use crate::link::{ExportInfo, ExportKind, ModuleExports};

#[derive(Debug, Clone)]
pub struct BindContext<'a> {
    pub imports: Vec<HirImport>,
    pub module_objects: HashMap<String, crate::module_graph::ModuleId>,
    pub exports: &'a [ModuleExports],
}

pub fn bind_module(ast: &Module, registry: &ContextRegistry) -> BindResult {
    bind_module_with_imports(ast, registry, &BindContext {
        imports: ast
            .imports
            .iter()
            .map(|i| HirImport {
                path: i.path.clone(),
                target: None,
                span: i.span,
            })
            .collect(),
        module_objects: HashMap::new(),
        exports: &[],
    })
}

pub fn bind_module_with_imports(
    ast: &Module,
    registry: &ContextRegistry,
    context: &BindContext,
) -> BindResult {
    let mut binder = Binder::new(ast, registry, context);
    let module = binder.bind();
    BindResult {
        module,
        diagnostics: binder.diagnostics.into_vec(),
    }
}
```

Additional binder wiring: add `context: &'a BindContext<'a>` field to `Binder`; constructor `new(ast, registry, context)` stores it; `bind()` uses `self.context.imports.clone()` for `HirModule.imports`; add `NameBinding::ImportedModule(ModuleId, String)`; in `resolve_name` check `self.context.module_objects` after `module_methods`; in `bind_ident` map `ImportedModule(module, name)` to `HirExpr::ModuleRef { module, name, span: ident.span }`. Keep existing `bind_module` behavior as a wrapper with empty imports/context so all M1a tests remain green.

Change `Binder` struct to hold `context: &'a BindContext<'a>`; constructor signature `fn new(ast, registry, context)`. `bind()` uses `let imports = self.context.imports.clone();` instead of mapping AST imports. Add `NameBinding::ImportedModule(crate::module_graph::ModuleId, String)` and resolution in `resolve_name` after `module_methods`:

```rust
        if let Some(&module) = self.context.module_objects.get(&key) {
            return Some(NameBinding::ImportedModule(module, name.to_string()));
        }
```

In `bind_ident` handle `ImportedModule(module, name)` → `HirExpr::ModuleRef { module, name, span: ident.span }`.

Add helper methods to `Binder`:

```rust
    fn find_export(&self, module: crate::module_graph::ModuleId, name: &str) -> Option<ExportInfo> {
        self.context
            .exports
            .iter()
            .find(|m| m.module == module)?
            .exports
            .iter()
            .find(|e| e.name.to_lowercase() == name.to_lowercase())
            .cloned()
    }

    fn resolve_import_module(&self, ident: &Ident) -> Option<crate::module_graph::ModuleId> {
        self.context.module_objects.get(&ident.name.to_lowercase()).copied()
    }
```

Modify `bind_expr` `Expr::Member { object, name, span }`: before generic binding:

```rust
            Expr::Member { object, name, span } => {
                if let Expr::Ident(ident) = object.as_ref() {
                    if let Some(module) = self.resolve_import_module(ident) {
                        if let Some(export) = self.find_export(module, &name.name) {
                            return match export.kind {
                                ExportKind::Var => HirExpr::ImportedVar {
                                    module,
                                    export: export.id,
                                    name: name.name.clone(),
                                    span: *span,
                                },
                                ExportKind::Method => HirExpr::ImportedMethodRef {
                                    module,
                                    export: export.id,
                                    name: name.name.clone(),
                                    span: *span,
                                },
                            };
                        }
                        self.diag(
                            name.span,
                            "sem.unknown_module_member",
                            format!("В модуле нет экспортного члена '{}'", name.name),
                        );
                    }
                }
                HirExpr::Member {
                    object: Box::new(self.bind_expr(object, locals)),
                    name: name.name.clone(),
                    span: *span,
                }
            }
```

Modify `bind_call` to detect member call on an import module before generic path. Add at start of `bind_call`:

```rust
        if let Expr::Member { object, name, .. } = callee {
            if let Expr::Ident(ident) = object.as_ref() {
                if let Some(module) = self.resolve_import_module(ident) {
                    if let Some(export) = self.find_export(module, &name.name) {
                        if export.kind == ExportKind::Method {
                            self.check_arity(span, &name.name, &export.params, args.len());
                            let bound_args = args.iter().map(|a| self.bind_expr(a, locals)).collect();
                            return HirExpr::Call {
                                target: HirCallTarget::ImportedMethod {
                                    module,
                                    export: export.id,
                                    name: name.name.clone(),
                                },
                                args: bound_args,
                                span,
                            };
                        }
                        self.diag(
                            name.span,
                            "sem.not_callable",
                            format!("'{}' не является вызываемой функцией", name.name),
                        );
                    }
                }
            }
        }
```

Also update `HirModule` construction in `bind()` to use `imports` from context. Update snapshot/hir tests only if they rely on `HirImport` fields (renderer ignores imports). Update `lib.rs` exports:

```rust
pub mod link;
pub use link::{bind_graph, ExportInfo, ExportKind, LinkedProgram, ModuleExports};
```

Also `crates/bsl-semantics/src/hir.rs` needs `ExportId` re-exported via `hir::*`; add `pub use hir::*;` already.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-semantics --test link` then `cargo test --workspace`.
Expected: 3 link tests pass; all M1a tests (104) pass with no warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-semantics
git commit -m "feat(semantics): link imports and resolve exported module members"
```

---

### Task 2: `bsl-ir` crate with AIR model and validator

**Files:**
- Modify: `Cargo.toml`
- Create: `crates/bsl-ir/Cargo.toml`
- Create: `crates/bsl-ir/src/lib.rs`
- Create: `crates/bsl-ir/src/air.rs`
- Create: `crates/bsl-ir/src/validate.rs`
- Test: `crates/bsl-ir/tests/air_model.rs`

**Interfaces:**
- Consumes: `bsl_syntax::{BinaryOp, UnaryOp, Span, Diagnostic, DiagnosticBag}`, `bsl_semantics::{SymbolId, ExportId, GlobalFunctionId, GlobalPropertyId, TypeId, ModuleId}`.
- Produces: `FuncId`, `BlockId`, `ValueId`, `SlotId`, `GlobalId`, `AirType`, `AirConst`, `AirSlot`, `AirGlobal`, `AirParam`, `AirFunction`, `AirBlock`, `AirOp`, `AirInstr`, `SlotRef`, `AirCallTarget`, `AirNewType`, `AirTerminator`, `AirModule`, `AirValidationError`, `AirModule::validate`.

- [ ] **Step 1: Write the failing AIR model/value tests**

Create `crates/bsl-ir/tests/air_model.rs`:

```rust
use bsl_ir::*;
use bsl_syntax::{BinaryOp, Span};
use bsl_semantics::SymbolId;

fn span() -> Span {
    Span::new(bsl_syntax::SourceId(0), 0, 1)
}

fn valid_module() -> AirModule {
    let instr = AirInstr::Binary {
        dest: 0,
        op: BinaryOp::Add,
        left: 1,
        right: 2,
    };
    AirModule {
        name: "m".to_string(),
        span: span(),
        globals: vec![AirGlobal {
            name: "Г".to_string(),
            symbol: SymbolId(0),
            ty: AirType::Any,
            export: true,
            span: span(),
        }],
        functions: vec![AirFunction {
            id: 0,
            name: "Ф".to_string(),
            symbol: Some(SymbolId(1)),
            params: vec![AirParam {
                slot: 0,
                name: "А".to_string(),
                by_value: true,
                optional: false,
            }],
            slots: vec![AirSlot {
                name: "А".to_string(),
                ty: AirType::Any,
            }],
            value_count: 3,
            entry: 0,
            blocks: vec![AirBlock {
                id: 0,
                ops: vec![
                    AirOp { instr: AirInstr::SlotGet { dest: 1, slot: SlotRef::Local(0) }, unwind: None },
                    AirOp { instr: AirInstr::Const { dest: 2, value: AirConst::Number("1".to_string()) }, unwind: None },
                    AirOp { instr, unwind: None },
                ],
                terminator: AirTerminator::Return { value: Some(0) },
                span: span(),
            }],
            span: span(),
        }],
    }
}

#[test]
fn valid_module_passes_validation() {
    assert_eq!(valid_module().validate(), Ok(()));
}

#[test]
fn validator_rejects_bad_block_targets_and_entry() {
    let mut module = valid_module();
    module.functions[0].blocks[0].terminator = AirTerminator::Jump(99);
    let errors = module.validate().unwrap_err();
    assert!(errors.iter().any(|e| e.code == "air.bad_block"));

    let mut module = valid_module();
    module.functions[0].entry = 5;
    let errors = module.validate().unwrap_err();
    assert!(errors.iter().any(|e| e.code == "air.bad_entry"));
}

#[test]
fn validator_rejects_bad_slots_globals_values_and_unwind() {
    let mut module = valid_module();
    module.functions[0].blocks[0].ops[0].instr = AirInstr::SlotGet {
        dest: 1,
        slot: SlotRef::Local(7),
    };
    assert!(module.validate().unwrap_err().iter().any(|e| e.code == "air.bad_slot"));

    let mut module = valid_module();
    module.functions[0].blocks[0].ops[1].unwind = Some(9);
    assert!(module.validate().unwrap_err().iter().any(|e| e.code == "air.bad_block"));

    let mut module = valid_module();
    module.functions[0].blocks[0].terminator = AirTerminator::Return { value: Some(42) };
    assert!(module.validate().unwrap_err().iter().any(|e| e.code == "air.bad_value"));

    let mut module = valid_module();
    module.functions[0].slots.clear();
    module.functions[0].params[0].slot = 0;
    let errors = module.validate().unwrap_err();
    assert!(errors.iter().any(|e| e.code == "air.bad_param"));
}

#[test]
fn validator_rejects_function_id_mismatch_or_empty_functions() {
    let mut module = valid_module();
    module.functions[0].id = 7;
    assert!(module.validate().unwrap_err().iter().any(|e| e.code == "air.bad_function_id"));

    let empty = AirModule { name: "e".into(), span: span(), globals: vec![], functions: vec![] };
    assert_eq!(empty.validate(), Ok(()));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-ir --test air_model`
Expected: FAIL — crate `bsl-ir`/types missing.

- [ ] **Step 3: Create AIR model and validator**

`Cargo.toml` workspace members add `"crates/bsl-ir"`.

`crates/bsl-ir/Cargo.toml`:

```toml
[package]
name = "bsl-ir"
version.workspace = true
edition.workspace = true

[dependencies]
bsl-syntax = { path = "../bsl-syntax" }
bsl-semantics = { path = "../bsl-semantics" }
```

`crates/bsl-ir/src/air.rs`:

```rust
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
```

`crates/bsl-ir/src/validate.rs`:

```rust
use crate::air::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AirValidationError {
    pub code: &'static str,
    pub message: String,
}

impl AirValidationError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

impl AirModule {
    pub fn validate(&self) -> Result<(), Vec<AirValidationError>> {
        let mut errors = Vec::new();
        for (index, function) in self.functions.iter().enumerate() {
            if function.id as usize != index {
                errors.push(AirValidationError::new(
                    "air.bad_function_id",
                    format!("Function {} has id {} at index {}", function.name, function.id, index),
                ));
            }
            if function.blocks.is_empty() {
                errors.push(AirValidationError::new("air.bad_entry", format!("Function {} has no blocks", function.name)));
                continue;
            }
            if function.entry as usize >= function.blocks.len() {
                errors.push(AirValidationError::new("air.bad_entry", format!("Bad entry block in {}", function.name)));
            }
            for (slot_index, param) in function.params.iter().enumerate() {
                if param.slot as usize >= function.slots.len() {
                    errors.push(AirValidationError::new(
                        "air.bad_param",
                        format!("Param {} of {} references missing slot {}", slot_index, function.name, param.slot),
                    ));
                }
            }
            for (block_index, block) in function.blocks.iter().enumerate() {
                if block.id as usize != block_index {
                    errors.push(AirValidationError::new(
                        "air.bad_block_id",
                        format!("Block {} has id {} in {}", block_index, block.id, function.name),
                    ));
                }
                for op in &block.ops {
                    if let Some(target) = op.unwind {
                        if target as usize >= function.blocks.len() {
                            errors.push(AirValidationError::new(
                                "air.bad_block",
                                format!("Unwind target {} out of range in {}", target, function.name),
                            ));
                        }
                    }
                    validate_instr(&op.instr, self, function, &mut errors);
                }
                match &block.terminator {
                    AirTerminator::Jump(target) => check_block(*target, function, &mut errors),
                    AirTerminator::Branch { condition, then_block, else_block } => {
                        check_value(*condition, function, &mut errors);
                        check_block(*then_block, function, &mut errors);
                        check_block(*else_block, function, &mut errors);
                    }
                    AirTerminator::Return { value } => {
                        if let Some(value) = value {
                            check_value(*value, function, &mut errors);
                        }
                    }
                    AirTerminator::Raise { value, unwind } => {
                        if let Some(value) = value {
                            check_value(*value, function, &mut errors);
                        }
                        if let Some(target) = unwind {
                            check_block(*target, function, &mut errors);
                        }
                    }
                    AirTerminator::Unreachable => {}
                }
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors) }
    }
}

fn check_block(target: BlockId, function: &AirFunction, errors: &mut Vec<AirValidationError>) {
    if target as usize >= function.blocks.len() {
        errors.push(AirValidationError::new(
            "air.bad_block",
            format!("Target block {} out of range in {}", target, function.name),
        ));
    }
}

fn check_value(value: ValueId, function: &AirFunction, errors: &mut Vec<AirValidationError>) {
    if value >= function.value_count {
        errors.push(AirValidationError::new(
            "air.bad_value",
            format!("Value {} out of range in {}", value, function.name),
        ));
    }
}

fn check_slot(slot: &SlotRef, module: &AirModule, function: &AirFunction, errors: &mut Vec<AirValidationError>) {
    let ok = match slot {
        SlotRef::Local(id) => (*id as usize) < function.slots.len(),
        SlotRef::Global(id) => (*id as usize) < module.globals.len(),
    };
    if !ok {
        errors.push(AirValidationError::new(
            "air.bad_slot",
            format!("Slot reference out of range in {}", function.name),
        ));
    }
}

fn validate_instr(instr: &AirInstr, module: &AirModule, function: &AirFunction, errors: &mut Vec<AirValidationError>) {
    let mut check_dest = |dest: ValueId| check_value(dest, function, errors);
    match instr {
        AirInstr::Const { dest, .. }
        | AirInstr::This { dest }
        | AirInstr::MethodRef { dest, .. }
        | AirInstr::GlobalFunctionRef { dest, .. }
        | AirInstr::GlobalProperty { dest, .. }
        | AirInstr::ModuleRef { dest, .. }
        | AirInstr::ImportedVar { dest, .. }
        | AirInstr::ImportedMethodRef { dest, .. }
        | AirInstr::CatchException { dest } => check_dest(*dest),
        AirInstr::SlotGet { dest, slot } => {
            check_dest(*dest);
            check_slot(slot, module, function, errors);
        }
        AirInstr::SlotSet { slot, value } => {
            check_slot(slot, module, function, errors);
            check_value(*value, function, errors);
        }
        AirInstr::ToBool { dest, value } => {
            check_dest(*dest);
            check_value(*value, function, errors);
        }
        AirInstr::Unary { dest, operand, .. } => {
            check_dest(*dest);
            check_value(*operand, function, errors);
        }
        AirInstr::Binary { dest, left, right, .. } => {
            check_dest(*dest);
            check_value(*left, function, errors);
            check_value(*right, function, errors);
        }
        AirInstr::MemberGet { dest, object, .. } => {
            check_dest(*dest);
            check_value(*object, function, errors);
        }
        AirInstr::MemberSet { object, value, .. } => {
            check_value(*object, function, errors);
            check_value(*value, function, errors);
        }
        AirInstr::IndexGet { dest, object, index } => {
            check_dest(*dest);
            check_value(*object, function, errors);
            check_value(*index, function, errors);
        }
        AirInstr::IndexSet { object, index, value } => {
            check_value(*object, function, errors);
            check_value(*index, function, errors);
            check_value(*value, function, errors);
        }
        AirInstr::Call { dest, target, args } => {
            if let Some(dest) = dest { check_dest(*dest); }
            if let AirCallTarget::Dynamic(callee) = target { check_value(*callee, function, errors); }
            for arg in args { check_value(*arg, function, errors); }
        }
        AirInstr::New { dest, type_ref, args } => {
            check_dest(*dest);
            if let AirNewType::Dynamic(value) = type_ref { check_value(*value, function, errors); }
            for arg in args { check_value(*arg, function, errors); }
        }
        AirInstr::Execute { code } => check_value(*code, function, errors),
        AirInstr::AddHandler { event, handler } | AirInstr::RemoveHandler { event, handler } => {
            check_value(*event, function, errors);
            check_value(*handler, function, errors);
        }
        AirInstr::IteratorCreate { dest, collection } => {
            check_dest(*dest);
            check_value(*collection, function, errors);
        }
        AirInstr::IteratorNext { value_dest, done_dest, iterator } => {
            check_dest(*value_dest);
            check_dest(*done_dest);
            check_value(*iterator, function, errors);
        }
        AirInstr::IteratorClose { iterator } => check_value(*iterator, function, errors),
    }
}
```

`crates/bsl-ir/src/lib.rs`:

```rust
pub mod air;
pub mod validate;

pub use air::*;
pub use validate::AirValidationError;
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-ir --test air_model`, then `cargo test --workspace`.
Expected: 4 model tests pass; M0/M1a tests green; warning-free.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/bsl-ir
git commit -m "feat(ir): add AIR model and validator"
```

---

### Task 3: HIR→AIR lowering (expressions, statements, control flow, exceptions)

**Files:**
- Create: `crates/bsl-ir/src/lower.rs`
- Modify: `crates/bsl-ir/src/lib.rs`
- Test: `crates/bsl-ir/tests/lower.rs`

**Interfaces:**
- Consumes: HIR (`HirModule`, `HirStmt`, `HirExpr`, `HirCallTarget`, `HirNewType`, `SymbolTable`, symbol ids) and `bsl_semantics::{bind_module, ContextRegistry, ParamInfo}`; `bsl_syntax::{parse_module, SourceText, SourceId, BinaryOp, UnaryOp}`.
- Produces: `LowerResult { module: AirModule, diagnostics: Vec<Diagnostic> }`, `lower_module(hir: &HirModule, module_name: &str) -> LowerResult`; lowering maps: module vars → `AirGlobal`/`SlotRef::Global`, params/locals (lazy allocation) → `SlotRef::Local`, temp slots `$tmpN`; CFG blocks for ternary/short-circuit/loops/try/goto/labels; `AirOp.unwind` set to current handler for throwing ops; `Raise.unwind`.

- [ ] **Step 1: Write the failing lowering tests**

Create `crates/bsl-ir/tests/lower.rs`:

```rust
use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn lower(src: &str) -> LowerResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "parse: {:?}", parsed.diagnostics);
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    let result = bind_module(&parsed.module, &registry);
    assert!(result.diagnostics.is_empty(), "bind: {:?}", result.diagnostics);
    let lowered = lower_module(&result.module, "test");
    assert_eq!(lowered.module.validate(), Ok(()), "{:?}", lowered.module.validate());
    lowered
}

fn fn_body<'a>(lower: &'a LowerResult, name: &str) -> Vec<&'a AirInstr> {
    let f = lower.module.functions.iter().find(|f| f.name == name).unwrap();
    f.blocks.iter().flat_map(|b| b.ops.iter().map(|o| &o.instr)).collect()
}

#[test]
fn lowers_globals_locals_arithmetic_and_calls() {
    let result = lower(
        "Перем Глоб;\n\
         Функция Ф(П)\n\
             А = П + 1;\n\
             Глоб = А;\n\
             Возврат Удвоить(А);\n\
         КонецФункции\n\
         Функция Удвоить(Х)\n\
             Возврат Х * 2;\n\
         КонецФункции",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = result.module.functions.iter().find(|f| f.name == "Ф").unwrap();
    let ops = fn_body(&result, "Ф");
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Binary { op: bsl_syntax::BinaryOp::Add, .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::SlotSet { slot: SlotRef::Global(_), .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Call { target: AirCallTarget::Method { name, .. }, .. } if name == "Удвоить")));
    assert!(f.name == "Ф");
}

#[test]
fn lowers_new_member_index_dynamic_calls_and_imported_exprs() {
    let result = lower(
        "Процедура П(О)\n\
             М = Новый Массив(1, 2);\n\
             А = М[0];\n\
             Б = О.Поле;\n\
             В = М.Метод(1);\n\
             Г = Новый (О);\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let ops = fn_body(&result, "П");
    assert!(ops.iter().any(|i| matches!(i, AirInstr::New { type_ref: AirNewType::Resolved { name, .. }, .. } if name == "Массив")));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::IndexGet { .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::MemberGet { name, .. } if name == "Поле")));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Call { target: AirCallTarget::Dynamic(_), .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::New { type_ref: AirNewType::Dynamic(_), .. })));
}

#[test]
fn lowers_ternary_and_short_circuit_with_branches_and_temps() {
    let result = lower(
        "Функция Ф(А, Б, В)\n\
             Х = Истина И (А = Б);\n\
             У = Ложь ИЛИ (А = В);\n\
             Возврат ?(Х, У, А);\n\
         КонецФункции",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = result.module.functions.iter().find(|f| f.name == "Ф").unwrap();
    let branch_count = f.blocks.iter().filter(|b| matches!(b.terminator, AirTerminator::Branch { .. })).count();
    assert!(branch_count >= 3, "expected ternary and short-circuit branches, got {branch_count}");
    let has_to_bool = f.blocks.iter().flat_map(|b| &b.ops).any(|o| matches!(o.instr, AirInstr::ToBool { .. }));
    assert!(has_to_bool);
}

#[test]
fn lowers_if_while_for_foreach_and_iterators() {
    let result = lower(
        "Перем Массив;\n\
         Процедура П(Условие)\n\
             Если Условие Тогда\n\
                 А = 1;\n\
             ИначеЕсли Ложь Тогда\n\
                 А = 2;\n\
             Иначе\n\
                 А = 3;\n\
             КонецЕсли;\n\
             Пока Условие Цикл\n\
                 Продолжить;\n\
                 Прервать;\n\
             КонецЦикла;\n\
             Для Индекс = 1 По 3 Цикл\n\
                 А = Индекс;\n\
             КонецЦикла;\n\
             Для Каждого Эл Из Массив Цикл\n\
                 А = Эл;\n\
             КонецЦикла;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let ops = fn_body(&result, "П");
    assert!(ops.iter().any(|i| matches!(i, AirInstr::IteratorCreate { .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::IteratorNext { .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::IteratorClose { .. })));
    assert!(ops.iter().filter(|i| matches!(i, AirInstr::Binary { op: bsl_syntax::BinaryOp::Le, .. })).count() >= 1);
}

#[test]
fn lowers_try_raise_and_sets_unwind_edges() {
    let result = lower(
        "Процедура П()\n\
             Попытка\n\
                 А = 1 / 0;\n\
                 ВызватьИсключение \"ошибка\";\n\
             Исключение\n\
                 Б = 2;\n\
                 ВызватьИсключение;\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let f = result.module.functions.iter().find(|f| f.name == "П").unwrap();
    let catch_blocks: Vec<_> = f
        .blocks
        .iter()
        .filter(|b| b.ops.iter().any(|o| matches!(o.instr, AirInstr::CatchException { .. })))
        .map(|b| b.id)
        .collect();
    assert_eq!(catch_blocks.len(), 1);
    assert!(f.blocks.iter().flat_map(|b| &b.ops).any(|o| matches!(o.unwind, Some(t) if t == catch_blocks[0])));
    assert!(f.blocks.iter().any(|b| matches!(b.terminator, AirTerminator::Raise { unwind: Some(t), .. } if t == catch_blocks[0])));
    assert!(f.blocks.iter().any(|b| matches!(b.terminator, AirTerminator::Raise { value: None, .. })));
}

#[test]
fn lowers_goto_labels_handlers_execute_and_reports_bad_targets() {
    let result = lower(
        "Перем Событие;\n\
         Процедура Обработчик()\n\
         КонецПроцедуры\n\
         Процедура П()\n\
             Перейти ~Метка;\n\
             Выполнить \"А = 1\";\n\
             ДобавитьОбработчик Событие, Обработчик;\n\
             УдалитьОбработчик Событие, Обработчик;\n\
             ~Метка:\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let ops = fn_body(&result, "П");
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Execute { .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::AddHandler { .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::RemoveHandler { .. })));

    let text = SourceText::new(SourceId(0), "bad.os", "Процедура П()\nПерейти ~Нет;\nПрервать;\nКонецПроцедуры");
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let bad = lower_module(&bound.module, "bad");
    let codes: Vec<_> = bad.diagnostics.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"air.unknown_label"), "{codes:?}");
    assert!(codes.contains(&"air.break_outside_loop"), "{codes:?}");
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-ir --test lower`
Expected: FAIL — `lower_module`/`LowerResult` missing.

- [ ] **Step 3: Implement lowering**

Create `crates/bsl-ir/src/lower.rs`:

```rust
use std::collections::HashMap;

use bsl_semantics::{
    HirCallTarget, HirExpr, HirModule, HirNewType, HirStmt, SymbolId,
};
use bsl_syntax::{BinaryOp, Diagnostic, DiagnosticBag, Span, UnaryOp};

use crate::air::*;

pub struct LowerResult {
    pub module: AirModule,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lower_module(hir: &HirModule, module_name: &str) -> LowerResult {
    let mut diagnostics = DiagnosticBag::default();
    let mut globals = Vec::new();
    let mut global_map = HashMap::new();
    for var in &hir.vars {
        let id = globals.len() as GlobalId;
        globals.push(AirGlobal {
            name: var.name.clone(),
            symbol: var.symbol,
            ty: AirType::Any,
            export: var.export,
            span: var.span,
        });
        global_map.insert(var.symbol, id);
    }

    let mut functions = Vec::new();
    let entry_id = functions.len() as FuncId;
    let entry = FunctionLowerer::new(hir, module_name, "$entry", None, entry_id, &global_map, &mut diagnostics);
    functions.push(entry.lower(&[], &hir.body, hir.span));
    for method in &hir.methods {
        let params: Vec<(SymbolId, String, bool, bool)> = method
            .params
            .iter()
            .map(|p| (p.symbol, p.name.clone(), p.by_value, p.default.is_some()))
            .collect();
        let func_id = functions.len() as FuncId;
        let lowerer = FunctionLowerer::new(
            hir,
            module_name,
            &method.name,
            Some(method.symbol),
            func_id,
            &global_map,
            &mut diagnostics,
        );
        functions.push(lowerer.lower(&params, &method.body, method.span));
    }

    LowerResult {
        module: AirModule {
            name: module_name.to_string(),
            span: hir.span,
            globals,
            functions,
        },
        diagnostics: diagnostics.into_vec(),
    }
}

struct LoopTargets {
    break_block: BlockId,
    continue_block: BlockId,
}

struct FunctionLowerer<'a> {
    hir: &'a HirModule,
    globals: &'a HashMap<SymbolId, GlobalId>,
    diagnostics: &'a mut DiagnosticBag,
    id: FuncId,
    name: String,
    symbol: Option<SymbolId>,
    span: Span,
    slots: Vec<AirSlot>,
    slot_map: HashMap<SymbolId, SlotId>,
    params: Vec<AirParam>,
    blocks: Vec<AirBlock>,
    current: Option<BlockId>,
    next_value: ValueId,
    temp_counter: u32,
    loop_stack: Vec<LoopTargets>,
    labels: HashMap<String, BlockId>,
    current_handler: Option<BlockId>,
}
```

... (continues in `lower_impl.rs`; but plan must stay in one file for reviewers/implementers: include remaining methods in Step 3b below)

Add methods (same file):

```rust
impl<'a> FunctionLowerer<'a> {
    fn new(
        hir: &'a HirModule,
        _module_name: &str,
        name: &str,
        symbol: Option<SymbolId>,
        id: FuncId,
        globals: &'a HashMap<SymbolId, GlobalId>,
        diagnostics: &'a mut DiagnosticBag,
    ) -> Self {
        Self {
            hir,
            globals,
            diagnostics,
            id,
            name: name.to_string(),
            symbol,
            span: hir.span,
            slots: Vec::new(),
            slot_map: HashMap::new(),
            params: Vec::new(),
            blocks: Vec::new(),
            current: None,
            next_value: 0,
            temp_counter: 0,
            loop_stack: Vec::new(),
            labels: HashMap::new(),
            current_handler: None,
        }
    }

    fn lower(mut self, params: &[(SymbolId, String, bool, bool)], body: &[HirStmt], span: Span) -> AirFunction {
        self.span = span;
        self.open_entry();
        for (symbol, name, by_value, optional) in params {
            let slot = self.alloc_slot(name);
            self.slot_map.insert(*symbol, slot);
            self.params.push(AirParam { slot, name: name.clone(), by_value: *by_value, optional: *optional });
        }
        self.predeclare_labels(body);
        self.lower_statements(body);
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Return { value: None });
        }
        AirFunction {
            id: self.id,
            name: self.name,
            symbol: self.symbol,
            params: self.params,
            slots: self.slots,
            value_count: self.next_value,
            entry: 0,
            blocks: self.blocks,
            span: self.span,
        }
    }

    fn open_entry(&mut self) {
        let id = self.new_block();
        debug_assert_eq!(id, 0);
        self.current = Some(id);
    }

    fn new_block(&mut self) -> BlockId {
        let id = self.blocks.len() as BlockId;
        self.blocks.push(AirBlock { id, ops: Vec::new(), terminator: AirTerminator::Unreachable, span: self.span });
        id
    }

    fn switch_to(&mut self, block: BlockId) {
        self.current = Some(block);
    }

    fn current_block(&mut self) -> BlockId {
        if let Some(block) = self.current { block } else { let b = self.new_block(); self.current = Some(b); b }
    }

    fn set_terminator(&mut self, terminator: AirTerminator) {
        let block = self.current_block();
        self.blocks[block as usize].terminator = terminator;
        self.current = None;
    }

    fn alloc_value(&mut self) -> ValueId {
        let id = self.next_value;
        self.next_value += 1;
        id
    }

    fn alloc_slot(&mut self, name: &str) -> SlotId {
        let id = self.slots.len() as SlotId;
        self.slots.push(AirSlot { name: name.to_string(), ty: AirType::Any });
        id
    }

    fn temp_slot(&mut self, kind: &str) -> SlotRef {
        let name = format!("${}{}", kind, self.temp_counter);
        self.temp_counter += 1;
        SlotRef::Local(self.alloc_slot(&name))
    }

    fn slot_for(&mut self, symbol: SymbolId) -> SlotRef {
        if let Some(&global) = self.globals.get(&symbol) {
            return SlotRef::Global(global);
        }
        if let Some(&slot) = self.slot_map.get(&symbol) {
            return SlotRef::Local(slot);
        }
        let name = self.hir.symbols.try_get(symbol).map(|s| s.name.clone()).unwrap_or_else(|| format!("sym{symbol}"));
        let slot = self.alloc_slot(&name);
        self.slot_map.insert(symbol, slot);
        SlotRef::Local(slot)
    }

    fn push(&mut self, instr: AirInstr) {
        let block = self.current_block();
        let unwind = if can_throw(&instr) { self.current_handler } else { None };
        self.blocks[block as usize].ops.push(AirOp { instr, unwind });
    }

    fn emit_const(&mut self, value: AirConst) -> ValueId {
        let dest = self.alloc_value();
        self.push(AirInstr::Const { dest, value });
        dest
    }

    fn diag(&mut self, span: Span, code: &'static str, message: impl Into<String>) {
        self.diagnostics.error(span, code, message);
    }

    fn predeclare_labels(&mut self, stmts: &[HirStmt]) {
        let mut seen = HashMap::new();
        self.collect_labels(stmts, &mut seen);
    }

    fn collect_labels(&mut self, stmts: &[HirStmt], seen: &mut HashMap<String, BlockId>) {
        for stmt in stmts {
            match stmt {
                HirStmt::Label { name, span } => {
                    let key = name.to_lowercase();
                    if seen.contains_key(&key) {
                        self.diag(*span, "air.duplicate_label", format!("Метка '{}' уже объявлена", name));
                    } else {
                        let block = self.new_block();
                        seen.insert(key.clone(), block);
                        self.labels.insert(key, block);
                    }
                }
                HirStmt::If { branches, else_branch, .. } => {
                    for (_, body) in branches { self.collect_labels(body, seen); }
                    if let Some(body) = else_branch { self.collect_labels(body, seen); }
                }
                HirStmt::While { body, .. } | HirStmt::For { body, .. } | HirStmt::ForEach { body, .. } => {
                    self.collect_labels(body, seen);
                }
                HirStmt::Try { body, except_body, .. } => {
                    self.collect_labels(body, seen);
                    self.collect_labels(except_body, seen);
                }
                _ => {}
            }
        }
    }
}
```

Then add lowering methods (complete all variants):

```rust
impl<'a> FunctionLowerer<'a> {
    fn lower_statements(&mut self, stmts: &[HirStmt]) {
        for stmt in stmts {
            self.lower_stmt(stmt);
        }
    }

    fn lower_stmt(&mut self, stmt: &HirStmt) {
        match stmt {
            HirStmt::VarDecl { symbols, .. } => {
                for symbol in symbols {
                    let slot = self.slot_for(*symbol);
                    let undef = self.emit_const(AirConst::Undefined);
                    self.push(AirInstr::SlotSet { slot, value: undef });
                }
            }
            HirStmt::Assign { target, value, .. } => self.lower_assign(target, value),
            HirStmt::Expr { expr, .. } => { let _ = self.lower_expr(expr); }
            HirStmt::If { branches, else_branch, .. } => self.lower_if(branches, else_branch),
            HirStmt::While { condition, body, .. } => self.lower_while(condition, body),
            HirStmt::For { counter, from, to, body, span } => self.lower_for(counter, from, to, body, *span),
            HirStmt::ForEach { var, collection, body, .. } => self.lower_foreach(var, collection, body),
            HirStmt::Try { body, except_body, .. } => self.lower_try(body, except_body),
            HirStmt::Raise { value, .. } => {
                let value = value.as_ref().map(|v| self.lower_expr(v));
                let unwind = self.current_handler;
                self.set_terminator(AirTerminator::Raise { value, unwind });
            }
            HirStmt::Return { value, .. } => {
                let value = value.as_ref().map(|v| self.lower_expr(v));
                self.set_terminator(AirTerminator::Return { value });
            }
            HirStmt::Break { span } => {
                if let Some(loop_target) = self.loop_stack.last() {
                    let target = loop_target.break_block;
                    self.set_terminator(AirTerminator::Jump(target));
                } else {
                    self.diag(*span, "air.break_outside_loop", "Оператор Прервать вне цикла");
                }
            }
            HirStmt::Continue { span } => {
                if let Some(loop_target) = self.loop_stack.last() {
                    let target = loop_target.continue_block;
                    self.set_terminator(AirTerminator::Jump(target));
                } else {
                    self.diag(*span, "air.continue_outside_loop", "Оператор Продолжить вне цикла");
                }
            }
            HirStmt::Goto { label, span } => {
                let key = label.to_lowercase();
                if let Some(&target) = self.labels.get(&key) {
                    self.set_terminator(AirTerminator::Jump(target));
                } else {
                    self.diag(*span, "air.unknown_label", format!("Неизвестная метка '{}'", label));
                }
            }
            HirStmt::Label { name, .. } => {
                let key = name.to_lowercase();
                if let Some(&target) = self.labels.get(&key) {
                    if self.current.is_some() {
                        self.set_terminator(AirTerminator::Jump(target));
                    }
                    self.switch_to(target);
                }
            }
            HirStmt::Execute { code, .. } => {
                let value = self.lower_expr(code);
                self.push(AirInstr::Execute { code: value });
            }
            HirStmt::AddHandler { event, handler, .. } => {
                let event = self.lower_expr(event);
                let handler = self.lower_expr(handler);
                self.push(AirInstr::AddHandler { event, handler });
            }
            HirStmt::RemoveHandler { event, handler, .. } => {
                let event = self.lower_expr(event);
                let handler = self.lower_expr(handler);
                self.push(AirInstr::RemoveHandler { event, handler });
            }
        }
    }

    fn lower_expr(&mut self, expr: &HirExpr) -> ValueId {
        match expr {
            HirExpr::Number { raw, .. } => self.emit_const(AirConst::Number(raw.clone())),
            HirExpr::String { raw, .. } => self.emit_const(AirConst::String(raw.clone())),
            HirExpr::Date { raw, .. } => self.emit_const(AirConst::Date(raw.clone())),
            HirExpr::Bool { value, .. } => self.emit_const(AirConst::Bool(*value)),
            HirExpr::Undefined { .. } => self.emit_const(AirConst::Undefined),
            HirExpr::Null { .. } => self.emit_const(AirConst::Null),
            HirExpr::Omitted { .. } => self.emit_const(AirConst::Omitted),
            HirExpr::Var { symbol, .. } => {
                let slot = self.slot_for(*symbol);
                let dest = self.alloc_value();
                self.push(AirInstr::SlotGet { dest, slot });
                dest
            }
            HirExpr::This { .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::This { dest });
                dest
            }
            HirExpr::MethodRef { symbol, name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::MethodRef { dest, symbol: *symbol, name: name.clone() });
                dest
            }
            HirExpr::GlobalFunctionRef { id, name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::GlobalFunctionRef { dest, id: *id, name: name.clone() });
                dest
            }
            HirExpr::GlobalProperty { id, name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::GlobalProperty { dest, id: *id, name: name.clone() });
                dest
            }
            HirExpr::ModuleRef { module, name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::ModuleRef { dest, module: *module, name: name.clone() });
                dest
            }
            HirExpr::ImportedVar { module, export, name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::ImportedVar { dest, module: *module, export: *export, name: name.clone() });
                dest
            }
            HirExpr::ImportedMethodRef { module, export, name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::ImportedMethodRef { dest, module: *module, export: *export, name: name.clone() });
                dest
            }
            HirExpr::Member { object, name, .. } => {
                let object = self.lower_expr(object);
                let dest = self.alloc_value();
                self.push(AirInstr::MemberGet { dest, object, name: name.clone() });
                dest
            }
            HirExpr::Index { object, index, .. } => {
                let object = self.lower_expr(object);
                let index = self.lower_expr(index);
                let dest = self.alloc_value();
                self.push(AirInstr::IndexGet { dest, object, index });
                dest
            }
            HirExpr::Call { target, args, .. } => {
                let target = match target {
                    HirCallTarget::Method { symbol, name } => AirCallTarget::Method { symbol: *symbol, name: name.clone() },
                    HirCallTarget::GlobalFunction { id, name } => AirCallTarget::Global { id: *id, name: name.clone() },
                    HirCallTarget::ImportedMethod { module, export, name } => AirCallTarget::Imported { module: *module, export: *export, name: name.clone() },
                    HirCallTarget::Dynamic(callee) => AirCallTarget::Dynamic(self.lower_expr(callee)),
                };
                let args = args.iter().map(|a| self.lower_expr(a)).collect();
                let dest = self.alloc_value();
                self.push(AirInstr::Call { dest: Some(dest), target, args });
                dest
            }
            HirExpr::New { type_ref, args, .. } => {
                let type_ref = match type_ref {
                    HirNewType::Resolved { id, name } => AirNewType::Resolved { id: *id, name: name.clone() },
                    HirNewType::Dynamic(expr) => AirNewType::Dynamic(self.lower_expr(expr)),
                    HirNewType::Unresolved { name, span } => {
                        self.diag(*span, "air.unresolved_type", format!("Неразрешённый тип '{}'", name));
                        AirNewType::Unresolved { name: name.clone() }
                    }
                };
                let args = args.iter().map(|a| self.lower_expr(a)).collect();
                let dest = self.alloc_value();
                self.push(AirInstr::New { dest, type_ref, args });
                dest
            }
            HirExpr::Ternary { condition, when_true, when_false, .. } => self.lower_ternary(condition, when_true, when_false),
            HirExpr::Unary { op, operand, .. } => {
                let operand = self.lower_expr(operand);
                let dest = self.alloc_value();
                self.push(AirInstr::Unary { dest, op: *op, operand });
                dest
            }
            HirExpr::Binary { op, left, right, .. } => match op {
                BinaryOp::And | BinaryOp::Or => self.lower_short_circuit(*op, left, right),
                _ => {
                    let left = self.lower_expr(left);
                    let right = self.lower_expr(right);
                    let dest = self.alloc_value();
                    self.push(AirInstr::Binary { dest, op: *op, left, right });
                    dest
                }
            },
        }
    }

    fn lower_assign(&mut self, target: &HirExpr, value: &HirExpr) {
        let value_id = self.lower_expr(value);
        self.store_lvalue(target, value_id);
    }

    fn store_lvalue(&mut self, target: &HirExpr, value: ValueId) {
        match target {
            HirExpr::Var { symbol, .. } => {
                let slot = self.slot_for(*symbol);
                self.push(AirInstr::SlotSet { slot, value });
            }
            HirExpr::Member { object, name, .. } => {
                let object = self.lower_expr(object);
                self.push(AirInstr::MemberSet { object, name: name.clone(), value });
            }
            HirExpr::Index { object, index, .. } => {
                let object = self.lower_expr(object);
                let index = self.lower_expr(index);
                self.push(AirInstr::IndexSet { object, index, value });
            }
            other => {
                self.diag(other.span(), "air.invalid_assignment_target", "Недопустимая цель присваивания");
            }
        }
    }

    fn lower_ternary(&mut self, condition: &HirExpr, when_true: &HirExpr, when_false: &HirExpr) -> ValueId {
        let condition = self.lower_expr(condition);
        let then_block = self.new_block();
        let else_block = self.new_block();
        let merge = self.new_block();
        let result_slot = self.temp_slot("ternary");
        self.set_terminator(AirTerminator::Branch { condition, then_block, else_block });
        self.switch_to(then_block);
        let value = self.lower_expr(when_true);
        self.push(AirInstr::SlotSet { slot: result_slot.clone(), value });
        self.set_terminator(AirTerminator::Jump(merge));
        self.switch_to(else_block);
        let value = self.lower_expr(when_false);
        self.push(AirInstr::SlotSet { slot: result_slot.clone(), value });
        self.set_terminator(AirTerminator::Jump(merge));
        self.switch_to(merge);
        let dest = self.alloc_value();
        self.push(AirInstr::SlotGet { dest, slot: result_slot });
        dest
    }

    fn lower_short_circuit(&mut self, op: BinaryOp, left: &HirExpr, right: &HirExpr) -> ValueId {
        let left = self.lower_expr(left);
        let rhs_block = self.new_block();
        let short_block = self.new_block();
        let merge = self.new_block();
        let result_slot = self.temp_slot("bool");
        if op == BinaryOp::And {
            self.set_terminator(AirTerminator::Branch { condition: left, then_block: rhs_block, else_block: short_block });
            self.switch_to(short_block);
            let value = self.emit_const(AirConst::Bool(false));
            self.push(AirInstr::SlotSet { slot: result_slot.clone(), value });
            self.set_terminator(AirTerminator::Jump(merge));
            self.switch_to(rhs_block);
            let right = self.lower_expr(right);
            let dest = self.alloc_value();
            self.push(AirInstr::ToBool { dest, value: right });
            self.push(AirInstr::SlotSet { slot: result_slot.clone(), value: dest });
            self.set_terminator(AirTerminator::Jump(merge));
        } else {
            self.set_terminator(AirTerminator::Branch { condition: left, then_block: short_block, else_block: rhs_block });
            self.switch_to(short_block);
            let value = self.emit_const(AirConst::Bool(true));
            self.push(AirInstr::SlotSet { slot: result_slot.clone(), value });
            self.set_terminator(AirTerminator::Jump(merge));
            self.switch_to(rhs_block);
            let right = self.lower_expr(right);
            let dest = self.alloc_value();
            self.push(AirInstr::ToBool { dest, value: right });
            self.push(AirInstr::SlotSet { slot: result_slot.clone(), value: dest });
            self.set_terminator(AirTerminator::Jump(merge));
        }
        self.switch_to(merge);
        let dest = self.alloc_value();
        self.push(AirInstr::SlotGet { dest, slot: result_slot });
        dest
    }
}

fn can_throw(instr: &AirInstr) -> bool {
    matches!(
        instr,
        AirInstr::Unary { .. }
            | AirInstr::Binary { .. }
            | AirInstr::MemberGet { .. }
            | AirInstr::MemberSet { .. }
            | AirInstr::IndexGet { .. }
            | AirInstr::IndexSet { .. }
            | AirInstr::Call { .. }
            | AirInstr::New { .. }
            | AirInstr::Execute { .. }
            | AirInstr::AddHandler { .. }
            | AirInstr::RemoveHandler { .. }
            | AirInstr::IteratorCreate { .. }
            | AirInstr::IteratorNext { .. }
            | AirInstr::IteratorClose { .. }
    )
}
```

Then add control-flow lowering methods (same file, complete):

```rust
impl<'a> FunctionLowerer<'a> {
    fn lower_if(&mut self, branches: &[(HirExpr, Vec<HirStmt>)], else_branch: &Option<Vec<HirStmt>>) {
        let end = self.new_block();
        for (condition, body) in branches {
            let then_block = self.new_block();
            let next_block = self.new_block();
            let condition = self.lower_expr(condition);
            self.set_terminator(AirTerminator::Branch { condition, then_block, else_block: next_block });
            self.switch_to(then_block);
            self.lower_statements(body);
            if self.current.is_some() {
                self.set_terminator(AirTerminator::Jump(end));
            }
            self.switch_to(next_block);
        }
        if let Some(body) = else_branch {
            self.lower_statements(body);
            if self.current.is_some() {
                self.set_terminator(AirTerminator::Jump(end));
            }
        } else if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(end));
        }
        self.switch_to(end);
    }

    fn lower_while(&mut self, condition: &HirExpr, body: &[HirStmt]) {
        let header = self.new_block();
        let body_block = self.new_block();
        let exit = self.new_block();
        self.set_terminator(AirTerminator::Jump(header));
        self.switch_to(header);
        let condition = self.lower_expr(condition);
        self.set_terminator(AirTerminator::Branch { condition, then_block: body_block, else_block: exit });
        self.switch_to(body_block);
        self.loop_stack.push(LoopTargets { break_block: exit, continue_block: header });
        self.lower_statements(body);
        self.loop_stack.pop();
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(header));
        }
        self.switch_to(exit);
    }

    fn lower_for(&mut self, counter: &HirExpr, from: &HirExpr, to: &HirExpr, body: &[HirStmt], span: Span) {
        let HirExpr::Var { symbol, .. } = counter else {
            self.diag(span, "air.unsupported_for_target", "Счётчик цикла Для должен быть переменной");
            return;
        };
        let counter = HirExpr::Var { symbol: *symbol, name: String::new(), span };
        let from_slot = self.temp_slot("for_from");
        let to_slot = self.temp_slot("for_to");
        let from_value = self.lower_expr(from);
        self.push(AirInstr::SlotSet { slot: from_slot.clone(), value: from_value });
        let to_value = self.lower_expr(to);
        self.push(AirInstr::SlotSet { slot: to_slot.clone(), value: to_value });
        let from_read = self.alloc_value();
        self.push(AirInstr::SlotGet { dest: from_read, slot: from_slot });
        self.store_lvalue(&counter, from_read);
        let header = self.new_block();
        let body_block = self.new_block();
        let increment = self.new_block();
        let exit = self.new_block();
        self.set_terminator(AirTerminator::Jump(header));
        self.switch_to(header);
        let left = self.alloc_value();
        let slot = self.slot_for(*symbol);
        self.push(AirInstr::SlotGet { dest: left, slot });
        let right = self.alloc_value();
        self.push(AirInstr::SlotGet { dest: right, slot: to_slot });
        let condition = self.alloc_value();
        self.push(AirInstr::Binary { dest: condition, op: BinaryOp::Le, left, right });
        self.set_terminator(AirTerminator::Branch { condition, then_block: body_block, else_block: exit });
        self.switch_to(body_block);
        self.loop_stack.push(LoopTargets { break_block: exit, continue_block: increment });
        self.lower_statements(body);
        self.loop_stack.pop();
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(increment));
        }
        self.switch_to(increment);
        let current = self.alloc_value();
        let counter_slot = self.slot_for(*symbol);
        self.push(AirInstr::SlotGet { dest: current, slot: counter_slot });
        let one = self.emit_const(AirConst::Number("1".to_string()));
        let next = self.alloc_value();
        self.push(AirInstr::Binary { dest: next, op: BinaryOp::Add, left: current, right: one });
        self.store_lvalue(&counter, next);
        self.set_terminator(AirTerminator::Jump(header));
        self.switch_to(exit);
    }

    fn lower_foreach(&mut self, var: &HirExpr, collection: &HirExpr, body: &[HirStmt]) {
        let collection = self.lower_expr(collection);
        let iterator = self.alloc_value();
        self.push(AirInstr::IteratorCreate { dest: iterator, collection });
        let header = self.new_block();
        let body_block = self.new_block();
        let exit = self.new_block();
        self.set_terminator(AirTerminator::Jump(header));
        self.switch_to(header);
        let value_dest = self.alloc_value();
        let done_dest = self.alloc_value();
        self.push(AirInstr::IteratorNext { value_dest, done_dest, iterator });
        self.set_terminator(AirTerminator::Branch { condition: done_dest, then_block: exit, else_block: body_block });
        self.switch_to(body_block);
        self.store_lvalue(var, value_dest);
        self.loop_stack.push(LoopTargets { break_block: exit, continue_block: header });
        self.lower_statements(body);
        self.loop_stack.pop();
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(header));
        }
        self.switch_to(exit);
        self.push(AirInstr::IteratorClose { iterator });
    }

    fn lower_try(&mut self, body: &[HirStmt], except_body: &[HirStmt]) {
        let handler = self.new_block();
        let after = self.new_block();
        let outer_handler = self.current_handler;
        self.current_handler = Some(handler);
        self.lower_statements(body);
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(after));
        }
        self.switch_to(handler);
        self.current_handler = outer_handler;
        let exception = self.alloc_value();
        self.push(AirInstr::CatchException { dest: exception });
        self.lower_statements(except_body);
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(after));
        }
        self.switch_to(after);
        self.current_handler = outer_handler;
    }
}
```

Update `crates/bsl-ir/src/lib.rs`:

```rust
pub mod air;
pub mod lower;
pub mod validate;

pub use air::*;
pub use lower::{lower_module, LowerResult};
pub use validate::AirValidationError;
```

Ensure `use bsl_semantics::SymbolKind` is only kept if used (it may be unused after simplifying `store_lvalue`); remove unused imports so output stays warning-free. In `HirStmt::Raise` use pattern `HirStmt::Raise { value, .. }` so `span` isn't unused.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-ir --test lower`, then `cargo test --workspace`.
Expected: 6 lower tests + 4 model tests pass, all prior M0/M1a tests pass, no warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-ir Cargo.toml Cargo.lock
git commit -m "feat(ir): lower HIR to AIR with control flow, iterators and exceptions"
```

---

### Task 4: AIR snapshots and README status

**Files:**
- Test: `crates/bsl-ir/tests/air_snapshot.rs`
- Modify: `README.md`

**Interfaces:**
- Consumes: Task 3 `lower_module`, AIR model.
- Produces: deterministic AIR snapshot test over a representative module; README status updated to M1b (AIR lowering done, M1c optimizations+bytecode next).

- [ ] **Step 1: Write the failing snapshot test**

Create `crates/bsl-ir/tests/air_snapshot.rs`:

```rust
use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn render_module(module: &AirModule) -> String {
    let mut out = String::new();
    out.push_str(&format!("module {}\n", module.name));
    for (index, g) in module.globals.iter().enumerate() {
        out.push_str(&format!("global #{} {} export={}\n", index, g.name, g.export));
    }
    for f in &module.functions {
        out.push_str(&format!("func #{} {} params={:?}\n", f.id, f.name, f.params.iter().map(|p| p.name.clone()).collect::<Vec<_>>()));
        for b in &f.blocks {
            out.push_str(&format!("  block {}\n", b.id));
            for op in &b.ops {
                out.push_str(&format!("    {:?} unwind={:?}\n", op.instr, op.unwind));
            }
            out.push_str(&format!("    -> {:?}\n", b.terminator));
        }
    }
    out
}

#[test]
fn snapshot_lowered_module_structure() {
    let text = SourceText::new(SourceId(0), "snap.os", "Перем Счетчик Экспорт;\nФункция Удвоить(Знач Х)\nВозврат Х * 2;\nКонецФункции\nПроцедура П()\nСчетчик = 1;\nКонецПроцедуры");
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "snap");
    assert_eq!(lowered.module.validate(), Ok(()), "{:?}", lowered.module.validate());
    let rendered = render_module(&lowered.module);
    assert!(rendered.contains("global #0 Счетчик export=true"), "{rendered}");
    assert!(rendered.contains("func #0 $entry"), "{rendered}");
    assert!(rendered.contains("func #1 Удвоить"), "{rendered}");
    assert!(rendered.contains("func #2 П"), "{rendered}");
    assert!(rendered.contains("SlotSet { slot: Global(0)"), "{rendered}");
    assert!(rendered.contains("Binary { dest:"), "{rendered}");
    assert!(rendered.contains("-> Return"), "{rendered}");
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-ir --test air_snapshot`
Expected: FAIL only if renderer/format assertion disagrees with actual AIR (the test compiles now that Task 3 exists; if it passes immediately, still review that assertions are real). If an assertion exposes a lowering bug (e.g. wrong function order/ids), fix the lowering (do not weaken the assertion); if only formatting of debug output differs, adjust only the renderer/expected substring.

- [ ] **Step 3: Update README status**

Replace the status bullet:

```markdown
- Статус: **M1a — semantics/HIR skeleton** (`bsl-semantics`: `ContextRegistry`, HIR, binder, module graph; M1b AIR/bytecode — следующий план).
```

with:

```markdown
- Статус: **M1b — linking + AIR lowering** (`bsl-semantics` import linking; `bsl-ir` AIR model/validator/lowering; M1c optimizations+bytecode — следующий план).
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-ir`, `cargo test --workspace`, and `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --quiet`.
Expected: all pass, warning-free.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-ir README.md
git commit -m "test(ir): add AIR snapshots and update M1b status"
```

---

## M1b Acceptance Checklist

- [ ] `cargo test --workspace` passes (M0+M1a 104 + link 3 + IR model 4 + lower 6 + snapshot 1 = 118+ tests, 1 ignored parse-all).
- [ ] `bsl-ir` validates all lowered test modules; invalid AIR ids rejected with `air.*` codes.
- [ ] Cross-module linking: direct file imports produce `HirImport.target`, `ModuleRef`/`ImportedVar`/`ImportedMethod`, export visibility/arity diagnostics; `bind_module` API unchanged.
- [ ] Lowering covers all HIR expressions/statements (ternary/short-circuit CFG, loops/iterators, try/raise/unwind, goto/labels, handlers/execute), with `air.*` diagnostics for invalid/unsupported targets.
- [ ] README status updated; no external crates; clean-room; parse-all still passes.
- [ ] `cargo fmt --check` is not enforced yet (pre-existing drift in M0/M1a files; keep new/edited code rustfmt-clean manually).
