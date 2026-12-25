use std::collections::HashMap;

use bsl_semantics::{HirCallTarget, HirExpr, HirModule, HirNewType, HirStmt, SymbolId};
use bsl_syntax::{BinaryOp, Diagnostic, DiagnosticBag, Span};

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
