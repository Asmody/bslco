use std::cell::RefCell;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;

use bsl_runtime::{decode_utf16, type_name, Heap, HeapObject, Runtime, Value, ValueTag};
use bsl_vm::{TraceFrame, Vm, VmError};

use crate::compile::{compile_file, CompileError};
use crate::harness::{AssertRootHost, UnitTestHost, UnitTestState};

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

pub fn run_test_file(path: &Path) -> Result<TestReport, RunError> {
    run_test_file_inner(path, false)
}

/// Runs a test file with GC stress enabled on every VM safepoint.
///
/// Used by conformance tests to verify that host objects root the values they
/// retain.
pub fn run_test_file_with_gc_stress(path: &Path) -> Result<TestReport, RunError> {
    run_test_file_inner(path, true)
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

fn run_test_file_inner(path: &Path, gc_stress: bool) -> Result<TestReport, RunError> {
    let canonical_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let module_name = canonical_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("")
        .to_string();
    let _cwd_guard_lock = RUN_TEST_CWD_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous_dir = std::env::current_dir().ok();
    let _cwd_restore = CurrentDirRestore {
        previous: previous_dir,
    };
    if let Some(parent) = canonical_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::env::set_current_dir(parent).map_err(|error| {
            RunError::Vm(VmError::Internal(format!(
                "Ошибка установки текущего каталога '{}': {error}",
                parent.display()
            )))
        })?;
    }
    let program = compile_file(&canonical_path).map_err(RunError::Compile)?;

    let mut runtime = Runtime::new();
    if gc_stress {
        runtime.heap.set_gc_stress(true);
    }
    runtime.install_standard_globals();
    let state = Rc::new(RefCell::new(UnitTestState::default()));
    let host_value = runtime.add_host(Box::new(UnitTestHost {
        state: state.clone(),
    }));
    let assert_value = runtime.add_host(Box::new(AssertRootHost::new(state.clone())));
    runtime.set_named_global("Ожидаем", assert_value);
    let mut vm = Vm::new(program, runtime);
    vm.set_registry(crate::registry::standard_registry());
    vm.set_search_paths(vec![crate::compile::stdlib_path()]);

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

    let names = extract_test_names(&vm.runtime().heap, names_value)?;

    let total_tests = names.len();
    let mut failed_tests = 0usize;
    for name in &names {
        state.borrow_mut().current_test = Some(name.clone());
        let before = state.borrow().failures.len();
        let call_result = vm.call_export(&module_name, name, Vec::new());
        let mut test_failed = false;
        match call_result {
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
                crate::harness::cleanup_temp_files(&state);
                state.borrow_mut().current_test = None;
                return Err(RunError::Vm(other));
            }
        }
        crate::harness::cleanup_temp_files(&state);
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
    let messages: Vec<String> = {
        let state = state.borrow();
        state.failures[before..].to_vec()
    };
    let mut any = false;
    for message in messages {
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
        formatted.push_str(&format!(
            "\n    в {} (модуль {}, pc {})",
            frame.function, frame.module, frame.pc
        ));
    }
    formatted
}

fn extract_test_names(heap: &Heap, value: Value) -> Result<Vec<String>, RunError> {
    if value.tag() != ValueTag::Obj {
        return Err(RunError::InvalidTestList(format!(
            "ПолучитьСписокТестов должен вернуть Массив, получен тип {}",
            type_name(heap, value)
        )));
    }
    let Some(object_id) = value.as_obj() else {
        return Err(RunError::InvalidTestList(
            "ПолучитьСписокТестов вернул некорректную ссылку на массив".to_string(),
        ));
    };
    let items = match heap.get(object_id) {
        Ok(HeapObject::Array(items)) => items.clone(),
        Ok(_) => {
            return Err(RunError::InvalidTestList(format!(
                "ПолучитьСписокТестов должен вернуть Массив, получено значение типа {}",
                type_name(heap, value)
            )))
        }
        Err(error) => {
            return Err(RunError::InvalidTestList(format!(
                "Не удалось прочитать список тестов: {error}"
            )))
        }
    };

    let mut names = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        if item.tag() != ValueTag::Str {
            return Err(RunError::InvalidTestList(format!(
                "Элемент списка тестов {index} не является строкой (тип {})",
                type_name(heap, *item)
            )));
        }
        let Some(item_id) = item.heap_obj() else {
            return Err(RunError::InvalidTestList(format!(
                "Элемент списка тестов {index} содержит некорректную строковую ссылку"
            )));
        };
        let units = match heap.get(item_id) {
            Ok(HeapObject::String(units)) => units,
            Ok(_) => {
                return Err(RunError::InvalidTestList(format!(
                    "Элемент списка тестов {index} не является строкой"
                )))
            }
            Err(error) => {
                return Err(RunError::InvalidTestList(format!(
                    "Не удалось прочитать элемент списка тестов {index}: {error}"
                )))
            }
        };
        names.push(decode_utf16(units));
    }
    Ok(names)
}
