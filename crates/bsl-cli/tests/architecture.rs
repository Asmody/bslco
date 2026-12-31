use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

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
    let mut in_section = false;
    let mut deps = BTreeSet::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let header = &trimmed[1..trimmed.len() - 1];
            // `[dependencies.foo]` subtables declare `foo` as a dependency.
            if let Some(sub) = header.strip_prefix(&format!("{section}.")) {
                let name = sub.trim().trim_matches('"');
                if !name.is_empty() && !name.contains('.') {
                    deps.insert(name.to_string());
                }
                in_section = false;
                continue;
            }
            // Plain `[section]` and target-specific `[target.'...'.section]`.
            in_section = header == section || header.ends_with(&format!(".{section}"));
            continue;
        }
        if in_section && !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some((name, _)) = trimmed.split_once('=') {
                let name = name.trim().trim_matches('"');
                if !name.is_empty() {
                    deps.insert(name.to_string());
                }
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

fn assert_only_deps(crate_name: &str, allowed: &[&str]) {
    let deps = section_deps(crate_name, "dependencies");
    let allowed: BTreeSet<String> = allowed.iter().map(|item| item.to_string()).collect();
    assert!(
        deps.is_subset(&allowed),
        "{} has disallowed dependencies: {:?}",
        crate_name,
        deps.difference(&allowed).collect::<Vec<_>>()
    );
}

#[test]
fn dependency_rule_is_enforced() {
    assert!(section_deps("bsl-abi", "dependencies").is_empty());
    assert!(section_deps("bsl-stdlib", "dependencies").is_empty());
    assert!(section_deps("bsl-literal", "dependencies").is_empty());
    assert!(section_deps("bsl-syntax", "dependencies").is_empty());
    assert!(
        !section_deps("bsl-syntax", "dev-dependencies").contains("bsl-abi"),
        "bsl-syntax tests must not depend on bsl-abi"
    );

    assert_only_deps("bsl-semantics", &["bsl-syntax", "bsl-stdlib"]);
    assert_only_deps("bsl-ir", &["bsl-syntax", "bsl-semantics", "bsl-literal"]);
    assert_only_deps("bsl-frontend", &["bsl-syntax", "bsl-semantics", "bsl-ir"]);
    // Stage 3.6 increment 3: bsl-rt-core is the runtime's pure-model core
    // (value/heap state machine, ops/args/encoding, pure date math, regex
    // engine) and may only depend on the shared ABI contract;
    // bsl-rt-stdlib owns the `Runtime` facade, its dispatchers and every
    // domain module and depends only on the core; the FFI shell bsl-runtime
    // keeps the staticlib and re-exports both.
    assert_only_deps("bsl-rt-core", &["bsl-abi", "bsl-literal"]);
    assert_only_deps("bsl-rt-stdlib", &["bsl-rt-core"]);
    assert_only_deps(
        "bsl-runtime",
        &["bsl-abi", "bsl-stdlib", "bsl-rt-core", "bsl-rt-stdlib"],
    );
    for forbidden in [
        "bsl-rt-stdlib",
        "bsl-llvm",
        "bsl-cli",
        "bsl-conformance",
        "bsl-vm",
        "bsl-host",
    ] {
        assert!(
            !section_deps("bsl-rt-core", "dependencies").contains(forbidden),
            "bsl-rt-core [dependencies] must not include {forbidden}"
        );
    }
    for forbidden in [
        "bsl-abi",
        "bsl-stdlib",
        "bsl-runtime",
        "bsl-llvm",
        "bsl-cli",
        "bsl-conformance",
        "bsl-vm",
        "bsl-host",
    ] {
        assert!(
            !section_deps("bsl-rt-stdlib", "dependencies").contains(forbidden),
            "bsl-rt-stdlib [dependencies] must not include {forbidden}"
        );
    }

    for forbidden in ["bsl-conformance", "bsl-llvm", "bsl-cli"] {
        assert!(
            !section_deps("bsl-vm", "dependencies").contains(forbidden),
            "bsl-vm [dependencies] must not include {forbidden}"
        );
    }
    for forbidden in ["bsl-conformance", "bsl-vm", "bsl-runtime"] {
        assert!(
            !section_deps("bsl-llvm", "dependencies").contains(forbidden),
            "bsl-llvm [dependencies] must not include {forbidden}"
        );
    }
    assert!(section_deps("bsl-llvm", "dev-dependencies").contains("bsl-conformance"));
    for forbidden in ["bsl-llvm", "bsl-cli"] {
        assert!(
            !section_deps("bsl-conformance", "dependencies").contains(forbidden),
            "bsl-conformance [dependencies] must not include {forbidden}"
        );
    }
    // Stage 3.3: the script-execution service layer lives in bsl-host;
    // the CLI must not reach the reference/test crate.
    assert_only_deps(
        "bsl-host",
        &["bsl-runtime", "bsl-vm", "bsl-frontend", "bsl-semantics"],
    );
    for forbidden in ["bsl-llvm", "bsl-cli", "bsl-conformance"] {
        assert!(
            !section_deps("bsl-host", "dependencies").contains(forbidden),
            "bsl-host [dependencies] must not include {forbidden}"
        );
    }
    assert_only_deps("bsl-conformance", &["bsl-host"]);
    assert!(
        section_deps("bsl-conformance", "dependencies").contains("bsl-host"),
        "bsl-conformance re-exports the host surface: {deps:?}",
        deps = section_deps("bsl-conformance", "dependencies")
    );
    assert_only_deps("bsl-cli", &["bsl-syntax", "bsl-host", "bsl-llvm"]);
    assert!(
        !section_deps("bsl-cli", "dependencies").contains("bsl-conformance"),
        "bsl-cli [dependencies] must not include bsl-conformance (audit item 3.3)"
    );
}

fn source_files(crate_name: &str) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let entries = fs::read_dir(dir)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()));
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }
    let root = repo_path(&format!("crates/{crate_name}/src"));
    assert!(
        root.is_dir(),
        "missing source directory for {crate_name}: {}",
        root.display()
    );
    let mut files = Vec::new();
    walk(&root, &mut files);
    assert!(
        !files.is_empty(),
        "no Rust source files found for {crate_name} under {}",
        root.display()
    );
    files
}

#[test]
fn inner_layers_do_not_touch_os_services() {
    for crate_name in [
        "bsl-abi",
        "bsl-stdlib",
        "bsl-literal",
        "bsl-syntax",
        "bsl-semantics",
        "bsl-ir",
    ] {
        for path in source_files(crate_name) {
            let text = fs::read_to_string(&path).unwrap();
            for needle in ["std::fs", "std::process", "std::net", "std::env"] {
                assert!(
                    !text.contains(needle),
                    "{} must not reference {needle}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn frontend_and_llvm_do_not_reach_outer_layers() {
    for needle in [
        "bsl_vm",
        "bsl_runtime",
        "bsl_llvm",
        "bsl_conformance",
        "bsl_cli",
    ] {
        for path in source_files("bsl-frontend") {
            let text = fs::read_to_string(&path).unwrap();
            assert!(
                !text.contains(needle),
                "{} must not reference {needle}",
                path.display()
            );
        }
    }
    for path in source_files("bsl-llvm") {
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("bsl_conformance"),
            "{} must not reference bsl_conformance",
            path.display()
        );
    }
}
