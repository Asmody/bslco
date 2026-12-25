mod check;

use std::process::ExitCode;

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
        Some("--version") | Some("-V") => {
            println!("bslc 0.1.0");
            ExitCode::SUCCESS
        }
        Some("--help") | Some("-h") | None => {
            println!("usage: bslc check <file-or-dir>...");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown command: {other}");
            eprintln!("usage: bslc check <file-or-dir>...");
            ExitCode::from(2)
        }
    }
}
