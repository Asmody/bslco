use std::borrow::Cow;
use std::collections::HashMap;

use bsl_semantics::{
    HirArgMode, HirArrayItem, HirCallTarget, HirExpr, HirModule, HirNewType, HirStmt,
    HirStructField, LinkedProgram, ModuleId, SymbolId, TypeId,
};
use bsl_syntax::{Annotation, BinaryOp, Diagnostic, DiagnosticBag, MethodKind, Span, UnaryOp};

use crate::air::*;

const MAX_EXPRESSION_DEPTH: usize = 256;
const MAX_STATEMENT_DEPTH: usize = 64;

pub struct LowerResult {
    pub module: AirModule,
    pub diagnostics: Vec<Diagnostic>,
}

pub struct ProgramLowerResult {
    pub modules: Vec<AirModule>,
    pub diagnostics: Vec<Diagnostic>,
}

struct LowerParam {
    symbol: SymbolId,
    name: String,
    by_value: bool,
    optional: bool,
    annotations: Vec<Annotation>,
    default_thunk: Option<FuncId>,
}

struct PendingDefaultThunk {
    id: FuncId,
    name: String,
    expr: HirExpr,
    span: Span,
}

/// Lowers a single bound HIR module to AIR. The resulting module has
/// `module_id: None`; use [`lower_program`] for linked modules.
pub fn lower_module(hir: &HirModule, module_name: &str) -> LowerResult {
    let mut diagnostics = DiagnosticBag::default();
    let module = lower_module_into(hir, module_name, None, &mut diagnostics);
    LowerResult {
        module,
        diagnostics: diagnostics.into_vec(),
    }
}

/// Lowers every module of a linked program. Resulting `modules` are indexed by
/// `ModuleId` and carry `module_id: Some(id)`; diagnostics are sorted
/// deterministically by source span.
pub fn lower_program(program: &LinkedProgram) -> ProgramLowerResult {
    let mut modules = Vec::with_capacity(program.modules.len());
    let mut diagnostics = DiagnosticBag::default();
    for id in 0..program.modules.len() as ModuleId {
        let Some(hir) = program.module(id) else {
            continue;
        };
        let module_name = program
            .module_exports(id)
            .map(|exports| exports.name.clone())
            .unwrap_or_else(|| format!("module_{id}"));
        modules.push(lower_module_into(
            hir,
            &module_name,
            Some(id),
            &mut diagnostics,
        ));
    }
    let mut items = diagnostics.into_vec();
    items.sort_by_key(|d| (d.span.source.0, d.span.start, d.span.end));
    ProgramLowerResult {
        modules,
        diagnostics: items,
    }
}

/// Lowers a dynamic snippet expression into a single-function `$eval` AIR
/// module. Identifiers become `EvalName*` operations resolved at runtime.
pub fn lower_snippet_expression(expr: &HirExpr, module_name: &str) -> LowerResult {
    let span = expr.span();
    let hir = HirModule {
        imports: Vec::new(),
        module_objects: HashMap::new(),
        vars: Vec::new(),
        methods: Vec::new(),
        body: Vec::new(),
        symbols: Default::default(),
        span,
    };
    let mut diagnostics = DiagnosticBag::default();
    let lowerer =
        FunctionLowerer::new_snippet(&hir, "$eval", None, 0, Vec::new(), &[], &mut diagnostics);
    let function = lowerer.lower_snippet_expression_root(expr, span);
    let module = AirModule {
        name: module_name.to_string(),
        module_id: None,
        span,
        globals: Vec::new(),
        functions: vec![function],
    };
    LowerResult {
        module,
        diagnostics: diagnostics.into_vec(),
    }
}

/// Lowers dynamic snippet statements into a single-function `$eval` AIR
/// module returning `Undefined`.
pub fn lower_snippet_statements(stmts: &[HirStmt], module_name: &str) -> LowerResult {
    let span = stmts.first().map(HirStmt::span).unwrap_or_default();
    let hir = HirModule {
        imports: Vec::new(),
        module_objects: HashMap::new(),
        vars: Vec::new(),
        methods: Vec::new(),
        body: Vec::new(),
        symbols: Default::default(),
        span,
    };
    let mut diagnostics = DiagnosticBag::default();
    let lowerer =
        FunctionLowerer::new_snippet(&hir, "$eval", None, 0, Vec::new(), &[], &mut diagnostics);
    let function = lowerer.lower_snippet_statements_root(stmts, span);
    let module = AirModule {
        name: module_name.to_string(),
        module_id: None,
        span,
        globals: Vec::new(),
        functions: vec![function],
    };
    LowerResult {
        module,
        diagnostics: diagnostics.into_vec(),
    }
}

fn lower_module_into(
    hir: &HirModule,
    module_name: &str,
    module_id: Option<ModuleId>,
    diagnostics: &mut DiagnosticBag,
) -> AirModule {
    let mut globals = Vec::new();
    let mut global_map: Vec<Option<GlobalId>> = vec![None; hir.symbols.len()];
    for var in &hir.vars {
        let id = globals.len() as GlobalId;
        globals.push(AirGlobal {
            name: var.name.clone(),
            symbol: var.symbol,
            annotations: var.annotations.clone(),
            export: var.export,
            span: var.span,
        });
        if let Some(slot) = global_map.get_mut(var.symbol as usize) {
            *slot = Some(id);
        }
    }

    let mut functions = Vec::new();
    let entry_id = functions.len() as FuncId;
    let entry = FunctionLowerer::new(
        hir,
        "$entry",
        None,
        entry_id,
        Vec::new(),
        &global_map,
        diagnostics,
    );
    functions.push(entry.lower(&[], &hir.body, hir.span));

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
        let mut lowerer = FunctionLowerer::new(
            hir,
            &method.name,
            Some(method.symbol),
            func_id,
            method.annotations.clone(),
            &global_map,
            diagnostics,
        );
        lowerer.is_function = matches!(method.kind, MethodKind::Function);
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

    AirModule {
        name: module_name.to_string(),
        module_id,
        span: hir.span,
        globals,
        functions,
    }
}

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
        terminator: AirTerminator::Return {
            value: Some(result),
        },
        span,
    };
    AirFunction {
        id,
        name,
        symbol: None,
        annotations: Vec::new(),
        is_function: false,
        params: Vec::new(),
        slots: Vec::new(),
        value_count: next_value,
        entry: 0,
        blocks: vec![block],
        span,
    }
}

fn lower_literal_value(
    expr: &HirExpr,
    ops: &mut Vec<AirOp>,
    next_value: &mut u32,
) -> Option<ValueId> {
    let push_const = |value: AirConst, next_value: &mut u32, ops: &mut Vec<AirOp>| -> ValueId {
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
        HirExpr::Number { raw, .. } => {
            Some(push_const(AirConst::Number(raw.clone()), next_value, ops))
        }
        HirExpr::String { raw, .. } => {
            Some(push_const(AirConst::String(raw.clone()), next_value, ops))
        }
        HirExpr::Date { raw, .. } => Some(push_const(AirConst::Date(raw.clone()), next_value, ops)),
        HirExpr::Bool { value, .. } => Some(push_const(AirConst::Bool(*value), next_value, ops)),
        HirExpr::Undefined { .. } => Some(push_const(AirConst::Undefined, next_value, ops)),
        HirExpr::Null { .. } => Some(push_const(AirConst::Null, next_value, ops)),
        HirExpr::Unary { op, operand, .. }
            if matches!(op, UnaryOp::Plus | UnaryOp::Minus)
                && matches!(operand.as_ref(), HirExpr::Number { .. }) =>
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

#[derive(Clone, Copy)]
struct LoopTargets {
    break_block: BlockId,
    continue_block: BlockId,
    catch_depth: usize,
}

#[derive(Clone, Copy)]
struct CleanupScope {
    iterator: ValueId,
    exception_cleanup: BlockId,
}

#[derive(Clone, Copy)]
struct HandlerScope {
    block: BlockId,
    depth: usize,
}

#[derive(Clone, Copy)]
struct LabelTarget {
    block: BlockId,
    depth: usize,
    catch_depth: usize,
}

fn quote_string_literal(value: &str) -> String {
    let escaped = value.replace('"', "\"\"");
    let with_continuations = escaped.replace('\n', "\n|");
    format!("\"{}\"", with_continuations)
}

fn literal_int_value(expr: &HirExpr) -> Option<i64> {
    match expr {
        HirExpr::Number { raw, .. } => raw.trim().parse::<i64>().ok(),
        HirExpr::Unary {
            op: UnaryOp::Plus,
            operand,
            ..
        } => literal_int_value(operand),
        HirExpr::Unary {
            op: UnaryOp::Minus,
            operand,
            ..
        } => literal_int_value(operand)?.checked_neg(),
        _ => None,
    }
}

/// Labels inside a loop body can be targeted by `Goto` from outside the loop,
/// so a constant-empty loop with labels must keep the regular dynamic header.
fn statements_contain_label(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        HirStmt::Label { .. } => true,
        HirStmt::If {
            branches,
            else_branch,
            ..
        } => {
            branches
                .iter()
                .any(|(_, body)| statements_contain_label(body))
                || else_branch.as_deref().is_some_and(statements_contain_label)
        }
        HirStmt::While { body, .. } | HirStmt::For { body, .. } | HirStmt::ForEach { body, .. } => {
            statements_contain_label(body)
        }
        HirStmt::Try {
            body, except_body, ..
        } => statements_contain_label(body) || statements_contain_label(except_body),
        _ => false,
    })
}

fn lower_label_key(name: &str) -> Cow<'_, str> {
    if name.chars().all(|character| !character.is_uppercase()) {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(name.to_lowercase())
    }
}

struct FunctionLowerer<'a> {
    hir: &'a HirModule,
    globals: &'a [Option<GlobalId>],
    diagnostics: &'a mut DiagnosticBag,
    id: FuncId,
    name: String,
    symbol: Option<SymbolId>,
    annotations: Vec<Annotation>,
    is_function: bool,
    span: Span,
    current_span: Span,
    slots: Vec<AirSlot>,
    slot_map: Vec<Option<SlotId>>,
    params: Vec<AirParam>,
    blocks: Vec<AirBlock>,
    current: Option<BlockId>,
    next_value: ValueId,
    temp_counter: u32,
    loop_stack: Vec<LoopTargets>,
    cleanup_stack: Vec<CleanupScope>,
    labels: HashMap<String, LabelTarget>,
    current_handler: Option<HandlerScope>,
    catch_depth: usize,
    expr_depth: usize,
    stmt_depth: usize,
    snippet_mode: bool,
}

enum ForCounter {
    Slot(SlotRef),
    EvalName(String),
}

impl<'a> FunctionLowerer<'a> {
    fn new(
        hir: &'a HirModule,
        name: &str,
        symbol: Option<SymbolId>,
        id: FuncId,
        annotations: Vec<Annotation>,
        globals: &'a [Option<GlobalId>],
        diagnostics: &'a mut DiagnosticBag,
    ) -> Self {
        Self {
            hir,
            globals,
            diagnostics,
            id,
            name: name.to_string(),
            symbol,
            annotations,
            is_function: false,
            span: hir.span,
            current_span: hir.span,
            slots: Vec::new(),
            slot_map: vec![None; hir.symbols.len()],
            params: Vec::new(),
            blocks: Vec::new(),
            current: None,
            next_value: 0,
            temp_counter: 0,
            loop_stack: Vec::new(),
            cleanup_stack: Vec::new(),
            labels: HashMap::new(),
            current_handler: None,
            catch_depth: 0,
            expr_depth: 0,
            stmt_depth: 0,
            snippet_mode: false,
        }
    }

    fn new_snippet(
        hir: &'a HirModule,
        name: &str,
        symbol: Option<SymbolId>,
        id: FuncId,
        annotations: Vec<Annotation>,
        globals: &'a [Option<GlobalId>],
        diagnostics: &'a mut DiagnosticBag,
    ) -> Self {
        let mut lowerer = Self::new(hir, name, symbol, id, annotations, globals, diagnostics);
        lowerer.snippet_mode = true;
        lowerer
    }

    fn lower(mut self, params: &[LowerParam], body: &[HirStmt], span: Span) -> AirFunction {
        self.span = span;
        self.current_span = span;
        self.open_entry();
        for param in params {
            let slot = self.alloc_slot(&param.name);
            if let Some(entry) = self.slot_map.get_mut(param.symbol as usize) {
                *entry = Some(slot);
            }
            self.params.push(AirParam {
                slot,
                name: param.name.clone(),
                annotations: param.annotations.clone(),
                by_value: param.by_value,
                optional: param.optional,
                default_thunk: param.default_thunk,
            });
        }
        if !self.snippet_mode {
            self.predeclare_labels(body);
        }
        self.lower_statements(body);
        debug_assert_eq!(self.catch_depth, 0);
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Return { value: None });
        }
        self.finish()
    }

    fn lower_snippet_expression_root(mut self, expr: &HirExpr, span: Span) -> AirFunction {
        self.span = span;
        self.current_span = span;
        self.open_entry();
        let value = self.lower_expr(expr);
        debug_assert_eq!(self.catch_depth, 0);
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Return { value: Some(value) });
        }
        self.finish()
    }

    fn lower_snippet_statements_root(mut self, stmts: &[HirStmt], span: Span) -> AirFunction {
        self.span = span;
        self.current_span = span;
        self.open_entry();
        self.lower_statements(stmts);
        debug_assert_eq!(self.catch_depth, 0);
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Return { value: None });
        }
        self.finish()
    }

    fn finish(self) -> AirFunction {
        AirFunction {
            id: self.id,
            name: self.name,
            symbol: self.symbol,
            annotations: self.annotations,
            is_function: self.is_function,
            params: self.params,
            slots: self.slots,
            value_count: self.next_value,
            entry: 0,
            blocks: self.blocks,
            span: self.span,
        }
    }

    fn emit_string_raise(&mut self, message: &str, span: Span, unwind: Option<BlockId>) {
        let dest = self.alloc_value();
        self.push_with_unwind(
            AirInstr::Const {
                dest,
                value: AirConst::String(quote_string_literal(message)),
            },
            unwind,
        );
        self.set_terminator(AirTerminator::Raise {
            value: Some(dest),
            unwind,
            span,
        });
    }

    fn emit_counter_get(&mut self, counter: &ForCounter) -> ValueId {
        let dest = self.alloc_value();
        match counter {
            ForCounter::Slot(slot) => self.push(AirInstr::SlotGet { dest, slot: *slot }),
            ForCounter::EvalName(name) => self.push(AirInstr::EvalNameGet {
                dest,
                name: name.clone(),
            }),
        }
        dest
    }

    fn emit_counter_set(&mut self, counter: &ForCounter, value: ValueId) {
        match counter {
            ForCounter::Slot(slot) => self.push(AirInstr::SlotSet { slot: *slot, value }),
            ForCounter::EvalName(name) => self.push(AirInstr::EvalNameSet {
                name: name.clone(),
                value,
            }),
        }
    }

    fn open_entry(&mut self) {
        let id = self.new_block();
        debug_assert_eq!(id, 0);
        self.current = Some(id);
    }

    fn new_block(&mut self) -> BlockId {
        self.new_block_with_handler(false)
    }

    fn new_handler_block(&mut self) -> BlockId {
        self.new_block_with_handler(true)
    }

    fn new_block_with_handler(&mut self, handler: bool) -> BlockId {
        let id = self.blocks.len() as BlockId;
        self.blocks.push(AirBlock {
            id,
            handler,
            ops: Vec::new(),
            terminator: AirTerminator::Unreachable,
            span: self.current_span,
        });
        id
    }

    fn switch_to(&mut self, block: BlockId) {
        self.current = Some(block);
    }

    fn current_block(&mut self) -> BlockId {
        if let Some(block) = self.current {
            block
        } else {
            let b = self.new_block();
            self.current = Some(b);
            b
        }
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
        self.slots.push(AirSlot {
            name: name.to_string(),
        });
        id
    }

    fn temp_slot(&mut self, kind: &str) -> SlotRef {
        let name = format!("${}{}", kind, self.temp_counter);
        self.temp_counter += 1;
        SlotRef::Local(self.alloc_slot(&name))
    }

    fn slot_for(&mut self, symbol: SymbolId) -> SlotRef {
        if let Some(global) = self.globals.get(symbol as usize).copied().flatten() {
            return SlotRef::Global(global);
        }
        if let Some(slot) = self.slot_map.get(symbol as usize).copied().flatten() {
            return SlotRef::Local(slot);
        }
        let name = self
            .hir
            .symbols
            .try_get(symbol)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| format!("sym{symbol}"));
        let slot = self.alloc_slot(&name);
        if let Some(entry) = self.slot_map.get_mut(symbol as usize) {
            *entry = Some(slot);
        }
        SlotRef::Local(slot)
    }

    fn effective_unwind_target(&self) -> Option<BlockId> {
        self.effective_unwind_for_depth(self.cleanup_stack.len())
    }

    fn effective_unwind_for_depth(&self, remaining_depth: usize) -> Option<BlockId> {
        if let Some(handler) = self.current_handler {
            if handler.depth >= remaining_depth {
                return Some(handler.block);
            }
        }
        if remaining_depth > 0 {
            if let Some(scope) = self.cleanup_stack.get(remaining_depth - 1) {
                return Some(scope.exception_cleanup);
            }
        }
        self.current_handler.map(|handler| handler.block)
    }

    fn push(&mut self, instr: AirInstr) {
        let unwind = self.effective_unwind_target();
        self.push_with_unwind(instr, unwind);
    }

    fn push_with_unwind(&mut self, instr: AirInstr, unwind: Option<BlockId>) {
        let block = self.current_block();
        let unwind = if can_throw(&instr) { unwind } else { None };
        let span = self.current_span;
        self.blocks[block as usize].ops.push(AirOp {
            instr,
            unwind,
            span,
        });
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
        self.collect_labels(stmts, &mut seen, 0, 0, 0);
        self.labels = seen;
    }

    fn collect_labels(
        &mut self,
        stmts: &[HirStmt],
        seen: &mut HashMap<String, LabelTarget>,
        depth: usize,
        catch_depth: usize,
        recursion: usize,
    ) {
        if recursion >= MAX_STATEMENT_DEPTH {
            if let Some(stmt) = stmts.first() {
                self.diag(
                    stmt.span(),
                    "air.nesting_too_deep",
                    "Превышена допустимая глубина вложенности конструкций",
                );
            }
            return;
        }
        for stmt in stmts {
            match stmt {
                HirStmt::Label { name, span } => {
                    let key = lower_label_key(name);
                    if seen.contains_key(key.as_ref()) {
                        self.diag(
                            *span,
                            "air.duplicate_label",
                            format!("Метка '{}' уже объявлена", name),
                        );
                    } else {
                        let block = self.new_block();
                        seen.insert(
                            key.into_owned(),
                            LabelTarget {
                                block,
                                depth,
                                catch_depth,
                            },
                        );
                    }
                }
                HirStmt::If {
                    branches,
                    else_branch,
                    ..
                } => {
                    for (_, body) in branches {
                        self.collect_labels(body, seen, depth, catch_depth, recursion + 1);
                    }
                    if let Some(body) = else_branch {
                        self.collect_labels(body, seen, depth, catch_depth, recursion + 1);
                    }
                }
                HirStmt::While { body, .. } | HirStmt::For { body, .. } => {
                    self.collect_labels(body, seen, depth, catch_depth, recursion + 1);
                }
                HirStmt::ForEach { body, .. } => {
                    self.collect_labels(body, seen, depth + 1, catch_depth, recursion + 1);
                }
                HirStmt::Try {
                    body, except_body, ..
                } => {
                    self.collect_labels(body, seen, depth, catch_depth, recursion + 1);
                    self.collect_labels(except_body, seen, depth, catch_depth + 1, recursion + 1);
                }
                _ => {}
            }
        }
    }

    fn lower_statements(&mut self, stmts: &[HirStmt]) {
        if self.stmt_depth >= MAX_STATEMENT_DEPTH {
            if let Some(stmt) = stmts.first() {
                self.diag(
                    stmt.span(),
                    "air.nesting_too_deep",
                    "Превышена допустимая глубина вложенности конструкций",
                );
            }
            return;
        }
        self.stmt_depth += 1;
        for stmt in stmts {
            self.lower_stmt(stmt);
        }
        self.stmt_depth -= 1;
    }

    fn lower_stmt(&mut self, stmt: &HirStmt) {
        self.current_span = stmt.span();
        match stmt {
            HirStmt::VarDecl { symbols, .. } => {
                for symbol in symbols {
                    let slot = self.slot_for(*symbol);
                    let undef = self.emit_const(AirConst::Undefined);
                    self.push(AirInstr::SlotSet { slot, value: undef });
                }
            }
            HirStmt::EvalDeclare { names, .. } => {
                for name in names {
                    self.push(AirInstr::EvalNameDeclare { name: name.clone() });
                }
            }
            HirStmt::Assign { target, value, .. } => self.lower_assign(target, value),
            HirStmt::Expr { expr, .. } => {
                let _ = self.lower_expr(expr);
            }
            HirStmt::If {
                branches,
                else_branch,
                ..
            } => self.lower_if(branches, else_branch),
            HirStmt::While {
                condition, body, ..
            } => self.lower_while(condition, body),
            HirStmt::For {
                counter,
                from,
                to,
                body,
                span,
            } => self.lower_for(counter, from, to, body, *span),
            HirStmt::ForEach {
                var,
                collection,
                body,
                ..
            } => self.lower_foreach(var, collection, body),
            HirStmt::Try {
                body, except_body, ..
            } => self.lower_try(body, except_body),
            HirStmt::Raise { value, span } => {
                let value = value.as_ref().map(|v| self.lower_expr(v));
                let unwind = self.effective_unwind_target();
                self.set_terminator(AirTerminator::Raise {
                    value,
                    unwind,
                    span: *span,
                });
            }
            HirStmt::Return { value, span } => {
                if self.snippet_mode {
                    let unwind = self.effective_unwind_target();
                    self.emit_string_raise(
                        "Оператор \"Возврат\" может использоваться только внутри метода",
                        *span,
                        unwind,
                    );
                } else {
                    let value = value.as_ref().map(|v| self.lower_expr(v));
                    self.close_active_iterators();
                    self.emit_end_try(self.catch_depth);
                    self.set_terminator(AirTerminator::Return { value });
                }
            }
            HirStmt::Break { span } => {
                if let Some(loop_target) = self.loop_stack.last().copied() {
                    let exits = self.catch_depth.saturating_sub(loop_target.catch_depth);
                    self.emit_end_try(exits);
                    self.set_terminator(AirTerminator::Jump(loop_target.break_block));
                } else if self.snippet_mode {
                    self.emit_string_raise(
                        "Оператор \"Прервать\" может использоваться только внутри цикла",
                        *span,
                        None,
                    );
                } else {
                    self.diag(
                        *span,
                        "air.break_outside_loop",
                        "Оператор Прервать вне цикла",
                    );
                }
            }
            HirStmt::Continue { span } => {
                if let Some(loop_target) = self.loop_stack.last().copied() {
                    let exits = self.catch_depth.saturating_sub(loop_target.catch_depth);
                    self.emit_end_try(exits);
                    self.set_terminator(AirTerminator::Jump(loop_target.continue_block));
                } else if self.snippet_mode {
                    self.emit_string_raise(
                        "Оператор \"Продолжить\" может использоваться только внутри цикла",
                        *span,
                        None,
                    );
                } else {
                    self.diag(
                        *span,
                        "air.continue_outside_loop",
                        "Оператор Продолжить вне цикла",
                    );
                }
            }
            HirStmt::Goto { label, span } => {
                if self.snippet_mode {
                    let unwind = self.effective_unwind_target();
                    self.emit_string_raise("Операция не поддерживается: Перейти", *span, unwind);
                    return;
                }
                let key = lower_label_key(label);
                if let Some(target) = self.labels.get(key.as_ref()).copied() {
                    let current_depth = self.cleanup_stack.len();
                    if target.depth < current_depth {
                        let count = current_depth - target.depth;
                        let scopes: Vec<(usize, ValueId)> = self
                            .cleanup_stack
                            .iter()
                            .enumerate()
                            .rev()
                            .take(count)
                            .map(|(index, scope)| (index, scope.iterator))
                            .collect();
                        for (remaining_depth, iterator) in scopes {
                            let unwind = self.effective_unwind_for_depth(remaining_depth);
                            self.push_with_unwind(AirInstr::IteratorClose { iterator }, unwind);
                        }
                    }
                    self.emit_end_try(self.catch_depth.saturating_sub(target.catch_depth));
                    self.set_terminator(AirTerminator::Jump(target.block));
                } else {
                    self.diag(
                        *span,
                        "air.unknown_label",
                        format!("Неизвестная метка '{}'", label),
                    );
                }
            }
            HirStmt::Label { name, span } => {
                if self.snippet_mode {
                    let unwind = self.effective_unwind_target();
                    self.emit_string_raise("Операция не поддерживается: Метка", *span, unwind);
                    return;
                }
                let key = lower_label_key(name);
                if let Some(target) = self.labels.get(key.as_ref()).copied() {
                    let stmt_span = self.current_span;
                    if self.current.is_some() {
                        self.set_terminator(AirTerminator::Jump(target.block));
                    }
                    self.blocks[target.block as usize].span = stmt_span;
                    self.switch_to(target.block);
                }
            }
            HirStmt::Execute { code, .. } => {
                let value = self.lower_expr(code);
                self.push(AirInstr::Execute { code: value });
            }
            HirStmt::AddHandler {
                event,
                handler,
                span,
            } => {
                if self.snippet_mode {
                    let unwind = self.effective_unwind_target();
                    self.emit_string_raise(
                        "Операция не поддерживается: ДобавитьОбработчик",
                        *span,
                        unwind,
                    );
                    return;
                }
                let event = self.lower_event_ref(event);
                let handler = self.lower_expr(handler);
                self.push(AirInstr::AddHandler { event, handler });
            }
            HirStmt::RemoveHandler {
                event,
                handler,
                span,
            } => {
                if self.snippet_mode {
                    let unwind = self.effective_unwind_target();
                    self.emit_string_raise(
                        "Операция не поддерживается: УдалитьОбработчик",
                        *span,
                        unwind,
                    );
                    return;
                }
                let event = self.lower_event_ref(event);
                let handler = self.lower_expr(handler);
                self.push(AirInstr::RemoveHandler { event, handler });
            }
        }
    }

    fn emit_dynamic_member_call(
        &mut self,
        receiver: ValueId,
        method: &str,
        args: Vec<ValueId>,
    ) -> ValueId {
        let bound = self.alloc_value();
        self.push(AirInstr::MemberGet {
            dest: bound,
            object: receiver,
            name: method.to_string(),
        });
        let dest = self.alloc_value();
        self.push(AirInstr::Call {
            dest: Some(dest),
            target: AirCallTarget::Dynamic(bound),
            args,
        });
        dest
    }

    fn lower_array_literal(&mut self, array_type: TypeId, items: &[HirArrayItem]) -> ValueId {
        let result_slot = self.temp_slot("array_literal");
        let array = self.alloc_value();
        self.push(AirInstr::New {
            dest: array,
            type_ref: AirNewType::Resolved {
                id: array_type,
                name: "Массив".to_string(),
            },
            args: Vec::new(),
        });
        self.push(AirInstr::SlotSet {
            slot: result_slot,
            value: array,
        });
        for item in items {
            if item.spread {
                let source = self.lower_expr(&item.value);
                self.lower_spread_iteration(result_slot, source, item.span, false);
            } else {
                let value = self.lower_expr(&item.value);
                let receiver = self.alloc_value();
                self.push(AirInstr::SlotGet {
                    dest: receiver,
                    slot: result_slot,
                });
                self.emit_dynamic_member_call(receiver, "Добавить", vec![value]);
            }
        }
        let dest = self.alloc_value();
        self.push(AirInstr::SlotGet {
            dest,
            slot: result_slot,
        });
        dest
    }

    fn lower_struct_literal(&mut self, struct_type: TypeId, fields: &[HirStructField]) -> ValueId {
        let result_slot = self.temp_slot("struct_literal");
        let structure = self.alloc_value();
        self.push(AirInstr::New {
            dest: structure,
            type_ref: AirNewType::Resolved {
                id: struct_type,
                name: "Структура".to_string(),
            },
            args: Vec::new(),
        });
        self.push(AirInstr::SlotSet {
            slot: result_slot,
            value: structure,
        });
        let has_spread = fields.iter().any(|field| field.spread);
        for field in fields {
            if field.spread {
                let source = self.lower_expr(&field.value);
                self.lower_spread_iteration(result_slot, source, field.span, true);
            } else {
                let key = self.emit_const(AirConst::String(quote_string_literal(&field.key)));
                let value = self.lower_expr(&field.value);
                let receiver = self.alloc_value();
                self.push(AirInstr::SlotGet {
                    dest: receiver,
                    slot: result_slot,
                });
                if has_spread {
                    self.emit_dynamic_member_call(receiver, "Удалить", vec![key]);
                }
                self.emit_dynamic_member_call(receiver, "Вставить", vec![key, value]);
            }
        }
        let dest = self.alloc_value();
        self.push(AirInstr::SlotGet {
            dest,
            slot: result_slot,
        });
        dest
    }

    fn lower_spread_iteration(
        &mut self,
        target_slot: SlotRef,
        source: ValueId,
        span: Span,
        struct_pairs: bool,
    ) {
        let stmt_span = self.current_span;
        let iterator = self.alloc_value();
        self.push(AirInstr::IteratorCreate {
            dest: iterator,
            collection: source,
        });
        let entry_block = self.current_block();
        let outer_unwind = self.effective_unwind_target();
        let header = self.new_block();
        let body_block = self.new_block();
        let exit_close = self.new_block();
        let after = self.new_block();
        let cleanup = self.new_handler_block();

        self.switch_to(cleanup);
        self.current_span = span;
        self.push(AirInstr::IteratorClose { iterator });
        self.set_terminator(AirTerminator::Raise {
            value: None,
            unwind: outer_unwind,
            span,
        });
        self.switch_to(entry_block);
        self.current_span = span;

        self.cleanup_stack.push(CleanupScope {
            iterator,
            exception_cleanup: cleanup,
        });
        self.set_terminator(AirTerminator::Jump(header));
        self.switch_to(header);
        let value_dest = self.alloc_value();
        let done_dest = self.alloc_value();
        self.push(AirInstr::IteratorNext {
            value_dest,
            done_dest,
            iterator,
        });
        self.set_terminator(AirTerminator::Branch {
            condition: done_dest,
            then_block: exit_close,
            else_block: body_block,
        });
        self.switch_to(body_block);
        let receiver = self.alloc_value();
        self.push(AirInstr::SlotGet {
            dest: receiver,
            slot: target_slot,
        });
        if struct_pairs {
            let key = self.alloc_value();
            self.push(AirInstr::MemberGet {
                dest: key,
                object: value_dest,
                name: "Ключ".to_string(),
            });
            let value = self.alloc_value();
            self.push(AirInstr::MemberGet {
                dest: value,
                object: value_dest,
                name: "Значение".to_string(),
            });
            self.emit_dynamic_member_call(receiver, "Удалить", vec![key]);
            self.emit_dynamic_member_call(receiver, "Вставить", vec![key, value]);
        } else {
            self.emit_dynamic_member_call(receiver, "Добавить", vec![value_dest]);
        }
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(header));
        }
        self.cleanup_stack.pop();
        self.switch_to(exit_close);
        self.current_span = span;
        self.push(AirInstr::IteratorClose { iterator });
        self.set_terminator(AirTerminator::Jump(after));
        self.switch_to(after);
        self.current_span = stmt_span;
    }

    fn lower_event_ref(&mut self, expr: &HirExpr) -> ValueId {
        let (source, name) = match expr {
            HirExpr::Member { object, name, .. } => (
                self.lower_expr(object),
                self.emit_const(AirConst::String(quote_string_literal(name))),
            ),
            HirExpr::Index { object, index, .. } => {
                (self.lower_expr(object), self.lower_expr(index))
            }
            _ => return self.lower_expr(expr),
        };
        let keys = self.emit_const(AirConst::String(quote_string_literal("Источник,Имя")));
        let dest = self.alloc_value();
        self.push(AirInstr::New {
            dest,
            type_ref: AirNewType::Unresolved {
                name: "Структура".to_string(),
            },
            args: vec![keys, source, name],
        });
        dest
    }

    fn lower_expr(&mut self, expr: &HirExpr) -> ValueId {
        if self.expr_depth >= MAX_EXPRESSION_DEPTH {
            self.diag(
                expr.span(),
                "air.nesting_too_deep",
                "Превышена допустимая глубина вложенности выражения",
            );
            return self.emit_const(AirConst::Undefined);
        }
        self.expr_depth += 1;
        let dest = self.lower_expr_inner(expr);
        self.expr_depth -= 1;
        dest
    }

    fn lower_expr_inner(&mut self, expr: &HirExpr) -> ValueId {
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
                self.push(AirInstr::MethodRef {
                    dest,
                    symbol: *symbol,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::GlobalFunctionRef { id, name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::GlobalFunctionRef {
                    dest,
                    id: *id,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::GlobalProperty { id, name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::GlobalProperty {
                    dest,
                    id: *id,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::ModuleRef { module, name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::ModuleRef {
                    dest,
                    module: *module,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::ImportedVar {
                module,
                export,
                name,
                ..
            } => {
                let dest = self.alloc_value();
                self.push(AirInstr::ImportedVar {
                    dest,
                    module: *module,
                    export: *export,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::ImportedMethodRef {
                module,
                export,
                name,
                ..
            } => {
                let dest = self.alloc_value();
                self.push(AirInstr::ImportedMethodRef {
                    dest,
                    module: *module,
                    export: *export,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::Member { object, name, .. } => {
                let object = self.lower_expr(object);
                let dest = self.alloc_value();
                self.push(AirInstr::MemberGet {
                    dest,
                    object,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::EvalName { name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::EvalNameGet {
                    dest,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::Index { object, index, .. } => {
                let object = self.lower_expr(object);
                let index = self.lower_expr(index);
                let dest = self.alloc_value();
                self.push(AirInstr::IndexGet {
                    dest,
                    object,
                    index,
                });
                dest
            }
            HirExpr::Call {
                target,
                args,
                arg_modes,
                ..
            } => {
                let target = match target {
                    HirCallTarget::Method { symbol, name } => AirCallTarget::Method {
                        symbol: *symbol,
                        name: name.clone(),
                    },
                    HirCallTarget::GlobalFunction { id, name } => AirCallTarget::Global {
                        id: *id,
                        name: name.clone(),
                    },
                    HirCallTarget::ImportedMethod {
                        module,
                        export,
                        name,
                    } => AirCallTarget::Imported {
                        module: *module,
                        export: *export,
                        name: name.clone(),
                    },
                    HirCallTarget::Dynamic(callee) => {
                        AirCallTarget::Dynamic(self.lower_expr(callee))
                    }
                    HirCallTarget::EvalName { name } => {
                        AirCallTarget::EvalName { name: name.clone() }
                    }
                };
                let mut args_lowered = Vec::with_capacity(args.len());
                for (index, arg) in args.iter().enumerate() {
                    let mode = arg_modes.get(index).copied().unwrap_or(HirArgMode::Value);
                    let value = match mode {
                        HirArgMode::Value => self.lower_expr(arg),
                        HirArgMode::ByRef => self.lower_ref_arg(arg),
                    };
                    args_lowered.push(value);
                }
                let dest = self.alloc_value();
                self.push(AirInstr::Call {
                    dest: Some(dest),
                    target,
                    args: args_lowered,
                });
                dest
            }
            HirExpr::New { type_ref, args, .. } => {
                let type_ref = match type_ref {
                    HirNewType::Resolved { id, name } => AirNewType::Resolved {
                        id: *id,
                        name: name.clone(),
                    },
                    HirNewType::Dynamic(expr) => AirNewType::Dynamic(self.lower_expr(expr)),
                    HirNewType::Unresolved { name, .. } => {
                        AirNewType::Unresolved { name: name.clone() }
                    }
                };
                let args: Vec<ValueId> = args.iter().map(|a| self.lower_expr(a)).collect();
                let dest = self.alloc_value();
                self.push(AirInstr::New {
                    dest,
                    type_ref,
                    args,
                });
                dest
            }
            HirExpr::Ternary {
                condition,
                when_true,
                when_false,
                ..
            } => self.lower_ternary(condition, when_true, when_false),
            HirExpr::Unary { op, operand, .. } => {
                let operand = self.lower_expr(operand);
                let dest = self.alloc_value();
                self.push(AirInstr::Unary {
                    dest,
                    op: *op,
                    operand,
                });
                dest
            }
            HirExpr::Binary {
                op, left, right, ..
            } => match op {
                BinaryOp::And | BinaryOp::Or => self.lower_short_circuit(*op, left, right),
                _ => self.lower_binary_chain(expr),
            },
            HirExpr::ArrayLiteral {
                array_type, items, ..
            } => self.lower_array_literal(*array_type, items),
            HirExpr::StructLiteral {
                struct_type,
                fields,
                ..
            } => self.lower_struct_literal(*struct_type, fields),
        }
    }

    fn lower_ref_arg(&mut self, expr: &HirExpr) -> ValueId {
        match expr {
            HirExpr::EvalName { name, .. } => {
                let dest = self.alloc_value();
                self.push(AirInstr::EvalNameRef {
                    dest,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::Var { symbol, .. } => {
                let slot = self.slot_for(*symbol);
                let dest = self.alloc_value();
                self.push(AirInstr::RefMakeSlot { dest, slot });
                dest
            }
            HirExpr::Member { object, name, .. } => {
                let object = self.lower_expr(object);
                let dest = self.alloc_value();
                self.push(AirInstr::RefMakeMember {
                    dest,
                    object,
                    name: name.clone(),
                });
                dest
            }
            HirExpr::Index { object, index, .. } => {
                let object = self.lower_expr(object);
                let index = self.lower_expr(index);
                let dest = self.alloc_value();
                self.push(AirInstr::RefMakeIndex {
                    dest,
                    object,
                    index,
                });
                dest
            }
            other => self.lower_expr(other),
        }
    }

    fn lower_condition(&mut self, expr: &HirExpr) -> ValueId {
        let value = self.lower_expr(expr);
        let dest = self.alloc_value();
        self.push(AirInstr::ToBool { dest, value });
        dest
    }

    fn lower_assign(&mut self, target: &HirExpr, value: &HirExpr) {
        match target {
            HirExpr::EvalName { name, .. } => {
                let value = self.lower_expr(value);
                self.push(AirInstr::EvalNameSet {
                    name: name.clone(),
                    value,
                });
            }
            HirExpr::Var { symbol, .. } => {
                let slot = self.slot_for(*symbol);
                let value = self.lower_expr(value);
                self.push(AirInstr::SlotSet { slot, value });
            }
            HirExpr::Member { object, name, .. } => {
                let object = self.lower_expr(object);
                let value = self.lower_expr(value);
                self.push(AirInstr::MemberSet {
                    object,
                    name: name.clone(),
                    value,
                });
            }
            HirExpr::Index { object, index, .. } => {
                let object = self.lower_expr(object);
                let index = self.lower_expr(index);
                let value = self.lower_expr(value);
                self.push(AirInstr::IndexSet {
                    object,
                    index,
                    value,
                });
            }
            other => {
                self.diag(
                    other.span(),
                    "air.invalid_assignment_target",
                    "Недопустимая цель присваивания",
                );
            }
        }
    }

    fn store_lvalue(&mut self, target: &HirExpr, value: ValueId) {
        match target {
            HirExpr::EvalName { name, .. } => {
                self.push(AirInstr::EvalNameSet {
                    name: name.clone(),
                    value,
                });
            }
            HirExpr::Var { symbol, .. } => {
                let slot = self.slot_for(*symbol);
                self.push(AirInstr::SlotSet { slot, value });
            }
            HirExpr::Member { object, name, .. } => {
                let object = self.lower_expr(object);
                self.push(AirInstr::MemberSet {
                    object,
                    name: name.clone(),
                    value,
                });
            }
            HirExpr::Index { object, index, .. } => {
                let object = self.lower_expr(object);
                let index = self.lower_expr(index);
                self.push(AirInstr::IndexSet {
                    object,
                    index,
                    value,
                });
            }
            other => {
                self.diag(
                    other.span(),
                    "air.invalid_assignment_target",
                    "Недопустимая цель присваивания",
                );
            }
        }
    }

    fn lower_ternary(
        &mut self,
        condition: &HirExpr,
        when_true: &HirExpr,
        when_false: &HirExpr,
    ) -> ValueId {
        let condition = self.lower_condition(condition);
        let then_block = self.new_block();
        let else_block = self.new_block();
        let merge = self.new_block();
        let result_slot = self.temp_slot("ternary");
        self.set_terminator(AirTerminator::Branch {
            condition,
            then_block,
            else_block,
        });
        self.switch_to(then_block);
        let value = self.lower_expr(when_true);
        self.push(AirInstr::SlotSet {
            slot: result_slot,
            value,
        });
        self.set_terminator(AirTerminator::Jump(merge));
        self.switch_to(else_block);
        let value = self.lower_expr(when_false);
        self.push(AirInstr::SlotSet {
            slot: result_slot,
            value,
        });
        self.set_terminator(AirTerminator::Jump(merge));
        self.switch_to(merge);
        let dest = self.alloc_value();
        self.push(AirInstr::SlotGet {
            dest,
            slot: result_slot,
        });
        dest
    }

    /// Lowers a non-short-circuit binary expression by walking its left
    /// spine iteratively, so long left-associative chains (`a + b + c + ...`)
    /// don't recurse once per operand and don't count as expression nesting.
    fn lower_binary_chain(&mut self, root: &HirExpr) -> ValueId {
        let mut spine: Vec<(BinaryOp, &HirExpr)> = Vec::new();
        let mut cursor: &HirExpr = root;
        while let HirExpr::Binary {
            op, left, right, ..
        } = cursor
        {
            spine.push((*op, right.as_ref()));
            cursor = left.as_ref();
        }
        let mut left_value = self.lower_expr(cursor);
        for (op, right) in spine.into_iter().rev() {
            let right_value = self.lower_expr(right);
            let dest = self.alloc_value();
            self.push(AirInstr::Binary {
                dest,
                op,
                left: left_value,
                right: right_value,
            });
            left_value = dest;
        }
        left_value
    }

    fn lower_short_circuit(&mut self, op: BinaryOp, left: &HirExpr, right: &HirExpr) -> ValueId {
        let left = self.lower_condition(left);
        let rhs_block = self.new_block();
        let short_block = self.new_block();
        let merge = self.new_block();
        let result_slot = self.temp_slot("bool");
        if op == BinaryOp::And {
            self.set_terminator(AirTerminator::Branch {
                condition: left,
                then_block: rhs_block,
                else_block: short_block,
            });
        } else {
            self.set_terminator(AirTerminator::Branch {
                condition: left,
                then_block: short_block,
                else_block: rhs_block,
            });
        }
        self.switch_to(short_block);
        let value = self.emit_const(AirConst::Bool(op == BinaryOp::Or));
        self.push(AirInstr::SlotSet {
            slot: result_slot,
            value,
        });
        self.set_terminator(AirTerminator::Jump(merge));
        self.switch_to(rhs_block);
        let right = self.lower_expr(right);
        let dest = self.alloc_value();
        self.push(AirInstr::ToBool { dest, value: right });
        self.push(AirInstr::SlotSet {
            slot: result_slot,
            value: dest,
        });
        self.set_terminator(AirTerminator::Jump(merge));
        self.switch_to(merge);
        let dest = self.alloc_value();
        self.push(AirInstr::SlotGet {
            dest,
            slot: result_slot,
        });
        dest
    }

    fn lower_if(
        &mut self,
        branches: &[(HirExpr, Vec<HirStmt>)],
        else_branch: &Option<Vec<HirStmt>>,
    ) {
        let stmt_span = self.current_span;
        let end = self.new_block();
        for (condition, body) in branches {
            self.current_span = stmt_span;
            let then_block = self.new_block();
            let next_block = self.new_block();
            let condition = self.lower_condition(condition);
            self.set_terminator(AirTerminator::Branch {
                condition,
                then_block,
                else_block: next_block,
            });
            self.switch_to(then_block);
            self.lower_statements(body);
            self.current_span = stmt_span;
            if self.current.is_some() {
                self.set_terminator(AirTerminator::Jump(end));
            }
            self.switch_to(next_block);
        }
        self.current_span = stmt_span;
        if let Some(body) = else_branch {
            self.lower_statements(body);
            self.current_span = stmt_span;
            if self.current.is_some() {
                self.set_terminator(AirTerminator::Jump(end));
            }
        } else if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(end));
        }
        self.switch_to(end);
        self.current_span = stmt_span;
    }

    fn lower_while(&mut self, condition: &HirExpr, body: &[HirStmt]) {
        let stmt_span = self.current_span;
        let header = self.new_block();
        let body_block = self.new_block();
        let exit = self.new_block();
        self.set_terminator(AirTerminator::Jump(header));
        self.switch_to(header);
        self.current_span = stmt_span;
        let condition = self.lower_condition(condition);
        self.set_terminator(AirTerminator::Branch {
            condition,
            then_block: body_block,
            else_block: exit,
        });
        self.switch_to(body_block);
        self.loop_stack.push(LoopTargets {
            break_block: exit,
            continue_block: header,
            catch_depth: self.catch_depth,
        });
        self.lower_statements(body);
        self.loop_stack.pop();
        self.current_span = stmt_span;
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(header));
        }
        self.switch_to(exit);
        self.current_span = stmt_span;
    }

    fn lower_for(
        &mut self,
        counter: &HirExpr,
        from: &HirExpr,
        to: &HirExpr,
        body: &[HirStmt],
        span: Span,
    ) {
        let stmt_span = self.current_span;
        let counter_target = match counter {
            HirExpr::Var { symbol, .. } => ForCounter::Slot(self.slot_for(*symbol)),
            HirExpr::EvalName { name, .. } => ForCounter::EvalName(name.clone()),
            _ => {
                self.diag(
                    span,
                    "air.unsupported_for_target",
                    "Счётчик цикла Для должен быть переменной",
                );
                return;
            }
        };
        // Constant integer bounds with `from > to` guarantee zero iterations.
        // Keep lowering the body for diagnostics and label/Goto structure, but
        // jump straight to the loop exit from the header; unreachable removal
        // then drops the body and increment blocks.
        let constant_empty = matches!(
            (literal_int_value(from), literal_int_value(to)),
            (Some(start), Some(end)) if start > end
        ) && !statements_contain_label(body);
        let from_value = self.lower_expr(from);
        self.emit_counter_set(&counter_target, from_value);
        let to_value = self.lower_expr(to);
        let to_slot = self.temp_slot("for_to");
        self.push(AirInstr::SlotSet {
            slot: to_slot,
            value: to_value,
        });
        let header = self.new_block();
        let body_block = self.new_block();
        let increment = self.new_block();
        let exit = self.new_block();
        self.set_terminator(AirTerminator::Jump(header));
        self.switch_to(header);
        if constant_empty {
            self.set_terminator(AirTerminator::Jump(exit));
        } else {
            let left = self.emit_counter_get(&counter_target);
            let right = self.alloc_value();
            self.push(AirInstr::SlotGet {
                dest: right,
                slot: to_slot,
            });
            let condition = self.alloc_value();
            self.push(AirInstr::Binary {
                dest: condition,
                op: BinaryOp::Le,
                left,
                right,
            });
            self.set_terminator(AirTerminator::Branch {
                condition,
                then_block: body_block,
                else_block: exit,
            });
        }
        self.switch_to(body_block);
        self.loop_stack.push(LoopTargets {
            break_block: exit,
            continue_block: increment,
            catch_depth: self.catch_depth,
        });
        self.lower_statements(body);
        self.loop_stack.pop();
        self.current_span = stmt_span;
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(increment));
        }
        self.switch_to(increment);
        self.current_span = stmt_span;
        let current = self.emit_counter_get(&counter_target);
        let one = self.emit_const(AirConst::Number("1".to_string()));
        let next = self.alloc_value();
        self.push(AirInstr::Binary {
            dest: next,
            op: BinaryOp::Add,
            left: current,
            right: one,
        });
        self.emit_counter_set(&counter_target, next);
        self.set_terminator(AirTerminator::Jump(header));
        self.switch_to(exit);
        self.current_span = stmt_span;
    }

    fn lower_foreach(&mut self, var: &HirExpr, collection: &HirExpr, body: &[HirStmt]) {
        let stmt_span = self.current_span;
        let collection = self.lower_expr(collection);
        let iterator = self.alloc_value();
        self.push(AirInstr::IteratorCreate {
            dest: iterator,
            collection,
        });
        let entry_block = self.current_block();
        let outer_unwind = self.effective_unwind_target();
        let header = self.new_block();
        let body_block = self.new_block();
        let exit_close = self.new_block();
        let after = self.new_block();
        let cleanup = self.new_handler_block();

        self.switch_to(cleanup);
        self.push(AirInstr::IteratorClose { iterator });
        self.set_terminator(AirTerminator::Raise {
            value: None,
            unwind: outer_unwind,
            span: stmt_span,
        });
        self.switch_to(entry_block);

        self.cleanup_stack.push(CleanupScope {
            iterator,
            exception_cleanup: cleanup,
        });
        self.set_terminator(AirTerminator::Jump(header));
        self.switch_to(header);
        let value_dest = self.alloc_value();
        let done_dest = self.alloc_value();
        self.push(AirInstr::IteratorNext {
            value_dest,
            done_dest,
            iterator,
        });
        self.set_terminator(AirTerminator::Branch {
            condition: done_dest,
            then_block: exit_close,
            else_block: body_block,
        });
        self.switch_to(body_block);
        self.store_lvalue(var, value_dest);
        self.loop_stack.push(LoopTargets {
            break_block: exit_close,
            continue_block: header,
            catch_depth: self.catch_depth,
        });
        self.lower_statements(body);
        self.loop_stack.pop();
        self.current_span = stmt_span;
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(header));
        }
        self.cleanup_stack.pop();
        self.switch_to(exit_close);
        self.push(AirInstr::IteratorClose { iterator });
        self.set_terminator(AirTerminator::Jump(after));
        self.switch_to(after);
        self.current_span = stmt_span;
    }

    fn lower_try(&mut self, body: &[HirStmt], except_body: &[HirStmt]) {
        let stmt_span = self.current_span;
        let handler = self.new_handler_block();
        let handler_cleanup = self.new_handler_block();
        let after = self.new_block();
        let outer_handler = self.current_handler;
        self.current_handler = Some(HandlerScope {
            block: handler,
            depth: self.cleanup_stack.len(),
        });
        self.lower_statements(body);
        self.current_span = stmt_span;
        if self.current.is_some() {
            self.set_terminator(AirTerminator::Jump(after));
        }
        self.switch_to(handler);
        self.current_span = stmt_span;
        self.current_handler = outer_handler;
        let handler_outer_unwind = self.effective_unwind_target();
        self.current_handler = Some(HandlerScope {
            block: handler_cleanup,
            depth: self.cleanup_stack.len(),
        });
        let exception = self.alloc_value();
        self.push(AirInstr::CatchException { dest: exception });
        self.catch_depth += 1;
        self.lower_statements(except_body);
        self.catch_depth -= 1;
        self.current_span = stmt_span;
        if self.current.is_some() {
            // Normal fallthrough exits the handler and clears its caught exception.
            self.push(AirInstr::EndTry);
            self.set_terminator(AirTerminator::Jump(after));
        }
        // Exceptions raised inside the handler clear the handler's caught
        // exception before propagating to the enclosing target.
        self.switch_to(handler_cleanup);
        self.current_span = stmt_span;
        self.push(AirInstr::EndTry);
        self.set_terminator(AirTerminator::Raise {
            value: None,
            unwind: handler_outer_unwind,
            span: stmt_span,
        });
        self.switch_to(after);
        self.current_span = stmt_span;
        self.current_handler = outer_handler;
    }

    fn emit_end_try(&mut self, count: usize) {
        for _ in 0..count {
            self.push(AirInstr::EndTry);
        }
    }

    fn close_active_iterators(&mut self) {
        let scopes: Vec<(usize, ValueId)> = self
            .cleanup_stack
            .iter()
            .enumerate()
            .rev()
            .map(|(index, scope)| (index, scope.iterator))
            .collect();
        for (remaining_depth, iterator) in scopes {
            let unwind = self.effective_unwind_for_depth(remaining_depth);
            self.push_with_unwind(AirInstr::IteratorClose { iterator }, unwind);
        }
    }
}

/// May-throw contract for AIR: every instruction matched here gets
/// `AirOp.unwind` set from `effective_unwind_target`; all other instructions are
/// strictly non-throwing and carry `unwind: None`.
///
/// `Const`, `SlotGet` and `SlotSet` are included conservatively: decoding a
/// number or date literal can fail at runtime, and slot reads/writes may go
/// through by-reference aliases whose access raises runtime errors.
fn can_throw(instr: &AirInstr) -> bool {
    matches!(
        instr,
        AirInstr::Const { .. }
            | AirInstr::SlotGet { .. }
            | AirInstr::SlotSet { .. }
            | AirInstr::ToBool { .. }
            | AirInstr::Unary { .. }
            | AirInstr::Binary { .. }
            | AirInstr::MethodRef { .. }
            | AirInstr::GlobalFunctionRef { .. }
            | AirInstr::GlobalProperty { .. }
            | AirInstr::ModuleRef { .. }
            | AirInstr::ImportedVar { .. }
            | AirInstr::ImportedMethodRef { .. }
            | AirInstr::This { .. }
            | AirInstr::MemberGet { .. }
            | AirInstr::MemberSet { .. }
            | AirInstr::IndexGet { .. }
            | AirInstr::IndexSet { .. }
            | AirInstr::RefMakeMember { .. }
            | AirInstr::RefMakeIndex { .. }
            | AirInstr::RefGet { .. }
            | AirInstr::RefSet { .. }
            | AirInstr::Call { .. }
            | AirInstr::New { .. }
            | AirInstr::Execute { .. }
            | AirInstr::EvalNameGet { .. }
            | AirInstr::EvalNameSet { .. }
            | AirInstr::EvalNameRef { .. }
            | AirInstr::EvalNameDeclare { .. }
            | AirInstr::AddHandler { .. }
            | AirInstr::RemoveHandler { .. }
            | AirInstr::IteratorCreate { .. }
            | AirInstr::IteratorNext { .. }
            | AirInstr::IteratorClose { .. }
    )
}
