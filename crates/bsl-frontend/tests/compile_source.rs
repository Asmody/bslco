use bsl_frontend::{compile_source_module, validate_source_module, SourceCompileError};
use bsl_semantics::standard_registry;

#[test]
fn compile_source_accepts_implicit_body_variables_like_file_modules() {
    // OneScript oracle: a body assignment defines a variable visible to the
    // body's statements but NOT to the module's procedures/functions
    // ("Неизвестный символ" inside the procedure). Snippets and file modules
    // share the same rule since the binder collects body assignments.
    let source = "А = 1;\nСообщить(А);\n";
    let compiled = compile_source_module(source, "snippet", &standard_registry())
        .expect("implicit body assignment must compile");
    assert!(compiled
        .bytecode
        .functions
        .iter()
        .any(|f| f.name == "$entry"));

    let method_reader = "Функция Тест() Экспорт\n\
                          Возврат А;\n\
                      КонецФункции\n\
                      А = 1;\n";
    let error = compile_source_module(method_reader, "snippet", &standard_registry())
        .expect_err("procedures must not see implicit body variables");
    match error {
        SourceCompileError::Diagnostics { stage, diagnostics } => {
            assert_eq!(stage, "bind");
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.code == "sem.unknown_identifier"),
                "diagnostics: {diagnostics:?}"
            );
        }
        other => panic!("expected bind diagnostics, got {other:?}"),
    }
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
