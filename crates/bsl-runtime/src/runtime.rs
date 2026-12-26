use crate::collections;
use crate::decimal::Decimal;
use crate::error::RuntimeError;
use crate::heap::{CallableValue, Heap, HeapObject, HostId, IteratorState, RefTarget};
use crate::ops;
use crate::value::{ObjId, Value, ValueTag};

/// Implementation of an object provided by the host (for example, a runtime
/// context or test harness helper). Host objects are GC leaves and must not
/// store heap `Value`s across calls.
pub trait HostObject {
    fn type_name(&self) -> &str;
    fn get_member(&mut self, heap: &mut Heap, name: &str) -> Option<Value>;
    fn set_member(
        &mut self,
        heap: &mut Heap,
        name: &str,
        value: Value,
    ) -> Result<(), RuntimeError>;
    fn call_method(
        &mut self,
        heap: &mut Heap,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError>;
}

/// Runtime state shared by the VM and native code: the heap and the host
/// object table. Allocation helpers never collect; GC only runs through
/// explicit [`Heap::collect`] calls at VM safepoints.
pub struct Runtime {
    pub heap: Heap,
    pub(crate) hosts: Vec<Box<dyn HostObject>>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}

impl Runtime {
    pub fn new() -> Self {
        Self {
            heap: Heap::new(),
            hosts: Vec::new(),
        }
    }

    pub fn alloc_string(&mut self, s: &str) -> Value {
        self.alloc_string_utf16(crate::encode_utf16(s))
    }

    pub fn alloc_string_utf16(&mut self, units: Vec<u16>) -> Value {
        let id = self.heap.alloc(HeapObject::String(units));
        Value::string(id)
    }

    pub fn alloc_decimal(&mut self, value: Decimal) -> Value {
        let id = self.heap.alloc(HeapObject::Decimal(value));
        Value::decimal(id)
    }

    pub fn alloc_array(&mut self, items: Vec<Value>) -> Value {
        let id = self.heap.alloc(HeapObject::Array(items));
        Value::obj(id)
    }

    pub fn alloc_structure(&mut self) -> Value {
        let id = self.heap.alloc(HeapObject::Structure(Vec::new()));
        Value::obj(id)
    }

    pub fn alloc_map(&mut self) -> Value {
        let id = self.heap.alloc(HeapObject::Map(Vec::new()));
        Value::obj(id)
    }

    pub fn alloc_callable(&mut self, callable: CallableValue) -> Value {
        let id = self.heap.alloc(HeapObject::Callable(callable));
        Value::obj(id)
    }

    pub fn alloc_module_ref(&mut self, module: u32) -> Value {
        let id = self.heap.alloc(HeapObject::ModuleRef(module));
        Value::obj(id)
    }

    pub fn add_host(&mut self, host: Box<dyn HostObject>) -> Value {
        let host_id = self.hosts.len() as HostId;
        let stored_type_name = host.type_name().to_string();
        self.hosts.push(host);
        let id = self.heap.alloc(HeapObject::Host {
            id: host_id,
            type_name: stored_type_name,
        });
        Value::obj(id)
    }

    pub fn host_type_name(&self, id: HostId) -> Option<&str> {
        self.hosts.get(id as usize).map(|host| host.type_name())
    }

    pub fn to_bool(&self, value: Value) -> Result<bool, RuntimeError> {
        ops::to_bool(&self.heap, value)
    }

    pub fn member_get(&mut self, object: Value, name: &str) -> Result<Value, RuntimeError> {
        let object_id = match object.tag() {
            ValueTag::Obj => object.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, object),
                })
            }
        };
        enum MemberKind {
            Array,
            Structure,
            Map,
            Host(HostId),
            Other,
        }
        let kind = match self.heap.get(object_id)? {
            HeapObject::Array(_) => MemberKind::Array,
            HeapObject::Structure(_) => MemberKind::Structure,
            HeapObject::Map(_) => MemberKind::Map,
            HeapObject::Host { id, .. } => MemberKind::Host(*id),
            _ => MemberKind::Other,
        };
        match kind {
            MemberKind::Array => {
                if collections::is_array_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            MemberKind::Structure => {
                if let Some(value) = collections::structure_get_field(&self.heap, object_id, name)? {
                    return Ok(value);
                }
                if collections::is_structure_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            MemberKind::Map => {
                if collections::is_map_method(name) {
                    Ok(self.make_bound_method(object, name))
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            MemberKind::Host(host_id) => {
                let found = {
                    let Runtime { heap, hosts, .. } = self;
                    let host = hosts.get_mut(host_id as usize).ok_or_else(|| {
                        RuntimeError::Host(format!("Внешний объект {host_id} не найден"))
                    })?;
                    host.get_member(heap, name)
                };
                if let Some(value) = found {
                    Ok(value)
                } else {
                    Ok(self.make_bound_method(object, name))
                }
            }
            MemberKind::Other => Err(RuntimeError::UnknownMember(name.to_string())),
        }
    }

    pub fn member_set(
        &mut self,
        object: Value,
        name: &str,
        value: Value,
    ) -> Result<(), RuntimeError> {
        let object_id = match object.tag() {
            ValueTag::Obj => object.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, object),
                })
            }
        };
        enum SetKind {
            Structure,
            Host(HostId),
            Other,
        }
        let kind = match self.heap.get(object_id)? {
            HeapObject::Structure(_) => SetKind::Structure,
            HeapObject::Host { id, .. } => SetKind::Host(*id),
            _ => SetKind::Other,
        };
        match kind {
            SetKind::Structure => {
                collections::structure_set_field(&mut self.heap, object_id, name, value)
            }
            SetKind::Host(host_id) => {
                let Runtime { heap, hosts, .. } = self;
                let host = hosts.get_mut(host_id as usize).ok_or_else(|| {
                    RuntimeError::Host(format!("Внешний объект {host_id} не найден"))
                })?;
                host.set_member(heap, name, value)
            }
            SetKind::Other => Err(RuntimeError::TypeMismatch {
                expected: "Структура",
                actual: ops::type_name(&self.heap, object),
            }),
        }
    }

    pub fn index_get(&mut self, object: Value, index: Value) -> Result<Value, RuntimeError> {
        match object.tag() {
            ValueTag::Str => {
                let numeric_index = ops::index_to_i64(&self.heap, index)?;
                let unit = {
                    let units = ops::string_units(&self.heap, object)?;
                    let position = ops::one_based_position(numeric_index, units.len())?;
                    units[position]
                };
                Ok(self.alloc_string_utf16(vec![unit]))
            }
            ValueTag::Obj => {
                let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                enum IndexKind {
                    Array,
                    Structure,
                    Map,
                    Other,
                }
                let kind = match self.heap.get(object_id)? {
                    HeapObject::Array(_) => IndexKind::Array,
                    HeapObject::Structure(_) => IndexKind::Structure,
                    HeapObject::Map(_) => IndexKind::Map,
                    _ => IndexKind::Other,
                };
                match kind {
                    IndexKind::Array => {
                        collections::array_index_get(&self.heap, object_id, index)
                    }
                    IndexKind::Structure => {
                        let key = ops::decode_string(&self.heap, index)?;
                        Ok(collections::structure_get_field(&self.heap, object_id, &key)?
                            .unwrap_or(Value::undefined()))
                    }
                    IndexKind::Map => Ok(collections::map_find(&self.heap, object_id, index)?
                        .unwrap_or(Value::undefined())),
                    IndexKind::Other => Err(RuntimeError::TypeMismatch {
                        expected: "Массив, Структура или Соответствие",
                        actual: ops::type_name(&self.heap, object),
                    }),
                }
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Массив или Строка",
                actual: ops::type_name(&self.heap, object),
            }),
        }
    }

    pub fn index_set(
        &mut self,
        object: Value,
        index: Value,
        value: Value,
    ) -> Result<(), RuntimeError> {
        match object.tag() {
            ValueTag::Str => Err(RuntimeError::Unsupported(
                "Изменение строки не поддерживается".to_string(),
            )),
            ValueTag::Obj => {
                let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                enum IndexKind {
                    Array,
                    Structure,
                    Map,
                    Other,
                }
                let kind = match self.heap.get(object_id)? {
                    HeapObject::Array(_) => IndexKind::Array,
                    HeapObject::Structure(_) => IndexKind::Structure,
                    HeapObject::Map(_) => IndexKind::Map,
                    _ => IndexKind::Other,
                };
                match kind {
                    IndexKind::Array => {
                        collections::array_index_set(&mut self.heap, object_id, index, value)
                    }
                    IndexKind::Structure => {
                        let key = ops::decode_string(&self.heap, index)?;
                        collections::structure_set_field(&mut self.heap, object_id, &key, value)
                    }
                    IndexKind::Map => collections::map_set(&mut self.heap, object_id, index, value),
                    IndexKind::Other => Err(RuntimeError::TypeMismatch {
                        expected: "Массив, Структура или Соответствие",
                        actual: ops::type_name(&self.heap, object),
                    }),
                }
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Массив, Структура или Соответствие",
                actual: ops::type_name(&self.heap, object),
            }),
        }
    }

    pub fn call_method(
        &mut self,
        receiver: Value,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let object_id = match receiver.tag() {
            ValueTag::Obj => receiver.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, receiver),
                })
            }
        };
        enum CallKind {
            Array,
            Structure,
            Map,
            Host(HostId),
            Other,
        }
        let kind = match self.heap.get(object_id)? {
            HeapObject::Array(_) => CallKind::Array,
            HeapObject::Structure(_) => CallKind::Structure,
            HeapObject::Map(_) => CallKind::Map,
            HeapObject::Host { id, .. } => CallKind::Host(*id),
            _ => CallKind::Other,
        };
        match kind {
            CallKind::Array => collections::call_array_method(self, object_id, name, args),
            CallKind::Structure => collections::call_structure_method(self, object_id, name, args),
            CallKind::Map => collections::call_map_method(self, object_id, name, args),
            CallKind::Host(host_id) => {
                let Runtime { heap, hosts, .. } = self;
                let host = hosts.get_mut(host_id as usize).ok_or_else(|| {
                    RuntimeError::Host(format!("Внешний объект {host_id} не найден"))
                })?;
                host.call_method(heap, name, args)
            }
            CallKind::Other => Err(RuntimeError::UnknownMethod(name.to_string())),
        }
    }

    pub fn call_builtin(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        match name.to_lowercase().as_str() {
            "типзнч" => {
                let arg = single_builtin_arg(name, args)?;
                let label = ops::type_name(&self.heap, arg);
                Ok(self.alloc_string(&label))
            }
            "строка" => {
                let arg = single_builtin_arg(name, args)?;
                let rendered = ops::value_to_string(&self.heap, arg)?;
                Ok(self.alloc_string(&rendered))
            }
            "число" => {
                let arg = single_builtin_arg(name, args)?;
                self.builtin_number(arg)
            }
            "стрдлина" => {
                let arg = single_builtin_arg(name, args)?;
                let length = {
                    let units = ops::string_units(&self.heap, arg)?;
                    units.len() as i64
                };
                Ok(Value::int(length))
            }
            _ => Err(RuntimeError::UnknownMethod(name.to_string())),
        }
    }

    pub fn make_ref_cell(&mut self, value: Value) -> ObjId {
        self.heap.alloc(HeapObject::Ref(RefTarget::Cell(value)))
    }

    pub fn make_ref_member(&mut self, object: Value, name: &str) -> ObjId {
        self.heap.alloc(HeapObject::Ref(RefTarget::Member {
            object,
            name: name.to_string(),
        }))
    }

    pub fn make_ref_index(&mut self, object: Value, index: Value) -> ObjId {
        self.heap.alloc(HeapObject::Ref(RefTarget::Index { object, index }))
    }

    pub fn ref_get(&self, reference: Value) -> Result<Value, RuntimeError> {
        if reference.tag() != ValueTag::Ref {
            return Err(RuntimeError::TypeMismatch {
                expected: "Ссылка",
                actual: ops::type_name(&self.heap, reference),
            });
        }
        let id = reference.heap_obj().ok_or(RuntimeError::InvalidHandle)?;
        let target = match self.heap.get(id)? {
            HeapObject::Ref(target) => target.clone(),
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Значение не является ссылкой".to_string(),
                ))
            }
        };
        match target {
            RefTarget::Cell(value) => Ok(value),
            RefTarget::Member { object, name } => match object.tag() {
                ValueTag::Obj => {
                    let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                    match self.heap.get(object_id)? {
                        HeapObject::Structure(_) => {
                            collections::structure_get_field(&self.heap, object_id, &name)?
                                .ok_or_else(|| RuntimeError::UnknownMember(name.clone()))
                        }
                        HeapObject::Host { .. } => Err(RuntimeError::Unsupported(
                            "Чтение свойства внешнего объекта по ссылке не поддерживается"
                                .to_string(),
                        )),
                        _ => Err(RuntimeError::UnknownMember(name.clone())),
                    }
                }
                _ => Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, object),
                }),
            },
            RefTarget::Index { object, index } => match object.tag() {
                ValueTag::Obj => {
                    let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                    match self.heap.get(object_id)? {
                        HeapObject::Array(_) => {
                            collections::array_index_get(&self.heap, object_id, index)
                        }
                        HeapObject::Structure(_) => {
                            let key = ops::decode_string(&self.heap, index)?;
                            Ok(
                                collections::structure_get_field(&self.heap, object_id, &key)?
                                    .unwrap_or(Value::undefined()),
                            )
                        }
                        HeapObject::Map(_) => {
                            Ok(collections::map_find(&self.heap, object_id, index)?
                                .unwrap_or(Value::undefined()))
                        }
                        _ => Err(RuntimeError::TypeMismatch {
                            expected: "Массив, Структура или Соответствие",
                            actual: ops::type_name(&self.heap, object),
                        }),
                    }
                }
                ValueTag::Str => Err(RuntimeError::Unsupported(
                    "Чтение элемента строки по ссылке не поддерживается".to_string(),
                )),
                _ => Err(RuntimeError::TypeMismatch {
                    expected: "Массив или Строка",
                    actual: ops::type_name(&self.heap, object),
                }),
            },
        }
    }

    pub fn ref_set(&mut self, reference: Value, value: Value) -> Result<(), RuntimeError> {
        if reference.tag() != ValueTag::Ref {
            return Err(RuntimeError::TypeMismatch {
                expected: "Ссылка",
                actual: ops::type_name(&self.heap, reference),
            });
        }
        let id = reference.heap_obj().ok_or(RuntimeError::InvalidHandle)?;
        let target = match self.heap.get(id)? {
            HeapObject::Ref(target) => target.clone(),
            _ => {
                return Err(RuntimeError::InvalidOperand(
                    "Значение не является ссылкой".to_string(),
                ))
            }
        };
        match target {
            RefTarget::Cell(_) => match self.heap.get_mut(id)? {
                HeapObject::Ref(target) => {
                    *target = RefTarget::Cell(value);
                    Ok(())
                }
                _ => Err(RuntimeError::InvalidOperand(
                    "Значение не является ссылкой".to_string(),
                )),
            },
            RefTarget::Member { object, name } => self.member_set(object, &name, value),
            RefTarget::Index { object, index } => self.index_set(object, index, value),
        }
    }

    pub fn make_bound_method(&mut self, receiver: Value, name: &str) -> Value {
        let id = self.heap.alloc(HeapObject::BoundMethod {
            receiver,
            name: name.to_string(),
        });
        Value::obj(id)
    }

    pub fn new_object(&mut self, type_name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        let _ = args;
        match type_name.to_lowercase().as_str() {
            "массив" | "array" => Ok(self.alloc_array(Vec::new())),
            "структура" | "structure" => Ok(self.alloc_structure()),
            "соответствие" | "map" => Ok(self.alloc_map()),
            _ => Err(RuntimeError::UnknownType(type_name.to_string())),
        }
    }

    pub fn alloc_iterator(&mut self, collection: Value) -> Result<Value, RuntimeError> {
        let items = match collection.tag() {
            ValueTag::Obj => {
                let object_id = collection.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match self.heap.get(object_id)? {
                    HeapObject::Array(items) => items.clone(),
                    _ => {
                        return Err(RuntimeError::Unsupported(format!(
                            "Итератор не поддерживается для типа {}",
                            ops::type_name(&self.heap, collection)
                        )))
                    }
                }
            }
            _ => {
                return Err(RuntimeError::Unsupported(format!(
                    "Итератор не поддерживается для типа {}",
                    ops::type_name(&self.heap, collection)
                )))
            }
        };
        let id = self.heap.alloc(HeapObject::Iterator(IteratorState {
            items,
            index: 0,
        }));
        Ok(Value::obj(id))
    }

    pub fn iterator_next(&mut self, iterator: Value) -> Result<(Value, bool), RuntimeError> {
        let id = self.iterator_id(iterator)?;
        let state = match self.heap.get_mut(id)? {
            HeapObject::Iterator(state) => state,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Итератор",
                    actual: "Объект".to_string(),
                })
            }
        };
        if state.index >= state.items.len() {
            Ok((Value::undefined(), true))
        } else {
            let value = state.items[state.index];
            state.index += 1;
            Ok((value, false))
        }
    }

    pub fn iterator_close(&mut self, iterator: Value) -> Result<(), RuntimeError> {
        let id = self.iterator_id(iterator)?;
        let state = match self.heap.get_mut(id)? {
            HeapObject::Iterator(state) => state,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Итератор",
                    actual: "Объект".to_string(),
                })
            }
        };
        state.index = state.items.len();
        Ok(())
    }

    pub fn global_property(&self, name: &str) -> Result<Value, RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn iterator_id(&self, iterator: Value) -> Result<ObjId, RuntimeError> {
        if iterator.tag() != ValueTag::Obj {
            return Err(RuntimeError::TypeMismatch {
                expected: "Итератор",
                actual: ops::type_name(&self.heap, iterator),
            });
        }
        let id = iterator.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        match self.heap.get(id)? {
            HeapObject::Iterator(_) => Ok(id),
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Итератор",
                actual: ops::type_name(&self.heap, iterator),
            }),
        }
    }

    fn builtin_number(&mut self, value: Value) -> Result<Value, RuntimeError> {
        match value.tag() {
            ValueTag::Int | ValueTag::Decimal => Ok(value),
            ValueTag::Bool => Ok(Value::int(if value.as_bool().unwrap_or(false) {
                1
            } else {
                0
            })),
            ValueTag::Str => {
                let text = ops::decode_string(&self.heap, value)?;
                let parsed = ops::parse_number_text(text.trim())?;
                Ok(self.alloc_parsed_number(parsed))
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Число или Строка",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }
}

fn single_builtin_arg(name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::InsufficientArguments(name.to_string()));
    }
    if args.len() > 1 {
        return Err(RuntimeError::TypeMismatch {
            expected: "1 аргумент",
            actual: args.len().to_string(),
        });
    }
    Ok(args[0])
}
