use std::fs;
use std::path::{Path, PathBuf};

use bsl_conformance::{run_script_file_with_args, ScriptOutcome};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bslco_session_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

#[test]
fn run_script_file_with_args_exposes_arguments_through_session() {
    let dir = temp_dir("args");
    let script = write(
        &dir,
        "main.os",
        "Сообщить(АргументыКоманднойСтроки.Количество());\n\
         Сообщить(АргументыКоманднойСтроки[0]);\n",
    );
    let run = run_script_file_with_args(&script, &["first".to_string(), "second".to_string()])
        .expect("run script");
    assert_eq!(run.output, "2\nfirst\n");
    assert_eq!(run.outcome, ScriptOutcome::Success);
    let _ = fs::remove_dir_all(dir);
}
