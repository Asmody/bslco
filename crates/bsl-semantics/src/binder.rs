use std::collections::HashMap;

use bsl_syntax::{Diagnostic, DiagnosticBag, Expr, Ident, MethodDecl, Module, Span, Stmt};

use crate::hir::*;
use crate::link::{ExportInfo, ExportKind, ModuleExports};
use crate::module_graph::ModuleId;
use crate::registry::{
    lower_name_cow, names_equal, ContextRegistry, GlobalFunctionId, GlobalPropertyId, TypeId,
};
use crate::symbols::{ParamInfo, SymbolId, SymbolKind, SymbolTable};

pub struct BindResult {
    pub module: HirModule,
    pub diagnostics: Vec<Diagnostic>,
}

pub struct SnippetBindResult {
    pub expression: Option<HirExpr>,
    pub statements: Vec<HirStmt>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn bind_snippet_expression(expr: &Expr, registry: &ContextRegistry) -> SnippetBindResult {
    let context = BindContext {
        imports: Vec::new(),
        module_objects: HashMap::new(),
        exports: &[],
    };
    let mut binder = Binder::new_snippet(registry, &context);
    let locals = HashMap::new();
    let expression = binder.bind_expr(expr, &locals);
    SnippetBindResult {
        expression: Some(expression),
        statements: Vec::new(),
        diagnostics: binder.diagnostics.into_vec(),
    }
}

pub fn bind_snippet_statements(stmts: &[Stmt], registry: &ContextRegistry) -> SnippetBindResult {
    let context = BindContext {
        imports: Vec::new(),
        module_objects: HashMap::new(),
        exports: &[],
    };
    let mut binder = Binder::new_snippet(registry, &context);
    let locals = HashMap::new();
    let statements = binder.bind_statements(stmts, &locals);
    SnippetBindResult {
        expression: None,
        statements,
        diagnostics: binder.diagnostics.into_vec(),
    }
}

#[derive(Debug, Clone)]
pub struct BindContext<'a> {
    pub imports: Vec<HirImport>,
    pub module_objects: HashMap<String, ModuleId>,
    pub exports: &'a [ModuleExports],
}

pub fn bind_module(ast: &Module, registry: &ContextRegistry) -> BindResult {
    bind_module_with_imports(
        ast,
        registry,
        &BindContext {
            imports: ast
                .imports
                .iter()
                .map(|i| HirImport {
                    path: i.path.clone(),
                    target: None,
                    span: i.span,
                })
                .collect(),
            module_objects: HashMap::new(),
            exports: &[],
        },
    )
}

pub fn bind_module_with_imports(
    ast: &Module,
    registry: &ContextRegistry,
    context: &BindContext,
) -> BindResult {
    let mut binder = Binder::new(ast, registry, context);
    let module = binder.bind();
    BindResult {
        module,
        diagnostics: binder.diagnostics.into_vec(),
    }
}

enum NameBinding {
    Symbol(SymbolId, SymbolKind),
    This,
    GlobalFunction(GlobalFunctionId, String),
    GlobalProperty(GlobalPropertyId, String),
    ImportedModule(ModuleId, String),
}

struct MethodPredecl {
    symbol: SymbolId,
    params: Vec<ParamInfo>,
}

const MAX_EXPRESSION_DEPTH: usize = 256;
const MAX_STATEMENT_DEPTH: usize = 64;

struct Binder<'a> {
    ast: Option<&'a Module>,
    registry: &'a ContextRegistry,
    context: &'a BindContext<'a>,
    symbols: SymbolTable,
    diagnostics: DiagnosticBag,
    module_vars: HashMap<String, SymbolId>,
    module_methods: HashMap<String, SymbolId>,
    expr_depth: usize,
    stmt_depth: usize,
    snippet_mode: bool,
}

impl<'a> Binder<'a> {
    fn new(ast: &'a Module, registry: &'a ContextRegistry, context: &'a BindContext<'a>) -> Self {
        Self {
            ast: Some(ast),
            registry,
            context,
            symbols: SymbolTable::default(),
            diagnostics: DiagnosticBag::default(),
            module_vars: HashMap::new(),
            module_methods: HashMap::new(),
            expr_depth: 0,
            stmt_depth: 0,
            snippet_mode: false,
        }
    }

    fn new_snippet(registry: &'a ContextRegistry, context: &'a BindContext<'a>) -> Self {
        Self {
            ast: None,
            registry,
            context,
            symbols: SymbolTable::default(),
            diagnostics: DiagnosticBag::default(),
            module_vars: HashMap::new(),
            module_methods: HashMap::new(),
            expr_depth: 0,
            stmt_depth: 0,
            snippet_mode: true,
        }
    }

    fn diag(&mut self, span: Span, code: &'static str, message: impl Into<String>) {
        self.diagnostics.error(span, code, message);
    }

    fn bind(&mut self) -> HirModule {
        let ast = self.ast.expect("bind_module requires a parsed module");
        let vars = self.predeclare_vars(ast);
        let predecls = self.predeclare_methods(ast);
        self.validate_module_directives(ast);
        let mut methods = Vec::new();
        for (decl, predecl) in ast.methods.iter().zip(predecls.iter()) {
            methods.push(self.bind_method(decl, predecl));
        }
        let mut module_scope = HashMap::new();
        // OneScript oracle: assignments in the module body define implicit
        // variables visible to the body's statements but NOT to the module's
        // procedures/functions ("Неизвестный символ" inside a procedure).
        // Collecting body assignments here gives exactly that scope, for file
        // modules and dynamic snippets alike.
        self.collect_locals(&ast.body, &mut module_scope);
        let body = self.bind_statements(&ast.body, &module_scope);
        let imports = self.context.imports.clone();
        let module_objects = self.context.module_objects.clone();
        HirModule {
            imports,
            module_objects,
            vars,
            methods,
            body,
            symbols: std::mem::take(&mut self.symbols),
            span: ast.span,
        }
    }

    fn predeclare_vars(&mut self, ast: &Module) -> Vec<HirVar> {
        let mut vars = Vec::new();
        for decl in &ast.vars {
            for name in &decl.names {
                let key = name.name.to_lowercase();
                if self.module_vars.contains_key(&key) {
                    self.diag(
                        name.span,
                        "sem.duplicate_variable",
                        format!("Переменная '{}' уже объявлена", name.name),
                    );
                    continue;
                }
                let id = self.symbols.add(
                    &name.name,
                    SymbolKind::ModuleVar,
                    decl.export,
                    name.span,
                    None,
                );
                self.module_vars.insert(key, id);
                vars.push(HirVar {
                    symbol: id,
                    name: name.name.clone(),
                    annotations: decl.annotations.clone(),
                    export: decl.export,
                    span: name.span,
                });
            }
        }
        vars
    }

    fn predeclare_methods(&mut self, ast: &Module) -> Vec<MethodPredecl> {
        let mut predecls = Vec::new();
        for decl in &ast.methods {
            let mut params = Vec::new();
            let mut seen_params = HashMap::new();
            for param in &decl.params {
                let key = param.name.name.to_lowercase();
                if seen_params.insert(key, ()).is_some() {
                    self.diag(
                        param.name.span,
                        "sem.duplicate_param",
                        format!("Параметр '{}' уже объявлен", param.name.name),
                    );
                }
                let optional = param.default.is_some();
                params.push(ParamInfo {
                    name: param.name.name.clone(),
                    by_value: param.by_value,
                    optional,
                    variadic: false,
                });
            }

            let key = decl.name.name.to_lowercase();
            if self.module_methods.contains_key(&key) {
                self.diag(
                    decl.name.span,
                    "sem.duplicate_method",
                    format!("Метод '{}' уже объявлен", decl.name.name),
                );
            }
            let symbol = self.symbols.add(
                &decl.name.name,
                SymbolKind::ModuleMethod,
                decl.export,
                decl.name.span,
                Some(params.clone()),
            );
            self.module_methods.entry(key).or_insert(symbol);
            predecls.push(MethodPredecl { symbol, params });
        }
        predecls
    }

    fn validate_module_directives(&mut self, ast: &Module) {
        let iterator_directive = ast.module_directives.iter().find(|directive| {
            names_equal(&directive.name, "итератор") || names_equal(&directive.name, "iterator")
        });
        let Some(directive) = iterator_directive else {
            return;
        };
        if !self.module_methods.contains_key("следующий") {
            self.diag(
                directive.span,
                "sem.iterator_missing_next",
                "Обязательный метод Следующий отсутствует",
            );
        }
    }

    fn bind_method(&mut self, decl: &MethodDecl, predecl: &MethodPredecl) -> HirMethod {
        let mut locals: HashMap<String, SymbolId> = HashMap::new();
        let mut param_symbols = Vec::new();
        for param in &decl.params {
            let key = param.name.name.to_lowercase();
            let id = self.symbols.add(
                &param.name.name,
                SymbolKind::Param,
                false,
                param.name.span,
                None,
            );
            locals.entry(key).or_insert(id);
            param_symbols.push(id);
        }

        let mut params = Vec::new();
        for ((param, symbol), info) in decl
            .params
            .iter()
            .zip(param_symbols.iter())
            .zip(predecl.params.iter())
        {
            let default = param.default.as_ref().map(|e| self.bind_expr(e, &locals));
            params.push(HirParam {
                symbol: *symbol,
                name: param.name.name.clone(),
                annotations: param.annotations.clone(),
                by_value: info.by_value,
                default,
                span: param.span,
            });
        }

        self.collect_locals(&decl.body, &mut locals);
        let body = self.bind_statements(&decl.body, &locals);
        HirMethod {
            symbol: predecl.symbol,
            name: decl.name.name.clone(),
            annotations: decl.annotations.clone(),
            kind: decl.kind,
            params,
            export: decl.export,
            body,
            span: decl.span,
        }
    }

    fn collect_locals(&mut self, stmts: &[Stmt], locals: &mut HashMap<String, SymbolId>) {
        for stmt in stmts {
            self.collect_locals_stmt(stmt, locals);
        }
    }

    fn collect_locals_stmt(&mut self, stmt: &Stmt, locals: &mut HashMap<String, SymbolId>) {
        match stmt {
            Stmt::Var(decl) => {
                for name in &decl.names {
                    let key = name.name.to_lowercase();
                    if let std::collections::hash_map::Entry::Vacant(e) = locals.entry(key) {
                        let id = self.symbols.add(
                            &name.name,
                            SymbolKind::LocalVar,
                            false,
                            name.span,
                            None,
                        );
                        e.insert(id);
                    } else {
                        self.diag(
                            name.span,
                            "sem.duplicate_local",
                            format!("Локальная переменная '{}' уже объявлена", name.name),
                        );
                    }
                }
            }
            Stmt::Assign {
                target: Expr::Ident(name),
                ..
            } => {
                self.ensure_implicit_local(name, locals);
            }
            Stmt::For {
                counter: Expr::Ident(name),
                body,
                ..
            } => {
                self.ensure_implicit_local(name, locals);
                self.collect_locals(body, locals);
            }
            Stmt::ForEach { var, body, .. } => {
                self.ensure_implicit_local(var, locals);
                self.collect_locals(body, locals);
            }
            Stmt::If {
                branches,
                else_branch,
                ..
            } => {
                for (_, body) in branches {
                    self.collect_locals(body, locals);
                }
                if let Some(body) = else_branch {
                    self.collect_locals(body, locals);
                }
            }
            Stmt::While { body, .. } => self.collect_locals(body, locals),
            Stmt::Try {
                body, except_body, ..
            } => {
                self.collect_locals(body, locals);
                self.collect_locals(except_body, locals);
            }
            _ => {}
        }
    }

    fn ensure_implicit_local(&mut self, ident: &Ident, locals: &mut HashMap<String, SymbolId>) {
        let key = lower_name_cow(&ident.name);
        if locals.contains_key(key.as_ref())
            || self.module_vars.contains_key(key.as_ref())
            || key.as_ref() == "этотобъект"
        {
            return;
        }
        let id = self
            .symbols
            .add(&ident.name, SymbolKind::LocalVar, false, ident.span, None);
        locals.insert(key.into_owned(), id);
    }

    fn resolve_name(&self, name: &str, locals: &HashMap<String, SymbolId>) -> Option<NameBinding> {
        let key = lower_name_cow(name);
        if let Some(&symbol) = locals.get(key.as_ref()) {
            let kind = self.symbols.get(symbol).kind;
            return Some(NameBinding::Symbol(symbol, kind));
        }
        if let Some(&symbol) = self.module_vars.get(key.as_ref()) {
            return Some(NameBinding::Symbol(symbol, SymbolKind::ModuleVar));
        }
        if let Some(&symbol) = self.module_methods.get(key.as_ref()) {
            return Some(NameBinding::Symbol(symbol, SymbolKind::ModuleMethod));
        }
        if let Some(&module) = self.context.module_objects.get(key.as_ref()) {
            return Some(NameBinding::ImportedModule(module, name.to_string()));
        }
        if key.as_ref() == "этотобъект" {
            return Some(NameBinding::This);
        }
        if let Some(function) = self.registry.find_global_function(name) {
            return Some(NameBinding::GlobalFunction(
                function.id,
                function.name.clone(),
            ));
        }
        if let Some(property) = self.registry.find_global_property(name) {
            return Some(NameBinding::GlobalProperty(
                property.id,
                property.name.clone(),
            ));
        }
        None
    }

    fn find_export_of_kind(
        &self,
        module: ModuleId,
        name: &str,
        kind: ExportKind,
    ) -> Option<&ExportInfo> {
        self.context
            .exports
            .iter()
            .find(|m| m.module == module)?
            .exports
            .iter()
            .find(|e| e.kind == kind && names_equal(&e.name, name))
    }

    fn bind_ident(&mut self, ident: &Ident, locals: &HashMap<String, SymbolId>) -> HirExpr {
        if self.snippet_mode {
            return HirExpr::EvalName {
                name: ident.name.clone(),
                span: ident.span,
            };
        }
        let Some(binding) = self.resolve_name(&ident.name, locals) else {
            self.diag(
                ident.span,
                "sem.unknown_identifier",
                format!("Неизвестный идентификатор '{}'", ident.name),
            );
            return HirExpr::Undefined { span: ident.span };
        };
        match binding {
            NameBinding::Symbol(symbol, SymbolKind::ModuleMethod) => HirExpr::MethodRef {
                symbol,
                name: ident.name.clone(),
                span: ident.span,
            },
            NameBinding::Symbol(symbol, _) => HirExpr::Var {
                symbol,
                name: ident.name.clone(),
                span: ident.span,
            },
            NameBinding::This => HirExpr::This { span: ident.span },
            NameBinding::GlobalFunction(id, name) => HirExpr::GlobalFunctionRef {
                id,
                name,
                span: ident.span,
            },
            NameBinding::GlobalProperty(id, name) => HirExpr::GlobalProperty {
                id,
                name,
                span: ident.span,
            },
            NameBinding::ImportedModule(module, name) => HirExpr::ModuleRef {
                module,
                name,
                span: ident.span,
            },
        }
    }

    fn resolve_import_module(
        &self,
        ident: &Ident,
        locals: &HashMap<String, SymbolId>,
    ) -> Option<ModuleId> {
        match self.resolve_name(&ident.name, locals) {
            Some(NameBinding::ImportedModule(module, _)) => Some(module),
            _ => None,
        }
    }

    fn bind_expr(&mut self, expr: &Expr, locals: &HashMap<String, SymbolId>) -> HirExpr {
        if self.expr_depth >= MAX_EXPRESSION_DEPTH {
            self.diag(
                expr.span(),
                "sem.nesting_too_deep",
                "Превышена допустимая глубина вложенности выражения",
            );
            return HirExpr::Undefined { span: expr.span() };
        }
        self.expr_depth += 1;
        let result = self.bind_expr_inner(expr, locals);
        self.expr_depth -= 1;
        result
    }

    fn bind_expr_inner(&mut self, expr: &Expr, locals: &HashMap<String, SymbolId>) -> HirExpr {
        match expr {
            Expr::Number { raw, span } => HirExpr::Number {
                raw: raw.clone(),
                span: *span,
            },
            Expr::String { raw, span } => HirExpr::String {
                raw: raw.clone(),
                span: *span,
            },
            Expr::Date { raw, span } => HirExpr::Date {
                raw: raw.clone(),
                span: *span,
            },
            Expr::Bool { value, span } => HirExpr::Bool {
                value: *value,
                span: *span,
            },
            Expr::Undefined { span } => HirExpr::Undefined { span: *span },
            Expr::Null { span } => HirExpr::Null { span: *span },
            Expr::Omitted { span } => HirExpr::Omitted { span: *span },
            Expr::Ident(ident) => self.bind_ident(ident, locals),
            Expr::Member { object, name, span } => {
                if !self.snippet_mode {
                    if let Expr::Ident(ident) = object.as_ref() {
                        if let Some(module) = self.resolve_import_module(ident, locals) {
                            if let Some(export) =
                                self.find_export_of_kind(module, &name.name, ExportKind::Var)
                            {
                                return HirExpr::ImportedVar {
                                    module,
                                    export: export.id,
                                    name: name.name.clone(),
                                    span: *span,
                                };
                            }
                            if let Some(export) =
                                self.find_export_of_kind(module, &name.name, ExportKind::Method)
                            {
                                return HirExpr::ImportedMethodRef {
                                    module,
                                    export: export.id,
                                    name: name.name.clone(),
                                    span: *span,
                                };
                            }
                            self.diag(
                                name.span,
                                "sem.unknown_module_member",
                                format!("В модуле нет экспортного члена '{}'", name.name),
                            );
                        }
                    }
                }
                HirExpr::Member {
                    object: Box::new(self.bind_expr(object, locals)),
                    name: name.name.clone(),
                    span: *span,
                }
            }
            Expr::Index {
                object,
                index,
                span,
            } => HirExpr::Index {
                object: Box::new(self.bind_expr(object, locals)),
                index: Box::new(self.bind_expr(index, locals)),
                span: *span,
            },
            Expr::Call { callee, args, span } => self.bind_call(callee, args, *span, locals),
            Expr::New {
                type_expr,
                parenthesized_type,
                args,
                span,
            } => self.bind_new(type_expr, args, *span, *parenthesized_type, locals),
            Expr::Ternary {
                condition,
                when_true,
                when_false,
                span,
            } => HirExpr::Ternary {
                condition: Box::new(self.bind_expr(condition, locals)),
                when_true: Box::new(self.bind_expr(when_true, locals)),
                when_false: Box::new(self.bind_expr(when_false, locals)),
                span: *span,
            },
            Expr::Unary { op, operand, span } => HirExpr::Unary {
                op: *op,
                operand: Box::new(self.bind_expr(operand, locals)),
                span: *span,
            },
            Expr::Binary { .. } => {
                // Bind the left spine iteratively: long left-associative
                // chains (`a + b + c + ...`) must not recurse once per
                // operand nor count as expression nesting, so 256-deep
                // chains like OneScript's remain valid.
                let mut spine = Vec::new();
                let mut cursor = expr;
                while let Expr::Binary {
                    op,
                    left,
                    right,
                    span,
                } = cursor
                {
                    spine.push((*op, right, *span));
                    cursor = left.as_ref();
                }
                let mut left_hir = self.bind_expr(cursor, locals);
                for (op, right, span) in spine.into_iter().rev() {
                    let right_hir = self.bind_expr(right, locals);
                    left_hir = HirExpr::Binary {
                        op,
                        left: Box::new(left_hir),
                        right: Box::new(right_hir),
                        span,
                    };
                }
                left_hir
            }
            Expr::ArrayLiteral { items, span } => {
                if self.snippet_mode {
                    self.diag(
                        *span,
                        "sem.typedbsl_literal_in_eval",
                        "Литералы TypedBSL не поддерживаются в Вычислить",
                    );
                    return HirExpr::Undefined { span: *span };
                }
                let array_type = self.literal_type_id("Массив", *span);
                let items = items
                    .iter()
                    .map(|item| HirArrayItem {
                        spread: item.spread,
                        value: self.bind_expr(&item.value, locals),
                        span: item.span,
                    })
                    .collect();
                HirExpr::ArrayLiteral {
                    array_type,
                    items,
                    span: *span,
                }
            }
            Expr::StructLiteral { fields, span } => {
                if self.snippet_mode {
                    self.diag(
                        *span,
                        "sem.typedbsl_literal_in_eval",
                        "Литералы TypedBSL не поддерживаются в Вычислить",
                    );
                    return HirExpr::Undefined { span: *span };
                }
                let struct_type = self.literal_type_id("Структура", *span);
                let fields = fields
                    .iter()
                    .map(|field| HirStructField {
                        key: field.key.name.clone(),
                        spread: field.spread,
                        value: self.bind_expr(&field.value, locals),
                        span: field.span,
                    })
                    .collect();
                HirExpr::StructLiteral {
                    struct_type,
                    fields,
                    span: *span,
                }
            }
        }
    }

    fn literal_type_id(&mut self, name: &str, span: Span) -> TypeId {
        match self.registry.find_type(name) {
            Some(info) => info.id,
            None => {
                self.diag(
                    span,
                    "sem.unknown_type",
                    format!("Неизвестный тип '{name}' для литерала TypedBSL"),
                );
                TypeId(0)
            }
        }
    }

    fn bind_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        span: Span,
        locals: &HashMap<String, SymbolId>,
    ) -> HirExpr {
        if self.snippet_mode {
            let target = match callee {
                Expr::Ident(ident) => HirCallTarget::EvalName {
                    name: ident.name.clone(),
                },
                _ => HirCallTarget::Dynamic(Box::new(self.bind_expr(callee, locals))),
            };
            let (bound_args, arg_modes) = self.bind_call_args(args, None, true, locals);
            return HirExpr::Call {
                target,
                args: bound_args,
                arg_modes,
                span,
            };
        }
        let mut target: Option<HirCallTarget> = None;
        let mut params: Option<Vec<ParamInfo>> = None;

        if let Expr::Member { object, name, .. } = callee {
            if let Expr::Ident(ident) = object.as_ref() {
                if let Some(module) = self.resolve_import_module(ident, locals) {
                    let method_export = self
                        .find_export_of_kind(module, &name.name, ExportKind::Method)
                        .map(|export| (export.id, export.params.clone()));
                    if let Some((export_id, export_params)) = method_export {
                        self.check_arity(span, &name.name, &export_params, args.len());
                        target = Some(HirCallTarget::ImportedMethod {
                            module,
                            export: export_id,
                            name: name.name.clone(),
                        });
                        params = Some(export_params);
                    } else if self
                        .find_export_of_kind(module, &name.name, ExportKind::Var)
                        .is_some()
                    {
                        self.diag(
                            name.span,
                            "sem.not_callable",
                            format!("'{}' не является вызываемой функцией", name.name),
                        );
                    }
                }
            }
        }

        if target.is_none() {
            if let Expr::Ident(ident) = callee {
                let key = lower_name_cow(&ident.name);
                if let Some(&symbol) = self.module_methods.get(key.as_ref()) {
                    let method_params = self.symbols.get(symbol).params.clone().unwrap_or_default();
                    self.check_arity(span, &ident.name, &method_params, args.len());
                    target = Some(HirCallTarget::Method {
                        symbol,
                        name: ident.name.clone(),
                    });
                    params = Some(method_params);
                } else {
                    let binding = self.resolve_name(&ident.name, locals);
                    if matches!(binding, Some(NameBinding::ImportedModule(_, _))) {
                        self.diag(
                            ident.span,
                            "sem.not_callable",
                            format!("'{}' не является вызываемой функцией", ident.name),
                        );
                        target = Some(HirCallTarget::Dynamic(Box::new(
                            self.bind_ident(ident, locals),
                        )));
                    } else if let Some(function) = self.registry.find_global_function(&ident.name) {
                        let function_id = function.id;
                        let function_name = function.name.clone();
                        let function_params = function.params.clone();
                        self.check_arity(span, &ident.name, &function_params, args.len());
                        target = Some(HirCallTarget::GlobalFunction {
                            id: function_id,
                            name: function_name,
                        });
                        params = Some(function_params);
                    } else {
                        target = Some(self.bind_non_callable(ident, binding, locals));
                    }
                }
            } else {
                target = Some(HirCallTarget::Dynamic(Box::new(
                    self.bind_expr(callee, locals),
                )));
            }
        }

        let target = target.expect("call target resolved");
        let dynamic = matches!(target, HirCallTarget::Dynamic(_));
        let (bound_args, arg_modes) = self.bind_call_args(args, params.as_deref(), dynamic, locals);
        HirExpr::Call {
            target,
            args: bound_args,
            arg_modes,
            span,
        }
    }

    fn bind_call_args(
        &mut self,
        args: &[Expr],
        params: Option<&[ParamInfo]>,
        dynamic: bool,
        locals: &HashMap<String, SymbolId>,
    ) -> (Vec<HirExpr>, Vec<HirArgMode>) {
        let mut bound = Vec::with_capacity(args.len());
        let mut modes = Vec::with_capacity(args.len());
        for (index, arg) in args.iter().enumerate() {
            let expr = self.bind_expr(arg, locals);
            let wants_ref = if dynamic {
                true
            } else {
                params
                    .and_then(|p| p.get(index))
                    .map(|p| !p.by_value)
                    .unwrap_or(false)
            };
            let mode = if wants_ref
                && !matches!(arg, Expr::Omitted { .. })
                && is_assignable_argument(arg, &expr)
            {
                HirArgMode::ByRef
            } else {
                HirArgMode::Value
            };
            modes.push(mode);
            bound.push(expr);
        }
        (bound, modes)
    }

    fn bind_non_callable(
        &mut self,
        ident: &Ident,
        binding: Option<NameBinding>,
        locals: &HashMap<String, SymbolId>,
    ) -> HirCallTarget {
        if binding.is_some() {
            self.diag(
                ident.span,
                "sem.not_callable",
                format!("'{}' не является вызываемой функцией", ident.name),
            );
            HirCallTarget::Dynamic(Box::new(self.bind_ident(ident, locals)))
        } else {
            self.diag(
                ident.span,
                "sem.unknown_identifier",
                format!("Неизвестный идентификатор '{}'", ident.name),
            );
            HirCallTarget::Dynamic(Box::new(HirExpr::Undefined { span: ident.span }))
        }
    }

    fn bind_handler(&mut self, expr: &Expr, locals: &HashMap<String, SymbolId>) -> HirExpr {
        if self.snippet_mode {
            return self.bind_expr(expr, locals);
        }
        if let Expr::Ident(ident) = expr {
            let key = lower_name_cow(&ident.name);
            if let Some(&symbol) = self.module_methods.get(key.as_ref()) {
                return HirExpr::MethodRef {
                    symbol,
                    name: ident.name.clone(),
                    span: ident.span,
                };
            }
        }
        if let Expr::Member { object, name, span } = expr {
            if let Expr::Ident(ident) = object.as_ref() {
                if let Some(module) = self.resolve_import_module(ident, locals) {
                    if let Some(export) =
                        self.find_export_of_kind(module, &name.name, ExportKind::Method)
                    {
                        return HirExpr::ImportedMethodRef {
                            module,
                            export: export.id,
                            name: name.name.clone(),
                            span: *span,
                        };
                    }
                }
            }
        }
        self.bind_expr(expr, locals)
    }

    fn check_arity(&mut self, span: Span, name: &str, params: &[ParamInfo], argc: usize) {
        let min = params
            .iter()
            .rposition(|p| !p.optional)
            .map(|i| i + 1)
            .unwrap_or(0);
        let variadic = params.last().map(|p| p.variadic).unwrap_or(false);
        let max = if variadic { usize::MAX } else { params.len() };
        if argc < min || argc > max {
            let expected = if variadic {
                format!("не менее {min}")
            } else {
                format!("от {min} до {max}")
            };
            self.diag(
                span,
                "sem.wrong_arg_count",
                format!(
                    "Неверное число аргументов вызова '{}': передано {}, ожидается {}",
                    name, argc, expected
                ),
            );
        }
    }

    fn bind_new(
        &mut self,
        type_expr: &Expr,
        args: &[Expr],
        span: Span,
        parenthesized_type: bool,
        locals: &HashMap<String, SymbolId>,
    ) -> HirExpr {
        if self.snippet_mode {
            let type_ref = match type_expr {
                Expr::Ident(ident) if !parenthesized_type => HirNewType::Unresolved {
                    name: ident.name.clone(),
                    span: ident.span,
                },
                other => HirNewType::Dynamic(Box::new(self.bind_expr(other, locals))),
            };
            let bound_args = args.iter().map(|a| self.bind_expr(a, locals)).collect();
            return HirExpr::New {
                type_ref,
                args: bound_args,
                span,
            };
        }
        let type_ref = match type_expr {
            Expr::Ident(ident) => match self.registry.find_type(&ident.name) {
                Some(info) => HirNewType::Resolved {
                    id: info.id,
                    name: info.name.clone(),
                },
                None if parenthesized_type => {
                    // `Новый (Имя)` evaluates the parenthesized expression as a type
                    // name; a bare `Новый Имя` is always a class alias, even when a
                    // local variable with the same name exists.
                    match self.resolve_name(&ident.name, locals) {
                        Some(NameBinding::Symbol(_, _))
                        | Some(NameBinding::This)
                        | Some(NameBinding::GlobalProperty(_, _)) => {
                            HirNewType::Dynamic(Box::new(self.bind_ident(ident, locals)))
                        }
                        _ => HirNewType::Unresolved {
                            name: ident.name.clone(),
                            span: ident.span,
                        },
                    }
                }
                None => HirNewType::Unresolved {
                    name: ident.name.clone(),
                    span: ident.span,
                },
            },
            other => HirNewType::Dynamic(Box::new(self.bind_expr(other, locals))),
        };
        let bound_args = args.iter().map(|a| self.bind_expr(a, locals)).collect();
        HirExpr::New {
            type_ref,
            args: bound_args,
            span,
        }
    }

    fn bind_lvalue(&mut self, expr: &Expr, locals: &HashMap<String, SymbolId>) -> HirExpr {
        let bound = self.bind_expr(expr, locals);
        if let HirExpr::ImportedVar {
            module, name, span, ..
        } = &bound
        {
            // Assignment to an exported variable of an imported module:
            // lower it as a member assignment on the module object reference
            // so the VM can write the module's global storage.
            return HirExpr::Member {
                object: Box::new(HirExpr::ModuleRef {
                    module: *module,
                    name: name.clone(),
                    span: *span,
                }),
                name: name.clone(),
                span: *span,
            };
        }
        match (&bound, expr) {
            (HirExpr::Undefined { .. }, _) => bound,
            (HirExpr::Var { .. }, _)
            | (HirExpr::EvalName { .. }, _)
            | (HirExpr::Member { .. }, _)
            | (HirExpr::Index { .. }, _) => bound,
            _ => {
                self.diag(
                    expr.span(),
                    "sem.invalid_assignment_target",
                    "Недопустимая цель присваивания",
                );
                bound
            }
        }
    }

    fn bind_statements(
        &mut self,
        stmts: &[Stmt],
        locals: &HashMap<String, SymbolId>,
    ) -> Vec<HirStmt> {
        if self.stmt_depth >= MAX_STATEMENT_DEPTH {
            if let Some(stmt) = stmts.first() {
                self.diag(
                    stmt.span(),
                    "sem.nesting_too_deep",
                    "Превышена допустимая глубина вложенности конструкций",
                );
            }
            return Vec::new();
        }
        self.stmt_depth += 1;
        let result = stmts
            .iter()
            .filter_map(|stmt| self.bind_stmt(stmt, locals))
            .collect();
        self.stmt_depth -= 1;
        result
    }

    fn bind_stmt(&mut self, stmt: &Stmt, locals: &HashMap<String, SymbolId>) -> Option<HirStmt> {
        match stmt {
            Stmt::Var(decl) => {
                if self.snippet_mode {
                    return Some(HirStmt::EvalDeclare {
                        names: decl.names.iter().map(|name| name.name.clone()).collect(),
                        span: decl.span,
                    });
                }
                let mut symbols = Vec::new();
                for name in &decl.names {
                    let key = lower_name_cow(&name.name);
                    if let Some(&symbol) = locals.get(key.as_ref()) {
                        symbols.push(symbol);
                    } else if let Some(&symbol) = self.module_vars.get(key.as_ref()) {
                        symbols.push(symbol);
                    }
                }
                Some(HirStmt::VarDecl {
                    symbols,
                    span: decl.span,
                })
            }
            Stmt::Assign {
                target,
                value,
                span,
            } => Some(HirStmt::Assign {
                target: self.bind_lvalue(target, locals),
                value: self.bind_expr(value, locals),
                span: *span,
            }),
            Stmt::Expr { expr, span } => Some(HirStmt::Expr {
                expr: self.bind_expr(expr, locals),
                span: *span,
            }),
            Stmt::Return { value, span } => Some(HirStmt::Return {
                value: value.as_ref().map(|e| self.bind_expr(e, locals)),
                span: *span,
            }),
            Stmt::Raise { value, span } => Some(HirStmt::Raise {
                value: value.as_ref().map(|e| self.bind_expr(e, locals)),
                span: *span,
            }),
            Stmt::Break { span } => Some(HirStmt::Break { span: *span }),
            Stmt::Continue { span } => Some(HirStmt::Continue { span: *span }),
            Stmt::Execute { code, span } => Some(HirStmt::Execute {
                code: self.bind_expr(code, locals),
                span: *span,
            }),
            Stmt::AddHandler {
                event,
                handler,
                span,
            } => Some(HirStmt::AddHandler {
                event: self.bind_expr(event, locals),
                handler: self.bind_handler(handler, locals),
                span: *span,
            }),
            Stmt::RemoveHandler {
                event,
                handler,
                span,
            } => Some(HirStmt::RemoveHandler {
                event: self.bind_expr(event, locals),
                handler: self.bind_handler(handler, locals),
                span: *span,
            }),
            Stmt::If {
                branches,
                else_branch,
                span,
            } => {
                let bound_branches = branches
                    .iter()
                    .map(|(condition, body)| {
                        (
                            self.bind_expr(condition, locals),
                            self.bind_statements(body, locals),
                        )
                    })
                    .collect();
                let bound_else = else_branch
                    .as_ref()
                    .map(|body| self.bind_statements(body, locals));
                Some(HirStmt::If {
                    branches: bound_branches,
                    else_branch: bound_else,
                    span: *span,
                })
            }
            Stmt::While {
                condition,
                body,
                span,
            } => Some(HirStmt::While {
                condition: self.bind_expr(condition, locals),
                body: self.bind_statements(body, locals),
                span: *span,
            }),
            Stmt::For {
                counter,
                from,
                to,
                body,
                span,
            } => {
                let counter = match counter {
                    Expr::Ident(_) => self.bind_lvalue(counter, locals),
                    _ => {
                        self.diag(
                            counter.span(),
                            "sem.for_counter_not_variable",
                            "Счётчик цикла Для должен быть переменной",
                        );
                        self.bind_expr(counter, locals)
                    }
                };
                Some(HirStmt::For {
                    counter,
                    from: self.bind_expr(from, locals),
                    to: self.bind_expr(to, locals),
                    body: self.bind_statements(body, locals),
                    span: *span,
                })
            }
            Stmt::ForEach {
                var,
                collection,
                body,
                span,
            } => {
                let var_expr = Expr::Ident(var.clone());
                Some(HirStmt::ForEach {
                    var: self.bind_lvalue(&var_expr, locals),
                    collection: self.bind_expr(collection, locals),
                    body: self.bind_statements(body, locals),
                    span: *span,
                })
            }
            Stmt::Try {
                body,
                except_body,
                span,
            } => Some(HirStmt::Try {
                body: self.bind_statements(body, locals),
                except_body: self.bind_statements(except_body, locals),
                span: *span,
            }),
            Stmt::Goto { label, span } => Some(HirStmt::Goto {
                label: label.name.clone(),
                span: *span,
            }),
            Stmt::Label { name, span } => Some(HirStmt::Label {
                name: name.name.clone(),
                span: *span,
            }),
        }
    }
}

fn is_assignable_argument(raw: &Expr, bound: &HirExpr) -> bool {
    matches!(
        raw,
        Expr::Ident(_) | Expr::Member { .. } | Expr::Index { .. }
    ) && matches!(
        bound,
        HirExpr::Var { .. }
            | HirExpr::EvalName { .. }
            | HirExpr::Member { .. }
            | HirExpr::Index { .. }
    )
}
