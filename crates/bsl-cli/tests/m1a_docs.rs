#[test]
fn t2_audit_document_has_required_sections() {
    let path = format!("{}/../../docs/m1-t2-audit.md", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
    assert!(text.starts_with("# T2 audit"), "title heading missing");
    for required in ["## Аудит", "## Выбранный список T2 для v1"] {
        assert!(text.contains(required), "missing section: {required}");
    }
    for file in [
        "file-object.os",
        "text-read.os",
        "text-write.os",
        "encodings.os",
        "temp-files.os",
        "global-json.os",
        "regex.os",
    ] {
        assert!(text.contains(file), "audit missing {file}");
    }
    let selected = text
        .split("## Выбранный список T2 для v1")
        .nth(1)
        .unwrap();
    assert!(selected.lines().filter(|l| l.trim_start().starts_with("- ")).count() >= 1);
}
