use bsl_semantics::{
    bind_module, ContextRegistry, HirCallTarget, HirExpr, HirModule, HirNewType, HirStmt,
};
use bsl_syntax::{parse_module, BinaryOp, SourceId, SourceText, UnaryOp};

fn bind(src: &str) -> HirModule {
    let text = SourceText::new(SourceId(0), "snapshot.os", src);
    let parsed = parse_module(&text);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse: {:?}",
        parsed.diagnostics
    );
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    let result = bind_module(&parsed.module, &registry);
    assert!(
        result.diagnostics.is_empty(),
        "bind: {:?}",
        result.diagnostics
    );
    result.module
}

fn render_expr(expr: &HirExpr) -> String {
    match expr {
        HirExpr::Number { raw, .. } => raw.clone(),
        HirExpr::String { raw, .. } => raw.clone(),
        HirExpr::Date { raw, .. } => raw.clone(),
        HirExpr::Bool { value, .. } => if *value { "Истина" } else { "Ложь" }.to_string(),
        HirExpr::Undefined { .. } => "Неопределено".to_string(),
        HirExpr::Null { .. } => "Null".to_string(),
        HirExpr::Omitted { .. } => "<omitted>".to_string(),
        HirExpr::Var { symbol, name, .. } => format!("var#{symbol}:{name}"),
        HirExpr::EvalName { name, .. } => format!("eval:{name}"),
        HirExpr::This { .. } => "this".to_string(),
        HirExpr::MethodRef { symbol, name, .. } => format!("method-ref#{symbol}:{name}"),
        HirExpr::GlobalFunctionRef { name, .. } => format!("global:{name}"),
        HirExpr::GlobalProperty { name, .. } => format!("global-prop:{name}"),
        HirExpr::Member { object, name, .. } => format!("{}.{name}", render_expr(object)),
        HirExpr::ModuleRef { name, .. } => format!("module:{name}"),
        HirExpr::ImportedVar { name, .. } => format!("imported-var:{name}"),
        HirExpr::ImportedMethodRef { name, .. } => format!("imported-method:{name}"),
        HirExpr::Index { object, index, .. } => {
            format!("{}[{}]", render_expr(object), render_expr(index))
        }
        HirExpr::Call { target, args, .. } => {
            let callee = match target {
                HirCallTarget::Method { name, .. } => format!("method:{name}"),
                HirCallTarget::GlobalFunction { name, .. } => format!("global:{name}"),
                HirCallTarget::ImportedMethod { name, .. } => format!("imported:{name}"),
                HirCallTarget::Dynamic(callee) => render_expr(callee),
                HirCallTarget::EvalName { name } => format!("eval-call:{name}"),
            };
            let args: Vec<_> = args.iter().map(render_expr).collect();
            format!("{callee}({})", args.join(", "))
        }
        HirExpr::New { type_ref, args, .. } => {
            let ty = match type_ref {
                HirNewType::Resolved { name, .. } => format!("type:{name}"),
                HirNewType::Dynamic(expr) => format!("dyn:{}", render_expr(expr)),
                HirNewType::Unresolved { name, .. } => format!("?{name}"),
            };
            let args: Vec<_> = args.iter().map(render_expr).collect();
            format!("Новый {ty}({})", args.join(", "))
        }
        HirExpr::Ternary {
            condition,
            when_true,
            when_false,
            ..
        } => format!(
            "?({}, {}, {})",
            render_expr(condition),
            render_expr(when_true),
            render_expr(when_false)
        ),
        HirExpr::Unary { op, operand, .. } => {
            let op = match op {
                UnaryOp::Plus => "+",
                UnaryOp::Minus => "-",
                UnaryOp::Not => "Не",
            };
            format!("({op} {})", render_expr(operand))
        }
        HirExpr::Binary {
            op, left, right, ..
        } => {
            let op = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::Eq => "=",
                BinaryOp::NotEq => "<>",
                BinaryOp::Lt => "<",
                BinaryOp::Le => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Ge => ">=",
                BinaryOp::And => "И",
                BinaryOp::Or => "ИЛИ",
            };
            format!("({} {op} {})", render_expr(left), render_expr(right))
        }
        HirExpr::ArrayLiteral { items, .. } => {
            let parts: Vec<_> = items
                .iter()
                .map(|item| {
                    let value = render_expr(&item.value);
                    if item.spread {
                        format!("...{value}")
                    } else {
                        value
                    }
                })
                .collect();
            format!("[{}]", parts.join(", "))
        }
        HirExpr::StructLiteral { fields, .. } => {
            let parts: Vec<_> = fields
                .iter()
                .map(|field| {
                    let value = render_expr(&field.value);
                    if field.spread {
                        format!("...{value}")
                    } else {
                        format!("{}: {value}", field.key)
                    }
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn render_stmts(stmts: &[HirStmt], indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    for stmt in stmts {
        match stmt {
            HirStmt::VarDecl { symbols, .. } => {
                out.push_str(&format!("{pad}var-decl {symbols:?}\n"));
            }
            HirStmt::EvalDeclare { names, .. } => {
                out.push_str(&format!("{pad}eval-declare {names:?}\n"));
            }
            HirStmt::Assign { target, value, .. } => {
                out.push_str(&format!(
                    "{pad}assign {} = {}\n",
                    render_expr(target),
                    render_expr(value)
                ));
            }
            HirStmt::Expr { expr, .. } => {
                out.push_str(&format!("{pad}expr {}\n", render_expr(expr)));
            }
            HirStmt::Return { value, .. } => {
                let value = value
                    .as_ref()
                    .map(render_expr)
                    .unwrap_or_else(|| "<void>".to_string());
                out.push_str(&format!("{pad}return {value}\n"));
            }
            HirStmt::If {
                branches,
                else_branch,
                ..
            } => {
                out.push_str(&format!("{pad}if\n"));
                for (cond, body) in branches {
                    out.push_str(&format!("{pad}  when {}\n", render_expr(cond)));
                    render_stmts(body, indent + 4, out);
                }
                if let Some(body) = else_branch {
                    out.push_str(&format!("{pad}  else\n"));
                    render_stmts(body, indent + 4, out);
                }
            }
            HirStmt::While {
                condition, body, ..
            } => {
                out.push_str(&format!("{pad}while {}\n", render_expr(condition)));
                render_stmts(body, indent + 2, out);
            }
            HirStmt::For {
                counter,
                from,
                to,
                body,
                ..
            } => {
                out.push_str(&format!(
                    "{pad}for {} from {} to {}\n",
                    render_expr(counter),
                    render_expr(from),
                    render_expr(to)
                ));
                render_stmts(body, indent + 2, out);
            }
            HirStmt::ForEach {
                var,
                collection,
                body,
                ..
            } => {
                out.push_str(&format!(
                    "{pad}foreach {} in {}\n",
                    render_expr(var),
                    render_expr(collection)
                ));
                render_stmts(body, indent + 2, out);
            }
            HirStmt::Try {
                body, except_body, ..
            } => {
                out.push_str(&format!("{pad}try\n"));
                render_stmts(body, indent + 2, out);
                out.push_str(&format!("{pad}except\n"));
                render_stmts(except_body, indent + 2, out);
            }
            HirStmt::Raise { value, .. } => {
                let value = value
                    .as_ref()
                    .map(render_expr)
                    .unwrap_or_else(|| "<void>".to_string());
                out.push_str(&format!("{pad}raise {value}\n"));
            }
            HirStmt::Break { .. } => out.push_str(&format!("{pad}break\n")),
            HirStmt::Continue { .. } => out.push_str(&format!("{pad}continue\n")),
            HirStmt::Goto { label, .. } => out.push_str(&format!("{pad}goto {label}\n")),
            HirStmt::Label { name, .. } => out.push_str(&format!("{pad}label {name}\n")),
            HirStmt::Execute { code, .. } => {
                out.push_str(&format!("{pad}execute {}\n", render_expr(code)));
            }
            HirStmt::AddHandler { event, handler, .. } => {
                out.push_str(&format!(
                    "{pad}add-handler {}, {}\n",
                    render_expr(event),
                    render_expr(handler)
                ));
            }
            HirStmt::RemoveHandler { event, handler, .. } => {
                out.push_str(&format!(
                    "{pad}remove-handler {}, {}\n",
                    render_expr(event),
                    render_expr(handler)
                ));
            }
        }
    }
}

fn render_module(module: &HirModule) -> String {
    let mut out = String::new();
    out.push_str("symbols:\n");
    for symbol in module.symbols.iter() {
        out.push_str(&format!(
            "  #{} {:?} {} export={}\n",
            symbol.id, symbol.kind, symbol.name, symbol.export
        ));
    }
    out.push_str("vars:\n");
    for var in &module.vars {
        out.push_str(&format!(
            "  #{} {} export={}\n",
            var.symbol, var.name, var.export
        ));
    }
    out.push_str("methods:\n");
    for method in &module.methods {
        let params: Vec<_> = method
            .params
            .iter()
            .map(|p| {
                let default = p
                    .default
                    .as_ref()
                    .map(|d| format!("={}", render_expr(d)))
                    .unwrap_or_default();
                format!(
                    "#{}{}{}{}",
                    p.symbol,
                    p.name,
                    if p.by_value { ":val" } else { "" },
                    default
                )
            })
            .collect();
        out.push_str(&format!(
            "  #{} {:?} {}({}) export={}\n",
            method.symbol,
            method.kind,
            method.name,
            params.join(", "),
            method.export
        ));
        render_stmts(&method.body, 4, &mut out);
    }
    if !module.body.is_empty() {
        out.push_str("body:\n");
        render_stmts(&module.body, 2, &mut out);
    }
    out
}

#[test]
fn snapshot_simple_function() {
    let module = bind(
        "Перем Счетчик Экспорт;\n\
         Функция Удвоить(Знач Х)\n\
             Возврат Х * 2;\n\
         КонецФункции",
    );
    let expected = "\
symbols:
  #0 ModuleVar Счетчик export=true
  #1 ModuleMethod Удвоить export=false
  #2 Param Х export=false
vars:
  #0 Счетчик export=true
methods:
  #1 Function Удвоить(#2Х:val) export=false
    return (var#2:Х * 2)
";
    assert_eq!(render_module(&module), expected);
}

#[test]
fn snapshot_implicit_locals_and_control_flow() {
    let module = bind(
        "Процедура Тест()\n\
             А = 1;\n\
             Если А = 1 Тогда\n\
                 Б = 2;\n\
             КонецЕсли;\n\
         КонецПроцедуры",
    );
    let expected = "\
symbols:
  #0 ModuleMethod Тест export=false
  #1 LocalVar А export=false
  #2 LocalVar Б export=false
vars:
methods:
  #0 Procedure Тест() export=false
    assign var#1:А = 1
    if
      when (var#1:А = 1)
        assign var#2:Б = 2
";
    assert_eq!(render_module(&module), expected);
}
