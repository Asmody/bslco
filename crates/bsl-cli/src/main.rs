mod check;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: bslco check <file-or-dir>...\n       bslco test <file-or-dir>...\n       bslco run <script.os>\n       bslco build <script.os> [-o <exe>] [--emit-llvm <dir>]\n       bslco aot-test <script.os> [-o <exe>] [--emit-llvm <dir>]";
const RUN_USAGE: &str = "usage: bslco run <script.os>";

fn main() -> ExitCode {
    // A non-UTF-8 argument must produce a diagnostic with exit code 2, not a
    // panic (audit finding; `std::env::args` panics on invalid Unicode).
    let args: Vec<String> = match std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(args) => args,
        Err(_) => {
            eprintln!("error: аргументы командной строки должны быть в UTF-8");
            return ExitCode::from(2);
        }
    };
    match args.first().map(String::as_str) {
        Some("check") => {
            let paths = &args[1..];
            if paths.is_empty() {
                eprintln!("usage: bslco check <file-or-dir>...");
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
        Some("run") => run_script(&args[1..]),
        Some("build") => run_build(&args[1..]),
        Some("aot-test") => run_aot_test(&args[1..]),
        Some("--version") | Some("-V") => {
            println!("bslco {}", env!("CARGO_PKG_VERSION"));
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
        eprintln!("usage: bslco test <file-or-dir>...");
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

    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let mut all_ok = true;
    for file in &files {
        match bsl_conformance::run_test_file(file) {
            Ok(report) => {
                let _ = writeln!(
                    out,
                    "{}: {}/{} passed ({} checks)",
                    file.display(),
                    report.passed_tests,
                    report.total_tests,
                    report.checks
                );
                for failure in &report.failures {
                    let _ = writeln!(out, "  FAIL {}: {}", failure.test, failure.message);
                }
                if !report.ok() {
                    all_ok = false;
                }
            }
            Err(error) => {
                let _ = writeln!(out, "ERROR {}: {}", file.display(), error);
                all_ok = false;
            }
        }
    }
    let _ = out.flush();

    if all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

enum ParsedRun {
    Help,
    Script(PathBuf, Vec<String>),
}

fn parse_run_args(args: &[String]) -> Result<ParsedRun, ExitCode> {
    let mut script: Option<PathBuf> = None;
    let mut script_args = Vec::new();
    for arg in args {
        if script.is_some() {
            script_args.push(arg.clone());
            continue;
        }
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{RUN_USAGE}");
                return Ok(ParsedRun::Help);
            }
            value if value.starts_with('-') && value != "-" => {
                eprintln!("error: unknown option '{value}'");
                eprintln!("{RUN_USAGE}");
                return Err(ExitCode::from(2));
            }
            _ => {
                script = Some(PathBuf::from(arg));
            }
        }
    }
    match script {
        Some(script) => Ok(ParsedRun::Script(script, script_args)),
        None => {
            eprintln!("{RUN_USAGE}");
            Err(ExitCode::from(2))
        }
    }
}

fn run_script(args: &[String]) -> ExitCode {
    match parse_run_args(args) {
        Ok(ParsedRun::Help) => ExitCode::SUCCESS,
        Ok(ParsedRun::Script(script, script_args)) => run_script_with_args(script, script_args),
        Err(code) => code,
    }
}

fn run_script_with_args(script: PathBuf, script_args: Vec<String>) -> ExitCode {
    let run = match bsl_conformance::run_script_file_with_args(&script, &script_args) {
        Ok(run) => run,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    // When the session streamed output to stdout as it was produced, the
    // captured buffer would only duplicate it.
    if !run.streamed {
        let mut stdout = io::stdout();
        if stdout
            .write_all(run.output.as_bytes())
            .and_then(|_| stdout.flush())
            .is_err()
        {
            return ExitCode::from(2);
        }
    }
    match run.outcome {
        bsl_conformance::ScriptOutcome::Success => ExitCode::SUCCESS,
        // `ExitCode` is a byte: a plain `as u8` would silently turn
        // ЗавершитьРаботу(256) into exit code 0 (success). Clamp instead.
        bsl_conformance::ScriptOutcome::Exit(code) => ExitCode::from(code.clamp(0, 255) as u8),
        bsl_conformance::ScriptOutcome::BslException { message, trace } => {
            eprint!("error: {message}");
            for frame in &trace {
                eprint!(
                    "\n    в {} (модуль {}, pc {})",
                    frame.function, frame.module, frame.pc
                );
            }
            eprintln!();
            ExitCode::from(1)
        }
        bsl_conformance::ScriptOutcome::Internal(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

fn collect_test_files(path: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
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
                } else if is_os_file(&child) {
                    out.push(child);
                }
            }
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn is_os_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("os") || ext.eq_ignore_ascii_case("tbsl"))
        .unwrap_or(false)
}

struct BuildInvocation {
    script: PathBuf,
    output: PathBuf,
    emit_llvm: Option<PathBuf>,
}

enum ParsedBuild {
    Help,
    Invocation(BuildInvocation),
}

fn build_usage(command: &str) -> String {
    format!("usage: bslco {command} <script.os> [-o <exe>] [--emit-llvm <dir>]")
}

fn parse_build_args(command: &str, args: &[String]) -> Result<ParsedBuild, ExitCode> {
    let usage = build_usage(command);
    let mut script: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut emit_llvm: Option<PathBuf> = None;

    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "-h" | "--help" => {
                println!("{usage}");
                return Ok(ParsedBuild::Help);
            }
            "-o" | "--output" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("error: option '{arg}' requires a value");
                    eprintln!("{usage}");
                    return Err(ExitCode::from(2));
                };
                output = Some(PathBuf::from(value));
            }
            "--emit-llvm" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("error: option '{arg}' requires a value");
                    eprintln!("{usage}");
                    return Err(ExitCode::from(2));
                };
                emit_llvm = Some(PathBuf::from(value));
            }
            _ if arg.starts_with("--output=") => {
                let value = &arg["--output=".len()..];
                if value.is_empty() {
                    eprintln!("error: option '--output' requires a value");
                    eprintln!("{usage}");
                    return Err(ExitCode::from(2));
                }
                output = Some(PathBuf::from(value));
            }
            _ if arg.starts_with("--emit-llvm=") => {
                let value = &arg["--emit-llvm=".len()..];
                if value.is_empty() {
                    eprintln!("error: option '--emit-llvm' requires a value");
                    eprintln!("{usage}");
                    return Err(ExitCode::from(2));
                }
                emit_llvm = Some(PathBuf::from(value));
            }
            _ if arg.starts_with('-') && arg != "-" => {
                eprintln!("error: unknown option '{arg}'");
                eprintln!("{usage}");
                return Err(ExitCode::from(2));
            }
            _ => {
                if script.replace(PathBuf::from(arg)).is_some() {
                    eprintln!("error: expected one input script");
                    eprintln!("{usage}");
                    return Err(ExitCode::from(2));
                }
            }
        }
        index += 1;
    }

    let Some(script) = script else {
        eprintln!("{usage}");
        return Err(ExitCode::from(2));
    };
    let output = output.unwrap_or_else(|| default_output_path(&script));
    Ok(ParsedBuild::Invocation(BuildInvocation {
        script,
        output,
        emit_llvm,
    }))
}

fn run_build(args: &[String]) -> ExitCode {
    let invocation = match parse_build_args("build", args) {
        Ok(ParsedBuild::Help) => return ExitCode::SUCCESS,
        Ok(ParsedBuild::Invocation(invocation)) => invocation,
        Err(code) => return code,
    };
    let options = bsl_llvm::BuildOptions {
        target: bsl_llvm::AotTarget::host(),
        emit_llvm_dir: invocation.emit_llvm,
        optimize: true,
    };
    match bsl_llvm::build_executable(&invocation.script, &invocation.output, options) {
        Ok(built) => {
            println!("{}", built.executable.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
    }
}

fn run_aot_test(args: &[String]) -> ExitCode {
    let invocation = match parse_build_args("aot-test", args) {
        Ok(ParsedBuild::Help) => return ExitCode::SUCCESS,
        Ok(ParsedBuild::Invocation(invocation)) => invocation,
        Err(code) => return code,
    };
    let options = bsl_llvm::BuildOptions {
        target: bsl_llvm::AotTarget::host(),
        emit_llvm_dir: invocation.emit_llvm,
        optimize: true,
    };
    let built =
        match bsl_llvm::build_test_executable(&invocation.script, &invocation.output, options) {
            Ok(built) => built,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(1);
            }
        };
    let executable = match fs::canonicalize(&built.executable) {
        Ok(path) => path,
        Err(error) => {
            eprintln!(
                "error: failed to resolve built executable '{}': {error}",
                built.executable.display()
            );
            return ExitCode::from(2);
        }
    };
    let script_path = match fs::canonicalize(&invocation.script) {
        Ok(path) => path,
        Err(error) => {
            eprintln!(
                "error: failed to resolve script path '{}': {error}",
                invocation.script.display()
            );
            return ExitCode::from(2);
        }
    };
    let mut command = Command::new(&executable);
    if let Some(parent) = script_path.parent() {
        command.current_dir(parent);
    }
    let child = match command.output() {
        Ok(child) => child,
        Err(error) => {
            eprintln!(
                "error: failed to start built executable '{}': {error}",
                executable.display()
            );
            return ExitCode::from(2);
        }
    };
    if !child.stdout.is_empty() {
        let mut stdout = io::stdout();
        if stdout
            .write_all(&child.stdout)
            .and_then(|_| stdout.flush())
            .is_err()
        {
            return ExitCode::from(2);
        }
    }
    if !child.stderr.is_empty() {
        let mut stderr = io::stderr();
        if stderr
            .write_all(&child.stderr)
            .and_then(|_| stderr.flush())
            .is_err()
        {
            return ExitCode::from(2);
        }
    }
    match child.status.code() {
        Some(code) if (0..=255).contains(&code) => ExitCode::from(code as u8),
        Some(code) => {
            eprintln!("error: built executable exited with code {code}");
            ExitCode::from(1)
        }
        None => {
            eprintln!("error: built executable terminated abnormally without exit code");
            ExitCode::from(2)
        }
    }
}

fn default_output_path(script: &Path) -> PathBuf {
    let stem = script
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("program");
    if cfg!(windows) {
        PathBuf::from(format!("{stem}.exe"))
    } else {
        PathBuf::from(stem)
    }
}
