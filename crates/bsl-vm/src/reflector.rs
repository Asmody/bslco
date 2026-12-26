use bsl_runtime::{Decimal, HeapObject, Runtime, RuntimeError, UnOp, Value};
use bsl_semantics::ModuleId;
use bsl_syntax::{Annotation, AnnotationParam, AnnotationValue, Expr, UnaryOp};

use crate::vm::Vm;

struct ParamMeta {
    name: String,
    annotations: Vec<Annotation>,
}

struct MethodMeta {
    name: String,
    annotations: Vec<Annotation>,
    params: Vec<ParamMeta>,
}

struct GlobalMeta {
    name: String,
    annotations: Vec<Annotation>,
}

pub(crate) fn call_reflector_method(
    vm: &mut Vm,
    _frame_index: usize,
    name: &str,
    args: &[Value],
) -> Result<Value, crate::vm::StepError> {
    let args = match vm.runtime_mut().deref_args(args) {
        Ok(args) => args,
        Err(error) => return Err(vm.runtime_step_error(error)),
    };
    match name.to_lowercase().as_str() {
        "получитьтаблицуметодов" => {
            if args.len() != 1 {
                return Err(vm.bsl_message_error(format!(
                    "Неверное количество аргументов метода '{name}': передано {}, ожидается 1",
                    args.len()
                )));
            }
            let target = args[0];
            let module = match reflector_target_module(vm, target) {
                Some(module) => module,
                None => {
                    let actual = bsl_runtime::type_name(&vm.runtime().heap, target);
                    return Err(vm.bsl_message_error(format!(
                        "Ожидался объект сценария или модуль, получен {actual}"
                    )));
                }
            };
            let methods = reflector_methods_metadata(vm, module);
            let result = build_methods_table(vm.runtime_mut(), &methods);
            match result {
                Ok(value) => Ok(value),
                Err(error) => Err(vm.runtime_step_error(error)),
            }
        }
        "получитьтаблицусвойств" => {
            if args.is_empty() || args.len() > 2 {
                return Err(vm.bsl_message_error(format!(
                    "Неверное количество аргументов метода '{name}': передано {}, ожидается от 1 до 2",
                    args.len()
                )));
            }
            let target = args[0];
            let include_all = if let Some(arg) = args.get(1).copied() {
                match vm.runtime().to_bool(arg) {
                    Ok(value) => value,
                    Err(error) => return Err(vm.runtime_step_error(error)),
                }
            } else {
                false
            };
            if let Some(values) = reflector_enum_values(vm, target) {
                let result = build_enum_properties_table(vm.runtime_mut(), &values);
                return match result {
                    Ok(value) => Ok(value),
                    Err(error) => Err(vm.runtime_step_error(error)),
                };
            }
            let module = match reflector_target_module(vm, target) {
                Some(module) => module,
                None => {
                    let actual = bsl_runtime::type_name(&vm.runtime().heap, target);
                    return Err(vm.bsl_message_error(format!(
                        "Ожидался объект сценария, модуль или перечисление, получен {actual}"
                    )));
                }
            };
            let globals = reflector_globals_metadata(vm, module, include_all);
            let result = build_properties_table(vm.runtime_mut(), &globals);
            match result {
                Ok(value) => Ok(value),
                Err(error) => Err(vm.runtime_step_error(error)),
            }
        }
        _ => Err(vm.bsl_message_error(format!("Неизвестный метод рефлектора: {name}"))),
    }
}

fn reflector_target_module(vm: &Vm, target: Value) -> Option<ModuleId> {
    let id = target.as_obj()?;
    match vm.runtime().heap.get(id).ok()? {
        HeapObject::ScriptInstance { module, .. } => Some(*module),
        HeapObject::ModuleRef(module) => Some(*module),
        _ => None,
    }
}

fn reflector_enum_values(vm: &Vm, target: Value) -> Option<Vec<String>> {
    let id = target.as_obj()?;
    match vm.runtime().heap.get(id).ok()? {
        HeapObject::EnumType { values, .. } => Some(values.clone()),
        _ => None,
    }
}

fn reflector_methods_metadata(vm: &Vm, module: ModuleId) -> Vec<MethodMeta> {
    let Some(module) = vm.program().module(module) else {
        return Vec::new();
    };
    module
        .bytecode
        .functions
        .iter()
        .filter(|function| function.symbol.is_some() && !function.name.starts_with('$'))
        .map(|function| MethodMeta {
            name: function.name.clone(),
            annotations: function.annotations.clone(),
            params: function
                .params
                .iter()
                .map(|param| ParamMeta {
                    name: param.name.clone(),
                    annotations: param.annotations.clone(),
                })
                .collect(),
        })
        .collect()
}

fn reflector_globals_metadata(vm: &Vm, module: ModuleId, include_all: bool) -> Vec<GlobalMeta> {
    let Some(module) = vm.program().module(module) else {
        return Vec::new();
    };
    module
        .bytecode
        .globals
        .iter()
        .filter(|global| include_all || global.export)
        .map(|global| GlobalMeta {
            name: global.name.clone(),
            annotations: global.annotations.clone(),
        })
        .collect()
}

fn reflection_table(runtime: &mut Runtime, columns: &[&str]) -> Result<Value, RuntimeError> {
    let table = runtime.new_object("ТаблицаЗначений", &[])?;
    let columns_value = runtime.member_get(table, "Колонки")?;
    for column in columns {
        let name = runtime.alloc_string(column);
        runtime.call_method(columns_value, "Добавить", &[name])?;
    }
    Ok(table)
}

fn build_methods_table(
    runtime: &mut Runtime,
    methods: &[MethodMeta],
) -> Result<Value, RuntimeError> {
    let table = reflection_table(runtime, &["Имя", "Аннотации", "Параметры"])?;
    for method in methods {
        let row = runtime.call_method(table, "Добавить", &[])?;
        let name = runtime.alloc_string(&method.name);
        runtime.member_set(row, "Имя", name)?;
        let annotations = build_annotations_table(runtime, &method.annotations)?;
        runtime.member_set(row, "Аннотации", annotations)?;
        let params = build_params_table(runtime, &method.params)?;
        runtime.member_set(row, "Параметры", params)?;
    }
    Ok(table)
}

fn build_properties_table(
    runtime: &mut Runtime,
    globals: &[GlobalMeta],
) -> Result<Value, RuntimeError> {
    let table = reflection_table(runtime, &["Имя", "Аннотации"])?;
    for global in globals {
        let row = runtime.call_method(table, "Добавить", &[])?;
        let name = runtime.alloc_string(&global.name);
        runtime.member_set(row, "Имя", name)?;
        let annotations = build_annotations_table(runtime, &global.annotations)?;
        runtime.member_set(row, "Аннотации", annotations)?;
    }
    Ok(table)
}

fn build_enum_properties_table(
    runtime: &mut Runtime,
    values: &[String],
) -> Result<Value, RuntimeError> {
    let table = reflection_table(runtime, &["Имя"])?;
    for value in values {
        let row = runtime.call_method(table, "Добавить", &[])?;
        let name = runtime.alloc_string(value);
        runtime.member_set(row, "Имя", name)?;
    }
    Ok(table)
}

fn build_params_table(runtime: &mut Runtime, params: &[ParamMeta]) -> Result<Value, RuntimeError> {
    let table = reflection_table(runtime, &["Имя", "Аннотации"])?;
    for param in params {
        let row = runtime.call_method(table, "Добавить", &[])?;
        let name = runtime.alloc_string(&param.name);
        runtime.member_set(row, "Имя", name)?;
        let annotations = build_annotations_table(runtime, &param.annotations)?;
        runtime.member_set(row, "Аннотации", annotations)?;
    }
    Ok(table)
}

fn build_annotations_table(
    runtime: &mut Runtime,
    annotations: &[Annotation],
) -> Result<Value, RuntimeError> {
    let table = reflection_table(runtime, &["Имя", "Параметры"])?;
    for annotation in annotations {
        let row = runtime.call_method(table, "Добавить", &[])?;
        let name = runtime.alloc_string(&annotation.name.name);
        runtime.member_set(row, "Имя", name)?;
        let params = build_annotation_params_table(runtime, &annotation.params)?;
        runtime.member_set(row, "Параметры", params)?;
    }
    Ok(table)
}

fn build_annotation_params_table(
    runtime: &mut Runtime,
    params: &[AnnotationParam],
) -> Result<Value, RuntimeError> {
    let table = reflection_table(runtime, &["Имя", "Значение"])?;
    for param in params {
        let row = runtime.call_method(table, "Добавить", &[])?;
        let name = match &param.name {
            Some(ident) => runtime.alloc_string(&ident.name),
            None => Value::undefined(),
        };
        runtime.member_set(row, "Имя", name)?;
        let value = match &param.value {
            None => Value::undefined(),
            Some(AnnotationValue::Annotation(inner)) => {
                let annotation_table =
                    build_annotations_table(runtime, std::slice::from_ref(inner.as_ref()))?;
                runtime.index_get(annotation_table, Value::int(0))?
            }
            Some(AnnotationValue::Expr(expr)) => eval_annotation_expr(runtime, expr)?,
        };
        runtime.member_set(row, "Значение", value)?;
    }
    Ok(table)
}

fn eval_annotation_expr(runtime: &mut Runtime, expr: &Expr) -> Result<Value, RuntimeError> {
    match expr {
        Expr::Number { raw, .. } => decode_number_expr(runtime, raw),
        Expr::String { raw, .. } => {
            let text = bsl_runtime::decode_string_literal(raw)?;
            Ok(runtime.alloc_string(&text))
        }
        Expr::Date { raw, .. } => match crate::vm::parse_date_literal(raw) {
            Ok(crate::vm::DateLiteral::Empty) => Ok(Value::empty_date()),
            Ok(crate::vm::DateLiteral::Date(seconds)) => Ok(Value::date(seconds)),
            Err(message) => Err(RuntimeError::Bsl(message)),
        },
        Expr::Bool { value, .. } => Ok(Value::bool(*value)),
        Expr::Undefined { .. } => Ok(Value::undefined()),
        Expr::Null { .. } => Ok(Value::null()),
        Expr::Omitted { .. } => Ok(Value::undefined()),
        Expr::Unary { op, operand, .. } => {
            let inner = eval_annotation_expr(runtime, operand)?;
            let runtime_op = match op {
                UnaryOp::Plus => UnOp::Plus,
                UnaryOp::Minus => UnOp::Minus,
                UnaryOp::Not => UnOp::Not,
            };
            runtime.unary(runtime_op, inner)
        }
        _ => Ok(Value::undefined()),
    }
}

fn decode_number_expr(runtime: &mut Runtime, raw: &str) -> Result<Value, RuntimeError> {
    let text = raw.trim();
    let plain_integer = !text.contains('.') && !text.contains('e') && !text.contains('E');
    if plain_integer {
        if let Ok(value) = text.parse::<i64>() {
            return Ok(Value::int(value));
        }
    }
    let decimal = Decimal::parse(text)?;
    Ok(runtime.alloc_decimal(decimal))
}
