use std::fs;
use std::path::{Path, PathBuf};

use bsl_syntax::{parse_module, Severity, SourceId, SourceText};

fn collect_os(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            let child = entry.unwrap().path();
            if child.is_dir() {
                collect_os(&child, out);
            } else if child
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("os"))
                .unwrap_or(false)
            {
                out.push(child);
            }
        }
    } else {
        out.push(path.to_path_buf());
    }
}

#[test]
#[ignore = "requires BSLCO_REFERENCE_TESTS pointing at the OneScript tests directory"]
fn parse_all_reference_corpus() {
    let root = std::env::var("BSLCO_REFERENCE_TESTS")
        .expect("BSLCO_REFERENCE_TESTS must point to the OneScript tests directory");
    let mut files = Vec::new();
    collect_os(Path::new(&root), &mut files);
    files.sort();
    assert!(!files.is_empty(), "no .os files found under {root}");

    let expected_errors = ["preprocessor/use-fail.os", "preprocessor/multiline-fail.os"];
    let root_path = Path::new(&root);
    let mut failures = Vec::new();
    let mut unexpected_ok = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()));
        let source = SourceText::new(SourceId(0), file.display().to_string(), text);
        let output = parse_module(&source);
        let errors: Vec<_> = output
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .cloned()
            .collect();
        let relative = file
            .strip_prefix(root_path)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        let should_fail = expected_errors.contains(&relative.as_str());
        if should_fail && errors.is_empty() {
            unexpected_ok.push(relative.clone());
        } else if !should_fail && !errors.is_empty() {
            failures.push((relative.clone(), errors));
        }
    }
    if !unexpected_ok.is_empty() {
        eprintln!("files expected to fail but parsed cleanly: {unexpected_ok:?}");
    }
    if !failures.is_empty() {
        for (file, errors) in &failures {
            eprintln!("{}: {} errors", file, errors.len());
            for error in errors.iter().take(5) {
                eprintln!("  {}: {}", error.code, error.message);
            }
        }
        panic!(
            "{} of {} files failed to parse",
            failures.len(),
            files.len()
        );
    }
    assert!(
        unexpected_ok.is_empty(),
        "expected-error fixtures parsed cleanly"
    );
    println!(
        "parsed {} files ({} expected-error fixtures)",
        files.len(),
        expected_errors.len()
    );
}
