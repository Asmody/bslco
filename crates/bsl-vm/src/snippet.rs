//! Runtime support for dynamic `Вычислить`/`Выполнить` snippets.
//!
//! Snippets are compiled by `bsl-frontend` into a single `$eval` module and
//! executed by the regular VM loop. Identifier access goes through the
//! `EvalName*` instructions, which resolve names through the activation chain
//! of nested snippets down to the caller frame and its module globals.

use std::collections::HashMap;

use bsl_frontend::{compile_snippet, CompiledSnippet, SnippetKind};
use bsl_ir::FuncId;
use bsl_runtime::{HeapObject, ObjId, Value};
use bsl_semantics::ModuleId;

use crate::program::VmModule;
use crate::vm::{Frame, SlotStorage, StepError, Vm};

const SNIPPET_CACHE_LIMIT: usize = 128;

#[derive(Debug, Clone, Copy)]
pub(crate) enum EvalBinding {
    Cell(ObjId),
    FrameSlot(usize),
    GlobalSlot { module: ModuleId, slot: usize },
    Imported(ModuleId),
    This,
    GlobalProperty,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum EvalCallCache {
    ModuleFunction(FuncId),
    NotModuleFunction,
}

pub(crate) struct SnippetState {
    pub(crate) root_frame: usize,
    pub(crate) parent_frame: Option<usize>,
    pub(crate) locals: HashMap<String, ObjId>,
    pub(crate) bindings: HashMap<String, EvalBinding>,
    pub(crate) calls: HashMap<String, EvalCallCache>,
}

pub(crate) struct SnippetCacheEntry {
    pub(crate) module: ModuleId,
    pub(crate) kind: SnippetKind,
    pub(crate) last_used: u64,
    pub(crate) active: usize,
}

fn snippet_vm_module(compiled: CompiledSnippet) -> VmModule {
    let entry_function = compiled
        .bytecode
        .functions
        .iter()
        .find(|function| function.name == "$entry")
        .map(|function| function.id)
        .unwrap_or(0);
    VmModule {
        id: 0,
        name: compiled.bytecode.name.clone(),
        bytecode: compiled.bytecode,
        entry_function,
        exports: Vec::new(),
        exports_by_lower: HashMap::new(),
        symbol_functions: HashMap::new(),
        functions_by_lower: HashMap::new(),
        global_symbols: HashMap::new(),
        module_objects: HashMap::new(),
        source_text: Some(compiled.source_text),
    }
}

impl Vm {
    /// Logical frame for context-sensitive builtins: the frame that invoked
    /// the outermost snippet in the current activation chain.
    pub(crate) fn context_frame(&self, frame_index: usize) -> usize {
        self.frames
            .get(frame_index)
            .and_then(|frame| frame.snippet.as_deref())
            .map(|state| state.root_frame)
            .unwrap_or(frame_index)
    }

    fn root_frame(&self, frame_index: usize) -> usize {
        self.context_frame(frame_index)
    }

    pub(crate) fn eval_expression_text(
        &mut self,
        frame_index: usize,
        source: &str,
    ) -> Result<Value, StepError> {
        self.run_snippet(SnippetKind::Expression, frame_index, source)
    }

    pub(crate) fn execute_code_text(
        &mut self,
        frame_index: usize,
        source: &str,
    ) -> Result<(), StepError> {
        self.run_snippet(SnippetKind::Statements, frame_index, source)
            .map(|_| ())
    }

    fn run_snippet(
        &mut self,
        kind: SnippetKind,
        frame_index: usize,
        source: &str,
    ) -> Result<Value, StepError> {
        let (module, cached) = self.acquire_snippet_module(kind, source)?;
        let state = self.new_snippet_state(frame_index);
        let result = self.call_snippet_function(module, 0, Box::new(state));
        if !cached {
            self.reset_snippet_module_slot(module);
            self.snippet_free_slots.push(module);
        }
        result
    }

    fn new_snippet_state(&self, frame_index: usize) -> SnippetState {
        let outer = self
            .frames
            .get(frame_index)
            .and_then(|frame| frame.snippet.as_deref());
        match outer {
            Some(outer) => SnippetState {
                root_frame: outer.root_frame,
                parent_frame: Some(frame_index),
                locals: HashMap::new(),
                bindings: HashMap::new(),
                calls: HashMap::new(),
            },
            None => SnippetState {
                root_frame: frame_index,
                parent_frame: None,
                locals: HashMap::new(),
                bindings: HashMap::new(),
                calls: HashMap::new(),
            },
        }
    }

    fn acquire_snippet_module(
        &mut self,
        kind: SnippetKind,
        source: &str,
    ) -> Result<(ModuleId, bool), StepError> {
        let key = (kind, source.to_string());
        if let Some(entry) = self.snippet_cache.get_mut(&key) {
            debug_assert_eq!(entry.kind, kind);
            self.snippet_clock += 1;
            entry.last_used = self.snippet_clock;
            return Ok((entry.module, true));
        }
        let compiled = match compile_snippet(kind, source, self.snippet_registry()) {
            Ok(compiled) => compiled,
            Err(error) => return Err(self.bsl_message_error(error.message)),
        };
        if self.snippet_cache.len() >= SNIPPET_CACHE_LIMIT {
            let evict_key = self
                .snippet_cache
                .iter()
                .filter(|(_, entry)| entry.active == 0)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone());
            if let Some(evict_key) = evict_key {
                if let Some(entry) = self.snippet_cache.remove(&evict_key) {
                    self.reset_snippet_module_slot(entry.module);
                    self.snippet_free_slots.push(entry.module);
                }
            }
        }
        let cache_has_room = self.snippet_cache.len() < SNIPPET_CACHE_LIMIT;
        let module = snippet_vm_module(compiled);
        let slot = if let Some(id) = self.snippet_free_slots.pop() {
            self.replace_snippet_module_slot(id, module);
            id
        } else {
            self.push_snippet_module_slot(module)
        };
        if cache_has_room {
            self.snippet_clock += 1;
            self.snippet_cache.insert(
                key,
                SnippetCacheEntry {
                    module: slot,
                    kind,
                    last_used: self.snippet_clock,
                    active: 0,
                },
            );
            Ok((slot, true))
        } else {
            Ok((slot, false))
        }
    }

    pub(crate) fn call_snippet_function(
        &mut self,
        module: ModuleId,
        func_id: FuncId,
        state: Box<SnippetState>,
    ) -> Result<Value, StepError> {
        if self.call_depth >= self.max_call_depth {
            return Err(self.bsl_message_error(format!(
                "Превышена максимальная глубина вызовов ({})",
                self.max_call_depth
            )));
        }
        self.call_depth += 1;
        let result = self.call_snippet_function_inner(module, func_id, state);
        self.call_depth -= 1;
        result
    }

    fn call_snippet_function_inner(
        &mut self,
        module: ModuleId,
        func_id: FuncId,
        state: Box<SnippetState>,
    ) -> Result<Value, StepError> {
        let (register_count, slot_count, entry_pc) =
            self.snippet_function_shape(module, func_id)?;
        let root_frame = state.root_frame;
        if let Some(entry) = self
            .snippet_cache
            .values_mut()
            .find(|entry| entry.module == module)
        {
            entry.active += 1;
        }
        let result = {
            let this = self.frames.get(root_frame).and_then(|frame| frame.this);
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
            frame.regs.clear();
            frame.regs.resize(register_count, Value::undefined());
            frame.slots.clear();
            frame
                .slots
                .resize(slot_count, SlotStorage::Value(Value::undefined()));
            frame.snippet = Some(state);
            self.frames.push(frame);
            self.run_frame_loop()
        };
        if let Some(entry) = self
            .snippet_cache
            .values_mut()
            .find(|entry| entry.module == module)
        {
            entry.active = entry.active.saturating_sub(1);
        }
        result
    }

    fn current_snippet_binding(&self, frame_index: usize, key: &str) -> Option<EvalBinding> {
        self.frames
            .get(frame_index)
            .and_then(|frame| frame.snippet.as_deref())
            .and_then(|state| state.bindings.get(key).copied())
    }

    fn set_snippet_binding(&mut self, frame_index: usize, key: String, binding: EvalBinding) {
        if let Some(state) = self
            .frames
            .get_mut(frame_index)
            .and_then(|frame| frame.snippet.as_deref_mut())
        {
            state.bindings.insert(key, binding);
        }
    }

    fn find_snippet_cell(&self, frame_index: usize, key: &str) -> Option<ObjId> {
        let mut current = Some(frame_index);
        while let Some(index) = current {
            let Some(state) = self
                .frames
                .get(index)
                .and_then(|frame| frame.snippet.as_deref())
            else {
                break;
            };
            if let Some(&cell) = state.locals.get(key) {
                return Some(cell);
            }
            current = state.parent_frame;
        }
        None
    }

    fn get_binding_value(
        &mut self,
        frame_index: usize,
        name: &str,
        binding: EvalBinding,
    ) -> Result<Option<Value>, StepError> {
        let root = self.root_frame(frame_index);
        match binding {
            EvalBinding::Cell(cell) => {
                let value = self
                    .runtime
                    .ref_get(Value::ref_value(cell))
                    .map_err(|error| self.runtime_step_error(error))?;
                Ok(Some(value))
            }
            EvalBinding::FrameSlot(slot) => {
                let value = self
                    .read_local_slot(root, slot)
                    .map_err(|error| self.runtime_step_error(error))?;
                Ok(Some(value))
            }
            EvalBinding::GlobalSlot { module, slot } => {
                let value = self
                    .read_global_slot_for_frame(root, module, slot)
                    .map_err(|error| self.runtime_step_error(error))?;
                Ok(Some(value))
            }
            EvalBinding::Imported(module) => Ok(Some(self.runtime.alloc_module_ref(module))),
            EvalBinding::This => Ok(Some(self.frame_this(root).unwrap_or_else(Value::undefined))),
            EvalBinding::GlobalProperty => Ok(self.runtime.global_property(name).ok()),
        }
    }

    pub(crate) fn read_eval_name(
        &mut self,
        frame_index: usize,
        name: &str,
    ) -> Result<Value, StepError> {
        let key = bsl_runtime::ops::lower_name(name).into_owned();
        if let Some(binding) = self.current_snippet_binding(frame_index, &key) {
            if let Some(value) = self.get_binding_value(frame_index, name, binding)? {
                return Ok(value);
            }
        }
        if let Some(cell) = self.find_snippet_cell(frame_index, &key) {
            self.set_snippet_binding(frame_index, key, EvalBinding::Cell(cell));
            return self
                .runtime
                .ref_get(Value::ref_value(cell))
                .map_err(|error| self.runtime_step_error(error));
        }
        let root = self.root_frame(frame_index);
        let module = self.frame_module(root)?;
        if let Some(slot) = self.find_frame_local_slot(root, name) {
            let value = self
                .read_local_slot(root, slot)
                .map_err(|error| self.runtime_step_error(error))?;
            self.set_snippet_binding(frame_index, key, EvalBinding::FrameSlot(slot));
            return Ok(value);
        }
        if let Some(slot) = self.find_module_global_slot(module, name) {
            let value = self
                .read_global_slot_for_frame(root, module, slot)
                .map_err(|error| self.runtime_step_error(error))?;
            self.set_snippet_binding(frame_index, key, EvalBinding::GlobalSlot { module, slot });
            return Ok(value);
        }
        if let Some(imported) = self.imported_module_id(module, name) {
            self.set_snippet_binding(frame_index, key, EvalBinding::Imported(imported));
            return Ok(self.runtime.alloc_module_ref(imported));
        }
        if key == "этотобъект" {
            self.set_snippet_binding(frame_index, key, EvalBinding::This);
            return Ok(self.frame_this(root).unwrap_or_else(Value::undefined));
        }
        if let Ok(value) = self.runtime.global_property(name) {
            self.set_snippet_binding(frame_index, key, EvalBinding::GlobalProperty);
            return Ok(value);
        }
        Err(self.bsl_message_error(format!("Неизвестный идентификатор: {name}")))
    }

    fn lookup_eval_name_inner(
        &mut self,
        frame_index: usize,
        name: &str,
    ) -> Result<Option<Value>, StepError> {
        let key = bsl_runtime::ops::lower_name(name).into_owned();
        if let Some(binding) = self.current_snippet_binding(frame_index, &key) {
            if let Some(value) = self.get_binding_value(frame_index, name, binding)? {
                return Ok(Some(value));
            }
        }
        if let Some(cell) = self.find_snippet_cell(frame_index, &key) {
            self.set_snippet_binding(frame_index, key, EvalBinding::Cell(cell));
            let value = self
                .runtime
                .ref_get(Value::ref_value(cell))
                .map_err(|error| self.runtime_step_error(error))?;
            return Ok(Some(value));
        }
        let root = self.root_frame(frame_index);
        let module = self.frame_module(root)?;
        if let Some(slot) = self.find_frame_local_slot(root, name) {
            let value = self
                .read_local_slot(root, slot)
                .map_err(|error| self.runtime_step_error(error))?;
            self.set_snippet_binding(frame_index, key, EvalBinding::FrameSlot(slot));
            return Ok(Some(value));
        }
        if let Some(slot) = self.find_module_global_slot(module, name) {
            let value = self
                .read_global_slot_for_frame(root, module, slot)
                .map_err(|error| self.runtime_step_error(error))?;
            self.set_snippet_binding(frame_index, key, EvalBinding::GlobalSlot { module, slot });
            return Ok(Some(value));
        }
        if let Some(imported) = self.imported_module_id(module, name) {
            self.set_snippet_binding(frame_index, key, EvalBinding::Imported(imported));
            return Ok(Some(self.runtime.alloc_module_ref(imported)));
        }
        if key == "этотобъект" {
            self.set_snippet_binding(frame_index, key, EvalBinding::This);
            return Ok(Some(self.frame_this(root).unwrap_or_else(Value::undefined)));
        }
        if let Ok(value) = self.runtime.global_property(name) {
            self.set_snippet_binding(frame_index, key, EvalBinding::GlobalProperty);
            return Ok(Some(value));
        }
        Ok(None)
    }

    fn cached_structural_binding(&self, frame_index: usize, key: &str) -> Option<EvalBinding> {
        self.current_snippet_binding(frame_index, key)
            .filter(|binding| {
                matches!(
                    binding,
                    EvalBinding::Cell(_)
                        | EvalBinding::FrameSlot(_)
                        | EvalBinding::GlobalSlot { .. }
                )
            })
    }

    fn find_existing_binding(
        &mut self,
        frame_index: usize,
        name: &str,
        key: &str,
    ) -> Result<Option<EvalBinding>, StepError> {
        if let Some(binding) = self.cached_structural_binding(frame_index, key) {
            return Ok(Some(binding));
        }
        if let Some(cell) = self.find_snippet_cell(frame_index, key) {
            let binding = EvalBinding::Cell(cell);
            self.set_snippet_binding(frame_index, key.to_string(), binding);
            return Ok(Some(binding));
        }
        let root = self.root_frame(frame_index);
        let module = self.frame_module(root)?;
        if let Some(slot) = self.find_frame_local_slot(root, name) {
            let binding = EvalBinding::FrameSlot(slot);
            self.set_snippet_binding(frame_index, key.to_string(), binding);
            return Ok(Some(binding));
        }
        if let Some(slot) = self.find_module_global_slot(module, name) {
            let binding = EvalBinding::GlobalSlot { module, slot };
            self.set_snippet_binding(frame_index, key.to_string(), binding);
            return Ok(Some(binding));
        }
        Ok(None)
    }

    fn write_binding_value(
        &mut self,
        frame_index: usize,
        binding: EvalBinding,
        value: Value,
    ) -> Result<(), StepError> {
        let root = self.root_frame(frame_index);
        match binding {
            EvalBinding::Cell(cell) => self
                .runtime
                .ref_set(Value::ref_value(cell), value)
                .map_err(|error| self.runtime_step_error(error)),
            EvalBinding::FrameSlot(slot) => self
                .write_local_slot(root, slot, value)
                .map_err(|error| self.runtime_step_error(error)),
            EvalBinding::GlobalSlot { module, slot } => self
                .write_global_slot_for_frame(root, module, slot, value)
                .map_err(|error| self.runtime_step_error(error)),
            EvalBinding::Imported(_) | EvalBinding::This | EvalBinding::GlobalProperty => Err(
                StepError::Internal("Некорректная привязка для записи".to_string()),
            ),
        }
    }

    pub(crate) fn write_eval_name(
        &mut self,
        frame_index: usize,
        name: &str,
        value: Value,
    ) -> Result<(), StepError> {
        let key = bsl_runtime::ops::lower_name(name).into_owned();
        if let Some(binding) = self.find_existing_binding(frame_index, name, &key)? {
            return self.write_binding_value(frame_index, binding, value);
        }
        let cell = self.runtime.make_ref_cell(value);
        let Some(state) = self
            .frames
            .get_mut(frame_index)
            .and_then(|frame| frame.snippet.as_deref_mut())
        else {
            return Err(StepError::Internal("Кадр сниппета не найден".to_string()));
        };
        state.locals.insert(key.clone(), cell);
        state.bindings.insert(key, EvalBinding::Cell(cell));
        Ok(())
    }

    pub(crate) fn ref_eval_name(
        &mut self,
        frame_index: usize,
        name: &str,
    ) -> Result<Value, StepError> {
        let key = bsl_runtime::ops::lower_name(name).into_owned();
        let Some(binding) = self.find_existing_binding(frame_index, name, &key)? else {
            // Read-only fallbacks (global properties, imported modules,
            // ЭтотОбъект) cannot be aliased; pass their value through a
            // temporary cell so dynamic calls still work. Unknown names fail
            // with the canonical identifier error.
            let value = self.read_eval_name(frame_index, name)?;
            let cell = self.runtime.make_ref_cell(value);
            return Ok(Value::ref_value(cell));
        };
        let root = self.root_frame(frame_index);
        match binding {
            EvalBinding::Cell(cell) => Ok(Value::ref_value(cell)),
            EvalBinding::FrameSlot(slot) => self
                .ref_make_local_slot(root, slot)
                .map_err(|error| self.runtime_step_error(error)),
            EvalBinding::GlobalSlot { module, slot } => self
                .ref_make_global_slot_for_frame(root, module, slot)
                .map_err(|error| self.runtime_step_error(error)),
            EvalBinding::Imported(_) | EvalBinding::This | EvalBinding::GlobalProperty => Err(
                StepError::Internal("Некорректная привязка для ссылки".to_string()),
            ),
        }
    }

    pub(crate) fn declare_eval_name(
        &mut self,
        frame_index: usize,
        name: &str,
    ) -> Result<(), StepError> {
        let key = bsl_runtime::ops::lower_name(name).into_owned();
        if self
            .find_existing_binding(frame_index, name, &key)?
            .is_some()
        {
            return Ok(());
        }
        let cell = self.runtime.make_ref_cell(Value::undefined());
        let Some(state) = self
            .frames
            .get_mut(frame_index)
            .and_then(|frame| frame.snippet.as_deref_mut())
        else {
            return Err(StepError::Internal("Кадр сниппета не найден".to_string()));
        };
        state.locals.insert(key.clone(), cell);
        state.bindings.insert(key, EvalBinding::Cell(cell));
        Ok(())
    }

    fn is_callable_value(&self, value: Value) -> bool {
        let Some(object_id) = value.as_obj() else {
            return false;
        };
        matches!(
            self.runtime().heap.get(object_id),
            Ok(HeapObject::BoundMethod { .. }) | Ok(HeapObject::Callable(_))
        )
    }

    pub(crate) fn eval_name_call(
        &mut self,
        frame_index: usize,
        name: &str,
        args: &[Value],
    ) -> Result<Value, StepError> {
        let key = bsl_runtime::ops::lower_name(name).into_owned();
        let root = self.root_frame(frame_index);
        let module = self.frame_module(root)?;
        let cached_call = self
            .frames
            .get(frame_index)
            .and_then(|frame| frame.snippet.as_deref())
            .and_then(|state| state.calls.get(&key).copied());
        let module_function = match cached_call {
            Some(EvalCallCache::ModuleFunction(func_id)) => Some(func_id),
            Some(EvalCallCache::NotModuleFunction) => None,
            None => {
                let found = self.find_callable_module_function(module, name);
                let entry = match found {
                    Some(func_id) => EvalCallCache::ModuleFunction(func_id),
                    None => EvalCallCache::NotModuleFunction,
                };
                if let Some(state) = self
                    .frames
                    .get_mut(frame_index)
                    .and_then(|frame| frame.snippet.as_deref_mut())
                {
                    state.calls.insert(key.clone(), entry);
                }
                found
            }
        };
        if let Some(func_id) = module_function {
            let this = self.frame_this(root);
            return self.call_function_with_this(module, func_id, args, this);
        }
        if let Some(value) = self.lookup_eval_name_inner(frame_index, name)? {
            if self.is_callable_value(value) {
                return self.invoke_dynamic_callee(frame_index, value, args);
            }
        }
        let lower = bsl_runtime::ops::lower_name(name);
        if matches!(lower.as_ref(), "вычислить" | "eval") {
            if args.len() != 1 {
                return Err(self.bsl_message_error(format!(
                    "Неверное количество аргументов '{}': передано {}, ожидается 1",
                    name,
                    args.len()
                )));
            }
            let source = self.eval_source_text(args[0], name)?;
            return self.eval_expression_text(frame_index, &source);
        }
        self.call_global_lower(frame_index, lower.as_ref(), args)
    }
}
