use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use bsl_ir::{
    AirConst, BytecodeCallTarget, BytecodeInstr, BytecodeModule, BytecodeNewType, FuncId, GlobalId,
    Pc, SlotRef,
};
use bsl_runtime::{
    decode_string_literal, decode_utf16, error_info, parse_date_literal, parse_number_literal,
    value_to_string, BinOp, CallableValue, DateLiteral, ErrorLocation, HeapObject, NumberLiteral,
    ObjId, Runtime, RuntimeError, UnOp, Value, ValueTag,
};
use bsl_semantics::{
    ContextRegistry, ExportId, ExportInfo, ExportKind, ExternalModule, ModuleId, SymbolId,
};
use bsl_syntax::{BinaryOp, UnaryOp};

use crate::dynamic::{compile_file_unit, compile_source_unit, CompiledUnit};
use crate::error::{TraceFrame, VmError};
use crate::program::{VmExportKind, VmModule, VmProgram};
use crate::snippet::{EvalBinding, SnippetCacheEntry, SnippetState};

/// Default bound on BSL call depth; shared with the AOT runtime for VM/AOT
/// parity (see `bsl-abi`). Rust recursion per BSL call overflows an 8 MB
/// stack in debug builds around depth 500-1000, so hosts run the VM on a
/// thread with a larger stack and the limit raises a catchable BSL exception.
pub use bsl_abi::DEFAULT_MAX_CALL_DEPTH;

fn max_call_depth_from_env() -> usize {
    match std::env::var("BSLCO_MAX_CALL_DEPTH") {
        Ok(value) => value
            .trim()
            .parse::<usize>()
            .map(|depth| depth.clamp(32, 1_048_576))
            .unwrap_or(DEFAULT_MAX_CALL_DEPTH),
        Err(_) => DEFAULT_MAX_CALL_DEPTH,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModuleState {
    Uninitialized,
    Initializing,
    Initialized,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum SlotStorage {
    Value(Value),
    Alias(ObjId),
}

pub(crate) struct Frame {
    pub(crate) module: ModuleId,
    pub(crate) func_id: FuncId,
    pub(crate) pc: Pc,
    pub(crate) regs: Vec<Value>,
    pub(crate) slots: Vec<SlotStorage>,
    pub(crate) this: Option<Value>,
    pub(crate) pending_exception: Option<Value>,
    pub(crate) caught_stack: Vec<Value>,
    pub(crate) snippet: Option<Box<SnippetState>>,
}

#[derive(Clone, Copy)]
struct ParamMeta {
    slot: usize,
    by_value: bool,
    optional: bool,
    default_thunk: Option<FuncId>,
}

struct FuncMeta {
    id: FuncId,
    register_count: usize,
    slot_count: usize,
    entry_pc: Pc,
    params: Vec<ParamMeta>,
}

fn build_func_meta(function: &bsl_ir::BytecodeFunction) -> FuncMeta {
    FuncMeta {
        id: function.id,
        register_count: function.register_count as usize,
        slot_count: function.slots.len(),
        entry_pc: function.entry_pc,
        params: function
            .params
            .iter()
            .map(|param| ParamMeta {
                slot: param.slot as usize,
                by_value: param.by_value,
                optional: param.optional,
                default_thunk: param.default_thunk,
            })
            .collect(),
    }
}

enum DynamicCall {
    BoundMethod { receiver: Value, name: String },
    Callable(CallableValue),
}

enum StepOutcome {
    Continue,
    Return(Value),
}

pub(crate) struct Throw {
    pub(crate) value: Value,
    pub(crate) trace: Vec<TraceFrame>,
}

pub(crate) enum StepError {
    Bsl(Throw),
    Internal(String),
}

struct InstrArgs {
    stack: [Value; 8],
    heap: Vec<Value>,
    len: usize,
}

impl InstrArgs {
    fn new(regs: &[Value], arg_regs: &[u32]) -> Self {
        let mut stack = [Value::undefined(); 8];
        let mut heap = Vec::new();
        if arg_regs.len() <= stack.len() {
            for (slot, reg) in stack.iter_mut().zip(arg_regs.iter()) {
                *slot = regs[*reg as usize];
            }
        } else {
            heap.reserve(arg_regs.len());
            for reg in arg_regs {
                heap.push(regs[*reg as usize]);
            }
        }
        Self {
            stack,
            heap,
            len: arg_regs.len(),
        }
    }

    fn as_slice(&self) -> &[Value] {
        if self.len <= self.stack.len() {
            &self.stack[..self.len]
        } else {
            &self.heap
        }
    }
}

pub struct Vm {
    program: VmProgram,
    pub(crate) runtime: Runtime,
    pub(crate) frames: Vec<Frame>,
    globals: Vec<Vec<SlotStorage>>,
    module_states: Vec<ModuleState>,
    registry: ContextRegistry,
    /// Canonical lowercase names of registered global functions indexed by
    /// `GlobalFunctionId`; avoids per-call `to_lowercase` allocations.
    global_lower_names: Vec<Option<Rc<str>>>,
    search_paths: Vec<PathBuf>,
    class_registry: HashMap<String, ModuleId>,
    default_instances: Vec<Option<Value>>,
    /// Values that must survive a safepoint while they only live in Rust
    /// locals (for example `call_export` arguments during module init).
    pub(crate) transient_roots: Vec<Value>,
    /// Lazily decoded function constants: module -> function -> constant -> value.
    /// Cached heap values are roots for GC.
    constant_cache: Vec<Vec<Vec<Option<Value>>>>,
    /// Lightweight per-function metadata used to set up calls without cloning
    /// the bytecode parameter descriptors.
    func_meta: Vec<Vec<FuncMeta>>,
    /// Recycled call frames to avoid reallocating register/slot vectors on
    /// every function call.
    pub(crate) frame_pool: Vec<Frame>,
    /// Shared immutable instruction references: cloning an `Rc` per step is
    /// O(1) instead of deep-cloning the whole `BytecodeInstr` (names, argument
    /// arrays and call targets) on every dispatched instruction.
    instr_cache: Vec<Vec<Vec<Rc<BytecodeInstr>>>>,
    start_script_path: Option<PathBuf>,
    /// Current BSL call depth; each `call_function_with_this` counts once.
    pub(crate) call_depth: usize,
    /// Maximum BSL call depth. Overrides: `BSLCO_MAX_CALL_DEPTH`.
    pub(crate) max_call_depth: usize,
    /// Compiled dynamic snippets keyed by `(kind, source)`.
    pub(crate) snippet_cache: HashMap<(bsl_frontend::SnippetKind, String), SnippetCacheEntry>,
    pub(crate) snippet_clock: u64,
    /// Snippet module slots that may be reused.
    pub(crate) snippet_free_slots: Vec<ModuleId>,
}

impl Vm {
    /// Creates a VM for a compiled program with the context registry required
    /// for dynamic compilation (`ПодключитьСценарий`, `ЗагрузитьСценарий*`,
    /// `Вычислить`) and global-name resolution.
    pub fn new(program: VmProgram, runtime: Runtime, registry: ContextRegistry) -> Vm {
        let global_lower_names = registry
            .global_functions()
            .iter()
            .map(|info| Some(Rc::<str>::from(info.name.to_lowercase())))
            .collect();
        let globals = program
            .modules
            .iter()
            .map(|module| {
                vec![SlotStorage::Value(Value::undefined()); module.bytecode.globals.len()]
            })
            .collect();
        let module_count = program.modules.len();
        let module_states = vec![ModuleState::Uninitialized; module_count];
        let default_instances = vec![None; module_count];
        let constant_cache = program
            .modules
            .iter()
            .map(|module| {
                module
                    .bytecode
                    .functions
                    .iter()
                    .map(|function| vec![None; function.constants.len()])
                    .collect()
            })
            .collect();
        let func_meta = program
            .modules
            .iter()
            .map(|module| {
                module
                    .bytecode
                    .functions
                    .iter()
                    .map(build_func_meta)
                    .collect()
            })
            .collect();
        let instr_cache = program
            .modules
            .iter()
            .map(|module| {
                module
                    .bytecode
                    .functions
                    .iter()
                    .map(|function| {
                        function
                            .ops
                            .iter()
                            .map(|op| Rc::new(op.instr.clone()))
                            .collect()
                    })
                    .collect()
            })
            .collect();
        let start_script_path = program.start_script_path.clone();
        let mut class_registry = HashMap::new();
        for (name, module) in &program.class_symbols {
            class_registry.insert(bsl_runtime::ops::lower_name(name).into_owned(), *module);
        }
        Vm {
            program,
            runtime,
            frames: Vec::new(),
            globals,
            module_states,
            registry,
            global_lower_names,
            search_paths: Vec::new(),
            class_registry,
            default_instances,
            transient_roots: Vec::new(),
            constant_cache,
            func_meta,
            frame_pool: Vec::new(),
            instr_cache,
            start_script_path,
            call_depth: 0,
            max_call_depth: max_call_depth_from_env(),
            snippet_cache: HashMap::new(),
            snippet_clock: 0,
            snippet_free_slots: Vec::new(),
        }
    }

    /// Overrides the start script path metadata returned by
    /// `СтартовыйСценарий()`. Passing `None` falls back to the current module
    /// path.
    pub fn set_start_script_path(&mut self, path: Option<PathBuf>) {
        self.start_script_path = path;
    }

    pub fn set_search_paths(&mut self, paths: Vec<PathBuf>) {
        self.search_paths = paths;
    }

    pub fn call_export(
        &mut self,
        module_name: &str,
        function_name: &str,
        args: Vec<Value>,
    ) -> Result<Value, VmError> {
        let module_id =
            self.program
                .module_by_name(module_name)
                .ok_or_else(|| VmError::UnknownModule {
                    module: module_name.to_string(),
                })?;
        let export = self
            .program
            .export_by_name(module_id, function_name)
            .cloned()
            .ok_or_else(|| VmError::UnknownExport {
                module: module_name.to_string(),
                export: function_name.to_string(),
            })?;
        if export.kind != VmExportKind::Method {
            return Err(VmError::UnknownExport {
                module: module_name.to_string(),
                export: function_name.to_string(),
            });
        }
        let func_id = export
            .target_symbol
            .and_then(|symbol| self.program.function_for_symbol(module_id, symbol))
            .ok_or_else(|| VmError::UnknownExport {
                module: module_name.to_string(),
                export: function_name.to_string(),
            })?;
        let root_start = self.transient_roots.len();
        self.transient_roots.extend_from_slice(&args);
        let result = match self.ensure_initialized() {
            Ok(()) => match self.default_instance(module_id) {
                Ok(default_this) => {
                    self.call_function_with_this(module_id, func_id, &args, Some(default_this))
                }
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        let result = match result {
            Ok(value) => Ok(value),
            Err(error) => Err(self.step_error_to_vm_error(error)),
        };
        self.transient_roots.truncate(root_start);
        result
    }

    /// Executes the module bodies of a compiled program without calling an
    /// exported method. Used for runtime snippets and other top-level scripts.
    pub fn run_module_body(&mut self) -> Result<Value, VmError> {
        match self.ensure_initialized() {
            Ok(()) => Ok(Value::undefined()),
            Err(error) => Err(self.step_error_to_vm_error(error)),
        }
    }

    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut Runtime {
        &mut self.runtime
    }

    pub fn export_exists(&self, module_name: &str, function_name: &str) -> bool {
        let Some(module_id) = self.program.module_by_name(module_name) else {
            return false;
        };
        self.program
            .export_by_name(module_id, function_name)
            .is_some()
    }

    pub fn program(&self) -> &VmProgram {
        &self.program
    }

    fn step_error_to_vm_error(&self, error: StepError) -> VmError {
        match error {
            StepError::Internal(message) => VmError::Internal(message),
            StepError::Bsl(Throw { value, trace }) => {
                let message = value_to_string(&self.runtime.heap, value)
                    .unwrap_or_else(|_| "Ошибка".to_string());
                VmError::BslException { message, trace }
            }
        }
    }

    pub(crate) fn runtime_step_error(&mut self, error: RuntimeError) -> StepError {
        let message = error.to_string();
        self.bsl_message_error(message)
    }

    pub(crate) fn bsl_message_error(&mut self, message: impl Into<String>) -> StepError {
        let message = message.into();
        let value = self.runtime.alloc_string(&message);
        StepError::Bsl(Throw {
            value,
            trace: Vec::new(),
        })
    }

    fn ensure_initialized(&mut self) -> Result<(), StepError> {
        for id in 0..self.program.modules.len() as ModuleId {
            self.ensure_module_ready(id)?;
        }
        Ok(())
    }

    fn ensure_module_ready(&mut self, module: ModuleId) -> Result<(), StepError> {
        match self.module_states.get(module as usize).copied() {
            Some(ModuleState::Initialized) => Ok(()),
            Some(ModuleState::Uninitialized) => self.init_module(module),
            Some(ModuleState::Initializing) => {
                let name = self.module_name(module);
                Err(self.bsl_message_error(format!("Циклическая инициализация модуля '{name}'")))
            }
            None => Err(self.bsl_message_error(format!("Неизвестный модуль: {module}"))),
        }
    }

    fn init_module(&mut self, module: ModuleId) -> Result<(), StepError> {
        match self.module_states.get(module as usize).copied() {
            Some(ModuleState::Initialized) => return Ok(()),
            Some(ModuleState::Initializing) => {
                let name = self.module_name(module);
                return Err(
                    self.bsl_message_error(format!("Циклическая инициализация модуля '{name}'"))
                );
            }
            Some(ModuleState::Uninitialized) => {}
            None => {
                return Err(self.bsl_message_error(format!("Неизвестный модуль: {module}")));
            }
        }
        self.module_states[module as usize] = ModuleState::Initializing;
        // OneScript runs class-only library module bodies per `Новый`
        // instance (see `instantiate_script`), never at module init time.
        if self.program.class_only_modules.contains(&module) {
            self.module_states[module as usize] = ModuleState::Initialized;
            return Ok(());
        }
        let entry = self.program.entry_function(module);
        // The module body runs as a method of the module object, so
        // `ЭтотОбъект` inside it refers to the module's default instance.
        let default_this = self.default_instance(module)?;
        match self.call_function_with_this(module, entry, &[], Some(default_this)) {
            Ok(_) => {
                self.module_states[module as usize] = ModuleState::Initialized;
                Ok(())
            }
            Err(error) => {
                // A failed init must not leave the module in `Initializing`:
                // later accesses would report a misleading "cycle" instead of
                // the real init failure (audit item 3.8). Reset so the next
                // access re-runs init and surfaces the actual error again.
                self.module_states[module as usize] = ModuleState::Uninitialized;
                Err(error)
            }
        }
    }

    pub(crate) fn call_function_with_this(
        &mut self,
        module: ModuleId,
        func_id: FuncId,
        args: &[Value],
        this: Option<Value>,
    ) -> Result<Value, StepError> {
        if self.call_depth >= self.max_call_depth {
            return Err(self.bsl_message_error(format!(
                "Превышена максимальная глубина вызовов ({})",
                self.max_call_depth
            )));
        }
        self.call_depth += 1;
        let result = self.call_function_with_this_inner(module, func_id, args, this);
        self.call_depth -= 1;
        result
    }

    fn call_function_with_this_inner(
        &mut self,
        module: ModuleId,
        func_id: FuncId,
        args: &[Value],
        this: Option<Value>,
    ) -> Result<Value, StepError> {
        let (register_count, slot_count, entry_pc, params_len) = {
            let Some(metas) = self.func_meta.get(module as usize) else {
                return Err(StepError::Internal(format!("Неизвестный модуль: {module}")));
            };
            let Some(meta) = metas.get(func_id as usize) else {
                let name = self
                    .program
                    .module(module)
                    .map(|module| module.name.clone())
                    .unwrap_or_default();
                return Err(StepError::Internal(format!(
                    "Неизвестная функция {func_id} в модуле '{name}'"
                )));
            };
            if meta.id != func_id {
                let name = self
                    .program
                    .module(module)
                    .map(|module| module.name.clone())
                    .unwrap_or_default();
                return Err(StepError::Internal(format!(
                    "Идентификатор функции {} не совпадает с {func_id} в модуле '{name}'",
                    meta.id
                )));
            }
            (
                meta.register_count,
                meta.slot_count,
                meta.entry_pc,
                meta.params.len(),
            )
        };

        if args.len() > params_len {
            return Err(self.bsl_message_error("Слишком много фактических параметров"));
        }
        let mut frame = self.frame_pool.pop().unwrap_or_else(|| Frame {
            module,
            func_id,
            pc: entry_pc,
            regs: Vec::new(),
            slots: Vec::new(),
            this: None,
            pending_exception: None,
            caught_stack: Vec::new(),
            snippet: None,
        });
        frame.module = module;
        frame.func_id = func_id;
        frame.pc = entry_pc;
        frame.this = this;
        frame.pending_exception = None;
        frame.caught_stack.clear();
        frame.snippet = None;
        frame.regs.clear();
        frame.regs.resize(register_count, Value::undefined());
        frame.slots.clear();
        frame
            .slots
            .resize(slot_count, SlotStorage::Value(Value::undefined()));
        let bind_result = (|| -> Result<(), StepError> {
            for index in 0..params_len {
                let param = self.func_meta[module as usize][func_id as usize].params[index];
                let slot_index = param.slot;
                if slot_index >= frame.slots.len() {
                    return Err(StepError::Internal(format!(
                        "Некорректный слот параметра {slot_index}"
                    )));
                }
                let supplied = match args.get(index).copied() {
                    Some(arg) if arg != Value::omitted() => Some(arg),
                    Some(_) if param.optional => None,
                    Some(_) => Some(Value::undefined()),
                    None => None,
                };
                match supplied {
                    Some(arg) => {
                        if arg.tag() == ValueTag::Ref {
                            if param.by_value {
                                let value = match self.runtime.ref_get(arg) {
                                    Ok(value) => value,
                                    Err(error) => return Err(self.runtime_step_error(error)),
                                };
                                frame.slots[slot_index] = SlotStorage::Value(value);
                            } else {
                                match arg.heap_obj() {
                                    Some(alias) => {
                                        frame.slots[slot_index] = SlotStorage::Alias(alias)
                                    }
                                    None => {
                                        return Err(StepError::Internal(
                                            "Некорректное значение ссылки".to_string(),
                                        ))
                                    }
                                }
                            }
                        } else {
                            frame.slots[slot_index] = SlotStorage::Value(arg);
                        }
                    }
                    None => {
                        if param.optional {
                            let value = match param.default_thunk {
                                Some(thunk_id) => self.eval_default_thunk(module, thunk_id)?,
                                None => Value::undefined(),
                            };
                            frame.slots[slot_index] = SlotStorage::Value(value);
                        } else {
                            return Err(
                                self.bsl_message_error("Недостаточно фактических параметров")
                            );
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = bind_result {
            frame.regs.clear();
            frame.slots.clear();
            self.frame_pool.push(frame);
            return Err(error);
        }

        self.frames.push(frame);
        self.run_frame_loop()
    }

    /// Executes the top frame until it returns or an error escapes it.
    /// Shared by regular functions and dynamic snippet `$eval` functions.
    pub(crate) fn run_frame_loop(&mut self) -> Result<Value, StepError> {
        loop {
            let frame_index = self.frames.len() - 1;
            self.maybe_safepoint();
            let (pc, frame_module, frame_func) = {
                let frame = &self.frames[frame_index];
                (frame.pc, frame.module, frame.func_id)
            };
            let instruction = match self.fetch_instr(frame_module, frame_func, pc) {
                Some(instruction) => instruction,
                None => {
                    self.recycle_top_frame();
                    return Err(StepError::Internal(format!(
                        "Инструкция по адресу {pc} вне диапазона функции {frame_func} модуля {frame_module}"
                    )));
                }
            };
            match self.execute_step(frame_index, pc, &instruction) {
                Ok(StepOutcome::Continue) => {}
                Ok(StepOutcome::Return(value)) => {
                    self.recycle_top_frame();
                    return Ok(value);
                }
                Err(StepError::Bsl(mut throw)) => {
                    // `ЗавершитьРаботу` terminates the script immediately:
                    // OneScript does not let BSL `Попытка` handlers intercept it.
                    let terminating = self.runtime.exit_code().is_some();
                    if !terminating {
                        if let Some(handler_pc) = self.handler_for(frame_module, frame_func, pc) {
                            let frame = &mut self.frames[frame_index];
                            frame.pc = handler_pc;
                            frame.pending_exception = Some(throw.value);
                            continue;
                        }
                    }
                    let module_name = self.module_name(frame_module);
                    let function_name = self.function_name(frame_module, frame_func);
                    self.recycle_top_frame();
                    throw.trace.push(TraceFrame {
                        module: module_name,
                        function: function_name,
                        pc,
                    });
                    return Err(StepError::Bsl(throw));
                }
                Err(StepError::Internal(message)) => {
                    self.recycle_top_frame();
                    return Err(StepError::Internal(message));
                }
            }
        }
    }

    fn recycle_top_frame(&mut self) {
        if let Some(mut frame) = self.frames.pop() {
            frame.regs.clear();
            frame.slots.clear();
            frame.caught_stack.clear();
            frame.this = None;
            frame.pending_exception = None;
            frame.snippet = None;
            self.frame_pool.push(frame);
        }
    }

    fn execute_load_const(
        &mut self,
        frame_index: usize,
        pc: Pc,
        dest: u32,
        const_index: u32,
    ) -> Result<StepOutcome, StepError> {
        let current_module = self.frames[frame_index].module;

        let func_id = self.frames[frame_index].func_id;
        let cached = self
            .constant_cache
            .get(current_module as usize)
            .and_then(|module| module.get(func_id as usize))
            .and_then(|function| function.get(const_index as usize))
            .copied()
            .flatten();
        let value = match cached {
            Some(value) => value,
            None => {
                let constant = {
                    let frame = &self.frames[frame_index];
                    self.program
                        .module(frame.module)
                        .and_then(|module| module.bytecode.functions.get(frame.func_id as usize))
                        .and_then(|function| function.constants.get(const_index as usize))
                        .cloned()
                };
                let Some(constant) = constant else {
                    return Err(StepError::Internal(format!(
                        "Константа {const_index} не найдена"
                    )));
                };
                let value = self.decode_const(&constant)?;
                if let Some(slot) = self
                    .constant_cache
                    .get_mut(current_module as usize)
                    .and_then(|module| module.get_mut(func_id as usize))
                    .and_then(|function| function.get_mut(const_index as usize))
                {
                    *slot = Some(value);
                }
                value
            }
        };
        self.frames[frame_index].regs[dest as usize] = value;
        self.advance(frame_index, pc);
        Ok(StepOutcome::Continue)
    }
    fn execute_call_instr(
        &mut self,
        frame_index: usize,
        pc: Pc,
        current_module: ModuleId,
        dest: Option<u32>,
        target: &BytecodeCallTarget,
        arg_regs: &[u32],
    ) -> Result<StepOutcome, StepError> {
        let instr_args = InstrArgs::new(&self.frames[frame_index].regs, arg_regs);
        let arg_values = instr_args.as_slice();
        match target {
            BytecodeCallTarget::Method { symbol, name } => {
                let Some(func_id) = self.program.function_for_symbol(current_module, *symbol)
                else {
                    return Err(self.bsl_message_error(format!("Функция не найдена: {name}")));
                };
                let inherited_this = self.frames[frame_index].this;
                let value = self.call_function_with_this(
                    current_module,
                    func_id,
                    arg_values,
                    inherited_this,
                )?;
                if let Some(dest) = dest {
                    self.frames[frame_index].regs[dest as usize] = value;
                }
            }
            BytecodeCallTarget::Global { id, name } => {
                let lower = self
                    .global_lower_names
                    .get(id.0 as usize)
                    .and_then(Clone::clone);
                let value = match lower {
                    Some(lower) => self.call_global_lower(frame_index, &lower, arg_values)?,
                    None => self.call_global(frame_index, name.as_ref(), arg_values)?,
                };
                if let Some(dest) = dest {
                    self.frames[frame_index].regs[dest as usize] = value;
                }
            }
            BytecodeCallTarget::Imported {
                module: target_module,
                export,
                name,
            } => {
                let target_module = *target_module;
                let export = *export;
                self.ensure_module_ready(target_module)?;
                let Some(func_id) = self.imported_function(target_module, export) else {
                    return Err(self.bsl_message_error(format!("Неизвестный экспорт: {name}")));
                };
                let target_this = self.default_instance(target_module)?;
                let value = self.call_function_with_this(
                    target_module,
                    func_id,
                    arg_values,
                    Some(target_this),
                )?;
                if let Some(dest) = dest {
                    self.frames[frame_index].regs[dest as usize] = value;
                }
            }
            BytecodeCallTarget::Dynamic(callee_reg) => {
                let callee = self.frames[frame_index].regs[*callee_reg as usize];
                let value = self.invoke_dynamic_callee(frame_index, callee, arg_values)?;
                if let Some(dest) = dest {
                    self.frames[frame_index].regs[dest as usize] = value;
                }
            }
            BytecodeCallTarget::EvalName { name } => {
                let value = self.eval_name_call(frame_index, name, arg_values)?;
                if let Some(dest) = dest {
                    self.frames[frame_index].regs[dest as usize] = value;
                }
            }
        }
        self.advance(frame_index, pc);
        Ok(StepOutcome::Continue)
    }
    fn execute_new_instr(
        &mut self,
        frame_index: usize,
        pc: Pc,
        dest: u32,
        type_ref: &BytecodeNewType,
        arg_regs: &[u32],
    ) -> Result<StepOutcome, StepError> {
        let instr_args = InstrArgs::new(&self.frames[frame_index].regs, arg_regs);
        let arg_values = instr_args.as_slice();
        let dynamic_name;
        let type_name: &str = match type_ref {
            BytecodeNewType::Resolved { id: _, name } => name.as_ref(),
            BytecodeNewType::Unresolved { name } => name.as_ref(),
            BytecodeNewType::Dynamic(reg) => {
                let type_value = self.frames[frame_index].regs[*reg as usize];
                dynamic_name = self.decode_type_name(type_value)?;
                &dynamic_name
            }
        };
        let unpacked_args;
        let call_args = if matches!(type_ref, BytecodeNewType::Dynamic(_)) && arg_values.len() == 1
        {
            let first = self.deref_arg(arg_values[0])?;
            let items = first.as_obj().and_then(|id| {
                self.runtime
                    .heap
                    .get(id)
                    .ok()
                    .and_then(|object| match object {
                        HeapObject::Array(items) | HeapObject::FixedArray(items) => {
                            Some(items.clone())
                        }
                        _ => None,
                    })
            });
            if let Some(items) = items {
                unpacked_args = items;
                unpacked_args.as_slice()
            } else {
                arg_values
            }
        } else {
            arg_values
        };
        let value = self.construct_new_object(type_name, call_args)?;
        self.frames[frame_index].regs[dest as usize] = value;
        self.advance(frame_index, pc);
        Ok(StepOutcome::Continue)
    }
    fn execute_slot_or_ref_instr(
        &mut self,
        frame_index: usize,
        pc: Pc,
        current_module: ModuleId,
        instruction: &BytecodeInstr,
    ) -> Result<StepOutcome, StepError> {
        match instruction {
            BytecodeInstr::LoadSlot { dest, slot } => {
                let result = match slot {
                    SlotRef::Local(index) => self.read_local_slot(frame_index, *index as usize),
                    SlotRef::Global(index) => self.read_global_slot_for_frame(
                        frame_index,
                        current_module,
                        *index as usize,
                    ),
                };
                let value = match result {
                    Ok(value) => value,
                    Err(error) => return Err(self.runtime_step_error(error)),
                };
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::StoreSlot { slot, src } => {
                let value = self.frames[frame_index].regs[*src as usize];
                let result = match slot {
                    SlotRef::Local(index) => {
                        self.write_local_slot(frame_index, *index as usize, value)
                    }
                    SlotRef::Global(index) => self.write_global_slot_for_frame(
                        frame_index,
                        current_module,
                        *index as usize,
                        value,
                    ),
                };
                if let Err(error) = result {
                    return Err(self.runtime_step_error(error));
                }
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::RefMakeSlot { dest, slot } => {
                let result = match slot {
                    SlotRef::Local(index) => self.ref_make_local_slot(frame_index, *index as usize),
                    SlotRef::Global(index) => self.ref_make_global_slot_for_frame(
                        frame_index,
                        current_module,
                        *index as usize,
                    ),
                };
                let value = match result {
                    Ok(value) => value,
                    Err(error) => return Err(self.runtime_step_error(error)),
                };
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::RefMakeMember { dest, object, name } => {
                let object_value = self.frames[frame_index].regs[*object as usize];
                if self.is_script_instance(object_value) {
                    let reference = self.script_instance_ref_member(object_value, name)?;
                    self.frames[frame_index].regs[*dest as usize] = reference;
                } else {
                    let id = self.runtime.make_ref_member(object_value, name);
                    self.frames[frame_index].regs[*dest as usize] = Value::ref_value(id);
                }
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::RefMakeIndex {
                dest,
                object,
                index,
            } => {
                let object_value = self.frames[frame_index].regs[*object as usize];
                let index_value = self.frames[frame_index].regs[*index as usize];
                let id = self.runtime.make_ref_index(object_value, index_value);
                self.frames[frame_index].regs[*dest as usize] = Value::ref_value(id);
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::RefGet { dest, reference } => {
                let reference_value = self.frames[frame_index].regs[*reference as usize];
                let value = match self.runtime.ref_get(reference_value) {
                    Ok(value) => value,
                    Err(error) => return Err(self.runtime_step_error(error)),
                };
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::RefSet { reference, value } => {
                let reference_value = self.frames[frame_index].regs[*reference as usize];
                let assigned = self.frames[frame_index].regs[*value as usize];
                if let Err(error) = self.runtime.ref_set(reference_value, assigned) {
                    return Err(self.runtime_step_error(error));
                }
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::EvalNameGet { dest, name } => {
                let value = self.read_eval_name(frame_index, name)?;
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::EvalNameSet { name, value } => {
                let assigned = self.frames[frame_index].regs[*value as usize];
                self.write_eval_name(frame_index, name, assigned)?;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::EvalNameRef { dest, name } => {
                let reference = self.ref_eval_name(frame_index, name)?;
                self.frames[frame_index].regs[*dest as usize] = reference;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::EvalNameDeclare { name } => {
                self.declare_eval_name(frame_index, name)?;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            _ => unreachable!("non slot/ref instruction"),
        }
    }

    fn execute_iterator_instr(
        &mut self,
        frame_index: usize,
        pc: Pc,
        instruction: &BytecodeInstr,
    ) -> Result<StepOutcome, StepError> {
        match instruction {
            BytecodeInstr::IteratorCreate { dest, collection } => {
                let collection_value = self.frames[frame_index].regs[*collection as usize];
                let value = if self.is_script_instance(collection_value) {
                    self.call_instance_method_by_name(
                        collection_value,
                        "ПолучитьИтератор",
                        &[],
                        false,
                    )?
                } else {
                    match self.runtime.alloc_iterator(collection_value) {
                        Ok(value) => value,
                        Err(error) => return Err(self.runtime_step_error(error)),
                    }
                };
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::IteratorNext {
                value_dest,
                done_dest,
                iterator,
            } => {
                let iterator_value = self.frames[frame_index].regs[*iterator as usize];
                let (value, done) = if self.is_script_instance(iterator_value) {
                    let has_next =
                        self.call_instance_method_by_name(iterator_value, "Следующий", &[], false)?;
                    let flag = match self.runtime.to_bool(has_next) {
                        Ok(flag) => flag,
                        Err(error) => return Err(self.runtime_step_error(error)),
                    };
                    if flag {
                        let value = self.call_instance_method_by_name(
                            iterator_value,
                            "ТекущийЭлемент",
                            &[],
                            false,
                        )?;
                        (value, false)
                    } else {
                        (Value::undefined(), true)
                    }
                } else {
                    match self.runtime.iterator_next(iterator_value) {
                        Ok(result) => result,
                        Err(error) => return Err(self.runtime_step_error(error)),
                    }
                };
                self.frames[frame_index].regs[*value_dest as usize] = value;
                self.frames[frame_index].regs[*done_dest as usize] = Value::bool(done);
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::IteratorClose { iterator } => {
                let iterator_value = self.frames[frame_index].regs[*iterator as usize];
                if !self.is_script_instance(iterator_value) {
                    if let Err(error) = self.runtime.iterator_close(iterator_value) {
                        return Err(self.runtime_step_error(error));
                    }
                }
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            _ => unreachable!("non iterator instruction"),
        }
    }

    fn execute_step(
        &mut self,
        frame_index: usize,
        pc: Pc,
        instruction: &BytecodeInstr,
    ) -> Result<StepOutcome, StepError> {
        match instruction {
            BytecodeInstr::LoadSlot { .. }
            | BytecodeInstr::StoreSlot { .. }
            | BytecodeInstr::RefMakeSlot { .. }
            | BytecodeInstr::RefMakeMember { .. }
            | BytecodeInstr::RefMakeIndex { .. }
            | BytecodeInstr::RefGet { .. }
            | BytecodeInstr::RefSet { .. }
            | BytecodeInstr::EvalNameGet { .. }
            | BytecodeInstr::EvalNameSet { .. }
            | BytecodeInstr::EvalNameRef { .. }
            | BytecodeInstr::EvalNameDeclare { .. } => {
                let current_module = self.frames[frame_index].module;
                return self.execute_slot_or_ref_instr(
                    frame_index,
                    pc,
                    current_module,
                    instruction,
                );
            }
            BytecodeInstr::IteratorCreate { .. }
            | BytecodeInstr::IteratorNext { .. }
            | BytecodeInstr::IteratorClose { .. } => {
                return self.execute_iterator_instr(frame_index, pc, instruction);
            }
            _ => {}
        }
        let current_module = self.frames[frame_index].module;
        match instruction {
            BytecodeInstr::LoadConst { dest, const_index } => {
                self.execute_load_const(frame_index, pc, *dest, *const_index)
            }
            BytecodeInstr::This { dest } => {
                let this = self.frames[frame_index].this.unwrap_or(Value::undefined());
                self.frames[frame_index].regs[*dest as usize] = this;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::ToBool { dest, value } => {
                let value = self.frames[frame_index].regs[*value as usize];
                let flag = match self.runtime.to_bool(value) {
                    Ok(flag) => flag,
                    Err(error) => return Err(self.runtime_step_error(error)),
                };
                self.frames[frame_index].regs[*dest as usize] = Value::bool(flag);
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::Unary { dest, op, operand } => {
                let operand_value = self.frames[frame_index].regs[*operand as usize];
                let result = match self.runtime.unary(runtime_unary_op(*op), operand_value) {
                    Ok(value) => value,
                    Err(error) => return Err(self.runtime_step_error(error)),
                };
                self.frames[frame_index].regs[*dest as usize] = result;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::Binary {
                dest,
                op,
                left,
                right,
            } => {
                let left_value = self.frames[frame_index].regs[*left as usize];
                let right_value = self.frames[frame_index].regs[*right as usize];
                let value = self.binary_values(*op, left_value, right_value)?;
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::MethodRef { dest, symbol, name } => {
                let value = self.runtime.alloc_callable(CallableValue::ModuleMethod {
                    module: current_module,
                    symbol: *symbol,
                    name: name.to_string(),
                });
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::GlobalFunctionRef { dest, id, name } => {
                let value = self.runtime.alloc_callable(CallableValue::Builtin {
                    id: id.0,
                    name: name.to_string(),
                });
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::GlobalProperty { dest, id: _, name } => {
                let value = match self.runtime.global_property(name) {
                    Ok(value) => value,
                    Err(RuntimeError::UnknownMember(_)) => {
                        return Err(self.bsl_message_error("Свойство не найдено"))
                    }
                    Err(error) => return Err(self.runtime_step_error(error)),
                };
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::ModuleRef {
                dest,
                module,
                name: _,
            } => {
                let value = self.runtime.alloc_module_ref(*module);
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::ImportedVar {
                dest,
                module: target_module,
                export,
                name,
            } => {
                let target_module = *target_module;
                let export = *export;
                self.ensure_module_ready(target_module)?;
                let export_info = self.program.export(target_module, export).cloned();
                let Some(export_info) = export_info else {
                    return Err(
                        self.runtime_step_error(RuntimeError::UnknownMember(name.to_string()))
                    );
                };
                if export_info.kind != VmExportKind::Var {
                    return Err(
                        self.runtime_step_error(RuntimeError::UnknownMember(name.to_string()))
                    );
                }
                let global_id = export_info
                    .target_symbol
                    .and_then(|symbol| self.global_for_symbol(target_module, symbol));
                let Some(global_id) = global_id else {
                    return Err(
                        self.runtime_step_error(RuntimeError::UnknownMember(name.to_string()))
                    );
                };
                let value = match self.read_global_storage(target_module, global_id as usize) {
                    Ok(value) => value,
                    Err(error) => return Err(self.runtime_step_error(error)),
                };
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::ImportedMethodRef {
                dest,
                module,
                export,
                name,
            } => {
                let value = self.runtime.alloc_callable(CallableValue::ExportMethod {
                    module: *module,
                    export: export.0,
                    name: name.to_string(),
                });
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::MemberGet { dest, object, name } => {
                let object_value = self.frames[frame_index].regs[*object as usize];
                let value = self.get_member_value(frame_index, object_value, name)?;
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::MemberSet {
                object,
                name,
                value,
            } => {
                let object_value = self.frames[frame_index].regs[*object as usize];
                let assigned = self.frames[frame_index].regs[*value as usize];
                if let Some(target_module) = self.module_ref_module(object_value) {
                    self.set_module_member(target_module, name, assigned)?;
                } else if self.is_script_instance(object_value) {
                    self.script_instance_member_set(object_value, name, assigned)?;
                } else if let Err(error) = self.runtime.member_set(object_value, name, assigned) {
                    return Err(self.runtime_step_error(error));
                }
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::IndexGet {
                dest,
                object,
                index,
            } => {
                let object_value = self.frames[frame_index].regs[*object as usize];
                let index_value = self.frames[frame_index].regs[*index as usize];
                let value = if self.is_script_instance(object_value)
                    && index_value.tag() == ValueTag::Str
                {
                    let key = self.decode_string_value(index_value, "Индекс")?;
                    self.get_member_value(frame_index, object_value, &key)?
                } else {
                    match self.runtime.index_get(object_value, index_value) {
                        Ok(value) => value,
                        Err(error) => return Err(self.runtime_step_error(error)),
                    }
                };
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::IndexSet {
                object,
                index,
                value,
            } => {
                let object_value = self.frames[frame_index].regs[*object as usize];
                let index_value = self.frames[frame_index].regs[*index as usize];
                let assigned = self.frames[frame_index].regs[*value as usize];
                if self.is_script_instance(object_value) && index_value.tag() == ValueTag::Str {
                    let key = self.decode_string_value(index_value, "Индекс")?;
                    self.script_instance_member_set(object_value, &key, assigned)?;
                } else if let Err(error) =
                    self.runtime.index_set(object_value, index_value, assigned)
                {
                    return Err(self.runtime_step_error(error));
                }
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::Call {
                dest,
                target,
                args: arg_regs,
            } => self.execute_call_instr(
                frame_index,
                pc,
                current_module,
                *dest,
                target,
                arg_regs.as_ref(),
            ),
            BytecodeInstr::New {
                dest,
                type_ref,
                args: arg_regs,
            } => self.execute_new_instr(frame_index, pc, *dest, type_ref, arg_regs.as_ref()),
            BytecodeInstr::Execute { code } => {
                let code_value = self.frames[frame_index].regs[*code as usize];
                let source = self.eval_source_text(code_value, "Выполнить")?;
                self.execute_code_text(frame_index, &source)?;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::AddHandler { event, handler } => {
                let event_value = self.frames[frame_index].regs[*event as usize];
                let handler_value = self.frames[frame_index].regs[*handler as usize];
                if let Err(error) =
                    bsl_runtime::events::add_handler(&mut self.runtime, event_value, handler_value)
                {
                    return Err(self.runtime_step_error(error));
                }
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::RemoveHandler { event, handler } => {
                let event_value = self.frames[frame_index].regs[*event as usize];
                let handler_value = self.frames[frame_index].regs[*handler as usize];
                if let Err(error) = bsl_runtime::events::remove_handler(
                    &mut self.runtime,
                    event_value,
                    handler_value,
                ) {
                    return Err(self.runtime_step_error(error));
                }
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::CatchException { dest } => {
                let value = {
                    let frame = &mut self.frames[frame_index];
                    let mut value = frame.pending_exception.take();
                    if value.is_none() {
                        value = frame.caught_stack.pop();
                    }
                    let value = value.unwrap_or(Value::undefined());
                    frame.caught_stack.push(value);
                    value
                };
                self.frames[frame_index].regs[*dest as usize] = value;
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::EndTry => {
                self.frames[frame_index].caught_stack.pop();
                self.advance(frame_index, pc);
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::Jump { target } => {
                self.frames[frame_index].pc = *target;
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::Branch {
                condition,
                then_pc,
                else_pc,
            } => {
                let value = self.frames[frame_index].regs[*condition as usize];
                let flag = match self.runtime.to_bool(value) {
                    Ok(flag) => flag,
                    Err(error) => return Err(self.runtime_step_error(error)),
                };
                self.frames[frame_index].pc = if flag { *then_pc } else { *else_pc };
                Ok(StepOutcome::Continue)
            }
            BytecodeInstr::Return { value } => {
                let result = match value {
                    Some(reg) => self.frames[frame_index].regs[*reg as usize],
                    None => Value::undefined(),
                };
                Ok(StepOutcome::Return(result))
            }
            BytecodeInstr::Raise { value } => {
                let thrown = match value {
                    Some(reg) => {
                        let raw = self.frames[frame_index].regs[*reg as usize];
                        let (module, func_id, is_snippet) = {
                            let frame = &self.frames[frame_index];
                            (frame.module, frame.func_id, frame.snippet.is_some())
                        };
                        let location = if is_snippet {
                            None
                        } else {
                            self.raise_location(module, func_id, pc)
                        };
                        match error_info::prepare_raise(&mut self.runtime, raw, location) {
                            Ok(value) => value,
                            Err(error) => return Err(self.runtime_step_error(error)),
                        }
                    }
                    None => {
                        let frame = &mut self.frames[frame_index];
                        let mut value = frame.pending_exception.take();
                        if value.is_none() {
                            // Rethrow the current caught exception without
                            // removing it: handler-exit cleanup (EndTry or the
                            // handler cleanup chain) pops the scope.
                            value = frame.caught_stack.last().copied();
                        }
                        value.unwrap_or(Value::undefined())
                    }
                };
                Err(StepError::Bsl(Throw {
                    value: thrown,
                    trace: Vec::new(),
                }))
            }
            BytecodeInstr::Unreachable => Err(StepError::Internal(
                "Достигнута недостижимая инструкция".to_string(),
            )),
            _ => unreachable!("instruction handled by group dispatch"),
        }
    }

    fn advance(&mut self, frame_index: usize, pc: Pc) {
        self.frames[frame_index].pc = pc + 1;
    }

    fn resolve_dynamic_call(&mut self, callee: Value) -> Result<DynamicCall, StepError> {
        let Some(object_id) = callee.as_obj() else {
            return Err(self.bsl_message_error("Значение не является функцией"));
        };
        let inspected = {
            let heap = &self.runtime.heap;
            heap.get(object_id).map(|heap_object| match heap_object {
                HeapObject::BoundMethod { receiver, name } => Some(DynamicCall::BoundMethod {
                    receiver: *receiver,
                    name: name.clone(),
                }),
                HeapObject::Callable(callable) => Some(DynamicCall::Callable(callable.clone())),
                _ => None,
            })
        };
        match inspected {
            Ok(Some(dynamic)) => Ok(dynamic),
            Ok(None) => Err(self.bsl_message_error("Значение не является функцией")),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    fn decode_type_name(&mut self, value: Value) -> Result<String, StepError> {
        if value.tag() != ValueTag::Str {
            return Err(self.bsl_message_error("Имя типа должно быть строкой"));
        }
        let Some(id) = value.heap_obj() else {
            return Err(self.bsl_message_error("Повреждённое строковое значение"));
        };
        let fetched: Result<Option<Vec<u16>>, RuntimeError> =
            self.runtime
                .heap
                .get(id)
                .map(|heap_object| match heap_object {
                    HeapObject::String(units) => Some(units.clone()),
                    _ => None,
                });
        match fetched {
            Ok(Some(units)) => Ok(decode_utf16(&units)),
            Ok(None) => Err(self.bsl_message_error("Повреждённое строковое значение")),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    fn decode_const(&mut self, constant: &AirConst) -> Result<Value, StepError> {
        match constant {
            AirConst::Undefined => Ok(Value::undefined()),
            AirConst::Null => Ok(Value::null()),
            AirConst::Bool(value) => Ok(Value::bool(*value)),
            AirConst::Number(raw) => self.decode_number_const(raw),
            AirConst::String(raw) => self.decode_string_const(raw),
            AirConst::Date(raw) => self.decode_date_const(raw),
            AirConst::Omitted => Ok(Value::omitted()),
        }
    }

    pub(crate) fn decode_number_const(&mut self, raw: &str) -> Result<Value, StepError> {
        match parse_number_literal(raw) {
            Ok(NumberLiteral::Int(value)) => Ok(Value::int(value)),
            Ok(NumberLiteral::Decimal(decimal)) => Ok(self.runtime.alloc_decimal(decimal)),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    pub(crate) fn decode_string_const(&mut self, raw: &str) -> Result<Value, StepError> {
        match decode_string_literal(raw) {
            Ok(text) => Ok(self.runtime.alloc_string(&text)),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    pub(crate) fn decode_date_const(&mut self, raw: &str) -> Result<Value, StepError> {
        match parse_date_literal(raw) {
            Ok(DateLiteral::Empty) => Ok(Value::empty_date()),
            Ok(DateLiteral::Date(seconds)) => Ok(Value::date(seconds)),
            Err(message) => Err(self.bsl_message_error(message)),
        }
    }

    fn module_name(&self, module: ModuleId) -> String {
        self.program
            .module(module)
            .map(|module| module.name.clone())
            .unwrap_or_else(|| format!("module_{module}"))
    }

    fn function_name(&self, module: ModuleId, func_id: FuncId) -> String {
        self.program
            .module(module)
            .and_then(|module| module.bytecode.functions.get(func_id as usize))
            .map(|function| function.name.clone())
            .unwrap_or_else(|| format!("function_{func_id}"))
    }

    fn eval_default_thunk(
        &mut self,
        module: ModuleId,
        thunk_id: FuncId,
    ) -> Result<Value, StepError> {
        let (entry_pc, register_count, constants) = {
            let Some(vm_module) = self.program.module(module) else {
                return Err(StepError::Internal(format!("Неизвестный модуль: {module}")));
            };
            let Some(function) = vm_module.bytecode.functions.get(thunk_id as usize) else {
                return Err(StepError::Internal(format!(
                    "Неизвестная функция thunk {thunk_id} в модуле '{}'",
                    vm_module.name
                )));
            };
            if function.id != thunk_id {
                return Err(StepError::Internal(format!(
                    "Идентификатор функции thunk {} не совпадает с {thunk_id} в модуле '{}'",
                    function.id, vm_module.name
                )));
            }
            (
                function.entry_pc,
                function.register_count as usize,
                function.constants.clone(),
            )
        };
        let mut regs = vec![Value::undefined(); register_count];
        let mut pc = entry_pc;
        loop {
            let Some(instruction) = self.fetch_instr(module, thunk_id, pc) else {
                return Err(StepError::Internal(format!(
                    "Инструкция по адресу {pc} вне диапазона thunk {thunk_id} модуля {module}"
                )));
            };
            match instruction.as_ref() {
                BytecodeInstr::LoadConst { dest, const_index } => {
                    let cached = self
                        .constant_cache
                        .get(module as usize)
                        .and_then(|module| module.get(thunk_id as usize))
                        .and_then(|function| function.get(*const_index as usize))
                        .copied()
                        .flatten();
                    let value = match cached {
                        Some(value) => value,
                        None => {
                            let Some(constant) = constants.get(*const_index as usize) else {
                                return Err(StepError::Internal(format!(
                                    "Константа {const_index} не найдена в thunk {thunk_id}"
                                )));
                            };
                            let value = self.decode_const(constant)?;
                            if let Some(slot) = self
                                .constant_cache
                                .get_mut(module as usize)
                                .and_then(|module| module.get_mut(thunk_id as usize))
                                .and_then(|function| function.get_mut(*const_index as usize))
                            {
                                *slot = Some(value);
                            }
                            value
                        }
                    };
                    let Some(register) = regs.get_mut(*dest as usize) else {
                        return Err(StepError::Internal(format!(
                            "Регистр {dest} вне диапазона thunk {thunk_id}"
                        )));
                    };
                    *register = value;
                    pc += 1;
                }
                BytecodeInstr::Unary { dest, op, operand } => {
                    let Some(operand_value) = regs.get(*operand as usize).copied() else {
                        return Err(StepError::Internal(format!(
                            "Регистр {operand} вне диапазона thunk {thunk_id}"
                        )));
                    };
                    let value = match self.runtime.unary(runtime_unary_op(*op), operand_value) {
                        Ok(value) => value,
                        Err(error) => return Err(self.runtime_step_error(error)),
                    };
                    let Some(register) = regs.get_mut(*dest as usize) else {
                        return Err(StepError::Internal(format!(
                            "Регистр {dest} вне диапазона thunk {thunk_id}"
                        )));
                    };
                    *register = value;
                    pc += 1;
                }
                BytecodeInstr::Return { value } => {
                    return match value {
                        Some(reg) => regs.get(*reg as usize).copied().ok_or_else(|| {
                            StepError::Internal(format!(
                                "Регистр {reg} вне диапазона thunk {thunk_id}"
                            ))
                        }),
                        None => Ok(Value::undefined()),
                    };
                }
                _ => {
                    return Err(StepError::Internal(format!(
                        "Неподдерживаемая инструкция в thunk значения по умолчанию {thunk_id}"
                    )));
                }
            }
        }
    }

    pub(crate) fn ref_make_local_slot(
        &mut self,
        frame_index: usize,
        slot: usize,
    ) -> Result<Value, RuntimeError> {
        let storage = self
            .frames
            .get(frame_index)
            .and_then(|frame| frame.slots.get(slot))
            .copied()
            .ok_or_else(|| {
                RuntimeError::InvalidOperand(format!("Локальный слот {slot} не найден"))
            })?;
        match storage {
            SlotStorage::Value(value) => {
                let id = self.runtime.make_ref_cell(value);
                self.frames[frame_index].slots[slot] = SlotStorage::Alias(id);
                Ok(Value::ref_value(id))
            }
            SlotStorage::Alias(id) => Ok(Value::ref_value(id)),
        }
    }

    fn ref_make_global_storage(
        &mut self,
        module: ModuleId,
        slot: usize,
    ) -> Result<Value, RuntimeError> {
        let storage = self
            .globals
            .get(module as usize)
            .and_then(|globals| globals.get(slot))
            .copied()
            .ok_or_else(|| {
                RuntimeError::InvalidOperand(format!("Глобальный слот {slot} не найден"))
            })?;
        match storage {
            SlotStorage::Value(value) => {
                let id = self.runtime.make_ref_cell(value);
                self.globals[module as usize][slot] = SlotStorage::Alias(id);
                Ok(Value::ref_value(id))
            }
            SlotStorage::Alias(id) => Ok(Value::ref_value(id)),
        }
    }

    fn script_fields_id(&self, frame_index: usize, module: ModuleId) -> Option<ObjId> {
        let frame = self.frames.get(frame_index)?;
        let this = frame.this?;
        if this.tag() != ValueTag::Obj {
            return None;
        }
        let id = this.as_obj()?;
        match self.runtime.heap.get(id).ok()? {
            HeapObject::ScriptInstance {
                module: instance_module,
                fields: Some(_),
                ..
            } if *instance_module == module => Some(id),
            _ => None,
        }
    }

    pub(crate) fn ref_make_global_slot_for_frame(
        &mut self,
        frame_index: usize,
        module: ModuleId,
        slot: usize,
    ) -> Result<Value, RuntimeError> {
        if let Some(id) = self.script_fields_id(frame_index, module) {
            let existing = match self.runtime.heap.get(id)? {
                HeapObject::ScriptInstance {
                    fields: Some(fields),
                    ..
                } => fields.get(slot).copied().ok_or_else(|| {
                    RuntimeError::InvalidOperand(format!("Поле экземпляра {slot} не найдено"))
                })?,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался экземпляр сценария".to_string(),
                    ))
                }
            };
            if existing.tag() == ValueTag::Ref {
                return Ok(existing);
            }
            let ref_id = self.runtime.make_ref_cell(existing);
            let ref_value = Value::ref_value(ref_id);
            match self.runtime.heap.get_mut(id)? {
                HeapObject::ScriptInstance {
                    fields: Some(fields),
                    ..
                } => {
                    if slot >= fields.len() {
                        return Err(RuntimeError::InvalidOperand(format!(
                            "Поле экземпляра {slot} не найдено"
                        )));
                    }
                    fields[slot] = ref_value;
                    Ok(ref_value)
                }
                _ => Err(RuntimeError::InvalidOperand(
                    "Ожидался экземпляр сценария".to_string(),
                )),
            }
        } else {
            self.ref_make_global_storage(module, slot)
        }
    }

    fn handler_for(&self, module: ModuleId, func_id: FuncId, pc: Pc) -> Option<Pc> {
        let function = self
            .program
            .module(module)?
            .bytecode
            .functions
            .get(func_id as usize)?;
        function
            .handlers
            .iter()
            .find(|handler| handler.start_pc <= pc && pc < handler.end_pc)
            .map(|handler| handler.handler_pc)
    }

    fn fetch_instr(&self, module: ModuleId, func_id: FuncId, pc: Pc) -> Option<Rc<BytecodeInstr>> {
        self.instr_cache
            .get(module as usize)?
            .get(func_id as usize)?
            .get(pc as usize)
            .cloned()
    }

    fn imported_function(&self, module: ModuleId, export: ExportId) -> Option<FuncId> {
        let export = self.program.export(module, export)?;
        if export.kind != VmExportKind::Method {
            return None;
        }
        let symbol = export.target_symbol?;
        self.program.function_for_symbol(module, symbol)
    }

    fn global_for_symbol(&self, module: ModuleId, symbol: SymbolId) -> Option<GlobalId> {
        self.program
            .module(module)?
            .global_symbols
            .get(&symbol)
            .copied()
    }

    pub(crate) fn read_local_slot(
        &mut self,
        frame_index: usize,
        slot: usize,
    ) -> Result<Value, RuntimeError> {
        let storage = self
            .frames
            .get(frame_index)
            .and_then(|frame| frame.slots.get(slot))
            .copied()
            .ok_or_else(|| {
                RuntimeError::InvalidOperand(format!("Локальный слот {slot} не найден"))
            })?;
        match storage {
            SlotStorage::Value(value) => Ok(value),
            SlotStorage::Alias(id) => self.runtime.ref_get(Value::ref_value(id)),
        }
    }

    pub(crate) fn write_local_slot(
        &mut self,
        frame_index: usize,
        slot: usize,
        value: Value,
    ) -> Result<(), RuntimeError> {
        let storage = self
            .frames
            .get(frame_index)
            .and_then(|frame| frame.slots.get(slot))
            .copied()
            .ok_or_else(|| {
                RuntimeError::InvalidOperand(format!("Локальный слот {slot} не найден"))
            })?;
        match storage {
            SlotStorage::Value(_) => {
                self.frames[frame_index].slots[slot] = SlotStorage::Value(value);
                Ok(())
            }
            SlotStorage::Alias(id) => self.runtime.ref_set(Value::ref_value(id), value),
        }
    }

    fn read_global_storage(
        &mut self,
        module: ModuleId,
        slot: usize,
    ) -> Result<Value, RuntimeError> {
        let storage = self
            .globals
            .get(module as usize)
            .and_then(|globals| globals.get(slot))
            .copied()
            .ok_or_else(|| {
                RuntimeError::InvalidOperand(format!("Глобальный слот {slot} не найден"))
            })?;
        match storage {
            SlotStorage::Value(value) => Ok(value),
            SlotStorage::Alias(id) => self.runtime.ref_get(Value::ref_value(id)),
        }
    }

    pub(crate) fn read_global_slot_for_frame(
        &mut self,
        frame_index: usize,
        module: ModuleId,
        slot: usize,
    ) -> Result<Value, RuntimeError> {
        if let Some(id) = self.script_fields_id(frame_index, module) {
            let value = match self.runtime.heap.get(id)? {
                HeapObject::ScriptInstance {
                    fields: Some(fields),
                    ..
                } => fields.get(slot).copied().ok_or_else(|| {
                    RuntimeError::InvalidOperand(format!("Поле экземпляра {slot} не найдено"))
                })?,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался экземпляр сценария".to_string(),
                    ))
                }
            };
            if value.tag() == ValueTag::Ref {
                self.runtime.ref_get(value)
            } else {
                Ok(value)
            }
        } else {
            self.read_global_storage(module, slot)
        }
    }

    fn write_global_storage(
        &mut self,
        module: ModuleId,
        slot: usize,
        value: Value,
    ) -> Result<(), RuntimeError> {
        let storage = self
            .globals
            .get(module as usize)
            .and_then(|globals| globals.get(slot))
            .copied()
            .ok_or_else(|| {
                RuntimeError::InvalidOperand(format!("Глобальный слот {slot} не найден"))
            })?;
        match storage {
            SlotStorage::Value(_) => {
                self.globals[module as usize][slot] = SlotStorage::Value(value);
                Ok(())
            }
            SlotStorage::Alias(id) => self.runtime.ref_set(Value::ref_value(id), value),
        }
    }

    pub(crate) fn write_global_slot_for_frame(
        &mut self,
        frame_index: usize,
        module: ModuleId,
        slot: usize,
        value: Value,
    ) -> Result<(), RuntimeError> {
        if let Some(id) = self.script_fields_id(frame_index, module) {
            let existing = match self.runtime.heap.get(id)? {
                HeapObject::ScriptInstance {
                    fields: Some(fields),
                    ..
                } => fields.get(slot).copied().ok_or_else(|| {
                    RuntimeError::InvalidOperand(format!("Поле экземпляра {slot} не найдено"))
                })?,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался экземпляр сценария".to_string(),
                    ))
                }
            };
            if existing.tag() == ValueTag::Ref {
                return self.runtime.ref_set(existing, value);
            }
            match self.runtime.heap.get_mut(id)? {
                HeapObject::ScriptInstance {
                    fields: Some(fields),
                    ..
                } => {
                    if slot >= fields.len() {
                        return Err(RuntimeError::InvalidOperand(format!(
                            "Поле экземпляра {slot} не найдено"
                        )));
                    }
                    fields[slot] = value;
                    Ok(())
                }
                _ => Err(RuntimeError::InvalidOperand(
                    "Ожидался экземпляр сценария".to_string(),
                )),
            }
        } else {
            self.write_global_storage(module, slot, value)
        }
    }

    fn maybe_safepoint(&mut self) {
        if self.runtime.heap.should_collect() {
            let roots = self.collect_roots();
            self.runtime.heap.collect(&roots);
        }
    }

    fn default_instance(&mut self, module: ModuleId) -> Result<Value, StepError> {
        if let Some(Some(value)) = self.default_instances.get(module as usize).copied() {
            return Ok(value);
        }
        if module as usize >= self.program.modules.len() {
            return Err(StepError::Internal(format!("Неизвестный модуль: {module}")));
        }
        let name = self.module_name(module);
        let value = self.runtime.alloc_script_instance(module, &name, None);
        self.default_instances[module as usize] = Some(value);
        Ok(value)
    }

    pub(crate) fn is_script_instance(&self, value: Value) -> bool {
        if value.tag() != ValueTag::Obj {
            return false;
        }
        let Some(id) = value.as_obj() else {
            return false;
        };
        matches!(
            self.runtime.heap.get(id),
            Ok(HeapObject::ScriptInstance { .. })
        )
    }

    pub(crate) fn script_instance_parts(&self, value: Value) -> Option<(ObjId, ModuleId, String)> {
        if value.tag() != ValueTag::Obj {
            return None;
        }
        let id = value.as_obj()?;
        match self.runtime.heap.get(id).ok()? {
            HeapObject::ScriptInstance {
                module, type_name, ..
            } => Some((id, *module, type_name.clone())),
            _ => None,
        }
    }

    fn action_parts(&self, value: Value) -> Option<(Value, String)> {
        if value.tag() != ValueTag::Obj {
            return None;
        }
        let id = value.as_obj()?;
        match self.runtime.heap.get(id).ok()? {
            HeapObject::Action(state) => Some((state.receiver, state.method_name.clone())),
            _ => None,
        }
    }

    fn call_rendered_string_builtin(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        let root_start = self.transient_roots.len();
        for value in args {
            self.transient_roots.push(*value);
        }
        let mut rendered = Vec::with_capacity(args.len());
        for value in args {
            let value = self.deref_arg(*value)?;
            let value = if self.is_script_instance(value) {
                match self.render_script_instance(value) {
                    Ok(value) => value,
                    Err(error) => {
                        self.transient_roots.truncate(root_start);
                        return Err(error);
                    }
                }
            } else {
                value
            };
            self.transient_roots.push(value);
            rendered.push(value);
        }
        let result = self.runtime_call_builtin_lower(name, &rendered);
        self.transient_roots.truncate(root_start);
        result
    }

    pub(crate) fn find_module_function(&self, module: ModuleId, name: &str) -> Option<FuncId> {
        let lower = bsl_runtime::ops::lower_name(name);
        self.program
            .module(module)?
            .functions_by_lower
            .get(lower.as_ref())
            .copied()
    }

    fn find_constructor(&self, module: ModuleId) -> Option<FuncId> {
        self.find_module_function(module, "ПриСозданииОбъекта")
    }

    pub(crate) fn construct_new_object(
        &mut self,
        type_name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        let lower_type = bsl_runtime::ops::lower_name(type_name);
        if matches!(lower_type.as_str(), "действие" | "action") {
            let deref = self
                .runtime
                .deref_args(args)
                .map_err(|error| self.runtime_step_error(error))?;
            if deref.len() != 2 {
                return Err(
                    self.bsl_message_error("Конструктор Действие ожидает 2 аргумента".to_string())
                );
            }
            if let Some((_id, module, _name)) = self.script_instance_parts(deref[0]) {
                if deref[1].tag() != ValueTag::Str {
                    return Err(
                        self.bsl_message_error("Имя метода должно быть строкой".to_string())
                    );
                }
                let method = self.decode_string_value(deref[1], "Действие")?;
                let valid = self
                    .program
                    .export_by_name(module, &method)
                    .map(|export| export.kind == VmExportKind::Method)
                    .unwrap_or(false);
                if !valid {
                    return Err(
                        self.bsl_message_error(format!("Метод объекта не обнаружен: {method}"))
                    );
                }
            }
            return self
                .runtime
                .new_object("действие", args)
                .map_err(|error| self.runtime_step_error(error));
        }
        let registered = self.class_registry.get(lower_type.as_str()).copied();
        if let Some(module) = registered {
            return self.instantiate_script(module, type_name, args);
        }
        match self.runtime.new_object(type_name, args) {
            Ok(value) => Ok(value),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    fn instantiate_script(
        &mut self,
        module: ModuleId,
        type_name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        let globals_len = self
            .program
            .module(module)
            .map(|module| module.bytecode.globals.len())
            .ok_or_else(|| StepError::Internal(format!("Неизвестный модуль: {module}")))?;
        let ctor = self.find_constructor(module);
        if let Some(ctor) = ctor {
            let params = self
                .program
                .module(module)
                .and_then(|module| module.bytecode.functions.get(ctor as usize))
                .map(|function| function.params.clone())
                .ok_or_else(|| StepError::Internal(format!("Неизвестная функция thunk {ctor}")))?;
            let required = params
                .iter()
                .rposition(|param| !param.optional)
                .map(|index| index + 1)
                .unwrap_or(0);
            let total = params.len();
            let passed = args.len();
            if passed > total {
                return Err(self.bsl_message_error(format!(
                    "Слишком много фактических параметров: необходимых параметров: {required}, передано параметров {passed}"
                )));
            }
            if passed < required {
                return Err(self.bsl_message_error(format!(
                    "Недостаточно фактических параметров: необходимых параметров: {required}, передано параметров {passed}"
                )));
            }
        } else if !args.is_empty() {
            return Err(self.bsl_message_error("Конструктор не определен"));
        }
        let instance = self.runtime.alloc_script_instance(
            module,
            type_name,
            Some(vec![Value::undefined(); globals_len]),
        );
        let root_start = self.transient_roots.len();
        self.transient_roots.push(instance);
        // OneScript: the class module body runs for every new instance before
        // its `ПриСозданииОбъекта` constructor.
        let entry = self.program.entry_function(module);
        let result = self.call_function_with_this(module, entry, &[], Some(instance));
        let result = match result {
            Ok(_) => match ctor {
                Some(ctor) => self
                    .call_function_with_this(module, ctor, args, Some(instance))
                    .map(|_| ()),
                None => Ok(()),
            },
            Err(error) => Err(error),
        };
        self.transient_roots.truncate(root_start);
        result?;
        Ok(instance)
    }

    pub(crate) fn call_instance_method_by_name(
        &mut self,
        instance: Value,
        name: &str,
        args: &[Value],
        export_only: bool,
    ) -> Result<Value, StepError> {
        let Some((_id, module, _type_name)) = self.script_instance_parts(instance) else {
            return Err(self.bsl_message_error("Значение не является экземпляром сценария"));
        };
        let func_id = if export_only {
            let target = self
                .program
                .export_by_name(module, name)
                .filter(|export| export.kind == VmExportKind::Method)
                .and_then(|export| export.target_symbol)
                .and_then(|symbol| self.program.function_for_symbol(module, symbol));
            match target {
                Some(func_id) => func_id,
                None => {
                    return Err(
                        self.bsl_message_error(format!("Метод объекта не обнаружен: {name}"))
                    )
                }
            }
        } else {
            match self.find_module_function(module, name) {
                Some(func_id) => func_id,
                None => {
                    return Err(
                        self.bsl_message_error(format!("Метод объекта не обнаружен: {name}"))
                    )
                }
            }
        };
        self.call_function_with_this(module, func_id, args, Some(instance))
    }

    fn read_instance_global_raw(
        &mut self,
        instance_id: ObjId,
        module: ModuleId,
        slot: usize,
    ) -> Result<Value, RuntimeError> {
        let has_fields = match self.runtime.heap.get(instance_id)? {
            HeapObject::ScriptInstance { fields, .. } => fields.is_some(),
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался экземпляр сценария".to_string(),
                ))
            }
        };
        if has_fields {
            let value = match self.runtime.heap.get(instance_id)? {
                HeapObject::ScriptInstance {
                    fields: Some(fields),
                    ..
                } => fields.get(slot).copied().ok_or_else(|| {
                    RuntimeError::InvalidOperand(format!("Поле экземпляра {slot} не найдено"))
                })?,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался экземпляр сценария".to_string(),
                    ))
                }
            };
            if value.tag() == ValueTag::Ref {
                self.runtime.ref_get(value)
            } else {
                Ok(value)
            }
        } else {
            let storage = self
                .globals
                .get(module as usize)
                .and_then(|globals| globals.get(slot))
                .copied()
                .ok_or_else(|| {
                    RuntimeError::InvalidOperand(format!("Глобальный слот {slot} не найден"))
                })?;
            match storage {
                SlotStorage::Value(value) => Ok(value),
                SlotStorage::Alias(id) => self.runtime.ref_get(Value::ref_value(id)),
            }
        }
    }

    fn write_instance_global_raw(
        &mut self,
        instance_id: ObjId,
        module: ModuleId,
        slot: usize,
        value: Value,
    ) -> Result<(), RuntimeError> {
        let has_fields = match self.runtime.heap.get(instance_id)? {
            HeapObject::ScriptInstance { fields, .. } => fields.is_some(),
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался экземпляр сценария".to_string(),
                ))
            }
        };
        if has_fields {
            let existing = match self.runtime.heap.get(instance_id)? {
                HeapObject::ScriptInstance {
                    fields: Some(fields),
                    ..
                } => fields.get(slot).copied().ok_or_else(|| {
                    RuntimeError::InvalidOperand(format!("Поле экземпляра {slot} не найдено"))
                })?,
                _ => {
                    return Err(RuntimeError::InvalidOperand(
                        "Ожидался экземпляр сценария".to_string(),
                    ))
                }
            };
            if existing.tag() == ValueTag::Ref {
                return self.runtime.ref_set(existing, value);
            }
            match self.runtime.heap.get_mut(instance_id)? {
                HeapObject::ScriptInstance {
                    fields: Some(fields),
                    ..
                } => {
                    if slot >= fields.len() {
                        return Err(RuntimeError::InvalidOperand(format!(
                            "Поле экземпляра {slot} не найдено"
                        )));
                    }
                    fields[slot] = value;
                    Ok(())
                }
                _ => Err(RuntimeError::InvalidOperand(
                    "Ожидался экземпляр сценария".to_string(),
                )),
            }
        } else {
            self.write_global_storage(module, slot, value)
        }
    }

    pub(crate) fn script_instance_member_get(
        &mut self,
        instance: Value,
        name: &str,
    ) -> Result<Value, StepError> {
        let Some((instance_id, module, _type_name)) = self.script_instance_parts(instance) else {
            return Err(self.bsl_message_error("Значение не является экземпляром сценария"));
        };
        let export = self.program.export_by_name(module, name).cloned();
        let Some(export) = export else {
            return Err(self.bsl_message_error(format!("Метод объекта не обнаружен: {name}")));
        };
        match export.kind {
            VmExportKind::Var => {
                let Some(symbol) = export.target_symbol else {
                    return Err(
                        self.bsl_message_error(format!("Поле объекта не обнаружено: {name}"))
                    );
                };
                let Some(global_id) = self.global_for_symbol(module, symbol) else {
                    return Err(
                        self.bsl_message_error(format!("Поле объекта не обнаружено: {name}"))
                    );
                };
                let read = self.read_instance_global_raw(instance_id, module, global_id as usize);
                match read {
                    Ok(value) => Ok(value),
                    Err(error) => Err(self.runtime_step_error(error)),
                }
            }
            VmExportKind::Method => Ok(self.runtime.make_bound_method(instance, &export.name)),
        }
    }

    pub(crate) fn script_instance_ref_member(
        &mut self,
        instance: Value,
        name: &str,
    ) -> Result<Value, StepError> {
        let Some((instance_id, module, _type_name)) = self.script_instance_parts(instance) else {
            return Err(self.bsl_message_error("Значение не является экземпляром сценария"));
        };
        let export = self.program.export_by_name(module, name).cloned();
        let Some(export) = export else {
            return Err(self.bsl_message_error(format!("Поле объекта не обнаружено: {name}")));
        };
        if export.kind != VmExportKind::Var {
            return Err(self.bsl_message_error(format!("Поле объекта не обнаружено: {name}")));
        }
        let Some(symbol) = export.target_symbol else {
            return Err(self.bsl_message_error(format!("Поле объекта не обнаружено: {name}")));
        };
        let Some(global_id) = self.global_for_symbol(module, symbol) else {
            return Err(self.bsl_message_error(format!("Поле объекта не обнаружено: {name}")));
        };
        let result = self.ensure_instance_field_ref(instance_id, module, global_id as usize);
        match result {
            Ok(reference) => Ok(reference),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    fn ensure_instance_field_ref(
        &mut self,
        instance_id: ObjId,
        module: ModuleId,
        slot: usize,
    ) -> Result<Value, RuntimeError> {
        let fields_state = match self.runtime.heap.get(instance_id)? {
            HeapObject::ScriptInstance { fields, .. } => {
                fields.as_ref().map(|fields| fields.get(slot).copied())
            }
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Ожидался экземпляр сценария".to_string(),
                ))
            }
        };
        match fields_state {
            Some(Some(existing)) => {
                if existing.tag() == ValueTag::Ref {
                    return Ok(existing);
                }
                let ref_id = self.runtime.make_ref_cell(existing);
                let ref_value = Value::ref_value(ref_id);
                match self.runtime.heap.get_mut(instance_id)? {
                    HeapObject::ScriptInstance {
                        fields: Some(fields),
                        ..
                    } => {
                        if slot >= fields.len() {
                            return Err(RuntimeError::InvalidOperand(format!(
                                "Поле экземпляра {slot} не найдено"
                            )));
                        }
                        fields[slot] = ref_value;
                        Ok(ref_value)
                    }
                    _ => Err(RuntimeError::InvalidOperand(
                        "Ожидался экземпляр сценария".to_string(),
                    )),
                }
            }
            Some(None) => Err(RuntimeError::InvalidOperand(format!(
                "Поле экземпляра {slot} не найдено"
            ))),
            None => self.ref_make_global_storage(module, slot),
        }
    }

    pub(crate) fn script_instance_member_set(
        &mut self,
        instance: Value,
        name: &str,
        value: Value,
    ) -> Result<(), StepError> {
        let Some((instance_id, module, _type_name)) = self.script_instance_parts(instance) else {
            return Err(self.bsl_message_error("Значение не является экземпляром сценария"));
        };
        let export = self.program.export_by_name(module, name).cloned();
        let Some(export) = export else {
            return Err(self.bsl_message_error(format!("Поле объекта не обнаружено: {name}")));
        };
        if export.kind != VmExportKind::Var {
            return Err(self.bsl_message_error(format!("Поле объекта не обнаружено: {name}")));
        }
        let Some(symbol) = export.target_symbol else {
            return Err(self.bsl_message_error(format!("Поле объекта не обнаружено: {name}")));
        };
        let Some(global_id) = self.global_for_symbol(module, symbol) else {
            return Err(self.bsl_message_error(format!("Поле объекта не обнаружено: {name}")));
        };
        let write = self.write_instance_global_raw(instance_id, module, global_id as usize, value);
        match write {
            Ok(()) => Ok(()),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    fn prepare_sort_presentations(
        &mut self,
        receiver: Value,
        args: &[Value],
    ) -> Result<(), StepError> {
        let Some(values) = self.runtime.sort_presentation_values(receiver, args) else {
            return Ok(());
        };
        self.runtime.clear_script_presentations();
        let mut seen = Vec::new();
        for value in values {
            if self.is_script_instance(value) && !seen.contains(&value) {
                seen.push(value);
                let rendered = self.render_script_instance(value)?;
                let text = value_to_string(&self.runtime.heap, rendered)
                    .map_err(|error| self.runtime_step_error(error))?;
                self.runtime.set_script_presentation(value, text);
            }
        }
        Ok(())
    }

    fn render_script_instance(&mut self, instance: Value) -> Result<Value, StepError> {
        let Some((_id, module, type_name)) = self.script_instance_parts(instance) else {
            return Err(self.bsl_message_error("Значение не является экземпляром сценария"));
        };
        let Some(func_id) = self.find_module_function(module, "ОбработкаПолученияПредставления")
        else {
            return Ok(self.runtime.alloc_string(&type_name));
        };
        let empty = self.runtime.alloc_string("");
        let string_cell = self.runtime.make_ref_cell(empty);
        let flag_cell = self.runtime.make_ref_cell(Value::bool(true));
        let string_arg = Value::ref_value(string_cell);
        let flag_arg = Value::ref_value(flag_cell);
        let root_start = self.transient_roots.len();
        self.transient_roots.push(instance);
        self.transient_roots.push(string_arg);
        self.transient_roots.push(flag_arg);
        let call_result =
            self.call_function_with_this(module, func_id, &[string_arg, flag_arg], Some(instance));
        if let Err(error) = call_result {
            self.transient_roots.truncate(root_start);
            return Err(error);
        }
        let flag = self.runtime.ref_get(flag_arg);
        let text = self.runtime.ref_get(string_arg);
        self.transient_roots.truncate(root_start);
        let (flag, text) = match (flag, text) {
            (Ok(flag), Ok(text)) => (flag, text),
            (Err(error), _) | (_, Err(error)) => return Err(self.runtime_step_error(error)),
        };
        let standard = !(flag.tag() == ValueTag::Bool && flag.as_bool() == Some(false));
        if !standard {
            let rendered = match value_to_string(&self.runtime.heap, text) {
                Ok(rendered) => rendered,
                Err(error) => return Err(self.runtime_step_error(error)),
            };
            if !rendered.is_empty() {
                return Ok(self.runtime.alloc_string(&rendered));
            }
        }
        Ok(self.runtime.alloc_string(&type_name))
    }

    pub(crate) fn call_global(
        &mut self,
        frame_index: usize,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        let lower = bsl_runtime::ops::lower_name(name);
        self.call_global_lower(frame_index, lower.as_str(), args)
    }

    pub(crate) fn call_global_lower(
        &mut self,
        frame_index: usize,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        match name {
            "описаниеошибки" => {
                let description = match self.current_error_value(frame_index) {
                    Some(value) => error_info::rich_description(&self.runtime.heap, value),
                    None => String::new(),
                };
                Ok(self.runtime.alloc_string(&description))
            }
            "информацияобошибке" => {
                let value = self.current_error_value(frame_index);
                match value {
                    Some(value) if error_info::is_error_info(&self.runtime.heap, value) => {
                        Ok(value)
                    }
                    Some(value) => {
                        let description = error_info::short_description(&self.runtime.heap, value);
                        Ok(self.runtime.alloc_error_info(&description))
                    }
                    None => Ok(self.runtime.alloc_error_info("")),
                }
            }
            "строка" => {
                if args.len() == 1 {
                    let arg = self.deref_arg(args[0])?;
                    if self.is_script_instance(arg) {
                        return self.render_script_instance(arg);
                    }
                }
                self.runtime_call_builtin_lower(name, args)
            }
            "подключитьсценарий" => {
                let logical = self.context_frame(frame_index);
                self.call_connect_script(logical, name, args)
            }
            "загрузитьсценарий" => {
                let logical = self.context_frame(frame_index);
                self.call_load_script(logical, name, args)
            }
            "загрузитьсценарийизстроки" => {
                self.call_load_script_source(name, args)
            }
            "стрнайти" | "найти" | "стрзаменить" => {
                self.call_rendered_string_builtin(name, args)
            }
            "текущийсценарий" => {
                let logical = self.context_frame(frame_index);
                self.call_current_script(logical, name, args)
            }
            "стартовыйсценарий" | "entryscript" => {
                let logical = self.context_frame(frame_index);
                self.call_start_script(logical, name, args)
            }
            "вызватьсобытие" | "raiseevent" => {
                let logical = self.context_frame(frame_index);
                self.call_raise_event(logical, name, args)
            }
            "объединитьпути" => self.call_join_paths(name, args),
            "подробноепредставлениеошибки" | "краткоепредставлениеошибки" =>
            {
                self.expect_arg_count(name, args, 1)?;
                self.runtime_call_builtin_lower(name, args)
            }
            "вычислить" | "eval" => {
                self.expect_arg_count(name, args, 1)?;
                let source = self.eval_source_text(args[0], name)?;
                self.eval_expression_text(frame_index, &source)
            }
            _ => self.runtime_call_builtin_lower(name, args),
        }
    }

    pub(crate) fn frame_module(&self, frame_index: usize) -> Result<ModuleId, StepError> {
        self.frames
            .get(frame_index)
            .map(|frame| frame.module)
            .ok_or_else(|| StepError::Internal("Кадр вызова не найден".to_string()))
    }

    pub(crate) fn frame_this(&self, frame_index: usize) -> Option<Value> {
        self.frames.get(frame_index).and_then(|frame| frame.this)
    }

    pub(crate) fn find_frame_local_slot(&self, frame_index: usize, name: &str) -> Option<usize> {
        let frame = self.frames.get(frame_index)?;
        let function = self
            .program
            .module(frame.module)?
            .bytecode
            .functions
            .get(frame.func_id as usize)?;
        function.slots.iter().enumerate().find_map(|(index, slot)| {
            if slot.name.starts_with('$') {
                return None;
            }
            names_equal(&slot.name, name).then_some(index)
        })
    }

    pub(crate) fn find_module_global_slot(&self, module: ModuleId, name: &str) -> Option<usize> {
        self.program
            .module(module)?
            .bytecode
            .globals
            .iter()
            .position(|global| names_equal(&global.name, name))
    }

    pub(crate) fn imported_module_id(&self, module: ModuleId, name: &str) -> Option<ModuleId> {
        let lower = bsl_runtime::ops::lower_name(name);
        self.program
            .module(module)?
            .module_objects
            .get(lower.as_ref())
            .copied()
    }

    pub(crate) fn find_callable_module_function(
        &self,
        module: ModuleId,
        name: &str,
    ) -> Option<FuncId> {
        let lower = bsl_runtime::ops::lower_name(name);
        self.program
            .module(module)?
            .functions_by_lower
            .get(lower.as_ref())
            .copied()
    }

    pub(crate) fn decode_string_value(
        &mut self,
        value: Value,
        context: &str,
    ) -> Result<String, StepError> {
        let value = self.deref_arg(value)?;
        if value.tag() != ValueTag::Str {
            let actual = bsl_runtime::type_name(&self.runtime.heap, value);
            return Err(self.bsl_message_error(format!(
                "Неверный тип аргумента {context}: ожидался Строка, получен {actual}"
            )));
        }
        let Some(id) = value.heap_obj() else {
            return Err(self.bsl_message_error("Повреждённое строковое значение"));
        };
        let units = match self.runtime.heap.get(id) {
            Ok(HeapObject::String(units)) => units.clone(),
            Ok(_) => return Err(self.bsl_message_error("Повреждённое строковое значение")),
            Err(error) => return Err(self.runtime_step_error(error)),
        };
        Ok(decode_utf16(&units))
    }

    pub(crate) fn eval_source_text(
        &mut self,
        value: Value,
        context: &str,
    ) -> Result<String, StepError> {
        let value = self.deref_arg(value)?;
        if value.tag() == ValueTag::Str {
            return self.decode_string_value(value, context);
        }
        match value_to_string(&self.runtime.heap, value) {
            Ok(text) => Ok(text),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    pub(crate) fn binary_values(
        &mut self,
        op: BinaryOp,
        left: Value,
        right: Value,
    ) -> Result<Value, StepError> {
        let outcome = if op == BinaryOp::Add
            && (self.is_script_instance(left) || self.is_script_instance(right))
        {
            let root_start = self.transient_roots.len();
            self.transient_roots.push(left);
            self.transient_roots.push(right);
            let rendered_left = if self.is_script_instance(left) {
                match self.render_script_instance(left) {
                    Ok(value) => value,
                    Err(error) => {
                        self.transient_roots.truncate(root_start);
                        return Err(error);
                    }
                }
            } else {
                left
            };
            let rendered_right = if self.is_script_instance(right) {
                match self.render_script_instance(right) {
                    Ok(value) => value,
                    Err(error) => {
                        self.transient_roots.truncate(root_start);
                        return Err(error);
                    }
                }
            } else {
                right
            };
            let outcome = self
                .runtime
                .binary(runtime_binary_op(op), rendered_left, rendered_right);
            self.transient_roots.truncate(root_start);
            outcome
        } else {
            // `Runtime::binary` never reaches a safepoint, so operands kept in
            // Rust locals cannot be observed by the collector here.
            self.runtime.binary(runtime_binary_op(op), left, right)
        };
        match outcome {
            Ok(value) => Ok(value),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    fn module_ref_module(&mut self, value: Value) -> Option<ModuleId> {
        let object_id = value.as_obj()?;
        match self.runtime.heap.get(object_id) {
            Ok(HeapObject::ModuleRef(module)) => Some(*module),
            _ => None,
        }
    }

    /// Writes an exported variable of a module object (`Модуль.Переменная = ...`).
    fn set_module_member(
        &mut self,
        target_module: ModuleId,
        name: &str,
        assigned: Value,
    ) -> Result<(), StepError> {
        self.ensure_module_ready(target_module)?;
        let export = self.program.export_by_name(target_module, name).cloned();
        let Some(export) = export else {
            return Err(self.runtime_step_error(RuntimeError::UnknownMember(name.to_string())));
        };
        if export.kind != VmExportKind::Var {
            return Err(self.runtime_step_error(RuntimeError::UnknownMember(name.to_string())));
        }
        let global_id = export
            .target_symbol
            .and_then(|symbol| self.global_for_symbol(target_module, symbol));
        let Some(global_id) = global_id else {
            return Err(self.runtime_step_error(RuntimeError::UnknownMember(name.to_string())));
        };
        match self.write_global_storage(target_module, global_id as usize, assigned) {
            Ok(()) => Ok(()),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    pub(crate) fn get_member_value(
        &mut self,
        _frame_index: usize,
        object_value: Value,
        name: &str,
    ) -> Result<Value, StepError> {
        let module_ref = self.module_ref_module(object_value);
        if let Some(target_module) = module_ref {
            let export = self.program.export_by_name(target_module, name).cloned();
            let Some(export) = export else {
                return Err(self.runtime_step_error(RuntimeError::UnknownMember(name.to_string())));
            };
            match export.kind {
                VmExportKind::Var => {
                    self.ensure_module_ready(target_module)?;
                    let global_id = export
                        .target_symbol
                        .and_then(|symbol| self.global_for_symbol(target_module, symbol));
                    let Some(global_id) = global_id else {
                        return Err(
                            self.runtime_step_error(RuntimeError::UnknownMember(name.to_string()))
                        );
                    };
                    match self.read_global_storage(target_module, global_id as usize) {
                        Ok(value) => Ok(value),
                        Err(error) => Err(self.runtime_step_error(error)),
                    }
                }
                VmExportKind::Method => {
                    Ok(self.runtime.alloc_callable(CallableValue::ExportMethod {
                        module: target_module,
                        export: export.id.0,
                        name: export.name,
                    }))
                }
            }
        } else if self.is_script_instance(object_value) {
            self.script_instance_member_get(object_value, name)
        } else {
            match self.runtime.member_get(object_value, name) {
                Ok(value) => Ok(value),
                Err(error) => Err(self.runtime_step_error(error)),
            }
        }
    }

    pub(crate) fn invoke_dynamic_callee(
        &mut self,
        frame_index: usize,
        callee: Value,
        args: &[Value],
    ) -> Result<Value, StepError> {
        let root_start = self.transient_roots.len();
        self.transient_roots.push(callee);
        self.transient_roots.extend_from_slice(args);
        let result = self.invoke_dynamic_callee_inner(frame_index, callee, args);
        self.transient_roots.truncate(root_start);
        result
    }

    fn invoke_dynamic_callee_inner(
        &mut self,
        frame_index: usize,
        callee: Value,
        args: &[Value],
    ) -> Result<Value, StepError> {
        let dynamic = self.resolve_dynamic_call(callee)?;
        match dynamic {
            DynamicCall::BoundMethod { receiver, name } => {
                let action_target = self.action_parts(receiver);
                if let Some((target, method_name)) = action_target {
                    if names_equal(&name, "выполнить") || names_equal(&name, "execute") {
                        if self.is_script_instance(target) {
                            return self.call_instance_method_by_name(
                                target,
                                &method_name,
                                args,
                                true,
                            );
                        }
                        if self.runtime.is_reflector(target) {
                            return crate::reflector::call_reflector_method(
                                self,
                                frame_index,
                                &method_name,
                                args,
                            );
                        }
                        return self
                            .runtime
                            .call_method(target, &method_name, args)
                            .map_err(|error| self.runtime_step_error(error));
                    }
                    return Err(self.bsl_message_error(format!("Неизвестный метод: {name}")));
                }
                if self.is_script_instance(receiver) {
                    self.call_instance_method_by_name(receiver, &name, args, true)
                } else if self.runtime.is_reflector(receiver) {
                    crate::reflector::call_reflector_method(self, frame_index, &name, args)
                } else {
                    if names_equal(&name, "сортировать") {
                        self.prepare_sort_presentations(receiver, args)?;
                    }
                    match self.runtime.call_method(receiver, &name, args) {
                        Ok(value) => Ok(value),
                        Err(error) => Err(self.runtime_step_error(error)),
                    }
                }
            }
            DynamicCall::Callable(callable) => match callable {
                CallableValue::ModuleMethod {
                    module,
                    symbol,
                    name,
                } => {
                    let Some(func_id) = self.program.function_for_symbol(module, symbol) else {
                        return Err(self.bsl_message_error(format!("Функция не найдена: {name}")));
                    };
                    let logical = self.context_frame(frame_index);
                    let current_module = self.frames.get(logical).map(|frame| frame.module);
                    let inherited_this = if current_module == Some(module) {
                        self.frames.get(logical).and_then(|frame| frame.this)
                    } else {
                        Some(self.default_instance(module)?)
                    };
                    self.call_function_with_this(module, func_id, args, inherited_this)
                }
                CallableValue::ExportMethod {
                    module,
                    export,
                    name,
                } => {
                    self.ensure_module_ready(module)?;
                    let Some(func_id) = self.imported_function(module, ExportId(export)) else {
                        return Err(self.bsl_message_error(format!("Неизвестный экспорт: {name}")));
                    };
                    let target_this = self.default_instance(module)?;
                    self.call_function_with_this(module, func_id, args, Some(target_this))
                }
                CallableValue::Builtin { id, name } => {
                    let lower = self
                        .global_lower_names
                        .get(id as usize)
                        .and_then(Clone::clone);
                    match lower {
                        Some(lower) => self.call_global_lower(frame_index, &lower, args),
                        None => self.call_global(frame_index, &name, args),
                    }
                }
            },
        }
    }

    fn runtime_call_builtin_lower(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        match self.runtime.call_builtin_normalized(name, args) {
            Ok(value) => Ok(value),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    fn expect_arg_count(
        &mut self,
        name: &str,
        args: &[Value],
        expected: usize,
    ) -> Result<(), StepError> {
        if args.len() != expected {
            return Err(self.bsl_message_error(format!(
                "Неверное количество аргументов '{name}': передано {}, ожидается {expected}",
                args.len()
            )));
        }
        Ok(())
    }

    fn deref_arg(&mut self, value: Value) -> Result<Value, StepError> {
        match self.runtime.deref_value(value) {
            Ok(value) => Ok(value),
            Err(error) => Err(self.runtime_step_error(error)),
        }
    }

    fn expect_string_arg(
        &mut self,
        name: &str,
        args: &[Value],
        index: usize,
    ) -> Result<String, StepError> {
        let Some(value) = args.get(index).copied() else {
            return Err(self.bsl_message_error(format!("Недостаточно аргументов функции {name}")));
        };
        let value = self.deref_arg(value)?;
        if value.tag() != ValueTag::Str {
            let actual = bsl_runtime::type_name(&self.runtime.heap, value);
            return Err(self.bsl_message_error(format!(
                "Неверный тип аргумента {} функции {name}: ожидался Строка, получен {actual}",
                index + 1
            )));
        }
        let Some(id) = value.heap_obj() else {
            return Err(self.bsl_message_error("Повреждённое строковое значение"));
        };
        let units = match self.runtime.heap.get(id) {
            Ok(HeapObject::String(units)) => units.clone(),
            Ok(_) => return Err(self.bsl_message_error("Повреждённое строковое значение")),
            Err(error) => return Err(self.runtime_step_error(error)),
        };
        Ok(decode_utf16(&units))
    }

    fn call_raise_event(
        &mut self,
        frame_index: usize,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        if args.is_empty() || args.len() > 2 {
            return Err(self.bsl_message_error(format!("Неверное количество аргументов '{name}'")));
        }
        let event_name = self.decode_string_value(args[0], name)?;
        let source = self
            .frames
            .get(frame_index)
            .and_then(|frame| frame.this)
            .unwrap_or(Value::undefined());
        let mut parameters = Vec::new();
        if let Some(value) = args.get(1).copied() {
            let value = self.deref_arg(value)?;
            if !matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
            ) {
                if let Some(id) = value.as_obj() {
                    match self.runtime.heap.get(id) {
                        Ok(HeapObject::Array(items) | HeapObject::FixedArray(items)) => {
                            parameters = items.clone();
                        }
                        _ => {
                            return Err(self.bsl_message_error(
                                "Параметры события должны быть массивом".to_string(),
                            ))
                        }
                    }
                } else {
                    return Err(self
                        .bsl_message_error("Параметры события должны быть массивом".to_string()));
                }
            }
        }
        let handlers = bsl_runtime::events::handlers_for(&self.runtime, source, &event_name);
        let root_start = self.transient_roots.len();
        self.transient_roots.push(source);
        for handler in &handlers {
            self.transient_roots.push(*handler);
        }
        for parameter in &parameters {
            self.transient_roots.push(*parameter);
        }
        let result = (|| -> Result<(), StepError> {
            for handler in handlers.iter().copied() {
                self.invoke_dynamic_callee(frame_index, handler, &parameters)?;
            }
            Ok(())
        })();
        self.transient_roots.truncate(root_start);
        result?;
        Ok(Value::undefined())
    }

    fn call_join_paths(&mut self, name: &str, args: &[Value]) -> Result<Value, StepError> {
        if args.len() < 2 || args.len() > 4 {
            return Err(self.bsl_message_error(format!(
                "Неверное количество аргументов '{name}': передано {}, ожидается от 2 до 4",
                args.len()
            )));
        }
        self.runtime_call_builtin_lower("объединитьпути", args)
    }

    fn call_current_script(
        &mut self,
        frame_index: usize,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        self.expect_arg_count(name, args, 0)?;
        let module = self
            .frames
            .get(frame_index)
            .map(|frame| frame.module)
            .ok_or_else(|| StepError::Internal("Кадр вызова не найден".to_string()))?;
        let module_path = self
            .program
            .module_path(module)
            .map(|path| path.to_path_buf());
        Ok(self.runtime.alloc_current_script(module_path.as_deref()))
    }

    fn call_start_script(
        &mut self,
        frame_index: usize,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        self.expect_arg_count(name, args, 0)?;
        let path = match &self.start_script_path {
            Some(path) => Some(path.clone()),
            None => {
                let module = self
                    .frames
                    .get(frame_index)
                    .map(|frame| frame.module)
                    .ok_or_else(|| StepError::Internal("Кадр вызова не найден".to_string()))?;
                self.program
                    .module_path(module)
                    .map(|path| path.to_path_buf())
            }
        };
        Ok(self.runtime.alloc_current_script(path.as_deref()))
    }

    fn resolve_dynamic_path(&self, frame_index: usize, raw: &str) -> PathBuf {
        let normalized = if cfg!(windows) {
            raw.replace('/', "\\")
        } else {
            raw.to_string()
        };
        let raw_path = PathBuf::from(normalized);
        if raw_path.is_absolute() {
            return raw_path;
        }
        let frame_module = self.frames.get(frame_index).map(|frame| frame.module);
        if let Some(module) = frame_module {
            if let Some(module_path) = self.program.module_path(module) {
                if let Some(parent) = module_path.parent() {
                    let candidate = parent.join(&raw_path);
                    if candidate.is_file() {
                        return candidate;
                    }
                }
            }
        }
        for base in &self.search_paths {
            let candidate = base.join(&raw_path);
            if candidate.is_file() {
                return candidate;
            }
        }
        if raw_path.is_file() {
            return raw_path;
        }
        if let Some(module) = frame_module {
            if let Some(module_path) = self.program.module_path(module) {
                if let Some(parent) = module_path.parent() {
                    return parent.join(&raw_path);
                }
            }
        }
        raw_path
    }

    fn compile_file_dynamic(
        &mut self,
        frame_index: usize,
        raw_path: &str,
    ) -> Result<CompiledUnit, StepError> {
        let resolved = self.resolve_dynamic_path(frame_index, raw_path);
        let registry = self.registry.clone();
        let search_paths = self.search_paths.clone();
        let external = self.external_module_bindings();
        match compile_file_unit(&resolved, &registry, &search_paths, &external) {
            Ok(unit) => Ok(unit),
            Err(message) => Err(self.bsl_message_error(message)),
        }
    }

    /// Collects the module objects visible in the running program (OneScript
    /// library modules) so dynamically compiled scripts can reference them.
    fn external_module_bindings(&self) -> Vec<(ModuleId, ExternalModule)> {
        let mut seen = HashMap::new();
        let mut result = Vec::new();
        for module in &self.program.modules {
            for (name, module_id) in &module.module_objects {
                if seen.contains_key(name) {
                    continue;
                }
                let Some(target) = self.program.module(*module_id) else {
                    continue;
                };
                let exports = target
                    .exports
                    .iter()
                    .map(|export| ExportInfo {
                        id: export.id,
                        module: *module_id,
                        name: export.name.clone(),
                        kind: match export.kind {
                            VmExportKind::Var => ExportKind::Var,
                            VmExportKind::Method => ExportKind::Method,
                        },
                        params: export.params.clone(),
                        target_symbol: export.target_symbol,
                    })
                    .collect();
                seen.insert(name.clone(), *module_id);
                result.push((
                    *module_id,
                    ExternalModule {
                        name: name.clone(),
                        exports,
                    },
                ));
            }
        }
        result
    }

    fn append_compiled_unit(&mut self, unit: CompiledUnit) -> Result<ModuleId, StepError> {
        let base = self.program.modules.len() as ModuleId;
        let CompiledUnit {
            modules,
            paths,
            entry,
            class_symbols,
            class_only_modules,
            external_module_map,
        } = unit;
        let mut module_remap: HashMap<ModuleId, ModuleId> = HashMap::new();
        for offset in 0..modules.len() as ModuleId {
            module_remap.insert(offset, base + offset);
        }
        for (local, global) in external_module_map {
            module_remap.insert(local, global);
        }
        for (offset, mut module) in modules.into_iter().enumerate() {
            let expected_local = offset as ModuleId;
            if module.id != expected_local {
                return Err(StepError::Internal(format!(
                    "Некорректный локальный идентификатор динамического модуля {}",
                    module.id
                )));
            }
            remap_bytecode_module_ids(&mut module.bytecode, &module_remap, base);
            for module_id in module.module_objects.values_mut() {
                *module_id = module_remap
                    .get(module_id)
                    .copied()
                    .unwrap_or(*module_id + base);
            }
            let global_count = module.bytecode.globals.len();
            let new_id = self.program.push_dynamic_module(module);
            let instrs = self
                .program
                .module(new_id)
                .map(|module| {
                    module
                        .bytecode
                        .functions
                        .iter()
                        .map(|function| {
                            function
                                .ops
                                .iter()
                                .map(|op| Rc::new(op.instr.clone()))
                                .collect()
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.instr_cache.push(instrs);
            let function_constants = self
                .program
                .module(new_id)
                .map(|module| {
                    module
                        .bytecode
                        .functions
                        .iter()
                        .map(|function| vec![None; function.constants.len()])
                        .collect()
                })
                .unwrap_or_default();
            self.constant_cache.push(function_constants);
            let function_meta = self
                .program
                .module(new_id)
                .map(|module| {
                    module
                        .bytecode
                        .functions
                        .iter()
                        .map(build_func_meta)
                        .collect()
                })
                .unwrap_or_default();
            self.func_meta.push(function_meta);
            self.globals
                .push(vec![SlotStorage::Value(Value::undefined()); global_count]);
            self.module_states.push(ModuleState::Initialized);
            self.default_instances.push(None);
            if let Some(path) = paths.get(offset).and_then(|path| path.clone()) {
                self.program.set_module_path(new_id, path);
            }
        }
        for (name, module) in class_symbols {
            let global_module = module + base;
            self.class_registry.insert(
                bsl_runtime::ops::lower_name(&name).into_owned(),
                global_module,
            );
            self.program.class_symbols.push((name, global_module));
        }
        for module in class_only_modules {
            self.program.class_only_modules.push(module + base);
        }
        Ok(base + entry)
    }

    fn call_connect_script(
        &mut self,
        frame_index: usize,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        self.expect_arg_count(name, args, 2)?;
        let raw_path = self.expect_string_arg(name, args, 0)?;
        let alias = self.expect_string_arg(name, args, 1)?;
        let alias_key = bsl_runtime::ops::lower_name(&alias).into_owned();
        let resolved = self.resolve_dynamic_path(frame_index, &raw_path);
        let canonical = std::fs::canonicalize(&resolved).unwrap_or_else(|_| resolved.clone());
        if let Some(existing) = self.class_registry.get(&alias_key).copied() {
            let same_script = self
                .program
                .module_path(existing)
                .map(|path| path == canonical)
                .unwrap_or(false);
            if !same_script {
                return Err(self.bsl_message_error("Тип уже зарегистрирован".to_string()));
            }
        }
        let unit = self.compile_file_dynamic(frame_index, &raw_path)?;
        let entry = self.append_compiled_unit(unit)?;
        self.class_registry.insert(alias_key, entry);
        Ok(Value::undefined())
    }

    fn call_load_script(
        &mut self,
        frame_index: usize,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        self.expect_arg_count(name, args, 1)?;
        let raw_path = self.expect_string_arg(name, args, 0)?;
        let unit = self.compile_file_dynamic(frame_index, &raw_path)?;
        let entry = self.append_compiled_unit(unit)?;
        Ok(self.new_script_object(entry))
    }

    fn call_load_script_source(&mut self, name: &str, args: &[Value]) -> Result<Value, StepError> {
        self.expect_arg_count(name, args, 1)?;
        let source = self.expect_string_arg(name, args, 0)?;
        let registry = self.registry.clone();
        let unit = match compile_source_unit(&source, &registry, "snippet") {
            Ok(unit) => unit,
            Err(message) => return Err(self.bsl_message_error(message)),
        };
        let entry = self.append_compiled_unit(unit)?;
        Ok(self.new_script_object(entry))
    }

    fn new_script_object(&mut self, module: ModuleId) -> Value {
        let field_count = self
            .program
            .module(module)
            .map(|module| module.bytecode.globals.len())
            .unwrap_or(0);
        self.runtime.alloc_script_instance(
            module,
            "Сценарий",
            Some(vec![Value::undefined(); field_count]),
        )
    }

    pub(crate) fn snippet_registry(&self) -> &ContextRegistry {
        &self.registry
    }

    pub(crate) fn snippet_function_shape(
        &self,
        module: ModuleId,
        func_id: FuncId,
    ) -> Result<(usize, usize, Pc), StepError> {
        let Some(metas) = self.func_meta.get(module as usize) else {
            return Err(StepError::Internal(format!("Неизвестный модуль: {module}")));
        };
        let Some(meta) = metas.get(func_id as usize) else {
            let name = self.module_name(module);
            return Err(StepError::Internal(format!(
                "Неизвестная функция {func_id} в модуле '{name}'"
            )));
        };
        if meta.id != func_id {
            let name = self.module_name(module);
            return Err(StepError::Internal(format!(
                "Идентификатор функции {} не совпадает с {func_id} в модуле '{name}'",
                meta.id
            )));
        }
        Ok((meta.register_count, meta.slot_count, meta.entry_pc))
    }

    pub(crate) fn push_snippet_module_slot(&mut self, module: VmModule) -> ModuleId {
        let id = self.program.push_snippet_module(module);
        let (instrs, constants, meta, global_count) = {
            let module = self.program.module(id).expect("just pushed snippet module");
            let (instrs, constants, meta) = build_module_caches(module);
            (instrs, constants, meta, module.bytecode.globals.len())
        };
        self.instr_cache.push(instrs);
        self.constant_cache.push(constants);
        self.func_meta.push(meta);
        self.globals
            .push(vec![SlotStorage::Value(Value::undefined()); global_count]);
        self.module_states.push(ModuleState::Initialized);
        self.default_instances.push(None);
        id
    }

    pub(crate) fn replace_snippet_module_slot(&mut self, id: ModuleId, module: VmModule) {
        self.reset_snippet_module_slot(id);
        self.program.replace_snippet_module(id, module);
        let (instrs, constants, meta, global_count) = {
            let module = self.program.module(id).expect("snippet module slot exists");
            let (instrs, constants, meta) = build_module_caches(module);
            (instrs, constants, meta, module.bytecode.globals.len())
        };
        let index = id as usize;
        if let Some(slot) = self.instr_cache.get_mut(index) {
            *slot = instrs;
        }
        if let Some(slot) = self.constant_cache.get_mut(index) {
            *slot = constants;
        }
        if let Some(slot) = self.func_meta.get_mut(index) {
            *slot = meta;
        }
        if let Some(slot) = self.globals.get_mut(index) {
            *slot = vec![SlotStorage::Value(Value::undefined()); global_count];
        }
        if let Some(slot) = self.module_states.get_mut(index) {
            *slot = ModuleState::Initialized;
        }
        if let Some(slot) = self.default_instances.get_mut(index) {
            *slot = None;
        }
    }

    pub(crate) fn reset_snippet_module_slot(&mut self, id: ModuleId) {
        let index = id as usize;
        if let Some(slot) = self.instr_cache.get_mut(index) {
            slot.clear();
        }
        if let Some(slot) = self.constant_cache.get_mut(index) {
            slot.clear();
        }
        if let Some(slot) = self.func_meta.get_mut(index) {
            slot.clear();
        }
        if let Some(slot) = self.globals.get_mut(index) {
            slot.clear();
        }
        if let Some(slot) = self.module_states.get_mut(index) {
            *slot = ModuleState::Initialized;
        }
        if let Some(slot) = self.default_instances.get_mut(index) {
            *slot = None;
        }
    }

    fn collect_roots(&self) -> Vec<Value> {
        let mut roots = Vec::new();
        for frame in &self.frames {
            for value in &frame.regs {
                roots.push(*value);
            }
            for slot in &frame.slots {
                push_slot_root(&mut roots, slot);
            }
            if let Some(value) = frame.this {
                roots.push(value);
            }
            if let Some(value) = frame.pending_exception {
                roots.push(value);
            }
            for value in &frame.caught_stack {
                roots.push(*value);
            }
            if let Some(snippet) = &frame.snippet {
                for cell in snippet.locals.values() {
                    roots.push(Value::ref_value(*cell));
                }
                for binding in snippet.bindings.values() {
                    if let EvalBinding::Cell(cell) = binding {
                        roots.push(Value::ref_value(*cell));
                    }
                }
            }
        }
        for module_globals in &self.globals {
            for slot in module_globals {
                push_slot_root(&mut roots, slot);
            }
        }
        for value in self.default_instances.iter().flatten() {
            roots.push(*value);
        }
        roots.extend(self.runtime.named_global_roots());
        roots.extend(self.runtime.host_roots());
        roots.extend(self.runtime.type_cache_roots());
        roots.extend(self.runtime.event_roots());
        for value in &self.transient_roots {
            roots.push(*value);
        }
        for module_constants in &self.constant_cache {
            for function_constants in module_constants {
                for value in function_constants.iter().flatten() {
                    roots.push(*value);
                }
            }
        }
        roots
    }

    pub(crate) fn current_error_value(&self, frame_index: usize) -> Option<Value> {
        self.frames.get(frame_index).and_then(|frame| {
            frame
                .caught_stack
                .last()
                .copied()
                .or(frame.pending_exception)
        })
    }

    fn raise_location(&self, module: ModuleId, func_id: FuncId, pc: Pc) -> Option<ErrorLocation> {
        let vm_module = self.program.module(module)?;
        let source = vm_module.source_text.as_deref()?;
        let span = vm_module
            .bytecode
            .functions
            .get(func_id as usize)?
            .ops
            .get(pc as usize)?
            .span;
        Some(error_info::location_from_source(
            &vm_module.name,
            source,
            span.start,
        ))
    }
}

fn push_slot_root(roots: &mut Vec<Value>, slot: &SlotStorage) {
    match slot {
        SlotStorage::Value(value) => roots.push(*value),
        SlotStorage::Alias(id) => roots.push(Value::ref_value(*id)),
    }
}

type ModuleCaches = (
    Vec<Vec<Rc<BytecodeInstr>>>,
    Vec<Vec<Option<Value>>>,
    Vec<FuncMeta>,
);

fn build_module_caches(module: &VmModule) -> ModuleCaches {
    let instrs = module
        .bytecode
        .functions
        .iter()
        .map(|function| {
            function
                .ops
                .iter()
                .map(|op| Rc::new(op.instr.clone()))
                .collect()
        })
        .collect();
    let constants = module
        .bytecode
        .functions
        .iter()
        .map(|function| vec![None; function.constants.len()])
        .collect();
    let meta = module
        .bytecode
        .functions
        .iter()
        .map(build_func_meta)
        .collect();
    (instrs, constants, meta)
}

fn names_equal(left: &str, right: &str) -> bool {
    if left == right || left.eq_ignore_ascii_case(right) {
        return true;
    }
    left.chars()
        .flat_map(char::to_lowercase)
        .eq(right.chars().flat_map(char::to_lowercase))
}

fn remap_bytecode_module_ids(
    bytecode: &mut BytecodeModule,
    remap: &HashMap<ModuleId, ModuleId>,
    base: ModuleId,
) {
    let map = |id: ModuleId| remap.get(&id).copied().unwrap_or(id + base);
    if let Some(id) = bytecode.module_id {
        bytecode.module_id = Some(map(id));
    }
    for function in &mut bytecode.functions {
        for op in &mut function.ops {
            match &mut op.instr {
                BytecodeInstr::ModuleRef { module, .. }
                | BytecodeInstr::ImportedVar { module, .. }
                | BytecodeInstr::ImportedMethodRef { module, .. } => {
                    *module = map(*module);
                }
                BytecodeInstr::Call {
                    target: BytecodeCallTarget::Imported { module, .. },
                    ..
                } => {
                    *module = map(*module);
                }
                _ => {}
            }
        }
    }
}

fn runtime_binary_op(op: BinaryOp) -> BinOp {
    match op {
        BinaryOp::Add => BinOp::Add,
        BinaryOp::Sub => BinOp::Sub,
        BinaryOp::Mul => BinOp::Mul,
        BinaryOp::Div => BinOp::Div,
        BinaryOp::Mod => BinOp::Mod,
        BinaryOp::Eq => BinOp::Eq,
        BinaryOp::NotEq => BinOp::NotEq,
        BinaryOp::Lt => BinOp::Lt,
        BinaryOp::Le => BinOp::Le,
        BinaryOp::Gt => BinOp::Gt,
        BinaryOp::Ge => BinOp::Ge,
        BinaryOp::And => BinOp::And,
        BinaryOp::Or => BinOp::Or,
    }
}

pub(crate) fn runtime_unary_op(op: UnaryOp) -> UnOp {
    match op {
        UnaryOp::Plus => UnOp::Plus,
        UnaryOp::Minus => UnOp::Minus,
        UnaryOp::Not => UnOp::Not,
    }
}
