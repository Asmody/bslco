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
    for needle in [
        "AOT/VM = 0.72x",
        "VM/OneScript = 0.85x",
        "AOT/OneScript = 0.62x",
        "§7.4",
        "2026-12-28-compute-benchmarks.md",
    ] {
        assert_contains(
            &text,
            needle,
            "docs/architecture.md (honest benchmark/DoD notes)",
        );
    }
    assert!(
        !text.contains("compile_file_to_air")
            && !text.contains("runtime-разбор директив препроцессора"),
        "docs/architecture.md must not mention private helper or misleading preprocessor wording"
    );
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
    assert_contains(
        &readme,
        "26 файлов / 297 тестов",
        "README.md (static AOT file/test count)",
    );
    assert_contains(
        &readme,
        "36 эталонных файлов / 505 тестов",
        "README.md (VM reference file/test count)",
    );
    assert_contains(&readme, "M4c", "README.md (deferred full profile)");
    assert_contains(&readme, "full", "README.md (deferred full profile)");
    assert_contains(
        &readme,
        "AOT/OneScript 0.62x",
        "README.md (honest compute benchmark ratio)",
    );
    assert_contains(&readme, "§7.4", "README.md (DoD shortfall disclosure)");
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
