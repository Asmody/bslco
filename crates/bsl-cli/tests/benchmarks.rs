use std::fs;
use std::path::{Path, PathBuf};

fn benchmarks_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("benchmarks")
}

#[test]
fn benchmark_scripts_compile_and_contain_bench_marker() {
    let dir = benchmarks_dir();
    let mut scripts: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", dir.display()))
        .map(|entry| entry.expect("read benchmark directory entry").path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("os"))
        .collect();
    scripts.sort();

    let mut stems: Vec<String> = scripts
        .iter()
        .map(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .expect("benchmark file stem")
                .to_string()
        })
        .collect();
    stems.sort();
    assert_eq!(
        stems,
        vec![
            "calls".to_string(),
            "collections".to_string(),
            "decimal".to_string(),
            "io".to_string(),
            "loops".to_string(),
            "strings".to_string(),
        ],
        "unexpected benchmark set in {}",
        dir.display()
    );

    for path in &scripts {
        assert!(
            Path::new(path).is_file(),
            "benchmark entry is not a file: {}",
            path.display()
        );
        let source = fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
        assert!(
            source.contains("BENCH "),
            "benchmark {} must contain a BENCH marker",
            path.display()
        );
        if let Err(error) = bsl_conformance::compile_file(path) {
            panic!("benchmark {} failed to compile: {error}", path.display());
        }
    }
}
