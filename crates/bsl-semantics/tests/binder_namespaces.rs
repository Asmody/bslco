use bsl_semantics::{
    bind_module, BindResult, ContextRegistry, HirCallTarget, HirExpr, HirStmt, ParamInfo,
    SymbolKind,
};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn registry() -> ContextRegistry {
    let mut r = ContextRegistry::new();
    r.register_global_function(
        "Pow",
        &[],
        vec![ParamInfo::required("Число"), ParamInfo::required("Степень")],
        true,
    );
    r
}

fn bind(src: &str) -> BindResult {
    let text = SourceText::new(SourceId(0), "t.os", src);
    let parsed = parse_module(&text);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse diagnostics: {:?}",
        parsed.diagnostics
    );
    bind_module(&parsed.module, &registry())
}

#[test]
fn module_var_and_method_may_share_a_name() {
    let result = bind(
        "Перем Значение;\n\
         Функция Значение()\n\
             Возврат 1;\n\
         КонецФункции\n\
         Функция Тест()\n\
             А = Значение;\n\
             Б = Значение();\n\
             Возврат Значение;\n\
         КонецФункции",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        result
            .module
            .symbols
            .iter()
            .filter(|s| s.name == "Значение")
            .count(),
        2
    );
    let test = &result.module.methods[1];
    match &test.body[0] {
        HirStmt::Assign {
            value: HirExpr::Var { symbol, .. },
            ..
        } => {
            assert_eq!(
                result.module.symbols.get(*symbol).kind,
                SymbolKind::ModuleVar
            );
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &test.body[1] {
        HirStmt::Assign {
            value:
                HirExpr::Call {
                    target: HirCallTarget::Method { symbol, name },
                    ..
                },
            ..
        } => {
            assert_eq!(name, "Значение");
            assert_eq!(
                result.module.symbols.get(*symbol).kind,
                SymbolKind::ModuleMethod
            );
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    assert!(matches!(
        &test.body[2],
        HirStmt::Return { value: Some(HirExpr::Var { symbol, .. }), .. }
            if result.module.symbols.get(*symbol).kind == SymbolKind::ModuleVar
    ));
}

#[test]
fn implicit_local_may_shadow_module_method() {
    let result = bind(
        "Процедура Метод()\n\
         КонецПроцедуры\n\
         Процедура П()\n\
             Метод = 1;\n\
             А = Метод;\n\
             Метод();\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let method_id = result
        .module
        .symbols
        .iter()
        .find(|s| s.name == "Метод" && s.kind == SymbolKind::ModuleMethod)
        .expect("module method symbol")
        .id;
    let proc = &result.module.methods[1];
    match &proc.body[0] {
        HirStmt::Assign {
            target: HirExpr::Var { symbol, .. },
            ..
        } => {
            assert_eq!(
                result.module.symbols.get(*symbol).kind,
                SymbolKind::LocalVar
            );
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &proc.body[1] {
        HirStmt::Assign {
            value: HirExpr::Var { symbol, .. },
            ..
        } => {
            assert_eq!(
                result.module.symbols.get(*symbol).kind,
                SymbolKind::LocalVar
            );
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &proc.body[2] {
        HirStmt::Expr {
            expr:
                HirExpr::Call {
                    target: HirCallTarget::Method { symbol, .. },
                    ..
                },
            ..
        } => {
            assert_eq!(*symbol, method_id);
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn local_may_shadow_global_function_for_value_reads() {
    let result = bind(
        "Процедура П()\n\
             Pow = 1;\n\
             А = Pow;\n\
             Б = Pow(2, 3);\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let proc = &result.module.methods[0];
    match &proc.body[0] {
        HirStmt::Assign {
            target: HirExpr::Var { symbol, .. },
            ..
        } => {
            assert_eq!(
                result.module.symbols.get(*symbol).kind,
                SymbolKind::LocalVar
            );
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &proc.body[1] {
        HirStmt::Assign {
            value: HirExpr::Var { symbol, .. },
            ..
        } => {
            assert_eq!(
                result.module.symbols.get(*symbol).kind,
                SymbolKind::LocalVar
            );
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &proc.body[2] {
        HirStmt::Assign {
            value:
                HirExpr::Call {
                    target: HirCallTarget::GlobalFunction { name, .. },
                    ..
                },
            ..
        } => {
            assert_eq!(name, "Pow");
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn event_handler_prefers_module_method_over_local() {
    let result = bind(
        "Перем Событие;\n\
         Процедура Обработчик()\n\
         КонецПроцедуры\n\
         Процедура П()\n\
             Перем Обработчик;\n\
             ДобавитьОбработчик Событие, Обработчик;\n\
             УдалитьОбработчик Событие, Обработчик;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let method_id = result
        .module
        .symbols
        .iter()
        .find(|s| s.name == "Обработчик" && s.kind == SymbolKind::ModuleMethod)
        .expect("module method symbol")
        .id;
    let proc = &result.module.methods[1];
    match &proc.body[1] {
        HirStmt::AddHandler { event, handler, .. } => {
            assert!(matches!(
                event,
                HirExpr::Var { symbol, .. }
                    if result.module.symbols.get(*symbol).kind == SymbolKind::ModuleVar
            ));
            assert!(matches!(handler, HirExpr::MethodRef { symbol, .. } if *symbol == method_id));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &proc.body[2] {
        HirStmt::RemoveHandler { handler, .. } => {
            assert!(matches!(handler, HirExpr::MethodRef { symbol, .. } if *symbol == method_id));
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn assignment_to_implicit_this_object_is_rejected() {
    let result = bind(
        "Процедура П()\n\
             этотобъект = 1;\n\
         КонецПроцедуры",
    );
    let codes: Vec<_> = result.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(codes, vec!["sem.invalid_assignment_target"]);

    let declared = bind(
        "Перем ЭтотОбъект;\n\
         Процедура П()\n\
             этотобъект = 1;\n\
         КонецПроцедуры",
    );
    assert!(
        declared.diagnostics.is_empty(),
        "{:?}",
        declared.diagnostics
    );
    match &declared.module.methods[0].body[0] {
        HirStmt::Assign {
            target: HirExpr::Var { symbol, .. },
            ..
        } => {
            assert_eq!(
                declared.module.symbols.get(*symbol).kind,
                SymbolKind::ModuleVar
            );
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn mixed_case_names_resolve_case_insensitively() {
    let result = bind(
        "Перем СЧЕТЧИК;\n\
         Процедура П()\n\
             Счетчик = 1;\n\
             А = сЧеТчИк;\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert!(!result
        .diagnostics
        .iter()
        .any(|d| d.code == "sem.unknown_identifier"));
    let locals: Vec<_> = result
        .module
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::LocalVar)
        .collect();
    assert_eq!(locals.len(), 1);
    assert_eq!(locals[0].name, "А");
    let proc = &result.module.methods[0];
    match &proc.body[0] {
        HirStmt::Assign {
            target: HirExpr::Var { symbol, .. },
            ..
        } => {
            assert_eq!(
                result.module.symbols.get(*symbol).kind,
                SymbolKind::ModuleVar
            );
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
    match &proc.body[1] {
        HirStmt::Assign {
            value: HirExpr::Var { symbol, .. },
            ..
        } => {
            assert_eq!(
                result.module.symbols.get(*symbol).kind,
                SymbolKind::ModuleVar
            );
        }
        other => panic!("unexpected stmt: {other:?}"),
    }
}
