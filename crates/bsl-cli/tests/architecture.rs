use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(relative)
}

fn read_repo_file(relative: &str) -> String {
    let path = repo_path(relative);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn section_deps(crate_name: &str, section: &str) -> BTreeSet<String> {
    let manifest = read_repo_file(&format!("crates/{crate_name}/Cargo.toml"));
    let target = format!("[{section}]");
    let mut in_section = false;
    let mut deps = BTreeSet::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_section = trimmed == target;
            continue;
        }
        if in_section && !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some((name, _)) = trimmed.split_once('=') {
                deps.insert(name.trim().to_string());
            }
        }
    }
    deps
}

#[test]
fn bsl_llvm_does_not_depend_on_conformance_vm_or_runtime_in_production() {
    let deps = section_deps("bsl-llvm", "dependencies");
    for forbidden in ["bsl-conformance", "bsl-vm", "bsl-runtime"] {
        assert!(
            !deps.contains(forbidden),
            "bsl-llvm [dependencies] must not include {forbidden}: {deps:?}"
        );
    }
    let dev = section_deps("bsl-llvm", "dev-dependencies");
    assert!(
        dev.contains("bsl-conformance"),
        "differential tests keep bsl-conformance as dev-dependency: {dev:?}"
    );
}
