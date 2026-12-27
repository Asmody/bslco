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
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn assert_contains(haystack: &str, needle: &str, context: &str) {
    assert!(
        haystack.contains(needle),
        "{context} must contain {needle:?}"
    );
}

#[test]
fn architecture_doc_has_required_sections() {
    let text = read_repo_file("docs/architecture.md");
    for section in [
        "## Назначение и границы v1",
        "## Крейты и поток данных",
        "## Модель значений, память и GC",
        "## VM и исключения",
        "## LLVM AOT и статическая политика",
        "## Конформность, тесты и бенчмарки",
    ] {
        assert_contains(&text, section, "docs/architecture.md");
    }
}

#[test]
fn readme_documents_v1_state_and_limitations() {
    let readme = read_repo_file("README.md");
    for needle in [
        "bslco run <script.os>",
        "M5",
        "v1.0.0",
        "docs/architecture.md",
        "docs/benchmarks/2026-12-27-compute-benchmarks.md",
        "docs/benchmarks/2026-12-27-benchmark.md",
        "docs/decisions/2026-12-27-aot-dynamic-code-policy.md",
    ] {
        assert_contains(&readme, needle, "README.md");
    }
    assert_contains(&readme, "297", "README.md (static AOT test count)");
    assert_contains(&readme, "26", "README.md (static AOT file count)");
    assert_contains(&readme, "M4c", "README.md (deferred full profile)");
    assert_contains(&readme, "full", "README.md (deferred full profile)");
}

#[test]
fn changelog_has_v1_release_entry() {
    let changelog = read_repo_file("CHANGELOG.md");
    assert_contains(&changelog, "## [1.0.0] - 2026-12-27", "CHANGELOG.md");
    assert_contains(&changelog, "Ограничения v1", "CHANGELOG.md");
}

#[test]
fn ci_builds_release_workspace() {
    let ci = read_repo_file(".github/workflows/ci.yml");
    assert_contains(&ci, "cargo build --release --workspace", ".github/workflows/ci.yml");
}
