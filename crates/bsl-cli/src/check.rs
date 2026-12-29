use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use bsl_syntax::{parse_module, Severity, SourceId, SourceText};

pub fn run_check(paths: &[String]) -> io::Result<bool> {
    let mut files = Vec::new();
    for path in paths {
        collect_files(Path::new(path), &mut files)?;
    }
    files.sort();
    files.dedup();

    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let mut total_errors = 0usize;
    for file in &files {
        let text = fs::read_to_string(file)?;
        let source = SourceText::new(SourceId(0), file.display().to_string(), text);
        let output = parse_module(&source);
        for diagnostic in &output.diagnostics {
            let (line, column) = source.line_col(diagnostic.span.start);
            let severity = match diagnostic.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            writeln!(
                out,
                "{}:{}:{}: {}[{}]: {}",
                file.display(),
                line,
                column,
                severity,
                diagnostic.code,
                diagnostic.message
            )?;
            if diagnostic.severity == Severity::Error {
                total_errors += 1;
            }
        }
    }
    writeln!(
        out,
        "{} files checked, {} errors",
        files.len(),
        total_errors
    )?;
    out.flush()?;
    Ok(total_errors == 0)
}

fn collect_files(path: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let child = entry.path();
            if child.is_dir() {
                collect_files(&child, out)?;
            } else if is_bsl_file(&child) {
                out.push(child);
            }
        }
    } else {
        out.push(path.to_path_buf());
    }
    Ok(())
}

fn is_bsl_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("os") || ext.eq_ignore_ascii_case("tbsl"))
        .unwrap_or(false)
}
