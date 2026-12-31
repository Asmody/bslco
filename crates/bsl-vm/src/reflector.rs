use bsl_runtime::table::{append_table_row, new_table_with_columns};
use bsl_runtime::{
    parse_date_literal, parse_number_literal, DateLiteral, HeapObject, NumberLiteral, Runtime,
    RuntimeError, UnOp, Value,
};
use bsl_semantics::ModuleId;
use bsl_syntax::{Annotation, AnnotationParam, AnnotationValue, Expr, UnaryOp};

use crate::vm::Vm;

struct ParamMeta {
    name: String,
    annotations: Vec<Annotation>,
    by_value: bool,
    optional: bool,
    default_thunk: Option<bsl_ir::FuncId>,
}

struct MethodMeta {
    name: String,
    annotations: Vec<Annotation>,
    params: Vec<ParamMeta>,
    is_function: bool,
    export: bool,
}

struct GlobalMeta {
    name: String,
    annotations: Vec<Annotation>,
    export: bool,
}

pub(crate) fn call_reflector_method(
    vm: &mut Vm,
    _frame_index: usize,
    name: &str,
    args: &[Value],
) -> Result<Value, crate::vm::StepError> {
    let args = match vm.runtime_mut().deref_args_cow(args) {
        Ok(args) => args,
        Err(error) => return Err(vm.runtime_step_error(error)),
    };
    match bsl_runtime::ops::lower_name(name).as_str() {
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
            let result = build_methods_table(vm, module, &methods);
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
    let Some(program_module) = vm.program().module(module) else {
        return Vec::new();
    };
    let exported: Vec<String> = program_module
        .exports
        .iter()
        .filter(|export| export.kind == crate::program::VmExportKind::Method)
        .map(|export| export.name.to_lowercase())
        .collect();
    program_module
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
                    by_value: param.by_value,
                    optional: param.optional,
                    default_thunk: param.default_thunk,
                })
                .collect(),
            is_function: function.is_function,
            export: exported.contains(&function.name.to_lowercase()),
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
            export: global.export,
        })
        .collect()
}

fn build_methods_table(
    vm: &mut Vm,
    module: ModuleId,
    methods: &[MethodMeta],
) -> Result<Value, RuntimeError> {
    let table = new_table_with_columns(
        vm.runtime_mut(),
        &[
            "Имя",
            "КоличествоПараметров",
            "ЭтоФункция",
            "Аннотации",
            "Параметры",
            "Экспорт",
        ],
    )?;
    let root_start = vm.transient_roots.len();
    vm.transient_roots.push(table);
    let result = (|| -> Result<Value, RuntimeError> {
        for method in methods {
            let params = build_params_table(vm, module, &method.params)?;
            let runtime = vm.runtime_mut();
            let name = runtime.alloc_string(&method.name);
            let count = Value::int(method.params.len() as i64);
            let is_function = Value::bool(method.is_function);
            let annotations = build_annotations_table(runtime, &method.annotations)?;
            let is_export = Value::bool(method.export);
            append_table_row(
                runtime,
                table,
                vec![name, count, is_function, annotations, params, is_export],
            )?;
        }
        Ok(table)
    })();
    vm.transient_roots.truncate(root_start);
    result
}

fn build_properties_table(
    runtime: &mut Runtime,
    globals: &[GlobalMeta],
) -> Result<Value, RuntimeError> {
    let table = new_table_with_columns(runtime, &["Имя", "Аннотации", "Экспорт"])?;
    for global in globals {
        let name = runtime.alloc_string(&global.name);
        let annotations = build_annotations_table(runtime, &global.annotations)?;
        let is_export = Value::bool(global.export);
        append_table_row(runtime, table, vec![name, annotations, is_export])?;
    }
    Ok(table)
}

fn build_enum_properties_table(
    runtime: &mut Runtime,
    values: &[String],
) -> Result<Value, RuntimeError> {
    let table = new_table_with_columns(runtime, &["Имя"])?;
    for value in values {
        let name = runtime.alloc_string(value);
        append_table_row(runtime, table, vec![name])?;
    }
    Ok(table)
}

fn build_params_table(
    vm: &mut Vm,
    module: ModuleId,
    params: &[ParamMeta],
) -> Result<Value, RuntimeError> {
    let table = new_table_with_columns(
        vm.runtime_mut(),
        &[
            "Имя",
            "ПоЗначению",
            "ЕстьЗначениеПоУмолчанию",
            "ЗначениеПоУмолчанию",
            "Аннотации",
        ],
    )?;
    let root_start = vm.transient_roots.len();
    vm.transient_roots.push(table);
    let result = (|| -> Result<Value, RuntimeError> {
        for param in params {
            let default_value = match param.default_thunk {
                Some(thunk) => match vm.call_function_with_this(module, thunk, &[], None) {
                    Ok(value) => value,
                    Err(_) => Value::undefined(),
                },
                None => Value::undefined(),
            };
            let runtime = vm.runtime_mut();
            let name = runtime.alloc_string(&param.name);
            let by_value = Value::bool(param.by_value);
            let has_default = Value::bool(param.optional);
            let annotations = build_annotations_table(runtime, &param.annotations)?;
            append_table_row(
                runtime,
                table,
                vec![name, by_value, has_default, default_value, annotations],
            )?;
        }
        Ok(table)
    })();
    vm.transient_roots.truncate(root_start);
    result
}

fn append_annotation_row(
    runtime: &mut Runtime,
    table: Value,
    annotation: &Annotation,
) -> Result<Value, RuntimeError> {
    let name = runtime.alloc_string(&annotation.name.name);
    let params = build_annotation_params_table(runtime, &annotation.params)?;
    append_table_row(runtime, table, vec![name, params])
}

fn build_annotations_table(
    runtime: &mut Runtime,
    annotations: &[Annotation],
) -> Result<Value, RuntimeError> {
    let table = new_table_with_columns(runtime, &["Имя", "Параметры"])?;
    for annotation in annotations {
        append_annotation_row(runtime, table, annotation)?;
    }
    Ok(table)
}

fn build_annotation_row(
    runtime: &mut Runtime,
    annotation: &Annotation,
) -> Result<Value, RuntimeError> {
    let table = new_table_with_columns(runtime, &["Имя", "Параметры"])?;
    append_annotation_row(runtime, table, annotation)
}

fn build_annotation_params_table(
    runtime: &mut Runtime,
    params: &[AnnotationParam],
) -> Result<Value, RuntimeError> {
    let table = new_table_with_columns(runtime, &["Имя", "Значение"])?;
    for param in params {
        let name = match &param.name {
            Some(ident) => runtime.alloc_string(&ident.name),
            None => Value::undefined(),
        };
        let value = match &param.value {
            None => Value::undefined(),
            Some(AnnotationValue::Annotation(inner)) => {
                build_annotation_row(runtime, inner.as_ref())?
            }
            Some(AnnotationValue::Expr(expr)) => eval_annotation_expr(runtime, expr)?,
        };
        append_table_row(runtime, table, vec![name, value])?;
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
        Expr::Date { raw, .. } => match parse_date_literal(raw) {
            Ok(DateLiteral::Empty) => Ok(Value::empty_date()),
            Ok(DateLiteral::Date(seconds)) => Ok(Value::date(seconds)),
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
    match parse_number_literal(raw)? {
        NumberLiteral::Int(value) => Ok(Value::int(value)),
        NumberLiteral::Decimal(decimal) => Ok(runtime.alloc_decimal(decimal)),
    }
}
