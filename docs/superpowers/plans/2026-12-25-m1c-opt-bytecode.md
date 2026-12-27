# bslco M1c — AIR Optimizations, Default Thunks and Register Bytecode Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Complete spec milestone M1 for `bslco`: safe AIR optimizations (constant fold, dead pure-op elimination, branch simplification/unreachable-block removal), default-parameter literal thunks, and AIR→register-bytecode encoding with validation, line/handler tables, disassembler and snapshots; update README to M1c.

**Architecture:** Extends `crates/bsl-ir`: `opt.rs` transforms validated `AirModule`s preserving `validate() == Ok`; `AirParam.default_thunk: Option<FuncId>` + `lower.rs` appends zero-arg literal thunk `AirFunction`s after normal functions; `bytecode.rs` defines register bytecode (`BytecodeModule`/`BytecodeFunction`/`BytecodeInstr`/`ExceptionHandler`), `encode_module(&AirModule) -> Result<BytecodeModule, Vec<AirValidationError>>`, bytecode validator, and `line_table()`; `disasm.rs` renders deterministic textual disassembly. Bytecode executes in M2 (VM); LLVM AOT in M4.

**Tech Stack:** Rust 1.101 (edition 2021); cargo; no external crates.

**Spec:** `docs/superpowers/specs/2026-12-25-bsl-native-design.md` — §4.1 (AIR metadata/annotations), §4.3 (register bytecode, exception handler table, line table), §8.1 M1 (optimizations + bytecode lowering). Prior M1a/M1b plans in `docs/superpowers/plans/`; M1b merged on main at `53bdfb0`.

## Scope split

- **This plan (M1c):** AIR opt (`opt.rs`), default-param literal thunks, AIR→bytecode encoding, bytecode validation, handler/line tables, disassembler, bytecode/e2e snapshots, README M1c — completes M1.
- **Out of M1c / next plans:** binary bytecode serialization/persistence and standalone packaging (M2/M4), VM execution/runtime values/GC (M2), LLVM `.ll` emission/ABI/shadow frames (M4), full stdlib.
- Default parameters are literal-only per reference grammar (`[Знач] Identifier [= Literal]`): Number/String/Date/Bool/Undefined/Null and unary +/− over a Number literal. Non-literal defaults emit `air.non_literal_default` and get an Undefined thunk (valid module remains lowerable).

## Global Constraints

- Repo `C:\w\rust\bslco`; clean-room: do not copy code from the OneScript C# repo (behavior/tests only).
- Rust 1.101, edition 2021; no external crates; no runtime/VM/LLVM code.
- Optimizations run on validated AIR and must preserve `AirModule::validate() == Ok` and semantics: fold only `ToBool(Bool)`, `Not(Bool)`, `Eq/NotEq` on same primitive constants (`Bool`/`Null`/`Undefined`), `And/Or` on `Bool`; DCE removes only non-throwing pure dest ops (`Const`, `SlotGet`, `RefMakeSlot`) with unused dest; never remove may-throw ops, side effects, `CatchException`, terminators; remove unreachable blocks and remap all block refs (`Jump`/`Branch`/`Raise.unwind`/op `unwind`).
- Default thunks: `AirParam.default_thunk: Option<FuncId>`; thunk functions appended after all method functions so existing function ids stay unchanged (`$entry` 0, methods in HIR order, then `$default_<method>_<param>` in declaration order); optional param without default has `default_thunk: None`; non-literal default emits `air.non_literal_default` at expr span and returns Undefined constant thunk.
- Bytecode: register operands are AIR `ValueId` numbers (`Reg = u32`); `register_count = AirFunction.value_count`; per-function deduplicated `constants: Vec<AirConst>`; blocks flattened in block-id order (block start pcs); AIR `AirOp.unwind` and `AirTerminator::Raise.unwind` become disjoint sorted `ExceptionHandler { start_pc, end_pc (exclusive), handler_pc }` ranges; `BytecodeOp.span` preserves AIR op spans and `BytecodeFunction::line_table()` compresses them to `LineSpan { start_pc, end_pc, span }`.
- Work only inside `C:\w\rust\bslco`; implementers do not modify spec/plan docs; commit on the feature branch; commit `Cargo.lock` if changed.

## Review Focus

1. **Optimization soundness** — only safe folds; may-throw/side-effect ops kept; unreachable blocks removed with all block-id refs remapped; `validate()` stays `Ok`, idempotence `optimize(optimize(m)) == optimize(m)` (Task 1 tests).
2. **Default thunks** — ids point to appended functions with correct literals (including `-5` via Unary Minus), optional flags and names; no thunk for non-default optional; non-literal default diagnostic + Undefined thunk (Task 2 tests).
3. **Bytecode encoding fidelity** — every `AirInstr` variant mapped with register/const/slot/pc remaps; constants deduplicated; handler ranges derived from op+Raise unwinds; spans preserved; `BytecodeModule::validate()` accepts encoded output (Task 3 tests).
4. **Bytecode validation** — rejects bad register/const/slot/pc/handler ids without panicking; `encode_module` rejects invalid AIR with `Vec<AirValidationError>` (Task 3 tests).
5. **End-to-end/determinism** — link→lower→optimize→encode→validate on a multi-module program with imported call/default thunk/handler; disassembler snapshot exact and deterministic; README M1c; all 150 prior tests + parse-all stay green (Task 4 + checklist).

---

### Task 1: AIR optimizations (`opt.rs`)

**Files:**
- Create: `crates/bsl-ir/src/opt.rs`
- Modify: `crates/bsl-ir/src/lib.rs`
- Test: `crates/bsl-ir/tests/opt.rs`

**Interfaces:**
- Consumes: `air.rs` (`AirModule`, `AirFunction`, `AirBlock`, `AirOp`, `AirInstr`, `AirTerminator`, `AirConst`, `AirCallTarget`, `AirNewType`, `ValueId`, `BlockId`) and `bsl_syntax::{BinaryOp, UnaryOp}`.
- Produces: `optimize_module(&AirModule) -> AirModule`, `optimize_function(&mut AirFunction)`; fixpoint of safe const folding, branch-to-Jump on const condition, dead pure-op removal, unreachable block removal with reference remapping.

- [ ] **Step 1: Write the failing optimization tests**

Create `crates/bsl-ir/tests/opt.rs`:

```rust
use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText, UnaryOp};

fn lower(src: &str) -> AirModule {
    let text = SourceText::new(SourceId(0), "opt.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "opt");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.module.validate(), Ok(()));
    lowered.module
}

fn optimize(src: &str) -> AirModule {
    let module = lower(src);
    let optimized = optimize_module(&module);
    assert_eq!(optimized.validate(), Ok(()), "{:?}", optimized.validate());
    optimized
}

fn all_ops(module: &AirModule, name: &str) -> Vec<&AirInstr> {
    module
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap()
        .blocks
        .iter()
        .flat_map(|b| b.ops.iter().map(|o| &o.instr))
        .collect()
}

#[test]
fn dce_removes_unused_pure_ops_but_keeps_side_effects_and_throwing_ops() {
    let module = optimize(
        "Перем Г;\n\
         Процедура П()\n\
             42;\n\
             Г = 2;\n\
             1 / 0;\n\
         КонецПроцедуры",
    );
    let ops = all_ops(&module, "П");
    assert!(
        !ops.iter().any(|i| matches!(i, AirInstr::Const { value: AirConst::Number(r), .. } if r == "42")),
        "dead literal 42 must be removed"
    );
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Const { value: AirConst::Number(r), .. } if r == "2")));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::SlotSet { slot: SlotRef::Global(_), .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Binary { op: bsl_syntax::BinaryOp::Div, .. })));
}

#[test]
fn folds_bool_constants_and_collapses_constant_branches() {
    let module = optimize(
        "Функция Ф()\n\
             Если Истина Тогда\n\
                 Возврат Не Ложь;\n\
             Иначе\n\
                 Возврат Ложь;\n\
             КонецЕсли;\n\
         КонецФункции",
    );
    let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
    let ops = all_ops(&module, "Ф");
    assert!(!function.blocks.iter().any(|b| matches!(b.terminator, AirTerminator::Branch { .. })));
    assert!(!ops.iter().any(|i| matches!(i, AirInstr::ToBool { .. })));
    assert!(!ops.iter().any(|i| matches!(i, AirInstr::Unary { op: UnaryOp::Not, .. })));
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Const { value: AirConst::Bool(true), .. })));
    assert!(function.blocks.len() < 4, "else branch/merge should be collapsed or unreachable-removed");
    assert!(function.blocks.iter().any(|b| matches!(b.terminator, AirTerminator::Return { value: Some(_) })));
}

#[test]
fn folds_ternary_with_constant_condition_and_drops_unreachable_branch() {
    let module = optimize("Функция Ф()\n Возврат ?(Истина, 1, 2);\n КонецФункции");
    let function = module.functions.iter().find(|f| f.name == "Ф").unwrap();
    let ops = all_ops(&module, "Ф");
    assert!(!function.blocks.iter().any(|b| matches!(b.terminator, AirTerminator::Branch { .. })));
    assert!(
        !ops.iter().any(|i| matches!(i, AirInstr::Const { value: AirConst::Number(r), .. } if r == "2")),
        "unreachable else branch constants must be removed with the block"
    );
    assert!(ops.iter().any(|i| matches!(i, AirInstr::Const { value: AirConst::Number(r), .. } if r == "1")));
}

#[test]
fn optimization_is_idempotent_and_keeps_validation() {
    let module = optimize(
        "Перем Г;\n\
         Функция Ф(А)\n\
             Если Не Истина Тогда Г = 0; КонецЕсли;\n\
             Возврат А + 1;\n\
         КонецФункции",
    );
    let twice = optimize_module(&module);
    assert_eq!(twice, module);
    assert_eq!(twice.validate(), Ok(()));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-ir --test opt`
Expected: FAIL — `optimize_module` does not exist.

- [ ] **Step 3: Implement optimizer**

Create `crates/bsl-ir/src/opt.rs`:

```rust
use std::collections::{HashMap, HashSet};

use bsl_syntax::{BinaryOp, UnaryOp};

use crate::air::*;

pub fn optimize_module(module: &AirModule) -> AirModule {
    let mut optimized = module.clone();
    for function in &mut optimized.functions {
        optimize_function(function);
    }
    optimized
}

pub fn optimize_function(function: &mut AirFunction) {
    for _ in 0..8 {
        let before = function.clone();
        fold_constants_and_branches(function);
        eliminate_dead_pure_ops(function);
        remove_unreachable_blocks(function);
        if *function == before {
            break;
        }
    }
}

fn fold_constants_and_branches(function: &mut AirFunction) {
    for block in &mut function.blocks {
        let mut constants: HashMap<ValueId, AirConst> = HashMap::new();
        for op in &mut block.ops {
            let folded = match &op.instr {
                AirInstr::Const { dest, value } => {
                    constants.insert(*dest, value.clone());
                    None
                }
                AirInstr::ToBool { dest, value } => match constants.get(value) {
                    Some(AirConst::Bool(b)) => Some((*dest, AirConst::Bool(*b))),
                    _ => None,
                },
                AirInstr::Unary { dest, op: UnaryOp::Not, operand } => match constants.get(operand) {
                    Some(AirConst::Bool(b)) => Some((*dest, AirConst::Bool(!*b))),
                    _ => None,
                },
                AirInstr::Binary { dest, op, left, right } => {
                    match (constants.get(left), constants.get(right)) {
                        (Some(left_const), Some(right_const)) => {
                            fold_binary(*op, left_const, right_const).map(|value| (*dest, value))
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some((dest, value)) = folded {
                op.instr = AirInstr::Const {
                    dest,
                    value: value.clone(),
                };
                constants.insert(dest, value);
            }
        }
        let folded_terminator = match &block.terminator {
            AirTerminator::Branch { condition, then_block, else_block } => {
                match constants.get(condition) {
                    Some(AirConst::Bool(value)) => Some(AirTerminator::Jump(if *value {
                        *then_block
                    } else {
                        *else_block
                    })),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(terminator) = folded_terminator {
            block.terminator = terminator;
        }
    }
}

fn fold_binary(op: BinaryOp, left: &AirConst, right: &AirConst) -> Option<AirConst> {
    match (op, left, right) {
        (BinaryOp::Eq, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(a == b)),
        (BinaryOp::NotEq, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(a != b)),
        (BinaryOp::Eq, AirConst::Null, AirConst::Null) => Some(AirConst::Bool(true)),
        (BinaryOp::Eq, AirConst::Undefined, AirConst::Undefined) => Some(AirConst::Bool(true)),
        (BinaryOp::NotEq, AirConst::Null, AirConst::Null) => Some(AirConst::Bool(false)),
        (BinaryOp::NotEq, AirConst::Undefined, AirConst::Undefined) => Some(AirConst::Bool(false)),
        (BinaryOp::And, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(*a && *b)),
        (BinaryOp::Or, AirConst::Bool(a), AirConst::Bool(b)) => Some(AirConst::Bool(*a || *b)),
        _ => None,
    }
}

fn instr_dest_if_pure(instr: &AirInstr) -> Option<ValueId> {
    match instr {
        AirInstr::Const { dest, .. }
        | AirInstr::SlotGet { dest, .. }
        | AirInstr::RefMakeSlot { dest, .. } => Some(*dest),
        _ => None,
    }
}

fn collect_used_values(function: &AirFunction) -> HashSet<ValueId> {
    let mut used = HashSet::new();
    for block in &function.blocks {
        for op in &block.ops {
            instr_uses(&op.instr, &mut used);
        }
        match &block.terminator {
            AirTerminator::Branch { condition, .. } => {
                used.insert(*condition);
            }
            AirTerminator::Return { value: Some(value) } => {
                used.insert(*value);
            }
            AirTerminator::Raise { value: Some(value), .. } => {
                used.insert(*value);
            }
            _ => {}
        }
    }
    used
}

fn instr_uses(instr: &AirInstr, used: &mut HashSet<ValueId>) {
    match instr {
        AirInstr::Const { .. }
        | AirInstr::This { .. }
        | AirInstr::MethodRef { .. }
        | AirInstr::GlobalFunctionRef { .. }
        | AirInstr::GlobalProperty { .. }
        | AirInstr::ModuleRef { .. }
        | AirInstr::ImportedVar { .. }
        | AirInstr::ImportedMethodRef { .. }
        | AirInstr::RefMakeSlot { .. }
        | AirInstr::CatchException { .. } => {}
        AirInstr::SlotGet { .. } => {}
        AirInstr::SlotSet { value, .. } => {
            used.insert(*value);
        }
        AirInstr::RefMakeMember { object, .. } => {
            used.insert(*object);
        }
        AirInstr::RefMakeIndex { object, index, .. } => {
            used.insert(*object);
            used.insert(*index);
        }
        AirInstr::RefGet { reference, .. } => {
            used.insert(*reference);
        }
        AirInstr::RefSet { reference, value } => {
            used.insert(*reference);
            used.insert(*value);
        }
        AirInstr::ToBool { value, .. } => {
            used.insert(*value);
        }
        AirInstr::Unary { operand, .. } => {
            used.insert(*operand);
        }
        AirInstr::Binary { left, right, .. } => {
            used.insert(*left);
            used.insert(*right);
        }
        AirInstr::MemberGet { object, .. } => {
            used.insert(*object);
        }
        AirInstr::MemberSet { object, value, .. } => {
            used.insert(*object);
            used.insert(*value);
        }
        AirInstr::IndexGet { object, index, .. } => {
            used.insert(*object);
            used.insert(*index);
        }
        AirInstr::IndexSet { object, index, value } => {
            used.insert(*object);
            used.insert(*index);
            used.insert(*value);
        }
        AirInstr::Call { target, args, .. } => {
            if let AirCallTarget::Dynamic(callee) = target {
                used.insert(*callee);
            }
            for arg in args {
                used.insert(*arg);
            }
        }
        AirInstr::New { type_ref, args, .. } => {
            if let AirNewType::Dynamic(value) = type_ref {
                used.insert(*value);
            }
            for arg in args {
                used.insert(*arg);
            }
        }
        AirInstr::Execute { code } => {
            used.insert(*code);
        }
        AirInstr::AddHandler { event, handler }
        | AirInstr::RemoveHandler { event, handler } => {
            used.insert(*event);
            used.insert(*handler);
        }
        AirInstr::IteratorCreate { collection, .. } => {
            used.insert(*collection);
        }
        AirInstr::IteratorNext { iterator, .. } => {
            used.insert(*iterator);
        }
        AirInstr::IteratorClose { iterator } => {
            used.insert(*iterator);
        }
    }
}

fn eliminate_dead_pure_ops(function: &mut AirFunction) {
    loop {
        let used = collect_used_values(function);
        let mut changed = false;
        for block in &mut function.blocks {
            let before = block.ops.len();
            block.ops.retain(|op| match instr_dest_if_pure(&op.instr) {
                Some(dest) if !used.contains(&dest) => false,
                _ => true,
            });
            if block.ops.len() != before {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

fn remove_unreachable_blocks(function: &mut AirFunction) {
    let count = function.blocks.len();
    if count == 0 || function.entry as usize >= count {
        return;
    }
    let mut reachable = HashSet::new();
    let mut stack = vec![function.entry];
    while let Some(block_id) = stack.pop() {
        if block_id as usize >= count || !reachable.insert(block_id) {
            continue;
        }
        let block = &function.blocks[block_id as usize];
        for op in &block.ops {
            if let Some(target) = op.unwind {
                stack.push(target);
            }
        }
        match block.terminator {
            AirTerminator::Jump(target) => stack.push(target),
            AirTerminator::Branch { then_block, else_block, .. } => {
                stack.push(then_block);
                stack.push(else_block);
            }
            AirTerminator::Raise { unwind: Some(target), .. } => stack.push(target),
            _ => {}
        }
    }

    let mut mapping: HashMap<BlockId, BlockId> = HashMap::new();
    let mut new_blocks = Vec::with_capacity(reachable.len());
    for (old_index, block) in function.blocks.iter().enumerate() {
        let old_id = old_index as BlockId;
        if reachable.contains(&old_id) {
            let new_id = new_blocks.len() as BlockId;
            mapping.insert(old_id, new_id);
            let mut cloned = block.clone();
            cloned.id = new_id;
            new_blocks.push(cloned);
        }
    }
    if new_blocks.len() == count {
        return;
    }

    let fallback = function.entry;
    for block in &mut new_blocks {
        for op in &mut block.ops {
            if let Some(target) = op.unwind {
                op.unwind = Some(mapping.get(&target).copied().unwrap_or(fallback));
            }
        }
        block.terminator = match std::mem::replace(&mut block.terminator, AirTerminator::Unreachable) {
            AirTerminator::Jump(target) => AirTerminator::Jump(mapping.get(&target).copied().unwrap_or(fallback)),
            AirTerminator::Branch { condition, then_block, else_block } => AirTerminator::Branch {
                condition,
                then_block: mapping.get(&then_block).copied().unwrap_or(fallback),
                else_block: mapping.get(&else_block).copied().unwrap_or(fallback),
            },
            AirTerminator::Raise { value, unwind } => AirTerminator::Raise {
                value,
                unwind: unwind.map(|target| mapping.get(&target).copied().unwrap_or(fallback)),
            },
            other => other,
        };
    }
    function.entry = mapping.get(&function.entry).copied().unwrap_or(fallback);
    function.blocks = new_blocks;
}
```

Update `crates/bsl-ir/src/lib.rs`:

```rust
pub mod air;
pub mod lower;
pub mod opt;
pub mod validate;

pub use air::*;
pub use lower::{lower_module, lower_program, LowerResult, ProgramLowerResult};
pub use opt::{optimize_function, optimize_module};
pub use validate::AirValidationError;
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-ir --test opt`, then `cargo test --workspace`.
Expected: 4 opt tests pass; all 150 prior tests pass; warning-free.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-ir
git commit -m "feat(ir): add safe AIR constant folding, DCE and unreachable block removal"
```

---

### Task 2: Default-parameter literal thunks

**Files:**
- Modify: `crates/bsl-ir/src/air.rs`
- Modify: `crates/bsl-ir/src/lower.rs`
- Modify: `crates/bsl-ir/tests/air_model.rs`
- Test: `crates/bsl-ir/tests/default_thunks.rs`

**Interfaces:**
- Consumes: `HirParam.default: Option<HirExpr>`, `HirExpr`, `UnaryOp`; AIR `AirParam`, `AirFunction`, `AirInstr`, `AirTerminator`.
- Produces: `AirParam.default_thunk: Option<FuncId>`; lowerer appends zero-arg literal thunk functions after normal functions; `lower_default_thunk` helper; `air.non_literal_default` diagnostic.

- [ ] **Step 1: Write the failing default-thunk tests**

Create `crates/bsl-ir/tests/default_thunks.rs`:

```rust
use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText, UnaryOp};

fn lower(src: &str) -> LowerResult {
    let text = SourceText::new(SourceId(0), "def.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let result = lower_module(&bound.module, "def");
    assert_eq!(result.module.validate(), Ok(()), "{:?}", result.module.validate());
    result
}

#[test]
fn literal_defaults_get_appended_thunk_functions_and_ids() {
    let result = lower(
        "Процедура П(А = 1, Б = \"x\", В = Неопределено, Г = -5, Д = Истина)\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let method = result.module.functions.iter().find(|f| f.name == "П").unwrap();
    assert_eq!(method.id, 1);
    assert_eq!(method.params.len(), 5);
    let thunk_ids: Vec<_> = method
        .params
        .iter()
        .map(|p| p.default_thunk.expect("default thunk"))
        .collect();
    assert_eq!(thunk_ids, vec![2, 3, 4, 5, 6]);
    let names: Vec<_> = thunk_ids
        .iter()
        .map(|id| result.module.functions[*id as usize].name.as_str())
        .collect();
    assert_eq!(names, vec!["$default_П_А", "$default_П_Б", "$default_П_В", "$default_П_Г", "$default_П_Д"]);
    for id in &thunk_ids {
        let thunk = &result.module.functions[*id as usize];
        assert_eq!(thunk.id, *id);
        assert!(thunk.params.is_empty());
        assert_eq!(thunk.blocks.len(), 1);
        assert!(matches!(thunk.blocks[0].terminator, AirTerminator::Return { value: Some(_) }));
        assert!(thunk.blocks[0].ops.iter().any(|o| matches!(o.instr, AirInstr::Const { .. })));
    }
    let negative = &result.module.functions[thunk_ids[3] as usize];
    assert!(negative.blocks[0]
        .ops
        .iter()
        .any(|o| matches!(o.instr, AirInstr::Unary { op: UnaryOp::Minus, .. })));
}

#[test]
fn param_without_default_has_no_thunk_and_non_literal_default_is_diagnosed() {
    let result = lower(
        "Процедура П(А, Б = Ф())\n\
         КонецПроцедуры\n\
         Функция Ф()\n\
             Возврат 1;\n\
         КонецФункции",
    );
    let method = result.module.functions.iter().find(|f| f.name == "П").unwrap();
    assert_eq!(method.params[0].optional, false);
    assert_eq!(method.params[0].default_thunk, None);
    assert_eq!(method.params[1].optional, true);
    let thunk_id = method.params[1].default_thunk.expect("thunk exists even for diagnosed default");
    assert!(result.diagnostics.iter().any(|d| d.code == "air.non_literal_default"), "{:?}", result.diagnostics);
    let thunk = &result.module.functions[thunk_id as usize];
    assert!(thunk.blocks[0]
        .ops
        .iter()
        .any(|o| matches!(o.instr, AirInstr::Const { value: AirConst::Undefined, .. })));
    assert_eq!(result.module.validate(), Ok(()));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-ir --test default_thunks`
Expected: FAIL — `AirParam` has no `default_thunk` field.

- [ ] **Step 3: Implement default thunks**

1. In `crates/bsl-ir/src/air.rs` add to `AirParam`:

```rust
    /// ID of the zero-argument literal thunk function for an optional default value.
    /// `None` for required params and optional params without a literal default.
    pub default_thunk: Option<FuncId>,
```

and update the doc comment in `AirInstr` removing "Default-value thunks remain M1c."

2. In `crates/bsl-ir/src/lower.rs`:

- Add `UnaryOp` to the `bsl_syntax` import.
- Add `default_thunk: Option<FuncId>` to `LowerParam`.
- In `FunctionLowerer::lower` populate `default_thunk: param.default_thunk`.
- In `lower_module_into`, replace the method loop with thunk-aware version:

```rust
    struct PendingDefaultThunk {
        id: FuncId,
        name: String,
        expr: HirExpr,
        span: Span,
    }

    let mut pending_thunks: Vec<PendingDefaultThunk> = Vec::new();
    let mut next_thunk_id = functions.len() as FuncId + hir.methods.len() as FuncId;
    for method in &hir.methods {
        let mut params = Vec::with_capacity(method.params.len());
        for param in &method.params {
            let default_thunk = if let Some(default) = &param.default {
                let id = next_thunk_id;
                next_thunk_id += 1;
                pending_thunks.push(PendingDefaultThunk {
                    id,
                    name: format!("$default_{}_{}", method.name, param.name),
                    expr: default.clone(),
                    span: param.span,
                });
                Some(id)
            } else {
                None
            };
            params.push(LowerParam {
                symbol: param.symbol,
                name: param.name.clone(),
                by_value: param.by_value,
                optional: param.default.is_some(),
                annotations: param.annotations.clone(),
                default_thunk,
            });
        }
        let func_id = functions.len() as FuncId;
        let lowerer = FunctionLowerer::new(
            hir,
            module_name,
            &method.name,
            Some(method.symbol),
            func_id,
            method.annotations.clone(),
            &global_map,
            diagnostics,
        );
        functions.push(lowerer.lower(&params, &method.body, method.span));
    }
    for job in pending_thunks {
        functions.push(lower_default_thunk(
            job.id,
            job.name,
            &job.expr,
            job.span,
            diagnostics,
        ));
    }
```

(If Rust rejects the inner `struct PendingDefaultThunk` inside a function, move it next to `LowerParam` at module scope — do not leave an error.)

- Add helpers after `lower_module_into`:

```rust
fn lower_default_thunk(
    id: FuncId,
    name: String,
    expr: &HirExpr,
    span: Span,
    diagnostics: &mut DiagnosticBag,
) -> AirFunction {
    let mut ops = Vec::new();
    let mut next_value = 0u32;
    let result = match lower_literal_value(expr, &mut ops, &mut next_value) {
        Some(value) => value,
        None => {
            diagnostics.error(
                expr.span(),
                "air.non_literal_default",
                "Значение параметра по умолчанию должно быть литералом",
            );
            let dest = next_value;
            next_value += 1;
            ops.push(AirOp {
                instr: AirInstr::Const {
                    dest,
                    value: AirConst::Undefined,
                },
                unwind: None,
                span: expr.span(),
            });
            dest
        }
    };
    let block = AirBlock {
        id: 0,
        handler: false,
        ops,
        terminator: AirTerminator::Return { value: Some(result) },
        span,
    };
    AirFunction {
        id,
        name,
        symbol: None,
        annotations: Vec::new(),
        params: Vec::new(),
        slots: Vec::new(),
        value_count: next_value,
        entry: 0,
        blocks: vec![block],
        span,
    }
}

fn lower_literal_value(expr: &HirExpr, ops: &mut Vec<AirOp>, next_value: &mut u32) -> Option<ValueId> {
    let mut push_const = |value: AirConst, next_value: &mut u32, ops: &mut Vec<AirOp>| -> ValueId {
        let dest = *next_value;
        *next_value += 1;
        ops.push(AirOp {
            instr: AirInstr::Const { dest, value },
            unwind: None,
            span: expr.span(),
        });
        dest
    };
    match expr {
        HirExpr::Number { raw, .. } => Some(push_const(AirConst::Number(raw.clone()), next_value, ops)),
        HirExpr::String { raw, .. } => Some(push_const(AirConst::String(raw.clone()), next_value, ops)),
        HirExpr::Date { raw, .. } => Some(push_const(AirConst::Date(raw.clone()), next_value, ops)),
        HirExpr::Bool { value, .. } => Some(push_const(AirConst::Bool(*value), next_value, ops)),
        HirExpr::Undefined { .. } => Some(push_const(AirConst::Undefined, next_value, ops)),
        HirExpr::Null { .. } => Some(push_const(AirConst::Null, next_value, ops)),
        HirExpr::Unary { op, operand, .. }
            if matches!(operand.as_ref(), HirExpr::Number { .. }) =>
        {
            let operand_value = lower_literal_value(operand, ops, next_value)?;
            let dest = *next_value;
            *next_value += 1;
            ops.push(AirOp {
                instr: AirInstr::Unary {
                    dest,
                    op: *op,
                    operand: operand_value,
                },
                unwind: None,
                span: expr.span(),
            });
            Some(dest)
        }
        _ => None,
    }
}
```

3. Update `crates/bsl-ir/tests/air_model.rs` (and any other `AirParam` literal constructors): add `default_thunk: None`; import/use `UnaryOp` where needed.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-ir --test default_thunks`, then `cargo test --workspace`.
Expected: 2 default_thunks tests pass; all opt/model/lower tests pass; update any existing test assertions if adding thunks changes function counts (only fixtures with default params; explain in report); warning-free.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-ir
git commit -m "feat(ir): lower default parameter literals to thunk functions"
```

---

### Task 3: Register bytecode model, encoder and validator

**Files:**
- Create: `crates/bsl-ir/src/bytecode.rs`
- Modify: `crates/bsl-ir/src/lib.rs`
- Test: `crates/bsl-ir/tests/bytecode.rs`

**Interfaces:**
- Consumes: AIR model (`AirModule`, `AirFunction`, `AirInstr`, `AirTerminator`, `AirConst`, `AirCallTarget`, `AirNewType`, `SlotRef`, `AirGlobal`, `AirParam`, `AirSlot`, `AirValidationError`), `bsl_semantics::{ExportId, GlobalFunctionId, GlobalPropertyId, ModuleId, SymbolId}`.
- Produces: `Reg`, `Pc`, `BytecodeModule`, `BytecodeFunction`, `BytecodeOp`, `BytecodeInstr`, `ExceptionHandler`, `LineSpan`, `BytecodeValidationError`; `encode_module(&AirModule) -> Result<BytecodeModule, Vec<AirValidationError>>`; `BytecodeModule::validate()`, `BytecodeFunction::line_table()`.

- [ ] **Step 1: Write the failing bytecode tests**

Create `crates/bsl-ir/tests/bytecode.rs`:

```rust
use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn air(src: &str) -> AirModule {
    let text = SourceText::new(SourceId(0), "bc.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "bc");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.module.validate(), Ok(()));
    lowered.module
}

fn encoded(src: &str) -> BytecodeModule {
    let module = air(src);
    let bytecode = encode_module(&module).expect("encode");
    assert_eq!(bytecode.validate(), Ok(()), "{:?}", bytecode.validate());
    bytecode
}

#[test]
fn encodes_slots_constants_and_deduplicates_pool() {
    let module = encoded("Функция Ф(Х)\n Возврат Х + 1 + 1;\n КонецФункции");
    let f = module.functions.iter().find(|f| f.name == "Ф").unwrap();
    assert_eq!(f.constants.len(), 1, "duplicate constants must be deduped: {:?}", f.constants);
    assert_eq!(f.constants[0], AirConst::Number("1".to_string()));
    assert!(f.ops.iter().any(|op| matches!(op.instr, BytecodeInstr::LoadSlot { .. })));
    assert!(f.ops.iter().any(|op| matches!(op.instr, BytecodeInstr::LoadConst { const_index: 0, .. })));
    assert!(f.ops.iter().any(|op| matches!(op.instr, BytecodeInstr::Binary { .. })));
    assert!(matches!(f.ops.last().unwrap().instr, BytecodeInstr::Return { value: Some(_) }));
    for op in &f.ops {
        assert!(op.span.end >= op.span.start);
    }
    let lines = f.line_table();
    assert_eq!(lines.first().unwrap().start_pc, 0);
    assert_eq!(lines.last().unwrap().end_pc as usize, f.ops.len());
}

#[test]
fn encodes_handler_ranges_from_air_unwinds() {
    let module = encoded(
        "Процедура П(К)\n\
         Попытка\n\
             Для Каждого Эл Из К Цикл\n\
                 А = 1 / 0;\n\
             КонецЦикла;\n\
         Исключение\n\
         КонецПопытки\n\
         КонецПроцедуры",
    );
    let f = module.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(f.handlers.len() >= 2, "expected iterator cleanup + catch ranges: {:?}", f.handlers);
    let mut last_end = 0;
    for handler in &f.handlers {
        assert!(handler.start_pc < handler.end_pc);
        assert!(handler.end_pc as usize <= f.ops.len());
        assert!((handler.handler_pc as usize) < f.ops.len());
        assert!(handler.start_pc >= last_end, "handlers must be sorted and disjoint");
        last_end = handler.end_pc;
    }
}

#[test]
fn validation_rejects_bad_registers_constants_pcs_and_handlers() {
    let mut module = encoded("Функция Ф(Х)\n Возврат Х + 1;\n КонецФункции");
    let f = module.functions.iter_mut().find(|f| f.name == "Ф").unwrap();

    let mut bad_reg = module.clone();
    let f = bad_reg.functions.iter_mut().find(|f| f.name == "Ф").unwrap();
    f.ops[0].instr = BytecodeInstr::LoadSlot { dest: 99, slot: SlotRef::Local(0) };
    assert!(bad_reg.validate().unwrap_err().iter().any(|e| e.code == "bytecode.bad_reg"));

    let mut bad_const = module.clone();
    let f = bad_const.functions.iter_mut().find(|f| f.name == "Ф").unwrap();
    let const_pc = f.ops.iter().position(|o| matches!(o.instr, BytecodeInstr::LoadConst { .. })).unwrap();
    f.ops[const_pc].instr = BytecodeInstr::LoadConst { dest: 0, const_index: 99 };
    assert!(bad_const.validate().unwrap_err().iter().any(|e| e.code == "bytecode.bad_const"));

    let mut bad_pc = module.clone();
    let f = bad_pc.functions.iter_mut().find(|f| f.name == "Ф").unwrap();
    f.ops.push(BytecodeOp {
        instr: BytecodeInstr::Jump { target: 999 },
        span: f.span,
    });
    assert!(bad_pc.validate().unwrap_err().iter().any(|e| e.code == "bytecode.bad_pc"));

    let mut bad_handler = module.clone();
    let f = bad_handler.functions.iter_mut().find(|f| f.name == "Ф").unwrap();
    f.handlers.push(ExceptionHandler { start_pc: 2, end_pc: 1, handler_pc: 0 });
    assert!(bad_handler.validate().unwrap_err().iter().any(|e| e.code == "bytecode.bad_handler"));

    let _ = f;
    assert_eq!(module.validate(), Ok(()));
}

#[test]
fn encode_rejects_invalid_air() {
    let mut module = air("Функция Ф(Х)\n Возврат Х;\n КонецФункции");
    let f = module.functions.iter_mut().find(|f| f.name == "Ф").unwrap();
    f.blocks[0].ops[0].instr = AirInstr::SlotGet { dest: 0, slot: SlotRef::Local(99) };
    let errors = encode_module(&module).unwrap_err();
    assert!(errors.iter().any(|e| e.code == "air.bad_slot"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-ir --test bytecode`
Expected: FAIL — bytecode types/`encode_module` missing.

- [ ] **Step 3: Implement bytecode module**

Create `crates/bsl-ir/src/bytecode.rs`:

```rust
use bsl_semantics::{
    ExportId, GlobalFunctionId, GlobalPropertyId, ModuleId, SymbolId,
};
use bsl_syntax::{Annotation, BinaryOp, Span, UnaryOp};

use crate::air::*;
use crate::validate::AirValidationError;

pub type Reg = u32;
pub type Pc = u32;

#[derive(Debug, Clone, PartialEq)]
pub struct BytecodeModule {
    pub name: String,
    pub module_id: Option<ModuleId>,
    pub span: Span,
    pub globals: Vec<AirGlobal>,
    pub functions: Vec<BytecodeFunction>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BytecodeFunction {
    pub id: FuncId,
    pub name: String,
    pub symbol: Option<SymbolId>,
    pub annotations: Vec<Annotation>,
    pub params: Vec<AirParam>,
    pub slots: Vec<AirSlot>,
    pub register_count: u32,
    pub constants: Vec<AirConst>,
    pub ops: Vec<BytecodeOp>,
    pub handlers: Vec<ExceptionHandler>,
    pub entry_pc: Pc,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BytecodeOp {
    pub instr: BytecodeInstr,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExceptionHandler {
    pub start_pc: Pc,
    pub end_pc: Pc,
    pub handler_pc: Pc,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineSpan {
    pub start_pc: Pc,
    pub end_pc: Pc,
    pub span: Span,
}

impl BytecodeFunction {
    pub fn line_table(&self) -> Vec<LineSpan> {
        let mut table: Vec<LineSpan> = Vec::new();
        for (index, op) in self.ops.iter().enumerate() {
            let pc = index as Pc;
            if let Some(last) = table.last_mut() {
                if last.span == op.span && last.end_pc == pc {
                    last.end_pc = pc + 1;
                    continue;
                }
            }
            table.push(LineSpan {
                start_pc: pc,
                end_pc: pc + 1,
                span: op.span,
            });
        }
        table
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BytecodeInstr {
    LoadConst { dest: Reg, const_index: u32 },
    LoadSlot { dest: Reg, slot: SlotRef },
    StoreSlot { slot: SlotRef, src: Reg },
    RefMakeSlot { dest: Reg, slot: SlotRef },
    RefMakeMember { dest: Reg, object: Reg, name: String },
    RefMakeIndex { dest: Reg, object: Reg, index: Reg },
    RefGet { dest: Reg, reference: Reg },
    RefSet { reference: Reg, value: Reg },
    This { dest: Reg },
    ToBool { dest: Reg, value: Reg },
    Unary { dest: Reg, op: UnaryOp, operand: Reg },
    Binary { dest: Reg, op: BinaryOp, left: Reg, right: Reg },
    MethodRef { dest: Reg, symbol: SymbolId, name: String },
    GlobalFunctionRef { dest: Reg, id: GlobalFunctionId, name: String },
    GlobalProperty { dest: Reg, id: GlobalPropertyId, name: String },
    ModuleRef { dest: Reg, module: ModuleId, name: String },
    ImportedVar { dest: Reg, module: ModuleId, export: ExportId, name: String },
    ImportedMethodRef { dest: Reg, module: ModuleId, export: ExportId, name: String },
    MemberGet { dest: Reg, object: Reg, name: String },
    MemberSet { object: Reg, name: String, value: Reg },
    IndexGet { dest: Reg, object: Reg, index: Reg },
    IndexSet { object: Reg, index: Reg, value: Reg },
    Call { dest: Option<Reg>, target: AirCallTarget, args: Vec<Reg> },
    New { dest: Reg, type_ref: AirNewType, args: Vec<Reg> },
    Execute { code: Reg },
    AddHandler { event: Reg, handler: Reg },
    RemoveHandler { event: Reg, handler: Reg },
    IteratorCreate { dest: Reg, collection: Reg },
    IteratorNext { value_dest: Reg, done_dest: Reg, iterator: Reg },
    IteratorClose { iterator: Reg },
    CatchException { dest: Reg },
    Jump { target: Pc },
    Branch { condition: Reg, then_pc: Pc, else_pc: Pc },
    Return { value: Option<Reg> },
    Raise { value: Option<Reg> },
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytecodeValidationError {
    pub code: &'static str,
    pub message: String,
}

impl BytecodeValidationError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

pub fn encode_module(module: &AirModule) -> Result<BytecodeModule, Vec<AirValidationError>> {
    module.validate()?;
    let mut functions = Vec::with_capacity(module.functions.len());
    for function in &module.functions {
        functions.push(encode_function(function));
    }
    Ok(BytecodeModule {
        name: module.name.clone(),
        module_id: module.module_id,
        span: module.span,
        globals: module.globals.clone(),
        functions,
    })
}

fn encode_function(function: &AirFunction) -> BytecodeFunction {
    let mut block_pcs = vec![0u32; function.blocks.len()];
    let mut next_pc = 0u32;
    for (index, block) in function.blocks.iter().enumerate() {
        block_pcs[index] = next_pc;
        next_pc += block.ops.len() as u32 + 1;
    }
    let block_pc = |block: BlockId| -> Pc { block_pcs.get(block as usize).copied().unwrap_or(0) };

    let mut constants: Vec<AirConst> = Vec::new();
    let mut ops: Vec<BytecodeOp> = Vec::new();
    let mut unwind_targets: Vec<Option<Pc>> = Vec::new();
    for block in &function.blocks {
        for op in &block.ops {
            let instr = encode_instr(&op.instr, &mut constants);
            ops.push(BytecodeOp { instr, span: op.span });
            unwind_targets.push(op.unwind.map(block_pc));
        }
        let (instr, unwind) = match &block.terminator {
            AirTerminator::Jump(target) => (BytecodeInstr::Jump { target: block_pc(*target) }, None),
            AirTerminator::Branch { condition, then_block, else_block } => (
                BytecodeInstr::Branch {
                    condition: *condition,
                    then_pc: block_pc(*then_block),
                    else_pc: block_pc(*else_block),
                },
                None,
            ),
            AirTerminator::Return { value } => (BytecodeInstr::Return { value: *value }, None),
            AirTerminator::Raise { value, unwind } => (
                BytecodeInstr::Raise { value: *value },
                unwind.map(block_pc),
            ),
            AirTerminator::Unreachable => (BytecodeInstr::Unreachable, None),
        };
        ops.push(BytecodeOp { instr, span: block.span });
        unwind_targets.push(unwind);
    }

    let mut handlers = Vec::new();
    let mut pc = 0usize;
    while pc < unwind_targets.len() {
        if let Some(handler_pc) = unwind_targets[pc] {
            let start_pc = pc as Pc;
            let mut end = pc + 1;
            while end < unwind_targets.len() && unwind_targets[end] == Some(handler_pc) {
                end += 1;
            }
            handlers.push(ExceptionHandler {
                start_pc,
                end_pc: end as Pc,
                handler_pc,
            });
            pc = end;
        } else {
            pc += 1;
        }
    }

    BytecodeFunction {
        id: function.id,
        name: function.name.clone(),
        symbol: function.symbol,
        annotations: function.annotations.clone(),
        params: function.params.clone(),
        slots: function.slots.clone(),
        register_count: function.value_count,
        constants,
        ops,
        handlers,
        entry_pc: block_pc(function.entry),
        span: function.span,
    }
}

fn intern_const(constants: &mut Vec<AirConst>, value: &AirConst) -> u32 {
    if let Some(index) = constants.iter().position(|existing| existing == value) {
        index as u32
    } else {
        constants.push(value.clone());
        (constants.len() - 1) as u32
    }
}

fn encode_instr(instr: &AirInstr, constants: &mut Vec<AirConst>) -> BytecodeInstr {
    match instr {
        AirInstr::Const { dest, value } => BytecodeInstr::LoadConst {
            dest: *dest,
            const_index: intern_const(constants, value),
        },
        AirInstr::SlotGet { dest, slot } => BytecodeInstr::LoadSlot { dest: *dest, slot: slot.clone() },
        AirInstr::SlotSet { slot, value } => BytecodeInstr::StoreSlot { slot: slot.clone(), src: *value },
        AirInstr::RefMakeSlot { dest, slot } => BytecodeInstr::RefMakeSlot { dest: *dest, slot: slot.clone() },
        AirInstr::RefMakeMember { dest, object, name } => BytecodeInstr::RefMakeMember { dest: *dest, object: *object, name: name.clone() },
        AirInstr::RefMakeIndex { dest, object, index } => BytecodeInstr::RefMakeIndex { dest: *dest, object: *object, index: *index },
        AirInstr::RefGet { dest, reference } => BytecodeInstr::RefGet { dest: *dest, reference: *reference },
        AirInstr::RefSet { reference, value } => BytecodeInstr::RefSet { reference: *reference, value: *value },
        AirInstr::This { dest } => BytecodeInstr::This { dest: *dest },
        AirInstr::ToBool { dest, value } => BytecodeInstr::ToBool { dest: *dest, value: *value },
        AirInstr::Unary { dest, op, operand } => BytecodeInstr::Unary { dest: *dest, op: *op, operand: *operand },
        AirInstr::Binary { dest, op, left, right } => BytecodeInstr::Binary { dest: *dest, op: *op, left: *left, right: *right },
        AirInstr::MethodRef { dest, symbol, name } => BytecodeInstr::MethodRef { dest: *dest, symbol: *symbol, name: name.clone() },
        AirInstr::GlobalFunctionRef { dest, id, name } => BytecodeInstr::GlobalFunctionRef { dest: *dest, id: *id, name: name.clone() },
        AirInstr::GlobalProperty { dest, id, name } => BytecodeInstr::GlobalProperty { dest: *dest, id: *id, name: name.clone() },
        AirInstr::ModuleRef { dest, module, name } => BytecodeInstr::ModuleRef { dest: *dest, module: *module, name: name.clone() },
        AirInstr::ImportedVar { dest, module, export, name } => BytecodeInstr::ImportedVar { dest: *dest, module: *module, export: *export, name: name.clone() },
        AirInstr::ImportedMethodRef { dest, module, export, name } => BytecodeInstr::ImportedMethodRef { dest: *dest, module: *module, export: *export, name: name.clone() },
        AirInstr::MemberGet { dest, object, name } => BytecodeInstr::MemberGet { dest: *dest, object: *object, name: name.clone() },
        AirInstr::MemberSet { object, name, value } => BytecodeInstr::MemberSet { object: *object, name: name.clone(), value: *value },
        AirInstr::IndexGet { dest, object, index } => BytecodeInstr::IndexGet { dest: *dest, object: *object, index: *index },
        AirInstr::IndexSet { object, index, value } => BytecodeInstr::IndexSet { object: *object, index: *index, value: *value },
        AirInstr::Call { dest, target, args } => BytecodeInstr::Call { dest: *dest, target: target.clone(), args: args.clone() },
        AirInstr::New { dest, type_ref, args } => BytecodeInstr::New { dest: *dest, type_ref: type_ref.clone(), args: args.clone() },
        AirInstr::Execute { code } => BytecodeInstr::Execute { code: *code },
        AirInstr::AddHandler { event, handler } => BytecodeInstr::AddHandler { event: *event, handler: *handler },
        AirInstr::RemoveHandler { event, handler } => BytecodeInstr::RemoveHandler { event: *event, handler: *handler },
        AirInstr::IteratorCreate { dest, collection } => BytecodeInstr::IteratorCreate { dest: *dest, collection: *collection },
        AirInstr::IteratorNext { value_dest, done_dest, iterator } => BytecodeInstr::IteratorNext { value_dest: *value_dest, done_dest: *done_dest, iterator: *iterator },
        AirInstr::IteratorClose { iterator } => BytecodeInstr::IteratorClose { iterator: *iterator },
        AirInstr::CatchException { dest } => BytecodeInstr::CatchException { dest: *dest },
    }
}

impl BytecodeModule {
    pub fn validate(&self) -> Result<(), Vec<BytecodeValidationError>> {
        let mut errors = Vec::new();
        for (index, function) in self.functions.iter().enumerate() {
            if function.id as usize != index {
                errors.push(BytecodeValidationError::new(
                    "bytecode.bad_function_id",
                    format!("Function {} has id {} at index {}", function.name, function.id, index),
                ));
            }
            if function.entry_pc as usize >= function.ops.len() {
                errors.push(BytecodeValidationError::new(
                    "bytecode.bad_pc",
                    format!("Bad entry pc in {}", function.name),
                ));
            }
            for param in &function.params {
                if param.slot as usize >= function.slots.len() {
                    errors.push(BytecodeValidationError::new(
                        "bytecode.bad_slot",
                        format!("Param {} references missing slot {} in {}", param.name, param.slot, function.name),
                    ));
                }
            }
            let mut last_end = 0u32;
            for handler in &function.handlers {
                if handler.start_pc >= handler.end_pc
                    || handler.end_pc as usize > function.ops.len()
                    || handler.handler_pc as usize >= function.ops.len()
                    || handler.start_pc < last_end
                {
                    errors.push(BytecodeValidationError::new(
                        "bytecode.bad_handler",
                        format!("Bad handler range in {}", function.name),
                    ));
                }
                last_end = handler.end_pc;
            }
            for op in &function.ops {
                validate_instr(&op.instr, self, function, &mut errors);
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors) }
    }
}

fn check_reg(reg: Reg, function: &BytecodeFunction, errors: &mut Vec<BytecodeValidationError>) {
    if reg >= function.register_count {
        errors.push(BytecodeValidationError::new(
            "bytecode.bad_reg",
            format!("Register {} out of range in {}", reg, function.name),
        ));
    }
}

fn check_const(index: u32, function: &BytecodeFunction, errors: &mut Vec<BytecodeValidationError>) {
    if index as usize >= function.constants.len() {
        errors.push(BytecodeValidationError::new(
            "bytecode.bad_const",
            format!("Constant {} out of range in {}", index, function.name),
        ));
    }
}

fn check_pc(pc: Pc, function: &BytecodeFunction, errors: &mut Vec<BytecodeValidationError>) {
    if pc as usize >= function.ops.len() {
        errors.push(BytecodeValidationError::new(
            "bytecode.bad_pc",
            format!("Pc {} out of range in {}", pc, function.name),
        ));
    }
}

fn check_slot(slot: &SlotRef, module: &BytecodeModule, function: &BytecodeFunction, errors: &mut Vec<BytecodeValidationError>) {
    let valid = match slot {
        SlotRef::Local(index) => (*index as usize) < function.slots.len(),
        SlotRef::Global(index) => (*index as usize) < module.globals.len(),
    };
    if !valid {
        errors.push(BytecodeValidationError::new(
            "bytecode.bad_slot",
            format!("Slot reference out of range in {}", function.name),
        ));
    }
}

fn validate_instr(
    instr: &BytecodeInstr,
    module: &BytecodeModule,
    function: &BytecodeFunction,
    errors: &mut Vec<BytecodeValidationError>,
) {
    match instr {
        BytecodeInstr::LoadConst { dest, const_index } => {
            check_reg(*dest, function, errors);
            check_const(*const_index, function, errors);
        }
        BytecodeInstr::LoadSlot { dest, slot } => {
            check_reg(*dest, function, errors);
            check_slot(slot, module, function, errors);
        }
        BytecodeInstr::StoreSlot { slot, src } => {
            check_slot(slot, module, function, errors);
            check_reg(*src, function, errors);
        }
        BytecodeInstr::RefMakeSlot { dest, slot } => {
            check_reg(*dest, function, errors);
            check_slot(slot, module, function, errors);
        }
        BytecodeInstr::RefMakeMember { dest, object, .. } => {
            check_reg(*dest, function, errors);
            check_reg(*object, function, errors);
        }
        BytecodeInstr::RefMakeIndex { dest, object, index } => {
            check_reg(*dest, function, errors);
            check_reg(*object, function, errors);
            check_reg(*index, function, errors);
        }
        BytecodeInstr::RefGet { dest, reference } => {
            check_reg(*dest, function, errors);
            check_reg(*reference, function, errors);
        }
        BytecodeInstr::RefSet { reference, value } => {
            check_reg(*reference, function, errors);
            check_reg(*value, function, errors);
        }
        BytecodeInstr::This { dest } => check_reg(*dest, function, errors),
        BytecodeInstr::ToBool { dest, value } => {
            check_reg(*dest, function, errors);
            check_reg(*value, function, errors);
        }
        BytecodeInstr::Unary { dest, operand, .. } => {
            check_reg(*dest, function, errors);
            check_reg(*operand, function, errors);
        }
        BytecodeInstr::Binary { dest, left, right, .. } => {
            check_reg(*dest, function, errors);
            check_reg(*left, function, errors);
            check_reg(*right, function, errors);
        }
        BytecodeInstr::MethodRef { dest, .. }
        | BytecodeInstr::GlobalFunctionRef { dest, .. }
        | BytecodeInstr::GlobalProperty { dest, .. }
        | BytecodeInstr::ModuleRef { dest, .. }
        | BytecodeInstr::ImportedVar { dest, .. }
        | BytecodeInstr::ImportedMethodRef { dest, .. }
        | BytecodeInstr::Execute { code: dest }
        | BytecodeInstr::CatchException { dest } => check_reg(*dest, function, errors),
        BytecodeInstr::MemberGet { dest, object, .. } => {
            check_reg(*dest, function, errors);
            check_reg(*object, function, errors);
        }
        BytecodeInstr::MemberSet { object, value, .. } => {
            check_reg(*object, function, errors);
            check_reg(*value, function, errors);
        }
        BytecodeInstr::IndexGet { dest, object, index } => {
            check_reg(*dest, function, errors);
            check_reg(*object, function, errors);
            check_reg(*index, function, errors);
        }
        BytecodeInstr::IndexSet { object, index, value } => {
            check_reg(*object, function, errors);
            check_reg(*index, function, errors);
            check_reg(*value, function, errors);
        }
        BytecodeInstr::Call { dest, target, args } => {
            if let Some(dest) = dest { check_reg(*dest, function, errors); }
            if let AirCallTarget::Dynamic(callee) = target { check_reg(*callee, function, errors); }
            for arg in args { check_reg(*arg, function, errors); }
        }
        BytecodeInstr::New { dest, type_ref, args } => {
            check_reg(*dest, function, errors);
            if let AirNewType::Dynamic(value) = type_ref { check_reg(*value, function, errors); }
            for arg in args { check_reg(*arg, function, errors); }
        }
        BytecodeInstr::AddHandler { event, handler }
        | BytecodeInstr::RemoveHandler { event, handler } => {
            check_reg(*event, function, errors);
            check_reg(*handler, function, errors);
        }
        BytecodeInstr::IteratorCreate { dest, collection } => {
            check_reg(*dest, function, errors);
            check_reg(*collection, function, errors);
        }
        BytecodeInstr::IteratorNext { value_dest, done_dest, iterator } => {
            check_reg(*value_dest, function, errors);
            check_reg(*done_dest, function, errors);
            check_reg(*iterator, function, errors);
        }
        BytecodeInstr::IteratorClose { iterator } => check_reg(*iterator, function, errors),
        BytecodeInstr::Jump { target } => check_pc(*target, function, errors),
        BytecodeInstr::Branch { condition, then_pc, else_pc } => {
            check_reg(*condition, function, errors);
            check_pc(*then_pc, function, errors);
            check_pc(*else_pc, function, errors);
        }
        BytecodeInstr::Return { value } => {
            if let Some(value) = value { check_reg(*value, function, errors); }
        }
        BytecodeInstr::Raise { value } => {
            if let Some(value) = value { check_reg(*value, function, errors); }
        }
        BytecodeInstr::Unreachable => {}
    }
}
```

Note: the `BytecodeInstr` pattern grouping `MethodRef { dest,.. } | ... | Execute { code: dest }` uses `code` field renamed to `dest` for shared binding; if compiler complains about inconsistent field binding types or `Execute { code: dest }` not allowed in or-pattern with struct patterns of different shape, split Execute/CatchException into their own arm calling `check_reg(*code, ...)`. Keep warning-free.

Update `crates/bsl-ir/src/lib.rs`:

```rust
pub mod bytecode;
pub mod disasm; // added in Task 4; for this task omit until Task 4 or create later
```
For Task 3 use:

```rust
pub mod air;
pub mod bytecode;
pub mod lower;
pub mod opt;
pub mod validate;

pub use air::*;
pub use bytecode::{
    encode_module, BytecodeFunction, BytecodeInstr, BytecodeModule, BytecodeOp,
    BytecodeValidationError, ExceptionHandler, LineSpan, Pc, Reg,
};
pub use lower::{lower_module, lower_program, LowerResult, ProgramLowerResult};
pub use opt::{optimize_function, optimize_module};
pub use validate::AirValidationError;
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p bsl-ir --test bytecode`, then `cargo test --workspace`.
Expected: 4 bytecode tests pass; all prior tests pass; warning-free.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-ir
git commit -m "feat(ir): add register bytecode model, AIR encoder and validator"
```

---

### Task 4: Disassembler, bytecode snapshots, end-to-end pipeline and README

**Files:**
- Create: `crates/bsl-ir/src/disasm.rs`
- Modify: `crates/bsl-ir/src/lib.rs`
- Create: `crates/bsl-ir/tests/bytecode_snapshot.rs`
- Create: `crates/bsl-ir/tests/bytecode_e2e.rs`
- Modify: `README.md`

**Interfaces:**
- Consumes: Task 1 `optimize_module`, Task 2 `default_thunk`, Task 3 `encode_module`/`BytecodeModule`.
- Produces: `disassemble_module(&BytecodeModule) -> String` deterministic golden snapshot; end-to-end link→bind→lower→optimize→encode→validate test with imported call, default thunk and handler; README M1c status; completes M1 acceptance.

- [ ] **Step 1: Write the failing snapshot/e2e tests**

Create `crates/bsl-ir/tests/bytecode_snapshot.rs`:

```rust
use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

#[test]
fn disassembly_golden_snapshot() {
    let src = "Перем Счетчик Экспорт;\n\
               Функция Удвоить(Знач Х)\n\
               Возврат Х * 2;\n\
               КонецФункции\n\
               Процедура П()\n\
               Счетчик = 1;\n\
               КонецПроцедуры";
    let text = SourceText::new(SourceId(0), "snap.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "snap");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    let optimized = optimize_module(&lowered.module);
    let bytecode = encode_module(&optimized).expect("encode");
    assert_eq!(bytecode.validate(), Ok(()));
    let disasm = disassemble_module(&bytecode);
    assert_eq!(disasm, disassemble_module(&bytecode), "disassembly must be deterministic");
    let expected = "\
module snap
global #0 Счетчик export=true
func #0 $entry registers=0 params=[]
  pc 0: Return { value: None }
func #1 Удвоить registers=3 params=[Х:val]
  consts: [Number(\"2\")]
  pc 0: LoadSlot { dest: 0, slot: Local(0) }
  pc 1: LoadConst { dest: 1, const_index: 0 }
  pc 2: Binary { dest: 2, op: Mul, left: 0, right: 1 }
  pc 3: Return { value: Some(2) }
func #2 П registers=1 params=[]
  consts: [Number(\"1\")]
  pc 0: LoadConst { dest: 0, const_index: 0 }
  pc 1: StoreSlot { slot: Global(0), src: 0 }
  pc 2: Return { value: None }
";
    assert_eq!(disasm, expected);
}
```

Create `crates/bsl-ir/tests/bytecode_e2e.rs`:

```rust
use std::fs;
use std::path::PathBuf;

use bsl_ir::*;
use bsl_semantics::{bind_graph, ContextRegistry};
use bsl_semantics::module_graph::ModuleLoader;

fn temp_dir(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("bslco_m1c_e2e_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write(dir: &PathBuf, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

#[test]
fn link_lower_optimize_encode_end_to_end() {
    let dir = temp_dir("pipeline");
    let entry = write(
        &dir,
        "main.os",
        "#Использовать lib\n\
         Процедура П(Знач А = 1)\n\
             Попытка\n\
                 Результат = lib.Один(А);\n\
             Исключение\n\
                 Результат = 0;\n\
             КонецПопытки;\n\
         КонецПроцедуры",
    );
    write(
        &dir,
        "lib.os",
        "Функция Один(Знач Х = 1) Экспорт\n\
             Возврат Х;\n\
         КонецФункции",
    );
    let graph = ModuleLoader::new(Vec::new()).load(&entry).unwrap();
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    let program = bind_graph(&graph, &ContextRegistry::new());
    assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
    let lowered = lower_program(&program);
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    assert_eq!(lowered.modules.len(), 2);
    let mut encoded = Vec::new();
    for module in &lowered.modules {
        let optimized = optimize_module(module);
        assert_eq!(optimized.validate(), Ok(()));
        let bytecode = encode_module(&optimized).expect("encode");
        assert_eq!(bytecode.validate(), Ok(()), "{:?}", bytecode.validate());
        encoded.push((optimized.module_id, bytecode));
    }
    // main module id == 1 (lib loaded first)
    let (main_id, main_bc) = encoded.iter().find(|(id, m)| *id == Some(1) && m.name == "main").unwrap();
    assert_eq!(*main_id, Some(1));
    let p = main_bc.functions.iter().find(|f| f.name == "П").unwrap();
    assert!(p.ops.iter().any(|op| matches!(
        &op.instr,
        BytecodeInstr::Call { target: AirCallTarget::Imported { name, .. }, .. } if name == "Один"
    )));
    assert!(p.params.iter().any(|param| param.default_thunk.is_some()), "default param thunk id preserved");
    assert!(!p.handlers.is_empty());
    let disasm = disassemble_module(main_bc);
    assert!(disasm.contains("handler "));
    assert!(disasm.contains("Imported {"));
    let _ = fs::remove_dir_all(dir);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p bsl-ir --test bytecode_snapshot --test bytecode_e2e`
Expected: FAIL — `disassemble_module` missing.

- [ ] **Step 3: Implement disassembler and README**

Create `crates/bsl-ir/src/disasm.rs`:

```rust
use crate::bytecode::*;

pub fn disassemble_module(module: &BytecodeModule) -> String {
    let mut out = String::new();
    out.push_str(&format!("module {}\n", module.name));
    for (index, global) in module.globals.iter().enumerate() {
        out.push_str(&format!("global #{} {} export={}\n", index, global.name, global.export));
    }
    for function in &module.functions {
        let params: Vec<String> = function
            .params
            .iter()
            .map(|p| {
                if p.by_value {
                    format!("{}:val", p.name)
                } else if p.optional {
                    format!("{}:opt", p.name)
                } else {
                    p.name.clone()
                }
            })
            .collect();
        out.push_str(&format!(
            "func #{} {} registers={} params=[{}]\n",
            function.id,
            function.name,
            function.register_count,
            params.join(", ")
        ));
        if !function.constants.is_empty() {
            let constants: Vec<String> = function
                .constants
                .iter()
                .map(|c| format!("{c:?}"))
                .collect();
            out.push_str(&format!("  consts: [{}]\n", constants.join(", ")));
        }
        for (pc, op) in function.ops.iter().enumerate() {
            out.push_str(&format!("  pc {}: {:?}\n", pc, op.instr));
        }
        for handler in &function.handlers {
            out.push_str(&format!(
                "  handler {}..{} -> {}\n",
                handler.start_pc, handler.end_pc, handler.handler_pc
            ));
        }
    }
    out
}
```

Update `crates/bsl-ir/src/lib.rs` add `pub mod disasm;` and `pub use disasm::disassemble_module;`.

Update `README.md` status bullet replacing:

```markdown
- Статус: **M1b — linking + AIR lowering** (`bsl-semantics` import linking; `bsl-ir` AIR model/validator/lowering; M1c optimizations+bytecode — следующий план).
```

with:

```markdown
- Статус: **M1c — AIR optimizations + register bytecode** (M1 завершён: linking, AIR lowering/optimizations, default thunks, bytecode encode/validate/disasm; M2 runtime/VM — следующий план).
```

- [ ] **Step 4: Run all tests and acceptance**

Run: `cargo test -p bsl-ir`, `cargo test --workspace`, and `BSLCO_REFERENCE_TESTS=C:/w/onescript/OneScript/tests cargo test -p bsl-cli --test parse_all -- --ignored --quiet`.
Expected: snapshot and e2e pass; all prior tests pass; warning-free; parse-all green. If the golden disassembly differs only because `$entry` register count or op formatting differs from the expected string above, verify the encoder output is semantically correct (value_count=0 for empty entry, constants deduped, block order) and adjust only formatting/expectation to actual encoded structure — do not change AIR lowering semantics.

- [ ] **Step 5: Commit**

```bash
git add crates/bsl-ir README.md
git commit -m "test(ir): add bytecode disassembly snapshots and end-to-end pipeline coverage"
```

---

## M1c Acceptance Checklist

- [ ] `cargo test --workspace` passes (150 prior + opt 4 + default_thunks 2 + bytecode 4 + snapshot 1 + e2e 1 = 162 tests, 1 ignored parse-all) warning-free.
- [ ] `optimize_module` preserves `validate() == Ok`, idempotent, folds safe constants, DCE only pure unused ops, remaps unreachable block refs.
- [ ] Default literals produce appended thunk functions with correct ids/names; non-literal defaults diagnose `air.non_literal_default` and stay valid.
- [ ] `encode_module` maps all AIR instructions/terminators with register/const/slot/pc remapping, deduped constants, handler ranges from op+Raise unwinds, preserved spans/line table; bytecode validator rejects bad ids; `encode_module` rejects invalid AIR.
- [ ] Disassembler golden snapshot exact; multi-module e2e link→lower→optimize→encode validates and preserves imported calls/default thunk ids/handlers; README updated to M1c.
- [ ] No runtime/VM/LLVM code added; no external crates; clean-room.
