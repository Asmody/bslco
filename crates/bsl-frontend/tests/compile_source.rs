use bsl_frontend::{compile_source_module, validate_source_module, SourceCompileError};
use bsl_semantics::standard_registry;

#[test]
fn compile_source_adds_implicit_module_variables_and_exports() {
    let source = "Функция Тест() Экспорт\n\
                      Возврат А;\n\
                  КонецФункции\n\
                  А = 1;\n";
    let compiled = compile_source_module(source, "snippet", &standard_registry())
        .expect("compile_source_module");
    assert!(compiled
        .hir
        .vars
        .iter()
        .any(|v| v.name.eq_ignore_ascii_case("А")));
    assert!(compiled
        .hir
        .methods
        .iter()
        .any(|m| m.name == "Тест" && m.export));
    assert!(compiled
        .bytecode
        .functions
        .iter()
        .any(|f| f.name == "$entry"));
    assert!(compiled.source_text.contains("Функция Тест"));
}

#[test]
fn validate_source_reports_parse_diagnostics() {
    let error = validate_source_module("Процедура Сломанная(", "snippet", &standard_registry())
        .expect_err("broken syntax must fail validation");
    match error {
        SourceCompileError::Diagnostics { stage, diagnostics } => {
            assert_eq!(stage, "parse");
            assert!(!diagnostics.is_empty());
        }
        other => panic!("expected parse diagnostics, got {other:?}"),
    }
}
