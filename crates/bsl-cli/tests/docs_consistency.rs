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
        "AOT/VM = 0.23x",
        "VM/OneScript = 0.42x",
        "AOT/OneScript = 0.10x",
        "§7.4",
        "2026-12-31-compute-benchmarks.md",
    ] {
        assert_contains(&text, needle, "docs/architecture.md (benchmark/DoD notes)");
    }
    assert!(
        !text.contains("docs/superpowers") && !text.contains("m1-t2-audit"),
        "docs/architecture.md must not link to removed internal documents"
    );
}

#[test]
fn readme_documents_build_cli_aot_benchmarks_and_license() {
    let readme = read_repo_file("README.md");
    for needle in [
        "## Сборка",
        "## CLI",
        "## AOT-сборка",
        "## Бенчмарки",
        "## Документация",
        "## Лицензия",
        "## Благодарности",
        "bslco run <script.os> [args...]",
        "1.5.0",
        "docs/architecture.md",
        "docs/versioning.md",
        "docs/decisions/2026-12-27-aot-dynamic-code-policy.md",
        "docs/benchmarks/2026-12-31-compute-benchmarks.md",
        "AOT/OneScript = 0.10x",
        "LICENSE-MIT",
        "LICENSE-APACHE",
    ] {
        assert_contains(&readme, needle, "README.md");
    }
}

#[test]
fn changelog_has_v1_release_entry() {
    let changelog = read_repo_file("CHANGELOG.md");
    assert_contains(&changelog, "## [1.0.0] - 2026-12-29", "CHANGELOG.md");
    assert_contains(&changelog, "## [1.5.0] - 2026-12-31", "CHANGELOG.md");
    assert_contains(&changelog, "## [Unreleased]", "CHANGELOG.md");
    assert_contains(&changelog, "Ограничения v1", "CHANGELOG.md");
    assert_contains(&changelog, "docs/versioning.md", "CHANGELOG.md");
}

#[test]
fn ci_and_release_workflows_are_configured() {
    let ci = read_repo_file(".github/workflows/ci.yml");
    assert_contains(
        &ci,
        "cargo build --locked --release --workspace",
        ".github/workflows/ci.yml",
    );
    let release = read_repo_file(".github/workflows/release.yml");
    assert_contains(
        &release,
        "Verify tag matches Cargo.toml version",
        ".github/workflows/release.yml",
    );
}

#[test]
fn license_and_versioning_metadata_are_present() {
    assert_contains(&read_repo_file("LICENSE-MIT"), "MIT License", "LICENSE-MIT");
    assert_contains(
        &read_repo_file("LICENSE-APACHE"),
        "Apache License",
        "LICENSE-APACHE",
    );
    let cargo = read_repo_file("Cargo.toml");
    assert_contains(&cargo, "license = \"MIT OR Apache-2.0\"", "Cargo.toml");
    assert_contains(
        &cargo,
        "repository = \"https://github.com/Asmody/bslco\"",
        "Cargo.toml",
    );
    assert_contains(&cargo, "publish = false", "Cargo.toml");
    let versioning = read_repo_file("docs/versioning.md");
    assert_contains(&versioning, "SemVer", "docs/versioning.md");
}
