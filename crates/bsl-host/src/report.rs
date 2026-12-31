use std::cell::RefCell;
use std::fmt::{self, Write as _};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;

use bsl_runtime::test_host::{cleanup_temp_files, extract_test_names};
use bsl_vm::{TraceFrame, VmError};

use crate::compile::{compile_file, CompileError};
use crate::session::{new_runtime, new_vm, VmSessionConfig};
use bsl_runtime::test_host::{AssertRootHost, UnitTestHost, UnitTestState};

/// Stack for the thread the VM runs on. Debug builds use several KiB of Rust
/// stack per BSL call frame, and the default call-depth limit (1024) must be
/// reachable with a catchable BSL exception instead of a stack overflow.
/// Reserved address space is cheap; pages are committed on demand.
const VM_THREAD_STACK_SIZE: usize = 256 * 1024 * 1024;

/// Runs VM work on a dedicated thread with a large stack. VM data (`Rc`
/// graphs) is not `Send`, so the whole compile+run stays inside the closure;
/// `R: Send` keeps the returned report/panic boundary explicit.
fn run_on_vm_thread<R: Send + 'static>(work: impl FnOnce() -> R + Send + 'static) -> R {
    let handle = std::thread::Builder::new()
        .name("bslco-vm".to_string())
        .stack_size(VM_THREAD_STACK_SIZE)
        .spawn(work)
        .expect("spawn bslco VM thread");
    match handle.join() {
        Ok(result) => result,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// A single assertion failure or uncaught BSL exception.
///
/// `test` is the test method name, or `"<setup>"` for failures raised while
/// `ПолучитьСписокТестов` builds the test list.
#[derive(Debug, Clone)]
pub struct TestFailure {
    pub test: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct TestReport {
    pub file: PathBuf,
    pub module: String,
    pub total_tests: usize,
    pub passed_tests: usize,
    pub failed_tests: usize,
    pub checks: usize,
    pub failures: Vec<TestFailure>,
}

impl TestReport {
    pub fn ok(&self) -> bool {
        self.failed_tests == 0 && self.failures.is_empty()
    }
}

#[derive(Debug)]
pub enum RunError {
    Compile(CompileError),
    Vm(VmError),
    InvalidTestList(String),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Compile(error) => write!(f, "{error}"),
            RunError::Vm(error) => write!(f, "{error}"),
            RunError::InvalidTestList(message) => {
                write!(f, "Некорректный список тестов: {message}")
            }
        }
    }
}

impl std::error::Error for RunError {}

/// Outcome of executing a standalone script module body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptOutcome {
    Success,
    Exit(i32),
    BslException {
        message: String,
        trace: Vec<TraceFrame>,
    },
    Internal(String),
}

/// Captured output and outcome of a standalone script execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptRun {
    pub output: String,
    pub outcome: ScriptOutcome,
    /// True when the run streamed `Сообщить` output to stdout as it was
    /// produced; the caller must not print `output` again in that case.
    pub streamed: bool,
}

/// Executes the module body of a script file without a test host and captures
/// its output.
pub fn run_script_file(path: &Path) -> Result<ScriptRun, RunError> {
    run_script_file_with_args(path, &[])
}

/// Executes a standalone script with command-line arguments exposed as
/// `АргументыКоманднойСтроки`.
pub fn run_script_file_with_args(path: &Path, args: &[String]) -> Result<ScriptRun, RunError> {
    let _cwd_guard_lock = RUN_TEST_CWD_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let canonical_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let previous_dir = std::env::current_dir().ok();
    let _cwd_restore = CurrentDirRestore {
        previous: previous_dir,
    };
    if let Some(parent) = canonical_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::env::set_current_dir(parent).map_err(|error| {
            RunError::Compile(CompileError::Io(std::io::Error::new(
                error.kind(),
                format!(
                    "Ошибка установки текущего каталога '{}': {error}",
                    parent.display()
                ),
            )))
        })?;
    }

    let script_args = args.to_vec();
    run_on_vm_thread(move || run_script_vm_work(canonical_path, script_args))
}

/// Compile-and-run body of [`run_script_file_with_args`]; runs on the VM
/// thread so deep BSL recursion is bounded by the call-depth exception, not
/// by the host thread's stack.
fn run_script_vm_work(canonical_path: PathBuf, args: Vec<String>) -> Result<ScriptRun, RunError> {
    let program = compile_file(&canonical_path).map_err(RunError::Compile)?;
    let gc_stress = env_gc_stress();
    let mut runtime = new_runtime(&VmSessionConfig {
        command_line_args: &args,
        gc_stress,
        ..VmSessionConfig::default()
    });
    // Streaming output: Сообщить reaches stdout as produced, so interactive
    // scripts show progress and output survives a timeout or crash (audit
    // item 2.6). The buffer still keeps a copy; the CLI skips it when
    // `streamed` is set. Test runs stay buffered for their reports.
    runtime.set_streaming_output(true);
    let mut vm = new_vm(program, runtime, Some(canonical_path.clone()));

    let result = vm.run_module_body();
    let output = vm.runtime().output().to_string();
    let outcome = match vm.runtime().exit_code() {
        Some(code) => ScriptOutcome::Exit(code),
        None => match result {
            Ok(_) => ScriptOutcome::Success,
            Err(VmError::BslException { message, trace }) => {
                ScriptOutcome::BslException { message, trace }
            }
            Err(error) => ScriptOutcome::Internal(error.to_string()),
        },
    };
    Ok(ScriptRun {
        output,
        outcome,
        streamed: true,
    })
}

pub fn run_test_file(path: &Path) -> Result<TestReport, RunError> {
    run_test_file_inner(path, false, None)
}

/// Runs a test file with the process current directory set to `cwd` for the
/// duration of the run. Useful for external suites whose fixture paths are
/// relative to the suite root rather than the test file directory.
pub fn run_test_file_from(path: &Path, cwd: &Path) -> Result<TestReport, RunError> {
    run_test_file_inner(path, false, Some(cwd))
}

/// Runs a test file with GC stress enabled on every VM safepoint.
///
/// Used by conformance tests to verify that host objects root the values they
/// retain.
pub fn run_test_file_with_gc_stress(path: &Path) -> Result<TestReport, RunError> {
    run_test_file_inner(path, true, None)
}

pub fn run_test_file_with_gc_stress_from(path: &Path, cwd: &Path) -> Result<TestReport, RunError> {
    run_test_file_inner(path, true, Some(cwd))
}

static RUN_TEST_CWD_LOCK: Mutex<()> = Mutex::new(());

struct CurrentDirRestore {
    previous: Option<PathBuf>,
}

impl Drop for CurrentDirRestore {
    fn drop(&mut self) {
        if let Some(previous) = &self.previous {
            let _ = std::env::set_current_dir(previous);
        }
    }
}

fn run_test_file_inner(
    path: &Path,
    gc_stress: bool,
    cwd: Option<&Path>,
) -> Result<TestReport, RunError> {
    let _cwd_guard_lock = RUN_TEST_CWD_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let canonical_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let module_name = canonical_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("")
        .to_string();
    let previous_dir = std::env::current_dir().ok();
    let _cwd_restore = CurrentDirRestore {
        previous: previous_dir,
    };
    let working_dir = cwd.map(|dir| dir.to_path_buf()).or_else(|| {
        canonical_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.to_path_buf())
    });
    if let Some(parent) = working_dir {
        std::env::set_current_dir(&parent).map_err(|error| {
            RunError::Vm(VmError::Internal(format!(
                "Ошибка установки текущего каталога '{}': {error}",
                parent.display()
            )))
        })?;
    }
    let report_path = path.to_path_buf();
    let gc_stress = gc_stress || env_gc_stress();
    run_on_vm_thread(move || run_test_vm_work(canonical_path, module_name, report_path, gc_stress))
}

/// `BSLCO_GC_STRESS=1` forces collection on every VM safepoint, also in
/// `bslco run` / `bslco test`, as documented in the README (audit finding:
/// the variable was only honored by the programmatic API).
fn env_gc_stress() -> bool {
    std::env::var("BSLCO_GC_STRESS")
        .map(|value| value == "1")
        .unwrap_or(false)
}

/// Compile-and-run body of [`run_test_file_inner`]; runs on the VM thread so
/// deep BSL recursion is bounded by the call-depth exception, not by the host
/// thread's stack.
fn run_test_vm_work(
    canonical_path: PathBuf,
    module_name: String,
    report_path: PathBuf,
    gc_stress: bool,
) -> Result<TestReport, RunError> {
    let path = report_path;
    let program = compile_file(&canonical_path).map_err(RunError::Compile)?;
    let start_script_path = canonical_path
        .parent()
        .map(|parent| parent.join("testrunner.os"))
        .filter(|runner| runner.is_file())
        .map(|runner| fs::canonicalize(&runner).unwrap_or(runner))
        .unwrap_or_else(|| canonical_path.clone());

    let mut runtime = new_runtime(&VmSessionConfig {
        gc_stress,
        test_mode: true,
        start_script_path_string: Some(start_script_path.to_string_lossy().into_owned()),
        ..VmSessionConfig::default()
    });
    let state = Rc::new(RefCell::new(UnitTestState::with_code_checker(Rc::new(
        check_code_error,
    ))));
    let host_value = runtime.add_host(Box::new(UnitTestHost {
        state: state.clone(),
    }));
    let assert_value = runtime.add_host(Box::new(AssertRootHost::new(state.clone())));
    runtime.set_named_global("Ожидаем", assert_value);
    let mut vm = new_vm(program, runtime, Some(start_script_path));

    let names_value = vm
        .call_export(&module_name, "ПолучитьСписокТестов", vec![host_value])
        .map_err(RunError::Vm)?;

    // Assertions invoked while building the test list are setup failures, not
    // per-test failures; collect and clear them before the per-test loop.
    let mut failures = Vec::new();
    {
        let mut state = state.borrow_mut();
        for message in state.failures.drain(..) {
            failures.push(TestFailure {
                test: "<setup>".to_string(),
                message,
            });
        }
    }

    let names =
        extract_test_names(&vm.runtime().heap, names_value).map_err(RunError::InvalidTestList)?;

    let total_tests = names.len();
    let mut failed_tests = 0usize;
    for name in &names {
        state.borrow_mut().current_test = Some(name.clone());
        let before = state.borrow().failures.len();
        let mut test_failed = false;
        if vm.export_exists(&module_name, "ПередЗапускомТеста") {
            match vm.call_export(&module_name, "ПередЗапускомТеста", Vec::new()) {
                Ok(_) => {
                    test_failed |= take_new_failures(&state, before, name, &mut failures);
                }
                Err(VmError::BslException { message, trace }) => {
                    let _ = take_new_failures(&state, before, name, &mut failures);
                    failures.push(TestFailure {
                        test: name.clone(),
                        message: format_trace(&message, &trace),
                    });
                    test_failed = true;
                }
                Err(other) => {
                    cleanup_temp_files(&state);
                    state.borrow_mut().current_test = None;
                    return Err(RunError::Vm(other));
                }
            }
        }
        if !test_failed {
            let before_call = state.borrow().failures.len();
            let call_result = vm.call_export(&module_name, name, Vec::new());
            match call_result {
                Ok(_) => {
                    test_failed |= take_new_failures(&state, before_call, name, &mut failures);
                }
                Err(VmError::BslException { message, trace }) => {
                    let _ = take_new_failures(&state, before_call, name, &mut failures);
                    failures.push(TestFailure {
                        test: name.clone(),
                        message: format_trace(&message, &trace),
                    });
                    test_failed = true;
                }
                Err(other) => {
                    cleanup_temp_files(&state);
                    state.borrow_mut().current_test = None;
                    return Err(RunError::Vm(other));
                }
            }
        }
        if vm.export_exists(&module_name, "ПослеЗапускаТеста") {
            let before_after = state.borrow().failures.len();
            match vm.call_export(&module_name, "ПослеЗапускаТеста", Vec::new()) {
                Ok(_) => {
                    test_failed |= take_new_failures(&state, before_after, name, &mut failures);
                }
                Err(VmError::BslException { message, trace }) => {
                    let _ = take_new_failures(&state, before_after, name, &mut failures);
                    failures.push(TestFailure {
                        test: name.clone(),
                        message: format_trace(&message, &trace),
                    });
                    test_failed = true;
                }
                Err(other) => {
                    cleanup_temp_files(&state);
                    state.borrow_mut().current_test = None;
                    return Err(RunError::Vm(other));
                }
            }
        }
        cleanup_temp_files(&state);
        state.borrow_mut().current_test = None;
        if test_failed {
            failed_tests += 1;
        }
    }

    let passed_tests = total_tests - failed_tests;
    let checks = state.borrow().checks;
    Ok(TestReport {
        file: path.to_path_buf(),
        module: module_name,
        total_tests,
        passed_tests,
        failed_tests,
        checks,
        failures,
    })
}

pub fn run_test_files(files: &[PathBuf]) -> Vec<(PathBuf, Result<TestReport, RunError>)> {
    files
        .iter()
        .map(|path| (path.clone(), run_test_file(path)))
        .collect()
}

fn take_new_failures(
    state: &Rc<RefCell<UnitTestState>>,
    before: usize,
    test: &str,
    out: &mut Vec<TestFailure>,
) -> bool {
    let mut state = state.borrow_mut();
    let mut any = false;
    for message in state.failures.drain(before..) {
        out.push(TestFailure {
            test: test.to_string(),
            message,
        });
        any = true;
    }
    any
}

fn format_trace(message: &str, trace: &[TraceFrame]) -> String {
    if trace.is_empty() {
        return message.to_string();
    }
    let mut formatted = message.to_string();
    for frame in trace {
        let _ = write!(
            formatted,
            "\n    в {} (модуль {}, pc {})",
            frame.function, frame.module, frame.pc
        );
    }
    formatted
}

fn check_code_error(code: &str, expected: &str) -> Result<(), String> {
    match crate::compile::compile_source(code) {
        Err(error) => {
            let message = error.to_string();
            if message.contains(expected) {
                Ok(())
            } else {
                Err(format!(
                    "Ожидалась ошибка компиляции с текстом '{expected}', получено: {message}"
                ))
            }
        }
        Ok(program) => {
            let runtime = new_runtime(&VmSessionConfig::default());
            let mut vm = new_vm(program, runtime, None);
            match vm.run_module_body() {
                Ok(_) => Err(format!(
                    "Ожидалась ошибка с текстом '{expected}', но исходный код выполнен без ошибок"
                )),
                Err(VmError::BslException { message, .. }) => {
                    if message.contains(expected) {
                        Ok(())
                    } else {
                        Err(format!(
                            "Ожидалась ошибка с текстом '{expected}', получено: {message}"
                        ))
                    }
                }
                Err(error) => {
                    let message = error.to_string();
                    if message.contains(expected) {
                        Ok(())
                    } else {
                        Err(format!(
                            "Ожидалась ошибка с текстом '{expected}', получено: {message}"
                        ))
                    }
                }
            }
        }
    }
}
