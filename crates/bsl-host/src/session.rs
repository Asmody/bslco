use std::path::PathBuf;

use bsl_runtime::Runtime;
use bsl_vm::{Vm, VmProgram};

use crate::standard_registry;

#[derive(Debug, Clone, Default)]
pub(crate) struct VmSessionConfig<'a> {
    pub command_line_args: &'a [String],
    pub gc_stress: bool,
    pub test_mode: bool,
    pub start_script_path_string: Option<String>,
}

pub(crate) fn new_runtime(config: &VmSessionConfig<'_>) -> Runtime {
    let mut runtime = Runtime::new();
    if config.gc_stress {
        runtime.heap.set_gc_stress(true);
    }
    runtime.install_standard_globals();
    runtime.set_command_line_args(config.command_line_args.to_vec());
    runtime.set_test_mode(config.test_mode);
    runtime.set_start_script_path_string(config.start_script_path_string.clone());
    runtime
}

pub(crate) fn new_vm(
    program: VmProgram,
    runtime: Runtime,
    start_script_path: Option<PathBuf>,
) -> Vm {
    let mut vm = Vm::new(program, runtime, standard_registry());
    let library_paths = match &start_script_path {
        Some(path) => bsl_frontend::library_search_paths(path),
        None => vec![bsl_frontend::stdlib_path()],
    };
    vm.set_search_paths(library_paths);
    if let Some(path) = start_script_path {
        vm.set_start_script_path(Some(path));
    }
    vm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_runtime_applies_command_line_and_standard_globals() {
        let args = vec!["one".to_string(), "two".to_string()];
        let runtime = new_runtime(&VmSessionConfig {
            command_line_args: &args,
            ..VmSessionConfig::default()
        });
        assert_eq!(runtime.command_line_args(), args.as_slice());
        assert!(runtime.global_property("Консоль").is_ok());
    }

    #[test]
    fn new_vm_without_explicit_start_path_preserves_program_metadata() {
        let dir =
            std::env::temp_dir().join(format!("bslco_session_start_path_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("main.os");
        std::fs::write(
            &script,
            "Процедура Тест() Экспорт\n    Сообщить(СтартовыйСценарий().Источник);\nКонецПроцедуры\n",
        )
        .unwrap();
        let canonical = std::fs::canonicalize(&script).unwrap();
        let program = crate::compile::compile_file(&script).expect("compile_file");
        let runtime = new_runtime(&VmSessionConfig::default());
        let mut vm = new_vm(program, runtime, None);
        vm.call_export("main", "Тест", Vec::new())
            .expect("call exported test");
        assert_eq!(
            vm.runtime().output().trim_end(),
            canonical.to_string_lossy()
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
