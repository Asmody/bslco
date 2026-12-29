//! VM-only AST interpreter for `Вычислить`/`Eval` and `Выполнить`/`Execute`.
//!
//! Static AOT builds reject these constructs at emission time. Arithmetic and
//! comparisons delegate to `Runtime::unary`/`Runtime::binary` so evaluation
//! semantics stay aligned with the bytecode VM; control flow, calls and
//! lvalue assignment are handled by this interpreter. Parsed expressions and
//! statements are cached per thread in bounded maps (`EVAL_CACHE_LIMIT`).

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
        type_name: &'a str,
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

fn pop_operand(values: &mut Vec<Value>, message: &'static str) -> Result<Value, StepError> {
    values
        .pop()
        .ok_or_else(|| StepError::Internal(message.to_string()))
}

fn runtime_step<T>(vm: &mut Vm, result: Result<T, RuntimeError>) -> Result<T, StepError> {
    result.map_err(|error| vm.runtime_step_error(error))
}

fn cached_literal(
    vm: &mut Vm,
    cache: &mut HashMap<(usize, usize), Value>,
    key: (usize, usize),
    decode: impl FnOnce(&mut Vm) -> Result<Value, StepError>,
) -> Result<Value, StepError> {
    if let Some(value) = cache.get(&key).copied() {
        return Ok(value);
    }
    let value = decode(vm)?;
    cache.insert(key, value);
    vm.eval_root_push(value);
    Ok(value)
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
        eval_task(vm, frame_index, ctx, &mut work, &mut values, task)?;
    }
    values
        .pop()
        .ok_or_else(|| StepError::Internal("Выражение не вычислило значение".to_string()))
}

fn eval_task<'a>(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    work: &mut Vec<EvalTask<'a>>,
    values: &mut Vec<Value>,
    task: EvalTask<'a>,
) -> Result<(), StepError> {
    match task {
        EvalTask::Expr(current) => {
            schedule_expr(vm, frame_index, ctx, work, values, current)
        }
        EvalTask::PushValue(value) => {
            push_value(vm, values, value);
            Ok(())
        }
        EvalTask::MemberGet(name) => apply_member_get(vm, frame_index, values, name),
        EvalTask::IndexGet => apply_index_get(vm, values),
        EvalTask::UnaryOp(op) => apply_unary_op(vm, values, op),
        EvalTask::BinaryOp(op) => apply_binary_op(vm, values, op),
        EvalTask::ToBool => apply_to_bool(vm, values),
        EvalTask::ShortCircuit { op, right } => {
            apply_short_circuit(vm, work, values, op, right)
        }
        EvalTask::Ternary {
            when_true,
            when_false,
        } => apply_ternary(vm, work, values, when_true, when_false),
        EvalTask::StaticCall {
            module,
            func_id,
            arg_count,
        } => apply_static_call(vm, frame_index, values, module, func_id, arg_count),
        EvalTask::GlobalCall { name, arg_count } => {
            apply_global_call(vm, frame_index, values, name, arg_count)
        }
        EvalTask::InvokeDynamic { arg_count } => {
            apply_invoke_dynamic(vm, frame_index, values, arg_count)
        }
        EvalTask::SpecialEval { name } => {
            apply_special_eval(vm, frame_index, ctx, values, name)
        }
        EvalTask::RefIdent(name) => {
            apply_ref_ident(vm, frame_index, ctx, values, name)
        }
        EvalTask::RefMember(name) => apply_ref_member(vm, values, name),
        EvalTask::RefIndex => apply_ref_index(vm, values),
        EvalTask::Construct {
            type_name,
            arg_count,
        } => apply_construct(vm, values, type_name, arg_count),
        EvalTask::NewFromType { arg_count } => {
            apply_new_from_type(vm, values, arg_count)
        }
    }
}

fn schedule_expr<'a>(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    work: &mut Vec<EvalTask<'a>>,
    values: &mut Vec<Value>,
    current: &'a Expr,
) -> Result<(), StepError> {
    match current {
        Expr::Number { raw, .. } => {
            let key = (raw.as_ptr() as usize, raw.len());
            let value = cached_literal(vm, &mut ctx.number_consts, key, |vm| {
                vm.decode_number_const(raw)
            })?;
            push_value(vm, values, value);
        }
        Expr::String { raw, .. } => {
            let key = (raw.as_ptr() as usize, raw.len());
            let value = cached_literal(vm, &mut ctx.string_consts, key, |vm| {
                vm.decode_string_const(raw)
            })?;
            push_value(vm, values, value);
        }
        Expr::Date { raw, .. } => {
            let key = (raw.as_ptr() as usize, raw.len());
            let value = cached_literal(vm, &mut ctx.date_consts, key, |vm| {
                vm.decode_date_const(raw)
            })?;
            push_value(vm, values, value);
        }
        Expr::Bool { value, .. } => {
            push_value(vm, values, Value::bool(*value));
        }
        Expr::Undefined { .. } => {
            push_value(vm, values, Value::undefined());
        }
        Expr::Null { .. } => {
            push_value(vm, values, Value::null());
        }
        Expr::Omitted { .. } => {
            push_value(vm, values, Value::omitted());
        }
        Expr::Ident(ident) => {
            let Some(value) = lookup_variable(vm, frame_index, ctx, &ident.name)? else {
                return Err(vm.bsl_message_error(format!(
                    "Неизвестный идентификатор: {}",
                    ident.name
                )));
            };
            push_value(vm, values, value);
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
                work,
                values,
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
                        type_name: ident.name.as_str(),
                        arg_count: args.len(),
                    });
                    push_expr_args(work, args);
                    return Ok(());
                }
            }
            work.push(EvalTask::NewFromType {
                arg_count: args.len(),
            });
            push_expr_args(work, args);
            work.push(EvalTask::Expr(type_expr));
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
                work.push(EvalTask::ShortCircuit { op: *op, right });
                work.push(EvalTask::Expr(left));
            }
            _ => {
                work.push(EvalTask::BinaryOp(*op));
                work.push(EvalTask::Expr(right));
                work.push(EvalTask::Expr(left));
            }
        },
        Expr::ArrayLiteral { .. } | Expr::StructLiteral { .. } => {
            return Err(vm.bsl_message_error(
                "Литералы TypedBSL не поддерживаются в Вычислить".to_string(),
            ));
        }
    }
    Ok(())
}

fn apply_member_get(
    vm: &mut Vm,
    frame_index: usize,
    values: &mut Vec<Value>,
    name: &str,
) -> Result<(), StepError> {
    let object_value = pop_operand(values, "Нет объекта для чтения свойства")?;
    let value = vm.get_member_value(frame_index, object_value, name)?;
    push_value(vm, values, value);
    Ok(())
}

fn apply_index_get(vm: &mut Vm, values: &mut Vec<Value>) -> Result<(), StepError> {
    let index_value = pop_operand(values, "Нет индекса для чтения элемента")?;
    let object_value = pop_operand(values, "Нет объекта для чтения элемента")?;
    let result = vm.runtime_mut().index_get(object_value, index_value);
    let value = runtime_step(vm, result)?;
    push_value(vm, values, value);
    Ok(())
}

fn apply_unary_op(
    vm: &mut Vm,
    values: &mut Vec<Value>,
    op: UnaryOp,
) -> Result<(), StepError> {
    let operand_value = pop_operand(values, "Нет операнда унарной операции")?;
    let result = vm
        .runtime_mut()
        .unary(runtime_unary_op(op), operand_value);
    let value = runtime_step(vm, result)?;
    push_value(vm, values, value);
    Ok(())
}

fn apply_binary_op(
    vm: &mut Vm,
    values: &mut Vec<Value>,
    op: BinaryOp,
) -> Result<(), StepError> {
    let right_value = pop_operand(values, "Нет правого операнда")?;
    let left_value = pop_operand(values, "Нет левого операнда")?;
    let value = vm.binary_values(op, left_value, right_value)?;
    push_value(vm, values, value);
    Ok(())
}

fn apply_to_bool(vm: &mut Vm, values: &mut Vec<Value>) -> Result<(), StepError> {
    let value = pop_operand(values, "Нет значения для преобразования")?;
    let flag = to_bool_value(vm, value)?;
    push_value(vm, values, Value::bool(flag));
    Ok(())
}

fn apply_short_circuit<'a>(
    vm: &mut Vm,
    work: &mut Vec<EvalTask<'a>>,
    values: &mut Vec<Value>,
    op: BinaryOp,
    right: &'a Expr,
) -> Result<(), StepError> {
    let left_value = pop_operand(values, "Нет левого операнда")?;
    let left_flag = to_bool_value(vm, left_value)?;
    if op == BinaryOp::And {
        if !left_flag {
            push_value(vm, values, Value::bool(false));
        } else {
            work.push(EvalTask::ToBool);
            work.push(EvalTask::Expr(right));
        }
    } else if left_flag {
        push_value(vm, values, Value::bool(true));
    } else {
        work.push(EvalTask::ToBool);
        work.push(EvalTask::Expr(right));
    }
    Ok(())
}

fn apply_ternary<'a>(
    vm: &mut Vm,
    work: &mut Vec<EvalTask<'a>>,
    values: &mut Vec<Value>,
    when_true: &'a Expr,
    when_false: &'a Expr,
) -> Result<(), StepError> {
    let condition = pop_operand(values, "Нет условия тернарной операции")?;
    let chosen = if to_bool_value(vm, condition)? {
        when_true
    } else {
        when_false
    };
    work.push(EvalTask::Expr(chosen));
    Ok(())
}

fn apply_static_call(
    vm: &mut Vm,
    frame_index: usize,
    values: &mut Vec<Value>,
    module: ModuleId,
    func_id: FuncId,
    arg_count: usize,
) -> Result<(), StepError> {
    let args = pop_args(values, arg_count)?;
    let this = vm.frame_this(frame_index);
    let value = vm.call_function_with_this(module, func_id, &args, this)?;
    push_value(vm, values, value);
    Ok(())
}

fn apply_global_call(
    vm: &mut Vm,
    frame_index: usize,
    values: &mut Vec<Value>,
    name: &str,
    arg_count: usize,
) -> Result<(), StepError> {
    let args = pop_args(values, arg_count)?;
    let value = vm.call_global(frame_index, name, &args)?;
    push_value(vm, values, value);
    Ok(())
}

fn apply_invoke_dynamic(
    vm: &mut Vm,
    frame_index: usize,
    values: &mut Vec<Value>,
    arg_count: usize,
) -> Result<(), StepError> {
    let args = pop_args(values, arg_count)?;
    let callee = pop_operand(values, "Нет вызываемого значения")?;
    let value = vm.invoke_dynamic_callee(frame_index, callee, &args)?;
    push_value(vm, values, value);
    Ok(())
}

fn apply_special_eval(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    values: &mut Vec<Value>,
    name: &str,
) -> Result<(), StepError> {
    let arg_value = pop_operand(values, "Нет аргумента Вычислить")?;
    let source = vm.eval_source_text(arg_value, name)?;
    let value = eval_expression_source(vm, frame_index, ctx, &source)?;
    push_value(vm, values, value);
    Ok(())
}

fn apply_ref_ident(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    values: &mut Vec<Value>,
    name: &str,
) -> Result<(), StepError> {
    let reference = ref_ident_value(vm, frame_index, ctx, name)?;
    push_value(vm, values, reference);
    Ok(())
}

fn apply_ref_member(
    vm: &mut Vm,
    values: &mut Vec<Value>,
    name: &str,
) -> Result<(), StepError> {
    let object_value = pop_operand(values, "Нет объекта для ссылки")?;
    let reference = if vm.is_script_instance(object_value) {
        vm.script_instance_ref_member(object_value, name)?
    } else {
        let id = vm.runtime_mut().make_ref_member(object_value, name);
        Value::ref_value(id)
    };
    push_value(vm, values, reference);
    Ok(())
}

fn apply_ref_index(vm: &mut Vm, values: &mut Vec<Value>) -> Result<(), StepError> {
    let index_value = pop_operand(values, "Нет индекса для ссылки")?;
    let object_value = pop_operand(values, "Нет объекта для ссылки")?;
    let id = vm.runtime_mut().make_ref_index(object_value, index_value);
    push_value(vm, values, Value::ref_value(id));
    Ok(())
}

fn apply_construct(
    vm: &mut Vm,
    values: &mut Vec<Value>,
    type_name: &str,
    arg_count: usize,
) -> Result<(), StepError> {
    let args = pop_args(values, arg_count)?;
    let value = vm.construct_new_object(type_name, &args)?;
    push_value(vm, values, value);
    Ok(())
}

fn apply_new_from_type(
    vm: &mut Vm,
    values: &mut Vec<Value>,
    arg_count: usize,
) -> Result<(), StepError> {
    let args = pop_args(values, arg_count)?;
    let type_value = pop_operand(values, "Нет имени типа для Новый")?;
    let type_name = vm.eval_source_text(type_value, "Новый")?;
    let value = vm.construct_new_object(&type_name, &args)?;
    push_value(vm, values, value);
    Ok(())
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
        return schedule_ident_call(vm, frame_index, ctx, ident, ast_args, work, values);
    }
    work.push(EvalTask::InvokeDynamic {
        arg_count: ast_args.len(),
    });
    push_expr_args(work, ast_args);
    work.push(EvalTask::Expr(callee));
    Ok(())
}

fn schedule_ident_call<'a>(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    ident: &'a Ident,
    ast_args: &'a [Expr],
    work: &mut Vec<EvalTask<'a>>,
    values: &mut Vec<Value>,
) -> Result<(), StepError> {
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

    if schedule_special_call(vm, ctx, ident, ast_args, work, values)? {
        return Ok(());
    }

    work.push(EvalTask::GlobalCall {
        name: ident.name.as_str(),
        arg_count: ast_args.len(),
    });
    push_expr_args(work, ast_args);
    Ok(())
}

fn schedule_special_call<'a>(
    vm: &mut Vm,
    ctx: &EvalContext,
    ident: &'a Ident,
    ast_args: &'a [Expr],
    work: &mut Vec<EvalTask<'a>>,
    values: &mut Vec<Value>,
) -> Result<bool, StepError> {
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
                name: ident.name.as_str(),
            });
            work.push(EvalTask::Expr(&ast_args[0]));
            Ok(true)
        }
        "описаниеошибки" if !ctx.caught.is_empty() => {
            let description = match ctx.caught.last().copied() {
                Some(caught) => error_info::rich_description(&vm.runtime().heap, caught),
                None => String::new(),
            };
            let value = vm.runtime_mut().alloc_string(&description);
            push_value(vm, values, value);
            Ok(true)
        }
        "информацияобошибке" if !ctx.caught.is_empty() => {
            let caught = ctx.caught.last().copied();
            let value = match caught {
                Some(caught) if error_info::is_error_info(&vm.runtime().heap, caught) => caught,
                Some(caught) => {
                    let description = error_info::short_description(&vm.runtime().heap, caught);
                    vm.runtime_mut().alloc_error_info(&description)
                }
                None => vm.runtime_mut().alloc_error_info(""),
            };
            push_value(vm, values, value);
            Ok(true)
        }
        _ => Ok(false),
    }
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

enum EvalBinding {
    EvalCell(ObjId),
    FrameSlot(usize),
    GlobalSlot { module: ModuleId, slot: usize },
    None { module: ModuleId },
}

fn resolve_binding(
    vm: &Vm,
    frame_index: usize,
    ctx: &EvalContext,
    lower: &str,
    name: &str,
) -> Result<EvalBinding, StepError> {
    if let Some(&cell) = ctx.locals.get(lower) {
        return Ok(EvalBinding::EvalCell(cell));
    }
    if let Some(slot) = vm.find_frame_local_slot(frame_index, name) {
        return Ok(EvalBinding::FrameSlot(slot));
    }
    let module = vm.frame_module(frame_index)?;
    if let Some(slot) = vm.find_module_global_slot(module, name) {
        return Ok(EvalBinding::GlobalSlot { module, slot });
    }
    Ok(EvalBinding::None { module })
}

fn ref_ident_value(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    name: &str,
) -> Result<Value, StepError> {
    let key = bsl_runtime::ops::lower_name(name);
    match resolve_binding(vm, frame_index, ctx, key.as_ref(), name)? {
        EvalBinding::EvalCell(cell) => Ok(Value::ref_value(cell)),
        EvalBinding::FrameSlot(slot) => {
            let result = vm.ref_make_local_slot(frame_index, slot);
            runtime_step(vm, result)
        }
        EvalBinding::GlobalSlot { module, slot } => {
            let result = vm.ref_make_global_slot_for_frame(frame_index, module, slot);
            runtime_step(vm, result)
        }
        EvalBinding::None { .. } => {
            Err(vm.bsl_message_error(format!("Неизвестный идентификатор: {name}")))
        }
    }
}

fn lookup_variable(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &EvalContext,
    name: &str,
) -> Result<Option<Value>, StepError> {
    let key = bsl_runtime::ops::lower_name(name);
    match resolve_binding(vm, frame_index, ctx, key.as_ref(), name)? {
        EvalBinding::EvalCell(cell) => {
            let result = vm.runtime_mut().ref_get(Value::ref_value(cell));
            Ok(Some(runtime_step(vm, result)?))
        }
        EvalBinding::FrameSlot(slot) => {
            let result = vm.read_local_slot(frame_index, slot);
            Ok(Some(runtime_step(vm, result)?))
        }
        EvalBinding::GlobalSlot { module, slot } => {
            let result = vm.read_global_slot_for_frame(frame_index, module, slot);
            Ok(Some(runtime_step(vm, result)?))
        }
        EvalBinding::None { module } => {
            if let Some(imported) = vm.imported_module_id(module, name) {
                let value = vm.runtime_mut().alloc_module_ref(imported);
                return Ok(Some(value));
            }
            if key == "этотобъект" {
                return Ok(Some(
                    vm.frame_this(frame_index).unwrap_or_else(Value::undefined),
                ));
            }
            if let Ok(value) = vm.runtime().global_property(name) {
                return Ok(Some(value));
            }
            Ok(None)
        }
    }
}

fn to_bool_value(vm: &mut Vm, value: Value) -> Result<bool, StepError> {
    let result = vm.runtime().to_bool(value);
    runtime_step(vm, result)
}

fn with_roots<T>(
    vm: &mut Vm,
    f: impl FnOnce(&mut Vm) -> Result<T, StepError>,
) -> Result<T, StepError> {
    let mark = vm.root_mark();
    let result = f(vm);
    vm.roots_truncate(mark);
    result
}

fn exec_stmts(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    statements: &[Stmt],
) -> Result<Flow, StepError> {
    for statement in statements {
        let flow = with_roots(vm, |vm| exec_stmt(vm, frame_index, ctx, statement))?;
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
        Stmt::Var(decl) => exec_var_decl(vm, ctx, decl),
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
        } => exec_if(
            vm,
            frame_index,
            ctx,
            branches,
            else_branch.as_deref(),
        ),
        Stmt::While {
            condition, body, ..
        } => exec_while(vm, frame_index, ctx, condition, body),
        Stmt::For {
            counter,
            from,
            to,
            body,
            ..
        } => exec_for(vm, frame_index, ctx, counter, from, to, body),
        Stmt::ForEach {
            var,
            collection,
            body,
            ..
        } => exec_foreach(vm, frame_index, ctx, var, collection, body),
        Stmt::Try {
            body, except_body, ..
        } => exec_try(vm, frame_index, ctx, body, except_body),
        Stmt::Raise { value, .. } => exec_raise(vm, frame_index, ctx, value.as_ref()),
        Stmt::Return { .. } => Err(vm.bsl_message_error(
            "Оператор \"Возврат\" может использоваться только внутри метода",
        )),
        Stmt::Break { .. } => Ok(Flow::Break),
        Stmt::Continue { .. } => Ok(Flow::Continue),
        Stmt::Execute { code, .. } => exec_execute(vm, frame_index, ctx, code),
        Stmt::Goto { .. } => Err(unsupported_statement(vm, "Перейти")),
        Stmt::Label { .. } => Err(unsupported_statement(vm, "Метка")),
        Stmt::AddHandler { .. } => Err(unsupported_statement(vm, "ДобавитьОбработчик")),
        Stmt::RemoveHandler { .. } => Err(unsupported_statement(vm, "УдалитьОбработчик")),
    }
}

fn unsupported_statement(vm: &mut Vm, name: &str) -> StepError {
    vm.runtime_step_error(RuntimeError::Unsupported(name.to_string()))
}

fn exec_var_decl(
    vm: &mut Vm,
    ctx: &mut EvalContext,
    decl: &bsl_syntax::VarDecl,
) -> Result<Flow, StepError> {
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

fn exec_if(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    branches: &[(Expr, Vec<Stmt>)],
    else_branch: Option<&[Stmt]>,
) -> Result<Flow, StepError> {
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

fn exec_while(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    condition: &Expr,
    body: &[Stmt],
) -> Result<Flow, StepError> {
    with_roots(vm, |vm| {
        loop {
            let outcome = with_roots(vm, |vm| -> Result<Option<Flow>, StepError> {
                let condition_value = eval_expr(vm, frame_index, ctx, condition)?;
                if !to_bool_value(vm, condition_value)? {
                    return Ok(None);
                }
                Ok(Some(exec_stmts(vm, frame_index, ctx, body)?))
            })?;
            match outcome {
                None | Some(Flow::Break) => break,
                Some(Flow::Normal) | Some(Flow::Continue) => {}
            }
        }
        Ok(Flow::Normal)
    })
}

fn exec_for(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    counter: &Expr,
    from: &Expr,
    to: &Expr,
    body: &[Stmt],
) -> Result<Flow, StepError> {
    with_roots(vm, |vm| {
        let from_value = eval_expr(vm, frame_index, ctx, from)?;
        assign_target(vm, frame_index, ctx, counter, from_value)?;
        let to_value = eval_expr(vm, frame_index, ctx, to)?;
        loop {
            let iteration = with_roots(vm, |vm| -> Result<Option<Flow>, StepError> {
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
            })?;
            match iteration {
                None | Some(Flow::Break) => break,
                Some(Flow::Normal) | Some(Flow::Continue) => {}
            }
        }
        Ok(Flow::Normal)
    })
}

fn exec_try(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    body: &[Stmt],
    except_body: &[Stmt],
) -> Result<Flow, StepError> {
    match exec_stmts(vm, frame_index, ctx, body) {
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
    }
}

fn exec_raise(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    value: Option<&Expr>,
) -> Result<Flow, StepError> {
    let thrown = match value {
        Some(expr) => {
            let raw = eval_expr(vm, frame_index, ctx, expr)?;
            let prepared = error_info::prepare_raise(vm.runtime_mut(), raw, None);
            runtime_step(vm, prepared)?
        }
        None => ctx.caught.last().copied().unwrap_or_else(Value::undefined),
    };
    Err(StepError::Bsl(Throw {
        value: thrown,
        trace: Vec::new(),
    }))
}

fn exec_execute(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    code: &Expr,
) -> Result<Flow, StepError> {
    let code_value = eval_expr(vm, frame_index, ctx, code)?;
    let source = vm.eval_source_text(code_value, "Выполнить")?;
    execute_code_with_ctx(vm, frame_index, ctx, &source)
}

fn exec_foreach(
    vm: &mut Vm,
    frame_index: usize,
    ctx: &mut EvalContext,
    var: &Ident,
    collection: &Expr,
    body: &[Stmt],
) -> Result<Flow, StepError> {
    with_roots(vm, |vm| {
        let collection_value = eval_expr(vm, frame_index, ctx, collection)?;
        let collection_is_script = vm.is_script_instance(collection_value);
        let iterator = if collection_is_script {
            vm.call_instance_method_by_name(collection_value, "ПолучитьИтератор", &[], false)?
        } else {
            let result = vm.runtime_mut().alloc_iterator(collection_value);
            runtime_step(vm, result)?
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
    })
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
    with_roots(vm, |vm| {
        loop {
            let step = with_roots(vm, |vm| -> Result<Option<Flow>, StepError> {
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
                    let result = vm.runtime_mut().iterator_next(iterator);
                    runtime_step(vm, result)?
                };
                if done {
                    return Ok(None);
                }
                vm.root_push(value);
                assign_ident(vm, frame_index, ctx, &var.name, value)?;
                Ok(Some(exec_stmts(vm, frame_index, ctx, body)?))
            })?;
            match step {
                None | Some(Flow::Break) => break,
                Some(Flow::Normal) | Some(Flow::Continue) => {}
            }
        }
        Ok(Flow::Normal)
    })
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
                runtime_step(vm, result)
            }
        }
        Expr::Index { object, index, .. } => {
            let object_value = eval_expr(vm, frame_index, ctx, object)?;
            let index_value = eval_expr(vm, frame_index, ctx, index)?;
            let result = vm
                .runtime_mut()
                .index_set(object_value, index_value, value);
            runtime_step(vm, result)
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
    match resolve_binding(vm, frame_index, ctx, key.as_ref(), name)? {
        EvalBinding::EvalCell(cell) => {
            let result = vm.runtime_mut().ref_set(Value::ref_value(cell), value);
            runtime_step(vm, result)
        }
        EvalBinding::FrameSlot(slot) => {
            let result = vm.write_local_slot(frame_index, slot, value);
            runtime_step(vm, result)
        }
        EvalBinding::GlobalSlot { module, slot } => {
            let result = vm.write_global_slot_for_frame(frame_index, module, slot, value);
            runtime_step(vm, result)
        }
        EvalBinding::None { .. } => {
            let cell = vm.runtime_mut().make_ref_cell(value);
            ctx.locals.insert(key.into_owned(), cell);
            vm.eval_root_push(Value::ref_value(cell));
            Ok(())
        }
    }
}
