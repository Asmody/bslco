use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use bsl_conformance::{compile_file, CompileError};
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
        if output
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            continue;
        }
        // Syntax is clean: run the rest of the frontend pipeline (binding,
        // lowering, bytecode validation) without executing the script, so
        // `check` catches the same errors `run` would fail on.
        match compile_file(file) {
            Ok(_) => {}
            Err(CompileError::Diagnostics { stage, diagnostics }) => {
                for diagnostic in &diagnostics {
                    let (line, column) = source.line_col(diagnostic.span.start);
                    writeln!(
                        out,
                        "{}:{}:{}: error[{}]: {} (этап {})",
                        file.display(),
                        line,
                        column,
                        diagnostic.code,
                        diagnostic.message,
                        stage
                    )?;
                    total_errors += 1;
                }
            }
            Err(other) => {
                writeln!(out, "{}: error: {other}", file.display())?;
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
    let mut visited = std::collections::HashSet::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            // Follow symbolic links at most once per directory: a cycle of
            // links pointing at itself must terminate (audit finding).
            let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !visited.insert(canonical) {
                continue;
            }
            for entry in fs::read_dir(&path)? {
                let child = entry?.path();
                if child.is_dir() {
                    stack.push(child);
                } else if is_bsl_file(&child) {
                    out.push(child);
                }
            }
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn is_bsl_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("os") || ext.eq_ignore_ascii_case("tbsl"))
        .unwrap_or(false)
}
