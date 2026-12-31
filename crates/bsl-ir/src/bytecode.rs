use std::collections::HashMap;
use std::rc::Rc;

use bsl_semantics::{ExportId, GlobalFunctionId, GlobalPropertyId, ModuleId, SymbolId};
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
    /// `true` for `Функция` declarations (`false` for `Процедура` and
    /// internal entry/thunk functions).
    pub is_function: bool,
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
pub enum BytecodeCallTarget {
    Method {
        symbol: SymbolId,
        name: Rc<str>,
    },
    Global {
        id: GlobalFunctionId,
        name: Rc<str>,
    },
    Imported {
        module: ModuleId,
        export: ExportId,
        name: Rc<str>,
    },
    Dynamic(Reg),
    EvalName {
        name: Rc<str>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum BytecodeNewType {
    Resolved {
        id: bsl_semantics::TypeId,
        name: Rc<str>,
    },
    Dynamic(Reg),
    Unresolved {
        name: Rc<str>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum BytecodeInstr {
    LoadConst {
        dest: Reg,
        const_index: u32,
    },
    LoadSlot {
        dest: Reg,
        slot: SlotRef,
    },
    StoreSlot {
        slot: SlotRef,
        src: Reg,
    },
    RefMakeSlot {
        dest: Reg,
        slot: SlotRef,
    },
    RefMakeMember {
        dest: Reg,
        object: Reg,
        name: Rc<str>,
    },
    RefMakeIndex {
        dest: Reg,
        object: Reg,
        index: Reg,
    },
    RefGet {
        dest: Reg,
        reference: Reg,
    },
    RefSet {
        reference: Reg,
        value: Reg,
    },
    This {
        dest: Reg,
    },
    ToBool {
        dest: Reg,
        value: Reg,
    },
    Unary {
        dest: Reg,
        op: UnaryOp,
        operand: Reg,
    },
    Binary {
        dest: Reg,
        op: BinaryOp,
        left: Reg,
        right: Reg,
    },
    MethodRef {
        dest: Reg,
        symbol: SymbolId,
        name: Rc<str>,
    },
    GlobalFunctionRef {
        dest: Reg,
        id: GlobalFunctionId,
        name: Rc<str>,
    },
    GlobalProperty {
        dest: Reg,
        id: GlobalPropertyId,
        name: Rc<str>,
    },
    ModuleRef {
        dest: Reg,
        module: ModuleId,
        name: Rc<str>,
    },
    ImportedVar {
        dest: Reg,
        module: ModuleId,
        export: ExportId,
        name: Rc<str>,
    },
    ImportedMethodRef {
        dest: Reg,
        module: ModuleId,
        export: ExportId,
        name: Rc<str>,
    },
    MemberGet {
        dest: Reg,
        object: Reg,
        name: Rc<str>,
    },
    MemberSet {
        object: Reg,
        name: Rc<str>,
        value: Reg,
    },
    IndexGet {
        dest: Reg,
        object: Reg,
        index: Reg,
    },
    IndexSet {
        object: Reg,
        index: Reg,
        value: Reg,
    },
    Call {
        dest: Option<Reg>,
        target: BytecodeCallTarget,
        args: Rc<[Reg]>,
    },
    New {
        dest: Reg,
        type_ref: BytecodeNewType,
        args: Rc<[Reg]>,
    },
    Execute {
        code: Reg,
    },
    EvalNameGet {
        dest: Reg,
        name: Rc<str>,
    },
    EvalNameSet {
        name: Rc<str>,
        value: Reg,
    },
    EvalNameRef {
        dest: Reg,
        name: Rc<str>,
    },
    EvalNameDeclare {
        name: Rc<str>,
    },
    AddHandler {
        event: Reg,
        handler: Reg,
    },
    RemoveHandler {
        event: Reg,
        handler: Reg,
    },
    IteratorCreate {
        dest: Reg,
        collection: Reg,
    },
    IteratorNext {
        value_dest: Reg,
        done_dest: Reg,
        iterator: Reg,
    },
    IteratorClose {
        iterator: Reg,
    },
    CatchException {
        dest: Reg,
    },
    EndTry,
    Jump {
        target: Pc,
    },
    Branch {
        condition: Reg,
        then_pc: Pc,
        else_pc: Pc,
    },
    Return {
        value: Option<Reg>,
    },
    Raise {
        value: Option<Reg>,
    },
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytecodeValidationError {
    pub code: &'static str,
    pub message: String,
}

impl BytecodeValidationError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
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
    let mut constant_ids: HashMap<AirConst, u32> = HashMap::new();
    let mut ops: Vec<BytecodeOp> = Vec::new();
    let mut unwind_targets: Vec<Option<Pc>> = Vec::new();
    for block in &function.blocks {
        for op in &block.ops {
            let instr = encode_instr(&op.instr, &mut constants, &mut constant_ids);
            ops.push(BytecodeOp {
                instr,
                span: op.span,
            });
            unwind_targets.push(op.unwind.map(block_pc));
        }
        let (instr, unwind, span) = match &block.terminator {
            AirTerminator::Jump(target) => (
                BytecodeInstr::Jump {
                    target: block_pc(*target),
                },
                None,
                block.span,
            ),
            AirTerminator::Branch {
                condition,
                then_block,
                else_block,
            } => (
                BytecodeInstr::Branch {
                    condition: *condition,
                    then_pc: block_pc(*then_block),
                    else_pc: block_pc(*else_block),
                },
                None,
                block.span,
            ),
            AirTerminator::Return { value } => {
                (BytecodeInstr::Return { value: *value }, None, block.span)
            }
            AirTerminator::Raise {
                value,
                unwind,
                span,
            } => (
                BytecodeInstr::Raise { value: *value },
                unwind.map(block_pc),
                *span,
            ),
            AirTerminator::Unreachable => (BytecodeInstr::Unreachable, None, block.span),
        };
        ops.push(BytecodeOp { instr, span });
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
        is_function: function.is_function,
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

fn intern_const(
    constants: &mut Vec<AirConst>,
    constant_ids: &mut HashMap<AirConst, u32>,
    value: &AirConst,
) -> u32 {
    if let Some(index) = constant_ids.get(value).copied() {
        return index;
    }
    let index = constants.len() as u32;
    constants.push(value.clone());
    constant_ids.insert(value.clone(), index);
    index
}

fn encode_instr(
    instr: &AirInstr,
    constants: &mut Vec<AirConst>,
    constant_ids: &mut HashMap<AirConst, u32>,
) -> BytecodeInstr {
    match instr {
        AirInstr::Const { dest, value } => BytecodeInstr::LoadConst {
            dest: *dest,
            const_index: intern_const(constants, constant_ids, value),
        },
        AirInstr::SlotGet { dest, slot } => BytecodeInstr::LoadSlot {
            dest: *dest,
            slot: *slot,
        },
        AirInstr::SlotSet { slot, value } => BytecodeInstr::StoreSlot {
            slot: *slot,
            src: *value,
        },
        AirInstr::RefMakeSlot { dest, slot } => BytecodeInstr::RefMakeSlot {
            dest: *dest,
            slot: *slot,
        },
        AirInstr::RefMakeMember { dest, object, name } => BytecodeInstr::RefMakeMember {
            dest: *dest,
            object: *object,
            name: Rc::from(name.as_str()),
        },
        AirInstr::RefMakeIndex {
            dest,
            object,
            index,
        } => BytecodeInstr::RefMakeIndex {
            dest: *dest,
            object: *object,
            index: *index,
        },
        AirInstr::RefGet { dest, reference } => BytecodeInstr::RefGet {
            dest: *dest,
            reference: *reference,
        },
        AirInstr::RefSet { reference, value } => BytecodeInstr::RefSet {
            reference: *reference,
            value: *value,
        },
        AirInstr::This { dest } => BytecodeInstr::This { dest: *dest },
        AirInstr::ToBool { dest, value } => BytecodeInstr::ToBool {
            dest: *dest,
            value: *value,
        },
        AirInstr::Unary { dest, op, operand } => BytecodeInstr::Unary {
            dest: *dest,
            op: *op,
            operand: *operand,
        },
        AirInstr::Binary {
            dest,
            op,
            left,
            right,
        } => BytecodeInstr::Binary {
            dest: *dest,
            op: *op,
            left: *left,
            right: *right,
        },
        AirInstr::MethodRef { dest, symbol, name } => BytecodeInstr::MethodRef {
            dest: *dest,
            symbol: *symbol,
            name: Rc::from(name.as_str()),
        },
        AirInstr::GlobalFunctionRef { dest, id, name } => BytecodeInstr::GlobalFunctionRef {
            dest: *dest,
            id: *id,
            name: Rc::from(name.as_str()),
        },
        AirInstr::GlobalProperty { dest, id, name } => BytecodeInstr::GlobalProperty {
            dest: *dest,
            id: *id,
            name: Rc::from(name.as_str()),
        },
        AirInstr::ModuleRef { dest, module, name } => BytecodeInstr::ModuleRef {
            dest: *dest,
            module: *module,
            name: Rc::from(name.as_str()),
        },
        AirInstr::ImportedVar {
            dest,
            module,
            export,
            name,
        } => BytecodeInstr::ImportedVar {
            dest: *dest,
            module: *module,
            export: *export,
            name: Rc::from(name.as_str()),
        },
        AirInstr::ImportedMethodRef {
            dest,
            module,
            export,
            name,
        } => BytecodeInstr::ImportedMethodRef {
            dest: *dest,
            module: *module,
            export: *export,
            name: Rc::from(name.as_str()),
        },
        AirInstr::MemberGet { dest, object, name } => BytecodeInstr::MemberGet {
            dest: *dest,
            object: *object,
            name: Rc::from(name.as_str()),
        },
        AirInstr::MemberSet {
            object,
            name,
            value,
        } => BytecodeInstr::MemberSet {
            object: *object,
            name: Rc::from(name.as_str()),
            value: *value,
        },
        AirInstr::IndexGet {
            dest,
            object,
            index,
        } => BytecodeInstr::IndexGet {
            dest: *dest,
            object: *object,
            index: *index,
        },
        AirInstr::IndexSet {
            object,
            index,
            value,
        } => BytecodeInstr::IndexSet {
            object: *object,
            index: *index,
            value: *value,
        },
        AirInstr::Call { dest, target, args } => BytecodeInstr::Call {
            dest: *dest,
            target: encode_call_target(target),
            args: Rc::from(args.as_slice()),
        },
        AirInstr::New {
            dest,
            type_ref,
            args,
        } => BytecodeInstr::New {
            dest: *dest,
            type_ref: encode_new_type(type_ref),
            args: Rc::from(args.as_slice()),
        },
        AirInstr::Execute { code } => BytecodeInstr::Execute { code: *code },
        AirInstr::EvalNameGet { dest, name } => BytecodeInstr::EvalNameGet {
            dest: *dest,
            name: Rc::from(name.as_str()),
        },
        AirInstr::EvalNameSet { name, value } => BytecodeInstr::EvalNameSet {
            name: Rc::from(name.as_str()),
            value: *value,
        },
        AirInstr::EvalNameRef { dest, name } => BytecodeInstr::EvalNameRef {
            dest: *dest,
            name: Rc::from(name.as_str()),
        },
        AirInstr::EvalNameDeclare { name } => BytecodeInstr::EvalNameDeclare {
            name: Rc::from(name.as_str()),
        },
        AirInstr::AddHandler { event, handler } => BytecodeInstr::AddHandler {
            event: *event,
            handler: *handler,
        },
        AirInstr::RemoveHandler { event, handler } => BytecodeInstr::RemoveHandler {
            event: *event,
            handler: *handler,
        },
        AirInstr::IteratorCreate { dest, collection } => BytecodeInstr::IteratorCreate {
            dest: *dest,
            collection: *collection,
        },
        AirInstr::IteratorNext {
            value_dest,
            done_dest,
            iterator,
        } => BytecodeInstr::IteratorNext {
            value_dest: *value_dest,
            done_dest: *done_dest,
            iterator: *iterator,
        },
        AirInstr::IteratorClose { iterator } => BytecodeInstr::IteratorClose {
            iterator: *iterator,
        },
        AirInstr::CatchException { dest } => BytecodeInstr::CatchException { dest: *dest },
        AirInstr::EndTry => BytecodeInstr::EndTry,
    }
}

fn encode_call_target(target: &AirCallTarget) -> BytecodeCallTarget {
    match target {
        AirCallTarget::Method { symbol, name } => BytecodeCallTarget::Method {
            symbol: *symbol,
            name: Rc::from(name.as_str()),
        },
        AirCallTarget::Global { id, name } => BytecodeCallTarget::Global {
            id: *id,
            name: Rc::from(name.as_str()),
        },
        AirCallTarget::Imported {
            module,
            export,
            name,
        } => BytecodeCallTarget::Imported {
            module: *module,
            export: *export,
            name: Rc::from(name.as_str()),
        },
        AirCallTarget::Dynamic(reg) => BytecodeCallTarget::Dynamic(*reg),
        AirCallTarget::EvalName { name } => BytecodeCallTarget::EvalName {
            name: Rc::from(name.as_str()),
        },
    }
}

fn encode_new_type(type_ref: &AirNewType) -> BytecodeNewType {
    match type_ref {
        AirNewType::Resolved { id, name } => BytecodeNewType::Resolved {
            id: *id,
            name: Rc::from(name.as_str()),
        },
        AirNewType::Unresolved { name } => BytecodeNewType::Unresolved {
            name: Rc::from(name.as_str()),
        },
        AirNewType::Dynamic(reg) => BytecodeNewType::Dynamic(*reg),
    }
}

impl BytecodeModule {
    pub fn validate(&self) -> Result<(), Vec<BytecodeValidationError>> {
        let mut errors = Vec::new();
        for (index, function) in self.functions.iter().enumerate() {
            if function.id as usize != index {
                errors.push(BytecodeValidationError::new(
                    "bytecode.bad_function_id",
                    format!(
                        "Function {} has id {} at index {}",
                        function.name, function.id, index
                    ),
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
                        format!(
                            "Param {} references missing slot {} in {}",
                            param.name, param.slot, function.name
                        ),
                    ));
                }
                if let Some(thunk) = param.default_thunk {
                    if thunk as usize >= self.functions.len() {
                        errors.push(BytecodeValidationError::new(
                            "bytecode.bad_thunk",
                            format!(
                                "Param {} references missing thunk {} in {}",
                                param.name, thunk, function.name
                            ),
                        ));
                    }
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
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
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

fn check_eval_name(
    name: &str,
    function: &BytecodeFunction,
    errors: &mut Vec<BytecodeValidationError>,
) {
    if name.is_empty() {
        errors.push(BytecodeValidationError::new(
            "bytecode.empty_eval_name",
            format!("Empty eval name in {}", function.name),
        ));
    }
}

fn check_slot(
    slot: &SlotRef,
    module: &BytecodeModule,
    function: &BytecodeFunction,
    errors: &mut Vec<BytecodeValidationError>,
) {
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
        BytecodeInstr::RefMakeIndex {
            dest,
            object,
            index,
        } => {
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
        BytecodeInstr::Binary {
            dest, left, right, ..
        } => {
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
        BytecodeInstr::EvalNameGet { dest, name } => {
            check_reg(*dest, function, errors);
            check_eval_name(name, function, errors);
        }
        BytecodeInstr::EvalNameSet { name, value } => {
            check_eval_name(name, function, errors);
            check_reg(*value, function, errors);
        }
        BytecodeInstr::EvalNameRef { dest, name } => {
            check_reg(*dest, function, errors);
            check_eval_name(name, function, errors);
        }
        BytecodeInstr::EvalNameDeclare { name } => check_eval_name(name, function, errors),
        BytecodeInstr::MemberGet { dest, object, .. } => {
            check_reg(*dest, function, errors);
            check_reg(*object, function, errors);
        }
        BytecodeInstr::MemberSet { object, value, .. } => {
            check_reg(*object, function, errors);
            check_reg(*value, function, errors);
        }
        BytecodeInstr::IndexGet {
            dest,
            object,
            index,
        } => {
            check_reg(*dest, function, errors);
            check_reg(*object, function, errors);
            check_reg(*index, function, errors);
        }
        BytecodeInstr::IndexSet {
            object,
            index,
            value,
        } => {
            check_reg(*object, function, errors);
            check_reg(*index, function, errors);
            check_reg(*value, function, errors);
        }
        BytecodeInstr::Call { dest, target, args } => {
            if let Some(dest) = dest {
                check_reg(*dest, function, errors);
            }
            match target {
                BytecodeCallTarget::Dynamic(callee) => check_reg(*callee, function, errors),
                BytecodeCallTarget::EvalName { name } => check_eval_name(name, function, errors),
                _ => {}
            }
            for arg in args.iter() {
                check_reg(*arg, function, errors);
            }
        }
        BytecodeInstr::New {
            dest,
            type_ref,
            args,
        } => {
            check_reg(*dest, function, errors);
            if let BytecodeNewType::Dynamic(value) = type_ref {
                check_reg(*value, function, errors);
            }
            for arg in args.iter() {
                check_reg(*arg, function, errors);
            }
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
        BytecodeInstr::IteratorNext {
            value_dest,
            done_dest,
            iterator,
        } => {
            check_reg(*value_dest, function, errors);
            check_reg(*done_dest, function, errors);
            check_reg(*iterator, function, errors);
        }
        BytecodeInstr::IteratorClose { iterator } => check_reg(*iterator, function, errors),
        BytecodeInstr::Jump { target } => check_pc(*target, function, errors),
        BytecodeInstr::Branch {
            condition,
            then_pc,
            else_pc,
        } => {
            check_reg(*condition, function, errors);
            check_pc(*then_pc, function, errors);
            check_pc(*else_pc, function, errors);
        }
        BytecodeInstr::Return { value } => {
            if let Some(value) = value {
                check_reg(*value, function, errors);
            }
        }
        BytecodeInstr::Raise { value } => {
            if let Some(value) = value {
                check_reg(*value, function, errors);
            }
        }
        BytecodeInstr::EndTry => {}
        BytecodeInstr::Unreachable => {}
    }
}
