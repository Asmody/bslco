use bsl_semantics::{
    bind_module, ContextRegistry, HirExpr, HirStmt,
};
use bsl_syntax::{parse_module, SourceId, SourceText};

#[test]
fn binds_tbsl_array_and_struct_literals_with_registry_type_ids() {
    let mut registry = ContextRegistry::new();
    registry.register_type("Массив", &["Array"], true);
    registry.register_type("Структура", &["Structure"], true);
    let text = SourceText::new(
        SourceId(0),
        "t.tbsl",
        "Перем А, Б, В, Г;\nА = [1, ...Б];\nВ = {X: А, ...Г};",
    );
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let result = bind_module(&parsed.module, &registry);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);

    let array_type = registry.find_type("Массив").unwrap().id;
    let struct_type = registry.find_type("Структура").unwrap().id;
    let mut saw_array = false;
    let mut saw_struct = false;
    for stmt in &result.module.body {
        let HirStmt::Assign { value, .. } = stmt else {
            continue;
        };
        match value {
            HirExpr::ArrayLiteral {
                array_type: actual_array,
                items,
                ..
            } => {
                assert_eq!(*actual_array, array_type);
                assert_eq!(items.len(), 2);
                assert!(!items[0].spread);
                assert!(items[1].spread);
                assert!(matches!(items[1].value, HirExpr::Var { .. }));
                saw_array = true;
            }
            HirExpr::StructLiteral {
                struct_type: actual_struct,
                fields,
                ..
            } => {
                assert_eq!(*actual_struct, struct_type);
                assert_eq!(fields.len(), 2);
                assert_eq!(fields[0].key, "X");
                assert!(!fields[0].spread);
                assert!(matches!(fields[0].value, HirExpr::Var { .. }));
                assert_eq!(fields[1].key, "");
                assert!(fields[1].spread);
                saw_struct = true;
            }
            _ => {}
        }
    }
    assert!(saw_array, "missing array literal binding");
    assert!(saw_struct, "missing struct literal binding");
}
