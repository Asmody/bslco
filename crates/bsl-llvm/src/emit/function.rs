use bsl_abi::{AotBinaryOp, AotUnaryOp};
use bsl_ir::{
    AirBlock, AirCallTarget, AirConst, AirFunction, AirInstr, AirModule, AirNewType, AirOp,
    AirTerminator, BlockId, SlotRef, ValueId,
};
use bsl_semantics::{LinkedProgram, ModuleId};
use bsl_syntax::{BinaryOp, UnaryOp};

use super::consts::StringPool;
use super::scan::instr_name;
use super::{
    function_symbol, LlvmError, ProgramIndex, SourceLines, NOT_ENOUGH_ARGS_MESSAGE,
    TOO_MANY_ARGS_MESSAGE, UNREACHABLE_MESSAGE,
};

pub(super) fn emit_function_into<'a, 's>(
    program: &'a LinkedProgram,
    modules: &'a [AirModule],
    index: &'a ProgramIndex,
    module_id: ModuleId,
    module: &'a AirModule,
    function: &'a AirFunction,
    strings: &'a StringPool,
    module_source: Option<&'s SourceLines<'s>>,
    out: &mut String,
) -> Result<(), LlvmError> {
    let mut emitter = FunctionEmitter::new(
        program,
        modules,
        index,
        module_id,
        module,
        function,
        strings,
        module_source,
        out,
    );
    emitter.emit()
}

struct FunctionPlan {
    arg_buffer_len: usize,
    needs_flag: bool,
    needs_retval: bool,
    needs_scratch: bool,
    has_return: bool,
    /// Every function registers a GC-visible shadow frame: leaves without
    /// calls can still take the `Ref`-alias slow paths (`bsl_local_get/set`,
    /// `bsl_ref_make_local`), which require an active frame for the bounds
    /// check and keep the leaf's slot values rooted. The runtime call-depth
    /// limit then counts every BSL call, in lockstep with the VM.
    needs_frame: bool,
}

fn plan_function(function: &AirFunction) -> FunctionPlan {
    let mut plan = FunctionPlan {
        arg_buffer_len: 0,
        needs_flag: false,
        needs_retval: false,
        needs_scratch: false,
        has_return: false,
        // Module entry functions are invoked directly from the runtime and
        // default-thunk calls can reach a safepoint during prologue binding;
        // frames are registered unconditionally, see the field docs.
        needs_frame: true,
    };
    let mut note_args = |args: &[ValueId]| {
        if args.len() > plan.arg_buffer_len {
            plan.arg_buffer_len = args.len();
        }
    };
    for block in &function.blocks {
        match &block.terminator {
            AirTerminator::Branch {
                then_block,
                else_block,
                ..
            } => {
                plan.needs_flag = true;
                if *then_block <= block.id || *else_block <= block.id {
                    plan.needs_frame = true;
                }
            }
            AirTerminator::Jump(target) => {
                if *target <= block.id {
                    plan.needs_frame = true;
                }
            }
            AirTerminator::Return { .. } => {
                plan.has_return = true;
                plan.needs_retval = true;
            }
            AirTerminator::Raise { value: None, .. } => plan.needs_frame = true,
            _ => {}
        }
        for op in &block.ops {
            match &op.instr {
                AirInstr::ToBool { .. } => plan.needs_flag = true,
                AirInstr::Call { dest, target, args } => {
                    note_args(args);
                    plan.needs_frame = true;
                    if matches!(
                        target,
                        AirCallTarget::Global { .. } | AirCallTarget::Dynamic(_)
                    ) && dest.is_none()
                    {
                        plan.needs_scratch = true;
                    }
                }
                AirInstr::New { args, .. } => {
                    note_args(args);
                    plan.needs_frame = true;
                }
                AirInstr::CatchException { .. } | AirInstr::EndTry => {
                    plan.needs_frame = true;
                }
                AirInstr::ImportedVar { .. } => {
                    plan.needs_frame = true;
                }
                _ => {}
            }
        }
    }
    plan
}

struct FunctionEmitter<'a, 's, 'o> {
    program: &'a LinkedProgram,
    modules: &'a [AirModule],
    index: &'a ProgramIndex,
    module_id: ModuleId,
    module: &'a AirModule,
    function: &'a AirFunction,
    strings: &'a StringPool,
    module_source: Option<&'s SourceLines<'s>>,
    plan: FunctionPlan,
    local_slots: usize,
    alloc_slots: usize,
    out: &'o mut String,
    temp_counter: u32,
    cont_counter: u32,
    last_was_safepoint: bool,
}

impl<'a, 's, 'o> FunctionEmitter<'a, 's, 'o> {
    fn new(
        program: &'a LinkedProgram,
        modules: &'a [AirModule],
        index: &'a ProgramIndex,
        module_id: ModuleId,
        module: &'a AirModule,
        function: &'a AirFunction,
        strings: &'a StringPool,
        module_source: Option<&'s SourceLines<'s>>,
        out: &'o mut String,
    ) -> Self {
        let plan = plan_function(function);
        let local_slots = function.slots.len();
        let total_slots = local_slots + function.value_count as usize;
        let alloc_slots = total_slots.max(1);
        Self {
            program,
            modules,
            index,
            module_id,
            module,
            function,
            strings,
            module_source,
            plan,
            local_slots,
            alloc_slots,
            out,
            temp_counter: 0,
            cont_counter: 0,
            last_was_safepoint: false,
        }
    }

    fn symbol(&self) -> String {
        function_symbol(self.module_id, self.function.id)
    }

    fn frame_desc_symbol(&self) -> String {
        format!("bsl.frame.m{}.f{}", self.module_id, self.function.id)
    }

    fn temp(&mut self, prefix: &str) -> String {
        let name = format!("%{prefix}.{}", self.temp_counter);
        self.temp_counter += 1;
        name
    }

    fn next_cont_label(&mut self) -> String {
        let label = format!("air.cont.{}", self.cont_counter);
        self.cont_counter += 1;
        label
    }

    fn next_label(&mut self, prefix: &str) -> String {
        let label = format!("bsl.{prefix}.{}", self.cont_counter);
        self.cont_counter += 1;
        label
    }

    fn raw_line(&mut self, line: &str) {
        self.out.push_str(line);
        self.out.push('\n');
    }

    fn emit_line(&mut self, line: &str) {
        self.out.push_str("  ");
        self.out.push_str(line);
        self.out.push('\n');
        self.last_was_safepoint = false;
    }

    fn label(&mut self, name: &str) {
        self.out.push_str(name);
        self.out.push_str(":\n");
        self.last_was_safepoint = false;
    }

    fn emit_safepoint(&mut self) {
        if !self.last_was_safepoint {
            self.emit_line("call void @bsl_safepoint(ptr %rt)");
            self.last_was_safepoint = true;
        }
    }

    fn slot_ptr(&mut self, slot_index: usize) -> String {
        let ptr = self.temp("slotp");
        self.emit_line(&format!(
            "{ptr} = getelementptr inbounds %bsl.Value, ptr %slots, i64 {slot_index}"
        ));
        ptr
    }

    fn value_ptr(&mut self, value: ValueId) -> String {
        self.slot_ptr(self.local_slots + value as usize)
    }

    fn store_const(&mut self, ptr: &str, tag: u8, payload: u64) {
        self.emit_line(&format!(
            "store %bsl.Value {}, ptr {ptr}, align 8",
            value_const(tag, payload)
        ));
    }

    fn status_switch(&mut self, status: &str, unwind: Option<BlockId>) -> String {
        let cont = self.next_cont_label();
        let bsl_target = match unwind {
            Some(block) => format!("air.b{block}"),
            None => "bsl.exit.bsl".to_string(),
        };
        self.emit_line(&format!(
            "switch i32 {status}, label %bsl.exit.internal [ i32 0, label %{cont} i32 1, label %{bsl_target} ]"
        ));
        self.label(&cont);
        cont
    }

    fn raise_switch(&mut self, status: &str, unwind: Option<BlockId>) {
        let target = match unwind {
            Some(block) => format!("air.b{block}"),
            None => "bsl.exit.bsl".to_string(),
        };
        self.emit_line(&format!(
            "switch i32 {status}, label %bsl.exit.internal [ i32 1, label %{target} ]"
        ));
    }

    fn emit_status_invoke(
        &mut self,
        callee: &str,
        args: &str,
        unwind: Option<BlockId>,
        safepoint_after: bool,
    ) {
        let status = self.temp("st");
        self.emit_line(&format!("{status} = call i32 {callee}({args})"));
        self.status_switch(&status, unwind);
        // Safepoints are emitted explicitly at function entry, call sites and
        // back edges, matching docs/architecture.md, instead of after every
        // runtime helper. The parameter is kept for call-site readability.
        let _ = safepoint_after;
    }

    fn emit_raise_message(&mut self, message: &str) {
        let symbol = self.strings.symbol(message);
        let status = self.temp("st");
        self.emit_line(&format!(
            "{status} = call i32 @bsl_raise_message(ptr %rt, ptr @{symbol}, i32 {})",
            message.len()
        ));
        self.raise_switch(&status, None);
    }

    fn emit(&mut self) -> Result<(), LlvmError> {
        self.raw_line(&format!(
            "define dso_local i32 @{}(ptr %rt, ptr %args, i32 %argc, ptr %out) {{",
            self.symbol()
        ));
        self.label("entry");
        self.emit_entry_allocas();
        for index in 0..self.alloc_slots {
            let ptr = self.slot_ptr(index);
            self.store_const(&ptr, 0, 0);
        }
        if self.plan.needs_frame {
            let frame_desc = self.frame_desc_symbol();
            // `bsl_frame_push` enforces the shared BSL call-depth limit and
            // returns a `Status`; nonzero routes through the standard exit
            // paths (BSL exception or internal failure).
            self.emit_status_invoke(
                "@bsl_frame_push",
                &format!("ptr %rt, ptr %slots, ptr @{frame_desc}"),
                None,
                false,
            );
        }
        self.emit_prologue_binding();
        for block in &self.function.blocks {
            self.emit_air_block(block)?;
        }
        self.emit_exit_blocks();
        self.raw_line("}");
        Ok(())
    }

    fn emit_entry_allocas(&mut self) {
        self.emit_line(&format!(
            "%slots = alloca [{} x %bsl.Value], align 8",
            self.alloc_slots
        ));
        if self.plan.needs_flag {
            self.emit_line("%bsl.flag = alloca i32, align 4");
        }
        if self.plan.needs_retval {
            self.emit_line("%bsl.retval = alloca %bsl.Value, align 8");
        }
        if self.plan.needs_scratch {
            self.emit_line("%bsl.scratch = alloca %bsl.Value, align 8");
        }
        if self.plan.arg_buffer_len > 0 {
            self.emit_line(&format!(
                "%bsl.args = alloca [{} x %bsl.Value], align 8",
                self.plan.arg_buffer_len
            ));
        }
    }

    fn next_param_label(&self, param_index: usize) -> String {
        if param_index + 1 < self.function.params.len() {
            format!("bsl.bind.{}", param_index + 1)
        } else {
            format!("air.b{}", self.function.entry)
        }
    }

    fn emit_prologue_binding(&mut self) {
        let param_count = self.function.params.len();
        let first_label = if param_count == 0 {
            format!("air.b{}", self.function.entry)
        } else {
            "bsl.bind.0".to_string()
        };
        self.emit_line(&format!(
            "%argc.too_many = icmp ugt i32 %argc, {param_count}"
        ));
        self.emit_line(&format!(
            "br i1 %argc.too_many, label %bsl.bind.too_many, label %{first_label}"
        ));
        self.label("bsl.bind.too_many");
        self.emit_raise_message(TOO_MANY_ARGS_MESSAGE);
        for (param_index, param) in self.function.params.iter().enumerate() {
            self.emit_param_block(param_index, param);
        }
    }

    fn emit_param_block(&mut self, param_index: usize, param: &bsl_ir::AirParam) {
        let next_label = self.next_param_label(param_index);
        let present = format!("bsl.bind.{param_index}.present");
        let omitted = format!("bsl.bind.{param_index}.omitted");
        let missing = format!("bsl.bind.{param_index}.missing");
        let value_label = format!("bsl.bind.{param_index}.value");
        let store_label = format!("bsl.bind.{param_index}.store");
        let refget_label = format!("bsl.bind.{param_index}.refget");
        let default_label = format!("bsl.bind.{param_index}.default");

        self.label(&format!("bsl.bind.{param_index}"));
        let has = self.temp("has");
        self.emit_line(&format!("{has} = icmp ugt i32 %argc, {param_index}"));
        self.emit_line(&format!("br i1 {has}, label %{present}, label %{missing}"));

        self.label(&present);
        let arg_ptr = self.temp("argp");
        self.emit_line(&format!(
            "{arg_ptr} = getelementptr inbounds %bsl.Value, ptr %args, i64 {param_index}"
        ));
        let arg_value = self.temp("argv");
        self.emit_line(&format!(
            "{arg_value} = load %bsl.Value, ptr {arg_ptr}, align 8"
        ));
        let tag = self.temp("tag");
        self.emit_line(&format!("{tag} = extractvalue %bsl.Value {arg_value}, 0"));
        let omitted_flag = self.temp("omitted");
        self.emit_line(&format!("{omitted_flag} = icmp eq i8 {tag}, 10"));
        self.emit_line(&format!(
            "br i1 {omitted_flag}, label %{omitted}, label %{value_label}"
        ));

        self.label(&omitted);
        if param.optional {
            self.emit_line(&format!("br label %{default_label}"));
        } else {
            let slot = self.slot_ptr(param.slot as usize);
            self.store_const(&slot, 0, 0);
            self.emit_line(&format!("br label %{next_label}"));
        }

        self.label(&missing);
        if param.optional {
            self.emit_line(&format!("br label %{default_label}"));
        } else {
            self.emit_raise_message(NOT_ENOUGH_ARGS_MESSAGE);
        }

        self.label(&value_label);
        if param.by_value {
            let is_ref = self.temp("isref");
            self.emit_line(&format!("{is_ref} = icmp eq i8 {tag}, 9"));
            self.emit_line(&format!(
                "br i1 {is_ref}, label %{refget_label}, label %{store_label}"
            ));
        } else {
            let slot = self.slot_ptr(param.slot as usize);
            self.emit_line(&format!(
                "store %bsl.Value {arg_value}, ptr {slot}, align 8"
            ));
            self.emit_line(&format!("br label %{next_label}"));
        }

        if param.by_value {
            self.label(&store_label);
            let slot = self.slot_ptr(param.slot as usize);
            self.emit_line(&format!(
                "store %bsl.Value {arg_value}, ptr {slot}, align 8"
            ));
            self.emit_line(&format!("br label %{next_label}"));

            self.label(&refget_label);
            let slot = self.slot_ptr(param.slot as usize);
            self.emit_status_invoke(
                "@bsl_ref_get",
                &format!("ptr %rt, ptr {arg_ptr}, ptr {slot}"),
                None,
                true,
            );
            self.emit_line(&format!("br label %{next_label}"));
        }

        if param.optional {
            self.label(&default_label);
            let slot = self.slot_ptr(param.slot as usize);
            match param.default_thunk {
                Some(thunk_id) => {
                    let callee = format!("@{}", function_symbol(self.module_id, thunk_id));
                    self.emit_status_invoke(
                        &callee,
                        &format!("ptr %rt, ptr null, i32 0, ptr {slot}"),
                        None,
                        true,
                    );
                    self.emit_line(&format!("br label %{next_label}"));
                }
                None => {
                    self.store_const(&slot, 0, 0);
                    self.emit_line(&format!("br label %{next_label}"));
                }
            }
        }
    }

    fn emit_air_block(&mut self, block: &AirBlock) -> Result<(), LlvmError> {
        self.label(&format!("air.b{}", block.id));
        for op in &block.ops {
            self.emit_op(op)?;
        }
        self.emit_terminator(&block.terminator, block.id);
        Ok(())
    }

    fn emit_op(&mut self, op: &AirOp) -> Result<(), LlvmError> {
        let unwind = op.unwind;
        match &op.instr {
            AirInstr::Const { dest, value } => {
                let dest_ptr = self.value_ptr(*dest);
                match value {
                    AirConst::Undefined => self.store_const(&dest_ptr, 0, 0),
                    AirConst::Null => self.store_const(&dest_ptr, 1, 0),
                    AirConst::Bool(value) => {
                        self.store_const(&dest_ptr, 2, u64::from(*value));
                    }
                    AirConst::Omitted => self.store_const(&dest_ptr, 10, 0),
                    AirConst::Number(raw) => match parse_int_literal(raw) {
                        Some(value) => self.store_const(&dest_ptr, 3, value as u64),
                        None => {
                            self.emit_const_decode("bsl_const_number", raw, &dest_ptr, unwind);
                        }
                    },
                    AirConst::String(raw) => {
                        self.emit_const_decode("bsl_const_string", raw, &dest_ptr, unwind);
                    }
                    AirConst::Date(raw) => {
                        self.emit_const_decode("bsl_const_date", raw, &dest_ptr, unwind);
                    }
                }
            }
            AirInstr::SlotGet { dest, slot } => {
                let dest_ptr = self.value_ptr(*dest);
                match slot {
                    SlotRef::Local(index) => self.emit_local_get(*index, &dest_ptr, unwind),
                    SlotRef::Global(index) => self.emit_status_invoke(
                        "@bsl_global_get",
                        &format!(
                            "ptr %rt, i32 {}, i32 {index}, ptr {dest_ptr}",
                            self.module_id
                        ),
                        unwind,
                        false,
                    ),
                }
            }
            AirInstr::SlotSet { slot, value } => {
                let value_ptr = self.value_ptr(*value);
                match slot {
                    SlotRef::Local(index) => self.emit_local_set(*index, &value_ptr, unwind),
                    SlotRef::Global(index) => self.emit_status_invoke(
                        "@bsl_global_set",
                        &format!(
                            "ptr %rt, i32 {}, i32 {index}, ptr {value_ptr}",
                            self.module_id
                        ),
                        unwind,
                        false,
                    ),
                }
            }
            AirInstr::RefMakeSlot { dest, slot } => {
                let dest_ptr = self.value_ptr(*dest);
                match slot {
                    SlotRef::Local(index) => self.emit_status_invoke(
                        "@bsl_ref_make_local",
                        &format!("ptr %rt, ptr %slots, i32 {index}, ptr {dest_ptr}"),
                        unwind,
                        true,
                    ),
                    SlotRef::Global(index) => self.emit_status_invoke(
                        "@bsl_ref_make_global",
                        &format!(
                            "ptr %rt, i32 {}, i32 {index}, ptr {dest_ptr}",
                            self.module_id
                        ),
                        unwind,
                        true,
                    ),
                }
            }
            AirInstr::RefMakeMember { dest, object, name } => {
                let dest_ptr = self.value_ptr(*dest);
                let object_ptr = self.value_ptr(*object);
                let symbol = self.strings.symbol(name);
                self.emit_status_invoke(
                    "@bsl_ref_make_member",
                    &format!(
                        "ptr %rt, ptr {object_ptr}, ptr @{symbol}, i32 {}, ptr {dest_ptr}",
                        name.len()
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::RefMakeIndex {
                dest,
                object,
                index,
            } => {
                let dest_ptr = self.value_ptr(*dest);
                let object_ptr = self.value_ptr(*object);
                let index_ptr = self.value_ptr(*index);
                self.emit_status_invoke(
                    "@bsl_ref_make_index",
                    &format!("ptr %rt, ptr {object_ptr}, ptr {index_ptr}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::RefGet { dest, reference } => {
                let dest_ptr = self.value_ptr(*dest);
                let reference_ptr = self.value_ptr(*reference);
                self.emit_status_invoke(
                    "@bsl_ref_get",
                    &format!("ptr %rt, ptr {reference_ptr}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::RefSet { reference, value } => {
                let reference_ptr = self.value_ptr(*reference);
                let value_ptr = self.value_ptr(*value);
                self.emit_status_invoke(
                    "@bsl_ref_set",
                    &format!("ptr %rt, ptr {reference_ptr}, ptr {value_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::This { .. } => {
                // Silently emitting `Неопределено` changed VM semantics
                // without a diagnostic; a script relying on `ЭтотОбъект`
                // must fail the build with a clear message instead
                // (audit item 2.7).
                return Err(LlvmError::Unsupported(format!(
                    "unsupported AIR instruction {} in module '{}' function '{}': ЭтотОбъект/This недоступен в статическом AOT",
                    instr_name(&AirInstr::This { dest: 0 }),
                    self.module.name, self.function.name
                )));
            }
            AirInstr::ToBool { dest, value } => {
                let value_ptr = self.value_ptr(*value);
                let dest_ptr = self.value_ptr(*dest);
                self.emit_to_bool_fast(&value_ptr, &dest_ptr, unwind);
            }
            AirInstr::Unary { dest, op, operand } => {
                let operand_ptr = self.value_ptr(*operand);
                let dest_ptr = self.value_ptr(*dest);
                self.emit_status_invoke(
                    "@bsl_unary",
                    &format!(
                        "ptr %rt, i32 {}, ptr {operand_ptr}, ptr {dest_ptr}",
                        unary_code(*op)
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::Binary {
                dest,
                op,
                left,
                right,
            } => {
                let left_ptr = self.value_ptr(*left);
                let right_ptr = self.value_ptr(*right);
                let dest_ptr = self.value_ptr(*dest);
                if matches!(
                    op,
                    BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Mod
                        | BinaryOp::Eq
                        | BinaryOp::NotEq
                        | BinaryOp::Lt
                        | BinaryOp::Le
                        | BinaryOp::Gt
                        | BinaryOp::Ge
                ) {
                    self.emit_binary_fast(*op, &left_ptr, &right_ptr, &dest_ptr, unwind);
                } else {
                    self.emit_status_invoke(
                        "@bsl_binary",
                        &format!(
                            "ptr %rt, i32 {}, ptr {left_ptr}, ptr {right_ptr}, ptr {dest_ptr}",
                            binary_code(*op)
                        ),
                        unwind,
                        false,
                    );
                }
            }
            AirInstr::MemberGet { dest, object, name } => {
                let dest_ptr = self.value_ptr(*dest);
                let object_ptr = self.value_ptr(*object);
                let symbol = self.strings.symbol(name);
                self.emit_status_invoke(
                    "@bsl_member_get",
                    &format!(
                        "ptr %rt, ptr {object_ptr}, ptr @{symbol}, i32 {}, ptr {dest_ptr}",
                        name.len()
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::MemberSet {
                object,
                name,
                value,
            } => {
                let object_ptr = self.value_ptr(*object);
                let value_ptr = self.value_ptr(*value);
                let symbol = self.strings.symbol(name);
                self.emit_status_invoke(
                    "@bsl_member_set",
                    &format!(
                        "ptr %rt, ptr {object_ptr}, ptr @{symbol}, i32 {}, ptr {value_ptr}",
                        name.len()
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::IndexGet {
                dest,
                object,
                index,
            } => {
                let dest_ptr = self.value_ptr(*dest);
                let object_ptr = self.value_ptr(*object);
                let index_ptr = self.value_ptr(*index);
                self.emit_status_invoke(
                    "@bsl_index_get",
                    &format!("ptr %rt, ptr {object_ptr}, ptr {index_ptr}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::IndexSet {
                object,
                index,
                value,
            } => {
                let object_ptr = self.value_ptr(*object);
                let index_ptr = self.value_ptr(*index);
                let value_ptr = self.value_ptr(*value);
                self.emit_status_invoke(
                    "@bsl_index_set",
                    &format!("ptr %rt, ptr {object_ptr}, ptr {index_ptr}, ptr {value_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::GlobalProperty { dest, name, .. } => {
                let dest_ptr = self.value_ptr(*dest);
                let symbol = self.strings.symbol(name);
                self.emit_status_invoke(
                    "@bsl_global_property",
                    &format!("ptr %rt, ptr @{symbol}, i32 {}, ptr {dest_ptr}", name.len()),
                    unwind,
                    true,
                );
            }
            AirInstr::New {
                dest,
                type_ref,
                args,
            } => {
                let type_name = match type_ref {
                    AirNewType::Resolved { name, .. } | AirNewType::Unresolved { name } => name,
                    AirNewType::Dynamic(_) => {
                        return Err(LlvmError::Unsupported(format!(
                            "unsupported AIR instruction New(Dynamic) in module '{}' function '{}'",
                            self.module.name, self.function.name
                        )));
                    }
                };
                let buffer = if args.is_empty() {
                    None
                } else {
                    Some(self.consume_arg_buffer())
                };
                let args_ptr = self.call_args_ptr(buffer.as_deref(), args);
                let symbol = self.strings.symbol(type_name);
                let dest_ptr = self.value_ptr(*dest);
                self.emit_status_invoke(
                    "@bsl_new",
                    &format!(
                        "ptr %rt, ptr @{symbol}, i32 {}, {args_ptr}, i32 {}, ptr {dest_ptr}",
                        type_name.len(),
                        args.len()
                    ),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
            AirInstr::IteratorCreate { dest, collection } => {
                let dest_ptr = self.value_ptr(*dest);
                let collection_ptr = self.value_ptr(*collection);
                self.emit_status_invoke(
                    "@bsl_iterator_create",
                    &format!("ptr %rt, ptr {collection_ptr}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::IteratorNext {
                value_dest,
                done_dest,
                iterator,
            } => {
                let value_dest_ptr = self.value_ptr(*value_dest);
                let done_dest_ptr = self.value_ptr(*done_dest);
                let iterator_ptr = self.value_ptr(*iterator);
                self.emit_status_invoke(
                    "@bsl_iterator_next",
                    &format!(
                        "ptr %rt, ptr {iterator_ptr}, ptr {value_dest_ptr}, ptr {done_dest_ptr}"
                    ),
                    unwind,
                    true,
                );
            }
            AirInstr::IteratorClose { iterator } => {
                let iterator_ptr = self.value_ptr(*iterator);
                self.emit_status_invoke(
                    "@bsl_iterator_close",
                    &format!("ptr %rt, ptr {iterator_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::ImportedVar {
                dest,
                module,
                export,
                name,
            } => {
                let global_index = self.index.resolve_imported_global(
                    self.program,
                    self.modules,
                    *module,
                    *export,
                    name,
                )?;
                self.emit_ensure_module(*module, unwind);
                let dest_ptr = self.value_ptr(*dest);
                self.emit_status_invoke(
                    "@bsl_global_get",
                    &format!("ptr %rt, i32 {module}, i32 {global_index}, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::Call { dest, target, args } => {
                self.emit_call(*dest, target, args, unwind)?;
            }
            AirInstr::CatchException { dest } => {
                let dest_ptr = self.value_ptr(*dest);
                self.emit_status_invoke(
                    "@bsl_catch_exception",
                    &format!("ptr %rt, ptr {dest_ptr}"),
                    unwind,
                    true,
                );
            }
            AirInstr::EndTry => {
                self.emit_line("call void @bsl_end_try(ptr %rt)");
            }
            AirInstr::EvalNameGet { .. }
            | AirInstr::EvalNameSet { .. }
            | AirInstr::EvalNameRef { .. }
            | AirInstr::EvalNameDeclare { .. } => {
                return Err(LlvmError::Unsupported(format!(
                    "unsupported AIR instruction {} in module '{}' function '{}'",
                    instr_name(&op.instr),
                    self.module.name,
                    self.function.name
                )));
            }
            other => {
                return Err(LlvmError::Unsupported(format!(
                    "unsupported AIR instruction {} in module '{}' function '{}'",
                    instr_name(other),
                    self.module.name,
                    self.function.name
                )));
            }
        }
        Ok(())
    }

    fn emit_const_decode(
        &mut self,
        helper: &str,
        raw: &str,
        dest_ptr: &str,
        unwind: Option<BlockId>,
    ) {
        let symbol = self.strings.symbol(raw);
        self.emit_status_invoke(
            &format!("@{helper}"),
            &format!("ptr %rt, ptr @{symbol}, i32 {}, ptr {dest_ptr}", raw.len()),
            unwind,
            false,
        );
    }

    fn emit_ensure_module(&mut self, target_module: ModuleId, unwind: Option<BlockId>) {
        self.emit_status_invoke(
            "@bsl_ensure_module",
            &format!("ptr %rt, i32 {target_module}"),
            unwind,
            true,
        );
        self.emit_safepoint();
    }

    fn consume_arg_buffer(&mut self) -> String {
        "bsl.args".to_string()
    }

    /// Emits an inline fast path for reading a local slot: if the slot does
    /// not contain a `Ref` alias the value is copied directly, otherwise the
    /// `bsl_local_get` helper dereferences it.
    fn emit_local_get(&mut self, index: u32, dest_ptr: &str, unwind: Option<BlockId>) {
        let source_ptr = self.slot_ptr(index as usize);
        let loaded = self.temp("slotv");
        self.emit_line(&format!(
            "{loaded} = load %bsl.Value, ptr {source_ptr}, align 8"
        ));
        let tag = self.temp("tag");
        self.emit_line(&format!("{tag} = extractvalue %bsl.Value {loaded}, 0"));
        let is_ref = self.temp("isref");
        self.emit_line(&format!("{is_ref} = icmp eq i8 {tag}, 9"));
        let fast = self.next_label("loc.get.fast");
        let slow = self.next_label("loc.get.slow");
        let join = self.next_label("loc.get.join");
        self.emit_line(&format!("br i1 {is_ref}, label %{slow}, label %{fast}"));
        self.label(&fast);
        self.emit_line(&format!(
            "store %bsl.Value {loaded}, ptr {dest_ptr}, align 8"
        ));
        self.emit_line(&format!("br label %{join}"));
        self.label(&slow);
        self.emit_status_invoke(
            "@bsl_local_get",
            &format!("ptr %rt, ptr %slots, i32 {index}, ptr {dest_ptr}"),
            unwind,
            false,
        );
        self.emit_line(&format!("br label %{join}"));
        self.label(&join);
    }

    /// Emits an inline fast path for writing a local slot: direct store for
    /// plain values, `bsl_local_set` only for alias (`Ref`) slots.
    fn emit_local_set(&mut self, index: u32, value_ptr: &str, unwind: Option<BlockId>) {
        let slot_ptr = self.slot_ptr(index as usize);
        let value = self.temp("setv");
        self.emit_line(&format!(
            "{value} = load %bsl.Value, ptr {value_ptr}, align 8"
        ));
        let existing = self.temp("oldv");
        self.emit_line(&format!(
            "{existing} = load %bsl.Value, ptr {slot_ptr}, align 8"
        ));
        let tag = self.temp("tag");
        self.emit_line(&format!("{tag} = extractvalue %bsl.Value {existing}, 0"));
        let is_ref = self.temp("isref");
        self.emit_line(&format!("{is_ref} = icmp eq i8 {tag}, 9"));
        let fast = self.next_label("loc.set.fast");
        let slow = self.next_label("loc.set.slow");
        let join = self.next_label("loc.set.join");
        self.emit_line(&format!("br i1 {is_ref}, label %{slow}, label %{fast}"));
        self.label(&fast);
        self.emit_line(&format!(
            "store %bsl.Value {value}, ptr {slot_ptr}, align 8"
        ));
        self.emit_line(&format!("br label %{join}"));
        self.label(&slow);
        self.emit_status_invoke(
            "@bsl_local_set",
            &format!("ptr %rt, ptr %slots, i32 {index}, ptr {value_ptr}"),
            unwind,
            false,
        );
        self.emit_line(&format!("br label %{join}"));
        self.label(&join);
    }

    /// Converts a value to a `Bool` with an inline fast path for `Bool`/`Int`.
    fn emit_to_bool_fast(&mut self, value_ptr: &str, dest_ptr: &str, unwind: Option<BlockId>) {
        let value = self.temp("tobv");
        self.emit_line(&format!(
            "{value} = load %bsl.Value, ptr {value_ptr}, align 8"
        ));
        let tag = self.temp("tag");
        self.emit_line(&format!("{tag} = extractvalue %bsl.Value {value}, 0"));
        let is_bool = self.temp("isbool");
        self.emit_line(&format!("{is_bool} = icmp eq i8 {tag}, 2"));
        let is_int = self.temp("isint");
        self.emit_line(&format!("{is_int} = icmp eq i8 {tag}, 3"));
        let simple = self.temp("simple");
        self.emit_line(&format!("{simple} = or i1 {is_bool}, {is_int}"));
        let fast = self.next_label("tob.fast");
        let slow = self.next_label("tob.slow");
        let join = self.next_label("tob.join");
        self.emit_line(&format!("br i1 {simple}, label %{fast}, label %{slow}"));
        self.label(&fast);
        let payload = self.temp("payload");
        self.emit_line(&format!("{payload} = extractvalue %bsl.Value {value}, 2"));
        let nonzero = self.temp("nz");
        self.emit_line(&format!("{nonzero} = icmp ne i64 {payload}, 0"));
        let flag64 = self.temp("flag64");
        self.emit_line(&format!("{flag64} = zext i1 {nonzero} to i64"));
        let bool_value = self.temp("boolval");
        self.emit_line(&format!(
            "{bool_value} = insertvalue %bsl.Value {{ i8 2, [7 x i8] zeroinitializer, i64 0 }}, i64 {flag64}, 2"
        ));
        self.emit_line(&format!(
            "store %bsl.Value {bool_value}, ptr {dest_ptr}, align 8"
        ));
        self.emit_line(&format!("br label %{join}"));
        self.label(&slow);
        let status = self.temp("st");
        self.emit_line(&format!(
            "{status} = call i32 @bsl_to_bool(ptr %rt, ptr {value_ptr}, ptr %bsl.flag)"
        ));
        self.status_switch(&status, unwind);
        let flag = self.temp("flag");
        self.emit_line(&format!("{flag} = load i32, ptr %bsl.flag, align 4"));
        let flag64 = self.temp("flag64");
        self.emit_line(&format!("{flag64} = zext i32 {flag} to i64"));
        let bool_value = self.temp("boolval");
        self.emit_line(&format!(
            "{bool_value} = insertvalue %bsl.Value {{ i8 2, [7 x i8] zeroinitializer, i64 0 }}, i64 {flag64}, 2"
        ));
        self.emit_line(&format!(
            "store %bsl.Value {bool_value}, ptr {dest_ptr}, align 8"
        ));
        self.emit_line(&format!("br label %{join}"));
        self.label(&join);
    }

    /// Emits an inline `Int` fast path for arithmetic/comparison ops, falling
    /// back to `bsl_binary` for other value types or overflow.
    fn emit_binary_fast(
        &mut self,
        op: BinaryOp,
        left_ptr: &str,
        right_ptr: &str,
        dest_ptr: &str,
        unwind: Option<BlockId>,
    ) {
        let left_value = self.temp("binl");
        self.emit_line(&format!(
            "{left_value} = load %bsl.Value, ptr {left_ptr}, align 8"
        ));
        let right_value = self.temp("binr");
        self.emit_line(&format!(
            "{right_value} = load %bsl.Value, ptr {right_ptr}, align 8"
        ));
        let left_tag = self.temp("ltag");
        self.emit_line(&format!(
            "{left_tag} = extractvalue %bsl.Value {left_value}, 0"
        ));
        let right_tag = self.temp("rtag");
        self.emit_line(&format!(
            "{right_tag} = extractvalue %bsl.Value {right_value}, 0"
        ));
        let left_int = self.temp("lint");
        self.emit_line(&format!("{left_int} = icmp eq i8 {left_tag}, 3"));
        let right_int = self.temp("rint");
        self.emit_line(&format!("{right_int} = icmp eq i8 {right_tag}, 3"));
        let both_int = self.temp("bothint");
        self.emit_line(&format!("{both_int} = and i1 {left_int}, {right_int}"));
        let fast = self.next_label("bin.fast");
        let slow = self.next_label("bin.slow");
        let join = self.next_label("bin.join");
        self.emit_line(&format!("br i1 {both_int}, label %{fast}, label %{slow}"));
        self.label(&fast);
        let left = self.temp("l");
        self.emit_line(&format!("{left} = extractvalue %bsl.Value {left_value}, 2"));
        let right = self.temp("r");
        self.emit_line(&format!(
            "{right} = extractvalue %bsl.Value {right_value}, 2"
        ));
        let fast_result = match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                let intrinsic = match op {
                    BinaryOp::Add => "llvm.sadd.with.overflow.i64",
                    BinaryOp::Sub => "llvm.ssub.with.overflow.i64",
                    _ => "llvm.smul.with.overflow.i64",
                };
                let pair = self.temp("ovf");
                self.emit_line(&format!(
                    "{pair} = call {{ i64, i1 }} @{intrinsic}(i64 {left}, i64 {right})"
                ));
                let result = self.temp("sum");
                self.emit_line(&format!("{result} = extractvalue {{ i64, i1 }} {pair}, 0"));
                let overflow = self.temp("ov");
                self.emit_line(&format!(
                    "{overflow} = extractvalue {{ i64, i1 }} {pair}, 1"
                ));
                let ok = self.next_label("bin.ok");
                self.emit_line(&format!("br i1 {overflow}, label %{slow}, label %{ok}"));
                self.label(&ok);
                Some((result, 3u8))
            }
            BinaryOp::Div | BinaryOp::Mod => {
                let zero = self.temp("zero");
                self.emit_line(&format!("{zero} = icmp eq i64 {right}, 0"));
                let min = self.temp("min");
                self.emit_line(&format!("{min} = icmp eq i64 {left}, -9223372036854775808"));
                let neg_one = self.temp("negone");
                self.emit_line(&format!("{neg_one} = icmp eq i64 {right}, -1"));
                let overflow = self.temp("divov");
                self.emit_line(&format!("{overflow} = and i1 {min}, {neg_one}"));
                let bad = self.temp("divbad");
                self.emit_line(&format!("{bad} = or i1 {zero}, {overflow}"));
                let guard = self.next_label("bin.guard");
                self.emit_line(&format!("br i1 {bad}, label %{slow}, label %{guard}"));
                self.label(&guard);
                if op == BinaryOp::Div {
                    // BSL integer division yields an Int only for exact
                    // quotients; otherwise it falls back to Decimal division.
                    let remainder = self.temp("rem");
                    self.emit_line(&format!("{remainder} = srem i64 {left}, {right}"));
                    let inexact = self.temp("inexact");
                    self.emit_line(&format!("{inexact} = icmp ne i64 {remainder}, 0"));
                    let exact = self.next_label("bin.exact");
                    self.emit_line(&format!("br i1 {inexact}, label %{slow}, label %{exact}"));
                    self.label(&exact);
                    let result = self.temp("q");
                    self.emit_line(&format!("{result} = sdiv i64 {left}, {right}"));
                    Some((result, 3u8))
                } else {
                    let result = self.temp("rem");
                    self.emit_line(&format!("{result} = srem i64 {left}, {right}"));
                    Some((result, 3u8))
                }
            }
            BinaryOp::Eq
            | BinaryOp::NotEq
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge => {
                let predicate = match op {
                    BinaryOp::Eq => "eq",
                    BinaryOp::NotEq => "ne",
                    BinaryOp::Lt => "slt",
                    BinaryOp::Le => "sle",
                    BinaryOp::Gt => "sgt",
                    _ => "sge",
                };
                let cmp = self.temp("cmp");
                self.emit_line(&format!("{cmp} = icmp {predicate} i64 {left}, {right}"));
                let extended = self.temp("cmpext");
                self.emit_line(&format!("{extended} = zext i1 {cmp} to i64"));
                Some((extended, 2u8))
            }
            _ => None,
        };
        if let Some((payload, tag)) = fast_result {
            let result_value = self.temp("binres");
            self.emit_line(&format!(
                "{result_value} = insertvalue %bsl.Value {{ i8 {tag}, [7 x i8] zeroinitializer, i64 0 }}, i64 {payload}, 2"
            ));
            self.emit_line(&format!(
                "store %bsl.Value {result_value}, ptr {dest_ptr}, align 8"
            ));
            self.emit_line(&format!("br label %{join}"));
        }
        self.label(&slow);
        self.emit_status_invoke(
            "@bsl_binary",
            &format!(
                "ptr %rt, i32 {}, ptr {left_ptr}, ptr {right_ptr}, ptr {dest_ptr}",
                binary_code(op)
            ),
            unwind,
            false,
        );
        self.emit_line(&format!("br label %{join}"));
        self.label(&join);
    }

    fn copy_call_args(&mut self, buffer: &str, args: &[ValueId]) {
        for (index, arg) in args.iter().enumerate() {
            let source = self.value_ptr(*arg);
            let loaded = self.temp("argval");
            self.emit_line(&format!(
                "{loaded} = load %bsl.Value, ptr {source}, align 8"
            ));
            let target = self.temp("argp");
            self.emit_line(&format!(
                "{target} = getelementptr inbounds %bsl.Value, ptr %{buffer}, i64 {index}"
            ));
            self.emit_line(&format!("store %bsl.Value {loaded}, ptr {target}, align 8"));
        }
    }

    fn call_args_ptr(&mut self, buffer: Option<&str>, args: &[ValueId]) -> String {
        if let Some(buffer) = buffer {
            self.copy_call_args(buffer, args);
            format!("ptr %{buffer}")
        } else {
            "ptr null".to_string()
        }
    }

    fn call_out_ptr(&mut self, dest: Option<ValueId>, scratch_when_none: bool) -> String {
        match dest {
            Some(dest) => format!("ptr {}", self.value_ptr(dest)),
            None if scratch_when_none => "ptr %bsl.scratch".to_string(),
            None => "ptr null".to_string(),
        }
    }

    fn emit_call(
        &mut self,
        dest: Option<ValueId>,
        target: &AirCallTarget,
        args: &[ValueId],
        unwind: Option<BlockId>,
    ) -> Result<(), LlvmError> {
        let buffer = if args.is_empty() {
            None
        } else {
            Some(self.consume_arg_buffer())
        };
        match target {
            AirCallTarget::Method { symbol, name } => {
                let Some(target_func) = self.index.function_for_symbol(self.module_id, *symbol)
                else {
                    return Err(LlvmError::InvalidProgram(format!(
                        "function symbol {symbol} named '{}' was not found in module '{}'",
                        name, self.module.name
                    )));
                };
                let args_ptr = self.call_args_ptr(buffer.as_deref(), args);
                let out_ptr = self.call_out_ptr(dest, false);
                let callee = format!("@{}", function_symbol(self.module_id, target_func));
                self.emit_status_invoke(
                    &callee,
                    &format!("ptr %rt, {args_ptr}, i32 {}, {out_ptr}", args.len()),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
            AirCallTarget::Imported {
                module,
                export,
                name,
            } => {
                let target_func = self.index.resolve_imported_function(
                    self.program,
                    self.modules,
                    *module,
                    *export,
                    name,
                )?;
                self.emit_ensure_module(*module, unwind);
                let args_ptr = self.call_args_ptr(buffer.as_deref(), args);
                let out_ptr = self.call_out_ptr(dest, false);
                let callee = format!("@{}", function_symbol(*module, target_func));
                self.emit_status_invoke(
                    &callee,
                    &format!("ptr %rt, {args_ptr}, i32 {}, {out_ptr}", args.len()),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
            AirCallTarget::Global { id: _, name } => {
                let args_ptr = self.call_args_ptr(buffer.as_deref(), args);
                let symbol = self.strings.symbol(name);
                let out_ptr = self.call_out_ptr(dest, true);
                self.emit_status_invoke(
                    "@bsl_call_builtin",
                    &format!(
                        "ptr %rt, ptr @{symbol}, i32 {}, {args_ptr}, i32 {}, {out_ptr}",
                        name.len(),
                        args.len()
                    ),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
            AirCallTarget::Dynamic(callee) => {
                let callee_ptr = self.value_ptr(*callee);
                let args_ptr = self.call_args_ptr(buffer.as_deref(), args);
                let out_ptr = self.call_out_ptr(dest, true);
                self.emit_status_invoke(
                    "@bsl_call_dynamic",
                    &format!(
                        "ptr %rt, ptr {callee_ptr}, {args_ptr}, i32 {}, {out_ptr}",
                        args.len()
                    ),
                    unwind,
                    true,
                );
                self.emit_safepoint();
            }
            AirCallTarget::EvalName { name } => {
                return Err(LlvmError::Unsupported(format!(
                    "unsupported AIR instruction Call(EvalName '{name}') in module '{}' function '{}'",
                    self.module.name, self.function.name
                )));
            }
        }
        Ok(())
    }

    fn emit_terminator(&mut self, terminator: &AirTerminator, block_id: BlockId) {
        match terminator {
            AirTerminator::Jump(target) => {
                if *target <= block_id {
                    self.emit_safepoint();
                }
                self.emit_line(&format!("br label %air.b{target}"));
            }
            AirTerminator::Branch {
                condition,
                then_block,
                else_block,
            } => {
                if *then_block <= block_id || *else_block <= block_id {
                    self.emit_safepoint();
                }
                let condition_ptr = self.value_ptr(*condition);
                let value = self.temp("condv");
                self.emit_line(&format!(
                    "{value} = load %bsl.Value, ptr {condition_ptr}, align 8"
                ));
                let tag = self.temp("condtag");
                self.emit_line(&format!("{tag} = extractvalue %bsl.Value {value}, 0"));
                let is_bool = self.temp("isbool");
                self.emit_line(&format!("{is_bool} = icmp eq i8 {tag}, 2"));
                let is_int = self.temp("isint");
                self.emit_line(&format!("{is_int} = icmp eq i8 {tag}, 3"));
                let simple = self.temp("simple");
                self.emit_line(&format!("{simple} = or i1 {is_bool}, {is_int}"));
                let fast = self.next_label("cond.fast");
                let slow = self.next_label("cond.slow");
                self.emit_line(&format!("br i1 {simple}, label %{fast}, label %{slow}"));
                self.label(&fast);
                let payload = self.temp("condpayload");
                self.emit_line(&format!("{payload} = extractvalue %bsl.Value {value}, 2"));
                let fast_cond = self.temp("cond");
                self.emit_line(&format!("{fast_cond} = icmp ne i64 {payload}, 0"));
                self.emit_line(&format!(
                    "br i1 {fast_cond}, label %air.b{then_block}, label %air.b{else_block}"
                ));
                self.label(&slow);
                let status = self.temp("st");
                self.emit_line(&format!(
                    "{status} = call i32 @bsl_condition(ptr %rt, ptr {condition_ptr}, ptr %bsl.flag)"
                ));
                self.status_switch(&status, None);
                let flag = self.temp("flag");
                self.emit_line(&format!("{flag} = load i32, ptr %bsl.flag, align 4"));
                let condition_i1 = self.temp("cond");
                self.emit_line(&format!("{condition_i1} = icmp ne i32 {flag}, 0"));
                self.emit_line(&format!(
                    "br i1 {condition_i1}, label %air.b{then_block}, label %air.b{else_block}"
                ));
            }
            AirTerminator::Return { value } => {
                let retval = match value {
                    Some(value) => {
                        let ptr = self.value_ptr(*value);
                        let loaded = self.temp("retv");
                        self.emit_line(&format!("{loaded} = load %bsl.Value, ptr {ptr}, align 8"));
                        loaded
                    }
                    None => value_const(0, 0),
                };
                self.emit_line(&format!(
                    "store %bsl.Value {retval}, ptr %bsl.retval, align 8"
                ));
                self.emit_line("br label %bsl.exit.ok");
            }
            AirTerminator::Raise {
                value,
                unwind,
                span,
            } => {
                let status = self.temp("st");
                match value {
                    Some(value) => {
                        let ptr = self.value_ptr(*value);
                        let location = self
                            .module_source
                            .filter(|source| span.start <= source.len())
                            .map(|source| source.line_at(span.start));
                        if let Some((line, source_line)) = location {
                            let module_symbol = self.strings.symbol(&self.module.name);
                            let line_symbol = self.strings.symbol(&source_line);
                            self.emit_line(&format!(
                                "{status} = call i32 @bsl_raise_value_at(ptr %rt, ptr {ptr}, ptr @{module_symbol}, i32 {}, i32 {line}, ptr @{line_symbol}, i32 {})",
                                self.module.name.len(),
                                source_line.len()
                            ));
                        } else {
                            self.emit_line(&format!(
                                "{status} = call i32 @bsl_raise_value(ptr %rt, ptr {ptr})"
                            ));
                        }
                    }
                    None => {
                        self.emit_line(&format!("{status} = call i32 @bsl_raise_current(ptr %rt)"));
                    }
                }
                self.raise_switch(&status, *unwind);
            }
            AirTerminator::Unreachable => {
                let symbol = self.strings.symbol(UNREACHABLE_MESSAGE);
                let status = self.temp("st");
                self.emit_line(&format!(
                    "{status} = call i32 @bsl_fail_internal(ptr %rt, ptr @{symbol}, i32 {})",
                    UNREACHABLE_MESSAGE.len()
                ));
                self.emit_line("br label %bsl.exit.internal");
            }
        }
    }

    fn emit_exit_blocks(&mut self) {
        if self.plan.has_return {
            self.label("bsl.exit.ok");
            if self.plan.needs_frame {
                self.emit_safepoint();
            }
            let out_null = self.temp("outnull");
            self.emit_line(&format!("{out_null} = icmp eq ptr %out, null"));
            self.emit_line(&format!(
                "br i1 {out_null}, label %bsl.exit.ok.ret, label %bsl.exit.ok.write"
            ));
            self.label("bsl.exit.ok.write");
            let retval = self.temp("ret");
            self.emit_line(&format!(
                "{retval} = load %bsl.Value, ptr %bsl.retval, align 8"
            ));
            self.emit_line(&format!("store %bsl.Value {retval}, ptr %out, align 8"));
            self.emit_line("br label %bsl.exit.ok.ret");
            self.label("bsl.exit.ok.ret");
            if self.plan.needs_frame {
                self.emit_line("call void @bsl_frame_pop(ptr %rt)");
            }
            self.emit_line("ret i32 0");
        }
        self.label("bsl.exit.bsl");
        if self.plan.needs_frame {
            self.emit_safepoint();
            self.emit_line("call void @bsl_frame_pop(ptr %rt)");
        }
        self.emit_line("ret i32 1");
        self.label("bsl.exit.internal");
        if self.plan.needs_frame {
            self.emit_safepoint();
            self.emit_line("call void @bsl_frame_pop(ptr %rt)");
        }
        self.emit_line("ret i32 2");
    }
}

fn value_const(tag: u8, payload: u64) -> String {
    format!("{{ i8 {tag}, [7 x i8] zeroinitializer, i64 {payload} }}")
}

/// Returns the integer value for a plain BSL number literal that fits in
/// `i64`, matching `parse_number_literal` (which falls back to Decimal for
/// fractional/exponent forms and overflowing integers).
fn parse_int_literal(raw: &str) -> Option<i64> {
    let text = raw.trim();
    if text.contains('.') || text.contains('e') || text.contains('E') {
        return None;
    }
    text.parse::<i64>().ok()
}

fn unary_code(op: UnaryOp) -> u32 {
    match op {
        UnaryOp::Plus => AotUnaryOp::Plus as u32,
        UnaryOp::Minus => AotUnaryOp::Minus as u32,
        UnaryOp::Not => AotUnaryOp::Not as u32,
    }
}

fn binary_code(op: BinaryOp) -> u32 {
    match op {
        BinaryOp::Add => AotBinaryOp::Add as u32,
        BinaryOp::Sub => AotBinaryOp::Sub as u32,
        BinaryOp::Mul => AotBinaryOp::Mul as u32,
        BinaryOp::Div => AotBinaryOp::Div as u32,
        BinaryOp::Mod => AotBinaryOp::Mod as u32,
        BinaryOp::Eq => AotBinaryOp::Eq as u32,
        BinaryOp::NotEq => AotBinaryOp::NotEq as u32,
        BinaryOp::Lt => AotBinaryOp::Lt as u32,
        BinaryOp::Le => AotBinaryOp::Le as u32,
        BinaryOp::Gt => AotBinaryOp::Gt as u32,
        BinaryOp::Ge => AotBinaryOp::Ge as u32,
        BinaryOp::And => AotBinaryOp::And as u32,
        BinaryOp::Or => AotBinaryOp::Or as u32,
    }
}
