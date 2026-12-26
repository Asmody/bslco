mod check;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: bslc check <file-or-dir>...\n       bslc test <file-or-dir>...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => {
            let paths = &args[1..];
            if paths.is_empty() {
                eprintln!("usage: bslc check <file-or-dir>...");
                return ExitCode::from(2);
            }
            match check::run_check(paths) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::from(1),
                Err(error) => {
                    eprintln!("error: {error}");
                    ExitCode::from(2)
                }
            }
        }
        Some("test") => run_test(&args[1..]),
        Some("--version") | Some("-V") => {
            println!("bslc 0.1.0");
            ExitCode::SUCCESS
        }
        Some("--help") | Some("-h") | None => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown command: {other}");
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn run_test(paths: &[String]) -> ExitCode {
    if paths.is_empty() {
        eprintln!("usage: bslc test <file-or-dir>...");
        return ExitCode::from(2);
    }

    let mut files = Vec::new();
    for path in paths {
        if let Err(error) = collect_test_files(Path::new(path), &mut files) {
            println!("ERROR {path}: {error}");
            return ExitCode::from(1);
        }
    }
    files.sort();
    files.dedup();

    let mut all_ok = true;
    for file in &files {
        match bsl_conformance::run_test_file(file) {
            Ok(report) => {
                println!(
                    "{}: {}/{} passed ({} checks)",
                    file.display(),
                    report.passed_tests,
                    report.total_tests,
                    report.checks
                );
                for failure in &report.failures {
                    println!("  FAIL {}: {}", failure.test, failure.message);
                }
                if !report.ok() {
                    all_ok = false;
                }
            }
            Err(error) => {
                println!("ERROR {}: {}", file.display(), error);
                all_ok = false;
            }
        }
    }

    if all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn collect_test_files(path: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let child = entry.path();
            if child.is_dir() {
                collect_test_files(&child, out)?;
            } else if is_os_file(&child) {
                out.push(child);
            }
        }
    } else {
        out.push(path.to_path_buf());
    }
    Ok(())
}

fn is_os_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("os"))
        .unwrap_or(false)
}
