use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use bsl_ir::FuncId;
use bsl_runtime::{error_info, HeapObject, ObjId, RuntimeError, Value};
use bsl_semantics::ModuleId;
use bsl_syntax::{
    parse_code_batch, parse_expression, BinaryOp, Diagnostic, Expr, Ident, Severity, SourceId,
    SourceText, Stmt, UnaryOp,
};

use crate::vm::{runtime_unary_op, StepError, Throw};
use crate::Vm;

enum Flow {
    Normal,
    Break,
    Continue,
}

struct EvalContext {
    locals: HashMap<String, ObjId>,
    caught: Vec<Value>,
    root_base: usize,
    number_consts: HashMap<(usize, usize), Value>,
    string_consts: HashMap<(usize, usize), Value>,
    date_consts: HashMap<(usize, usize), Value>,
}

impl EvalContext {
    fn new(vm: &Vm) -> Self {
        Self {
            locals: HashMap::new(),
            caught: Vec::new(),
            root_base: vm.root_mark(),
            number_consts: HashMap::new(),
            string_consts: HashMap::new(),
            date_consts: HashMap::new(),
        }
    }
}

impl Vm {
    pub(crate) fn eval_expression_text(
        &mut self,
        frame_index: usize,
        source: &str,
    ) -> Result<Value, StepError> {
        let mut ctx = EvalContext::new(self);
        let root_base = ctx.root_base;
        let eval_base = self.eval_root_mark();
        let result = eval_expression_source(self, frame_index, &mut ctx, source);
        self.roots_truncate(root_base);
        self.eval_roots_truncate(eval_base);
        result
    }

    pub(crate) fn execute_code_text(
        &mut self,
        frame_index: usize,
        source: &str,
    ) -> Result<(), StepError> {
        let mut ctx = EvalContext::new(self);
        let root_base = ctx.root_base;
        let eval_base = self.eval_root_mark();
        let result = execute_code_source(self, frame_index, &mut ctx, source);
        self.roots_truncate(root_base);
        self.eval_roots_truncate(eval_base);
        result
    }
}

fn eval_expression_source(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    source: &str,
) -> Result<Value, StepError> {
    let expr = parse_expression_source(vm, source)?;
    eval_expr(vm, frame_index, ctx, expr.as_ref())
}

fn execute_code_source(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    source: &str,
) -> Result<(), StepError> {
    let flow = execute_code_with_ctx(vm, frame_index, ctx, source)?;
    match flow {
        Flow::Normal => Ok(()),
        Flow::Break => Err(vm.bsl_message_error(
            "Оператор \"Прервать\" может использоваться только внутри цикла",
        )),
        Flow::Continue => Err(vm.bsl_message_error(
            "Оператор \"Продолжить\" может использоваться только внутри цикла",
        )),
    }
}

fn execute_code_with_ctx(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    source: &str,
) -> Result<Flow, StepError> {
    let statements = parse_statements_source(vm, source)?;
    exec_stmts(vm, frame_index, ctx, statements.as_slice())
}

const EVAL_CACHE_LIMIT: usize = 128;

thread_local! {
    static EXPR_CACHE: RefCell<HashMap<String, Rc<Expr>>> = RefCell::new(HashMap::new());
    static STMT_CACHE: RefCell<HashMap<String, Rc<Vec<Stmt>>>> = RefCell::new(HashMap::new());
}

fn parse_expression_source(vm: &mut Vm, source_text: &str) -> Result<Rc<Expr>, StepError> {
    if let Some(cached) = EXPR_CACHE.with(|cache| cache.borrow().get(source_text).cloned()) {
        return Ok(cached);
    }
    let source = SourceText::new(SourceId(0), "eval", source_text);
    let (expr, diagnostics) = parse_expression(&source);
    if has_errors(&diagnostics) {
        let message = format_diagnostics(&diagnostics, &source);
        return Err(vm.bsl_message_error(message));
    }
    match expr {
        Some(expr) => {
            let cached = Rc::new(expr);
            EXPR_CACHE.with(|cache| {
                let mut cache = cache.borrow_mut();
                if cache.len() >= EVAL_CACHE_LIMIT {
                    cache.clear();
                }
                cache.insert(source_text.to_string(), cached.clone());
            });
            Ok(cached)
        }
        None => Err(vm.bsl_message_error("Ошибка разбора выражения")),
    }
}

fn parse_statements_source(vm: &mut Vm, source_text: &str) -> Result<Rc<Vec<Stmt>>, StepError> {
    if let Some(cached) = STMT_CACHE.with(|cache| cache.borrow().get(source_text).cloned()) {
        return Ok(cached);
    }
    let source = SourceText::new(SourceId(0), "eval", source_text);
    let output = parse_code_batch(&source);
    if has_errors(&output.diagnostics) {
        let message = format_diagnostics(&output.diagnostics, &source);
        return Err(vm.bsl_message_error(message));
    }
    let cached = Rc::new(output.statements);
    STMT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= EVAL_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(source_text.to_string(), cached.clone());
    });
    Ok(cached)
}

fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
}

fn format_diagnostics(diagnostics: &[Diagnostic], source: &SourceText) -> String {
    let details: Vec<String> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .map(|diagnostic| {
            let (line, column) = source.line_col(diagnostic.span.start);
            format!(
                "{}: {} (строка {}, столбец {})",
                diagnostic.code, diagnostic.message, line, column
            )
        })
        .collect();
    if details.is_empty() {
        "Ошибка разбора кода".to_string()
    } else {
        format!("Ошибка разбора кода: {}", details.join("; "))
    }
}

enum EvalTask<'a> {
    Expr(&'a Expr),
    PushValue(Value),
    MemberGet(&'a str),
    IndexGet,
    UnaryOp(UnaryOp),
    BinaryOp(BinaryOp),
    ToBool,
    ShortCircuit { op: BinaryOp, right: &'a Expr },
    Ternary {
        when_true: &'a Expr,
        when_false: &'a Expr,
    },
    StaticCall {
        module: ModuleId,
        func_id: FuncId,
        arg_count: usize,
    },
    GlobalCall {
        name: &'a str,
        arg_count: usize,
    },
    InvokeDynamic {
        arg_count: usize,
    },
    SpecialEval {
        name: &'a str,
    },
    RefIdent(&'a str),
    RefMember(&'a str),
    RefIndex,
    Construct {
        type_name: String,
        arg_count: usize,
    },
    NewFromType {
        arg_count: usize,
    },
}

fn push_value(vm: &mut Vm, values: &mut Vec<Value>, value: Value) {
    vm.root_push(value);
    values.push(value);
}

fn pop_args(values: &mut Vec<Value>, count: usize) -> Result<Vec<Value>, StepError> {
    let start = values
        .len()
        .checked_sub(count)
        .ok_or_else(|| StepError::Internal("Недостаточно значений для вызова".to_string()))?;
    Ok(values.split_off(start))
}

fn push_expr_args<'a>(work: &mut Vec<EvalTask<'a>>, args: &'a [Expr]) {
    for arg in args.iter().rev() {
        work.push(EvalTask::Expr(arg));
    }
}

fn push_static_arg_tasks<'a>(
    work: &mut Vec<EvalTask<'a>>,
    ast_args: &'a [Expr],
    param_by_value: impl Fn(usize) -> bool,
) {
    for (index, arg) in ast_args.iter().enumerate().rev() {
        let by_ref = !param_by_value(index);
        if by_ref && is_lvalue_expr(arg) {
            match arg {
                Expr::Ident(ident) => work.push(EvalTask::RefIdent(&ident.name)),
                Expr::Member { object, name, .. } => {
                    work.push(EvalTask::RefMember(&name.name));
                    work.push(EvalTask::Expr(object));
                }
                Expr::Index { object, index, .. } => {
                    work.push(EvalTask::RefIndex);
                    work.push(EvalTask::Expr(index));
                    work.push(EvalTask::Expr(object));
                }
                _ => work.push(EvalTask::Expr(arg)),
            }
        } else if matches!(arg, Expr::Omitted { .. }) {
            work.push(EvalTask::PushValue(Value::omitted()));
        } else {
            work.push(EvalTask::Expr(arg));
        }
    }
}

fn eval_expr<'a>(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    expr: &'a Expr,
) -> Result<Value, StepError> {
    let mut work: Vec<EvalTask<'a>> = vec![EvalTask::Expr(expr)];
    let mut values: Vec<Value> = Vec::new();
    while let Some(task) = work.pop() {
        match task {
            EvalTask::Expr(current) => match current {
                Expr::Number { raw, .. } => {
                    let key = (raw.as_ptr() as usize, raw.len());
                    let value = match ctx.number_consts.get(&key).copied() {
                        Some(value) => value,
                        None => {
                            let value = vm.decode_number_const(raw)?;
                            ctx.number_consts.insert(key, value);
                            vm.eval_root_push(value);
                            value
                        }
                    };
                    push_value(vm, &mut values, value);
                }
                Expr::String { raw, .. } => {
                    let key = (raw.as_ptr() as usize, raw.len());
                    let value = match ctx.string_consts.get(&key).copied() {
                        Some(value) => value,
                        None => {
                            let value = vm.decode_string_const(raw)?;
                            ctx.string_consts.insert(key, value);
                            vm.eval_root_push(value);
                            value
                        }
                    };
                    push_value(vm, &mut values, value);
                }
                Expr::Date { raw, .. } => {
                    let key = (raw.as_ptr() as usize, raw.len());
                    let value = match ctx.date_consts.get(&key).copied() {
                        Some(value) => value,
                        None => {
                            let value = vm.decode_date_const(raw)?;
                            ctx.date_consts.insert(key, value);
                            vm.eval_root_push(value);
                            value
                        }
                    };
                    push_value(vm, &mut values, value);
                }
                Expr::Bool { value, .. } => {
                    push_value(vm, &mut values, Value::bool(*value));
                }
                Expr::Undefined { .. } => {
                    push_value(vm, &mut values, Value::undefined());
                }
                Expr::Null { .. } => {
                    push_value(vm, &mut values, Value::null());
                }
                Expr::Omitted { .. } => {
                    push_value(vm, &mut values, Value::omitted());
                }
                Expr::Ident(ident) => {
                    let Some(value) = lookup_variable(vm, frame_index, ctx, &ident.name)? else {
                        return Err(vm.bsl_message_error(format!(
                            "Неизвестный идентификатор: {}",
                            ident.name
                        )));
                    };
                    push_value(vm, &mut values, value);
                }
                Expr::Member { object, name, .. } => {
                    work.push(EvalTask::MemberGet(&name.name));
                    work.push(EvalTask::Expr(object));
                }
                Expr::Index { object, index, .. } => {
                    work.push(EvalTask::IndexGet);
                    work.push(EvalTask::Expr(index));
                    work.push(EvalTask::Expr(object));
                }
                Expr::Call { callee, args, .. } => {
                    schedule_call(
                        vm,
                        frame_index,
                        ctx,
                        callee.as_ref(),
                        args.as_slice(),
                        &mut work,
                        &mut values,
                    )?;
                }
                Expr::New {
                    type_expr,
                    parenthesized_type,
                    args,
                    ..
                } => {
                    if !*parenthesized_type {
                        if let Expr::Ident(ident) = type_expr.as_ref() {
                            work.push(EvalTask::Construct {
                                type_name: ident.name.clone(),
                                arg_count: args.len(),
                            });
                            push_expr_args(&mut work, args);
                        } else {
                            work.push(EvalTask::NewFromType {
                                arg_count: args.len(),
                            });
                            push_expr_args(&mut work, args);
                            work.push(EvalTask::Expr(type_expr));
                        }
                    } else {
                        work.push(EvalTask::NewFromType {
                            arg_count: args.len(),
                        });
                        push_expr_args(&mut work, args);
                        work.push(EvalTask::Expr(type_expr));
                    }
                }
                Expr::Ternary {
                    condition,
                    when_true,
                    when_false,
                    ..
                } => {
                    work.push(EvalTask::Ternary {
                        when_true,
                        when_false,
                    });
                    work.push(EvalTask::Expr(condition));
                }
                Expr::Unary { op, operand, .. } => {
                    work.push(EvalTask::UnaryOp(*op));
                    work.push(EvalTask::Expr(operand));
                }
                Expr::Binary {
                    op, left, right, ..
                } => match op {
                    BinaryOp::And | BinaryOp::Or => {
                        work.push(EvalTask::ShortCircuit {
                            op: *op,
                            right,
                        });
                        work.push(EvalTask::Expr(left));
                    }
                    _ => {
                        work.push(EvalTask::BinaryOp(*op));
                        work.push(EvalTask::Expr(right));
                        work.push(EvalTask::Expr(left));
                    }
                },
            },
            EvalTask::PushValue(value) => {
                push_value(vm, &mut values, value);
            }
            EvalTask::MemberGet(name) => {
                let object_value = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет объекта для чтения свойства".to_string())
                })?;
                let value = vm.get_member_value(frame_index, object_value, name)?;
                push_value(vm, &mut values, value);
            }
            EvalTask::IndexGet => {
                let index_value = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет индекса для чтения элемента".to_string())
                })?;
                let object_value = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет объекта для чтения элемента".to_string())
                })?;
                let value = match vm.runtime_mut().index_get(object_value, index_value) {
                    Ok(value) => value,
                    Err(error) => return Err(vm.runtime_step_error(error)),
                };
                push_value(vm, &mut values, value);
            }
            EvalTask::UnaryOp(op) => {
                let operand_value = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет операнда унарной операции".to_string())
                })?;
                let value = match vm
                    .runtime_mut()
                    .unary(runtime_unary_op(op), operand_value)
                {
                    Ok(value) => value,
                    Err(error) => return Err(vm.runtime_step_error(error)),
                };
                push_value(vm, &mut values, value);
            }
            EvalTask::BinaryOp(op) => {
                let right_value = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет правого операнда".to_string())
                })?;
                let left_value = values
                    .pop()
                    .ok_or_else(|| StepError::Internal("Нет левого операнда".to_string()))?;
                let value = vm.binary_values(op, left_value, right_value)?;
                push_value(vm, &mut values, value);
            }
            EvalTask::ToBool => {
                let value = values
                    .pop()
                    .ok_or_else(|| StepError::Internal("Нет значения для преобразования".to_string()))?;
                let flag = to_bool_value(vm, value)?;
                push_value(vm, &mut values, Value::bool(flag));
            }
            EvalTask::ShortCircuit { op, right } => {
                let left_value = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет левого операнда".to_string())
                })?;
                let left_flag = to_bool_value(vm, left_value)?;
                if op == BinaryOp::And {
                    if !left_flag {
                        push_value(vm, &mut values, Value::bool(false));
                    } else {
                        work.push(EvalTask::ToBool);
                        work.push(EvalTask::Expr(right));
                    }
                } else if left_flag {
                    push_value(vm, &mut values, Value::bool(true));
                } else {
                    work.push(EvalTask::ToBool);
                    work.push(EvalTask::Expr(right));
                }
            }
            EvalTask::Ternary {
                when_true,
                when_false,
            } => {
                let condition = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет условия тернарной операции".to_string())
                })?;
                let chosen = if to_bool_value(vm, condition)? {
                    when_true
                } else {
                    when_false
                };
                work.push(EvalTask::Expr(chosen));
            }
            EvalTask::StaticCall {
                module,
                func_id,
                arg_count,
            } => {
                let args = pop_args(&mut values, arg_count)?;
                let this = vm.frame_this(frame_index);
                let value = vm.call_function_with_this(module, func_id, &args, this)?;
                push_value(vm, &mut values, value);
            }
            EvalTask::GlobalCall { name, arg_count } => {
                let args = pop_args(&mut values, arg_count)?;
                let value = vm.call_global(frame_index, name, &args)?;
                push_value(vm, &mut values, value);
            }
            EvalTask::InvokeDynamic { arg_count } => {
                let args = pop_args(&mut values, arg_count)?;
                let callee = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет вызываемого значения".to_string())
                })?;
                let value = vm.invoke_dynamic_callee(frame_index, callee, &args)?;
                push_value(vm, &mut values, value);
            }
            EvalTask::SpecialEval { name } => {
                let arg_value = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет аргумента Вычислить".to_string())
                })?;
                let source = vm.eval_source_text(arg_value, name)?;
                let value = eval_expression_source(vm, frame_index, ctx, &source)?;
                push_value(vm, &mut values, value);
            }
            EvalTask::RefIdent(name) => {
                let reference = ref_ident_value(vm, frame_index, ctx, name)?;
                push_value(vm, &mut values, reference);
            }
            EvalTask::RefMember(name) => {
                let object_value = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет объекта для ссылки".to_string())
                })?;
                let reference = if vm.is_script_instance(object_value) {
                    vm.script_instance_ref_member(object_value, name)?
                } else {
                    let id = vm.runtime_mut().make_ref_member(object_value, name);
                    Value::ref_value(id)
                };
                push_value(vm, &mut values, reference);
            }
            EvalTask::RefIndex => {
                let index_value = values
                    .pop()
                    .ok_or_else(|| StepError::Internal("Нет индекса для ссылки".to_string()))?;
                let object_value = values
                    .pop()
                    .ok_or_else(|| StepError::Internal("Нет объекта для ссылки".to_string()))?;
                let id = vm.runtime_mut().make_ref_index(object_value, index_value);
                push_value(vm, &mut values, Value::ref_value(id));
            }
            EvalTask::Construct {
                type_name,
                arg_count,
            } => {
                let args = pop_args(&mut values, arg_count)?;
                let value = vm.construct_new_object(&type_name, &args)?;
                push_value(vm, &mut values, value);
            }
            EvalTask::NewFromType { arg_count } => {
                let args = pop_args(&mut values, arg_count)?;
                let type_value = values.pop().ok_or_else(|| {
                    StepError::Internal("Нет имени типа для Новый".to_string())
                })?;
                let type_name = vm.eval_source_text(type_value, "Новый")?;
                let value = vm.construct_new_object(&type_name, &args)?;
                push_value(vm, &mut values, value);
            }
        }
    }
    values
        .pop()
        .ok_or_else(|| StepError::Internal("Выражение не вычислило значение".to_string()))
}

fn schedule_call<'a>(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    callee: &'a Expr,
    ast_args: &'a [Expr],
    work: &mut Vec<EvalTask<'a>>,
    values: &mut Vec<Value>,
) -> Result<(), StepError> {
    if let Expr::Ident(ident) = callee {
        let module = vm.frame_module(frame_index)?;
        if let Some(func_id) = vm.find_callable_module_function(module, &ident.name) {
            work.push(EvalTask::StaticCall {
                module,
                func_id,
                arg_count: ast_args.len(),
            });
            push_static_arg_tasks(work, ast_args, |index| {
                vm.function_param_by_value(module, func_id, index)
            });
            return Ok(());
        }

        if let Some(value) = lookup_variable(vm, frame_index, ctx, &ident.name)? {
            if is_callable_value(vm, value) {
                vm.root_push(value);
                values.push(value);
                work.push(EvalTask::InvokeDynamic {
                    arg_count: ast_args.len(),
                });
                push_expr_args(work, ast_args);
                return Ok(());
            }
        }

        let lower = bsl_runtime::ops::lower_name(&ident.name);
        match lower.as_str() {
            "вычислить" | "eval" => {
                if ast_args.len() != 1 {
                    return Err(vm.bsl_message_error(format!(
                        "Неверное количество аргументов '{}': передано {}, ожидается 1",
                        ident.name,
                        ast_args.len()
                    )));
                }
                work.push(EvalTask::SpecialEval {
                    name: &ident.name,
                });
                work.push(EvalTask::Expr(&ast_args[0]));
                return Ok(());
            }
            "описаниеошибки" if !ctx.caught.is_empty() => {
                let description = match ctx.caught.last().copied() {
                    Some(caught) => {
                        error_info::rich_description(&vm.runtime().heap, caught)
                    }
                    None => String::new(),
                };
                let value = vm.runtime_mut().alloc_string(&description);
                push_value(vm, values, value);
                return Ok(());
            }
            "информацияобошибке" if !ctx.caught.is_empty() => {
                let caught = ctx.caught.last().copied();
                let value = match caught {
                    Some(caught) if error_info::is_error_info(&vm.runtime().heap, caught) => caught,
                    Some(caught) => {
                        let description =
                            error_info::short_description(&vm.runtime().heap, caught);
                        vm.runtime_mut().alloc_error_info(&description)
                    }
                    None => vm.runtime_mut().alloc_error_info(""),
                };
                push_value(vm, values, value);
                return Ok(());
            }
            _ => {}
        }

        work.push(EvalTask::GlobalCall {
            name: &ident.name,
            arg_count: ast_args.len(),
        });
        push_expr_args(work, ast_args);
        return Ok(());
    }

    work.push(EvalTask::InvokeDynamic {
        arg_count: ast_args.len(),
    });
    push_expr_args(work, ast_args);
    work.push(EvalTask::Expr(callee));
    Ok(())
}

fn is_callable_value(vm: &Vm, value: Value) -> bool {
    let Some(id) = value.as_obj() else {
        return false;
    };
    matches!(
        vm.runtime().heap.get(id),
        Ok(HeapObject::BoundMethod { .. }) | Ok(HeapObject::Callable(_))
    )
}

fn is_lvalue_expr(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Ident(_) | Expr::Member { .. } | Expr::Index { .. }
    )
}

fn ref_ident_value(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    name: &str,
) -> Result<Value, StepError> {
    let key = bsl_runtime::ops::lower_name(name);
    if let Some(&cell) = ctx.locals.get(key.as_ref()) {
        return Ok(Value::ref_value(cell));
    }
    if let Some(slot) = vm.find_frame_local_slot(frame_index, name) {
        return match vm.ref_make_local_slot(frame_index, slot) {
            Ok(value) => Ok(value),
            Err(error) => Err(vm.runtime_step_error(error)),
        };
    }
    let module = vm.frame_module(frame_index)?;
    if let Some(slot) = vm.find_module_global_slot(module, name) {
        return match vm.ref_make_global_slot_for_frame(frame_index, module, slot) {
            Ok(value) => Ok(value),
            Err(error) => Err(vm.runtime_step_error(error)),
        };
    }
    Err(vm.bsl_message_error(format!("Неизвестный идентификатор: {name}")))
}

fn lookup_variable(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &EvalContext,
    name: &str,
) -> Result<Option<Value>, StepError> {
    let key = bsl_runtime::ops::lower_name(name);
    if let Some(&cell) = ctx.locals.get(key.as_ref()) {
        let result = vm.runtime_mut().ref_get(Value::ref_value(cell));
        return match result {
            Ok(value) => Ok(Some(value)),
            Err(error) => Err(vm.runtime_step_error(error)),
        };
    }
    if let Some(slot) = vm.find_frame_local_slot(frame_index, name) {
        let result = vm.read_local_slot(frame_index, slot);
        return match result {
            Ok(value) => Ok(Some(value)),
            Err(error) => Err(vm.runtime_step_error(error)),
        };
    }
    let module = vm.frame_module(frame_index)?;
    if let Some(slot) = vm.find_module_global_slot(module, name) {
        let result = vm.read_global_slot_for_frame(frame_index, module, slot);
        return match result {
            Ok(value) => Ok(Some(value)),
            Err(error) => Err(vm.runtime_step_error(error)),
        };
    }
    if let Some(imported) = vm.imported_module_id(module, name) {
        let value = vm.runtime_mut().alloc_module_ref(imported);
        return Ok(Some(value));
    }
    if key == "этотобъект" {
        return Ok(Some(vm.frame_this(frame_index).unwrap_or_else(Value::undefined)));
    }
    if let Ok(value) = vm.runtime().global_property(name) {
        return Ok(Some(value));
    }
    Ok(None)
}

fn to_bool_value(vm: &mut Vm, value: Value) -> Result<bool, StepError> {
    let result = vm.runtime().to_bool(value);
    match result {
        Ok(flag) => Ok(flag),
        Err(error) => Err(vm.runtime_step_error(error)),
    }
}

fn exec_stmts(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    statements: &[Stmt],
) -> Result<Flow, StepError> {
    for statement in statements {
        let mark = vm.root_mark();
        let result = exec_stmt(vm, frame_index, ctx, statement);
        vm.roots_truncate(mark);
        let flow = result?;
        if !matches!(flow, Flow::Normal) {
            return Ok(flow);
        }
    }
    Ok(Flow::Normal)
}

fn exec_stmt(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    statement: &Stmt,
) -> Result<Flow, StepError> {
    match statement {
        Stmt::Var(decl) => {
            for name in &decl.names {
                let key = bsl_runtime::ops::lower_name(&name.name).into_owned();
                if !ctx.locals.contains_key(&key) {
                    let cell = vm.runtime_mut().make_ref_cell(Value::undefined());
                    ctx.locals.insert(key, cell);
                    vm.eval_root_push(Value::ref_value(cell));
                }
            }
            Ok(Flow::Normal)
        }
        Stmt::Assign { target, value, .. } => {
            let assigned = eval_expr(vm, frame_index, ctx, value)?;
            assign_target(vm, frame_index, ctx, target, assigned)?;
            Ok(Flow::Normal)
        }
        Stmt::Expr { expr, .. } => {
            eval_expr(vm, frame_index, ctx, expr)?;
            Ok(Flow::Normal)
        }
        Stmt::If {
            branches,
            else_branch,
            ..
        } => {
            for (condition, body) in branches {
                let condition_value = eval_expr(vm, frame_index, ctx, condition)?;
                if to_bool_value(vm, condition_value)? {
                    return exec_stmts(vm, frame_index, ctx, body);
                }
            }
            if let Some(body) = else_branch {
                return exec_stmts(vm, frame_index, ctx, body);
            }
            Ok(Flow::Normal)
        }
        Stmt::While {
            condition, body, ..
        } => {
            let loop_mark = vm.root_mark();
            loop {
                let iteration_mark = vm.root_mark();
                let outcome = (|| -> Result<Option<Flow>, StepError> {
                    let condition_value = eval_expr(vm, frame_index, ctx, condition)?;
                    if !to_bool_value(vm, condition_value)? {
                        return Ok(None);
                    }
                    Ok(Some(exec_stmts(vm, frame_index, ctx, body)?))
                })();
                vm.roots_truncate(iteration_mark);
                match outcome? {
                    None | Some(Flow::Break) => break,
                    Some(Flow::Normal) | Some(Flow::Continue) => {}
                }
            }
            vm.roots_truncate(loop_mark);
            Ok(Flow::Normal)
        }
        Stmt::For {
            counter,
            from,
            to,
            body,
            ..
        } => {
            let statement_mark = vm.root_mark();
            let outcome = (|| -> Result<(), StepError> {
                let from_value = eval_expr(vm, frame_index, ctx, from)?;
                assign_target(vm, frame_index, ctx, counter, from_value)?;
                let to_value = eval_expr(vm, frame_index, ctx, to)?;
                loop {
                    let iteration_mark = vm.root_mark();
                    let iteration = (|| -> Result<Option<Flow>, StepError> {
                        let current = eval_expr(vm, frame_index, ctx, counter)?;
                        let comparison = vm.binary_values(BinaryOp::Le, current, to_value)?;
                        if !to_bool_value(vm, comparison)? {
                            return Ok(None);
                        }
                        let flow = exec_stmts(vm, frame_index, ctx, body)?;
                        if matches!(flow, Flow::Break) {
                            return Ok(Some(Flow::Break));
                        }
                        let current = eval_expr(vm, frame_index, ctx, counter)?;
                        let next = vm.binary_values(BinaryOp::Add, current, Value::int(1))?;
                        assign_target(vm, frame_index, ctx, counter, next)?;
                        Ok(Some(flow))
                    })();
                    vm.roots_truncate(iteration_mark);
                    match iteration? {
                        None | Some(Flow::Break) => break,
                        Some(Flow::Normal) | Some(Flow::Continue) => {}
                    }
                }
                Ok(())
            })();
            vm.roots_truncate(statement_mark);
            outcome.map(|()| Flow::Normal)
        }
        Stmt::ForEach {
            var,
            collection,
            body,
            ..
        } => exec_foreach(vm, frame_index, ctx, var, collection, body),
        Stmt::Try {
            body, except_body, ..
        } => match exec_stmts(vm, frame_index, ctx, body) {
            Ok(flow) => Ok(flow),
            Err(StepError::Internal(message)) => Err(StepError::Internal(message)),
            Err(StepError::Bsl(throw)) => {
                let caught = throw.value;
                vm.root_push(caught);
                ctx.caught.push(caught);
                let result = exec_stmts(vm, frame_index, ctx, except_body);
                ctx.caught.pop();
                result
            }
        },
        Stmt::Raise { value, .. } => {
            let thrown = match value {
                Some(expr) => {
                    let raw = eval_expr(vm, frame_index, ctx, expr)?;
                    let prepared = error_info::prepare_raise(vm.runtime_mut(), raw, None);
                    match prepared {
                        Ok(value) => value,
                        Err(error) => return Err(vm.runtime_step_error(error)),
                    }
                }
                None => ctx.caught.last().copied().unwrap_or_else(Value::undefined),
            };
            Err(StepError::Bsl(Throw {
                value: thrown,
                trace: Vec::new(),
            }))
        }
        Stmt::Return { .. } => Err(vm.bsl_message_error(
            "Оператор \"Возврат\" может использоваться только внутри метода",
        )),
        Stmt::Break { .. } => Ok(Flow::Break),
        Stmt::Continue { .. } => Ok(Flow::Continue),
        Stmt::Execute { code, .. } => {
            let code_value = eval_expr(vm, frame_index, ctx, code)?;
            let source = vm.eval_source_text(code_value, "Выполнить")?;
            execute_code_with_ctx(vm, frame_index, ctx, &source)
        }
        Stmt::Goto { .. } => Err(vm.runtime_step_error(RuntimeError::Unsupported(
            "Перейти".to_string(),
        ))),
        Stmt::Label { .. } => Err(vm.runtime_step_error(RuntimeError::Unsupported(
            "Метка".to_string(),
        ))),
        Stmt::AddHandler { .. } => Err(vm.runtime_step_error(RuntimeError::Unsupported(
            "ДобавитьОбработчик".to_string(),
        ))),
        Stmt::RemoveHandler { .. } => Err(vm.runtime_step_error(RuntimeError::Unsupported(
            "УдалитьОбработчик".to_string(),
        ))),
    }
}

fn exec_foreach(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    var: &Ident,
    collection: &Expr,
    body: &[Stmt],
) -> Result<Flow, StepError> {
    let statement_mark = vm.root_mark();
    let outcome = (|| -> Result<Flow, StepError> {
        let collection_value = eval_expr(vm, frame_index, ctx, collection)?;
        let collection_is_script = vm.is_script_instance(collection_value);
        let iterator = if collection_is_script {
            vm.call_instance_method_by_name(collection_value, "ПолучитьИтератор", &[], false)?
        } else {
            match vm.runtime_mut().alloc_iterator(collection_value) {
                Ok(value) => value,
                Err(error) => return Err(vm.runtime_step_error(error)),
            }
        };
        let is_script_iterator = vm.is_script_instance(iterator);
        vm.root_push(iterator);
        let outcome =
            foreach_iterations(vm, frame_index, ctx, var, body, iterator, is_script_iterator);
        if is_script_iterator {
            outcome
        } else {
            let close_result = vm.runtime_mut().iterator_close(iterator);
            match (outcome, close_result) {
                (Ok(flow), Ok(())) => Ok(flow),
                (Ok(_), Err(error)) => Err(vm.runtime_step_error(error)),
                (Err(error), _) => Err(error),
            }
        }
    })();
    vm.roots_truncate(statement_mark);
    outcome
}

fn foreach_iterations(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    var: &Ident,
    body: &[Stmt],
    iterator: Value,
    is_script_iterator: bool,
) -> Result<Flow, StepError> {
    let loop_mark = vm.root_mark();
    loop {
        let iteration_mark = vm.root_mark();
        let (value, done) = if is_script_iterator {
            let has_next =
                vm.call_instance_method_by_name(iterator, "Следующий", &[], false)?;
            if to_bool_value(vm, has_next)? {
                let item = vm.call_instance_method_by_name(
                    iterator,
                    "ТекущийЭлемент",
                    &[],
                    false,
                )?;
                (item, false)
            } else {
                (Value::undefined(), true)
            }
        } else {
            match vm.runtime_mut().iterator_next(iterator) {
                Ok(result) => result,
                Err(error) => return Err(vm.runtime_step_error(error)),
            }
        };
        if done {
            vm.roots_truncate(iteration_mark);
            break;
        }
        vm.root_push(value);
        let step = (|| -> Result<Flow, StepError> {
            assign_ident(vm, frame_index, ctx, &var.name, value)?;
            exec_stmts(vm, frame_index, ctx, body)
        })();
        vm.roots_truncate(iteration_mark);
        match step? {
            Flow::Normal | Flow::Continue => {}
            Flow::Break => break,
        }
    }
    vm.roots_truncate(loop_mark);
    Ok(Flow::Normal)
}

fn assign_target(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    target: &Expr,
    value: Value,
) -> Result<(), StepError> {
    vm.root_push(value);
    match target {
        Expr::Ident(ident) => assign_ident(vm, frame_index, ctx, &ident.name, value),
        Expr::Member { object, name, .. } => {
            let object_value = eval_expr(vm, frame_index, ctx, object)?;
            if vm.is_script_instance(object_value) {
                vm.script_instance_member_set(object_value, &name.name, value)
            } else {
                let result = vm.runtime_mut().member_set(object_value, &name.name, value);
                match result {
                    Ok(()) => Ok(()),
                    Err(error) => Err(vm.runtime_step_error(error)),
                }
            }
        }
        Expr::Index { object, index, .. } => {
            let object_value = eval_expr(vm, frame_index, ctx, object)?;
            let index_value = eval_expr(vm, frame_index, ctx, index)?;
            let result = vm
                .runtime_mut()
                .index_set(object_value, index_value, value);
            match result {
                Ok(()) => Ok(()),
                Err(error) => Err(vm.runtime_step_error(error)),
            }
        }
        _ => Err(vm.bsl_message_error("Недопустимая цель присваивания")),
    }
}

fn assign_ident(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    name: &str,
    value: Value,
) -> Result<(), StepError> {
    let key = bsl_runtime::ops::lower_name(name);
    if let Some(&cell) = ctx.locals.get(key.as_ref()) {
        let result = vm.runtime_mut().ref_set(Value::ref_value(cell), value);
        return match result {
            Ok(()) => Ok(()),
            Err(error) => Err(vm.runtime_step_error(error)),
        };
    }
    if let Some(slot) = vm.find_frame_local_slot(frame_index, name) {
        let result = vm.write_local_slot(frame_index, slot, value);
        return match result {
            Ok(()) => Ok(()),
            Err(error) => Err(vm.runtime_step_error(error)),
        };
    }
    let module = vm.frame_module(frame_index)?;
    if let Some(slot) = vm.find_module_global_slot(module, name) {
        let result = vm.write_global_slot_for_frame(frame_index, module, slot, value);
        return match result {
            Ok(()) => Ok(()),
            Err(error) => Err(vm.runtime_step_error(error)),
        };
    }
    let cell = vm.runtime_mut().make_ref_cell(value);
    ctx.locals.insert(key.into_owned(), cell);
    vm.eval_root_push(Value::ref_value(cell));
    Ok(())
}
