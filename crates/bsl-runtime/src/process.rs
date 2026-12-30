//! Process execution API compatible with OneScript's `Процесс` / process
//! global functions.

use std::cell::RefCell;
use std::fmt;
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::args::{bool_arg, bsl, optional_string, string_arg};
use crate::error::RuntimeError;
use crate::heap::{HeapObject, TextEncoding};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

#[derive(Debug)]
pub struct ProcessBuffer {
    pub bytes: Vec<u8>,
    pub pos: usize,
    pub closed: bool,
}

#[derive(Clone)]
pub struct ProcessBufferHandle {
    pub inner: Arc<Mutex<ProcessBuffer>>,
}

impl ProcessBufferHandle {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(ProcessBuffer {
                bytes: Vec::new(),
                pos: 0,
                closed: false,
            })),
        }
    }
}

impl fmt::Debug for ProcessBufferHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProcessBufferHandle").finish()
    }
}

impl PartialEq for ProcessBufferHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

pub struct ProcessInner {
    pub command: String,
    pub pid: u32,
    pub name: String,
    pub encoding: TextEncoding,
    pub redirect_output: bool,
    pub redirect_input: bool,
    pub started: bool,
    pub exited: bool,
    pub exit_code: Option<i64>,
    child: Option<Child>,
    stdout_reader: Option<JoinHandle<()>>,
    stderr_reader: Option<JoinHandle<()>>,
    pub current_dir: Option<String>,
    pub env: Option<Vec<(String, String)>>,
    pub stdout: ProcessBufferHandle,
    pub stderr: ProcessBufferHandle,
    pub stdin: Arc<Mutex<Option<ChildStdin>>>,
    pub is_current: bool,
}

impl fmt::Debug for ProcessInner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProcessInner")
            .field("pid", &self.pid)
            .field("name", &self.name)
            .field("started", &self.started)
            .field("exited", &self.exited)
            .finish()
    }
}

#[derive(Clone)]
pub struct ProcessState {
    pub inner: Rc<RefCell<ProcessInner>>,
}

impl fmt::Debug for ProcessState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProcessState").finish()
    }
}

impl PartialEq for ProcessState {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessStreamKind {
    Stdout,
    Stderr,
    Stdin,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessStreamState {
    pub kind: ProcessStreamKind,
    pub owner: ProcessState,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleStreamState {
    pub kind: u8,
}

fn current_process_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "process".to_string())
}

/// Snapshot state for a process that is already running and cannot be
/// controlled through a child handle.
fn process_snapshot(pid: u32, name: String, is_current: bool) -> ProcessState {
    ProcessState {
        inner: Rc::new(RefCell::new(ProcessInner {
            command: String::new(),
            pid,
            name,
            encoding: TextEncoding::Utf8NoBom,
            redirect_output: false,
            redirect_input: false,
            started: true,
            exited: false,
            exit_code: None,
            child: None,
            stdout_reader: None,
            stderr_reader: None,
            stdout: ProcessBufferHandle::new(),
            stderr: ProcessBufferHandle::new(),
            stdin: Arc::new(Mutex::new(None)),
            current_dir: None,
            env: None,
            is_current,
        })),
    }
}

fn current_process_object() -> ProcessState {
    process_snapshot(std::process::id(), current_process_name(), true)
}

fn encoding_from_value(rt: &Runtime, value: Option<Value>) -> Result<TextEncoding, RuntimeError> {
    let Some(value) = value else {
        return Ok(TextEncoding::Utf8NoBom);
    };
    if matches!(
        value.tag(),
        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
    ) {
        return Ok(TextEncoding::Utf8NoBom);
    }
    if value.tag() == ValueTag::Str {
        let text = string_arg(&rt.heap, value)?;
        return filesystem_encoding(&text)
            .ok_or_else(|| bsl(format!("Недопустимая кодировка текста: {text}")));
    }
    if let Some(id) = value.as_obj() {
        if let Ok(HeapObject::EnumValue {
            enum_name,
            value_name,
        }) = rt.heap.get(id)
        {
            if ops::names_equal_ci(enum_name, "КодировкаТекста") {
                return filesystem_encoding(value_name)
                    .ok_or_else(|| bsl(format!("Недопустимая кодировка текста: {value_name}")));
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "КодировкаТекста или Строка",
        actual: ops::type_name(&rt.heap, value),
    })
}

fn filesystem_encoding(name: &str) -> Option<TextEncoding> {
    crate::filesystem::text_encoding_from_name(name)
}

fn env_from_value(
    rt: &Runtime,
    value: Option<Value>,
) -> Result<Option<Vec<(String, String)>>, RuntimeError> {
    let Some(value) = value else {
        return Ok(None);
    };
    if matches!(
        value.tag(),
        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
    ) {
        return Ok(None);
    }
    let Some(id) = value.as_obj() else {
        return Err(RuntimeError::TypeMismatch {
            expected: "Соответствие",
            actual: ops::type_name(&rt.heap, value),
        });
    };
    let mut out = Vec::new();
    match rt.heap.get(id)? {
        HeapObject::Map(map) => {
            for (key, item) in map.live_entries() {
                out.push((string_arg(&rt.heap, *key)?, string_arg(&rt.heap, *item)?));
            }
        }
        HeapObject::FixedMap(entries) => {
            for (key, item) in entries {
                out.push((string_arg(&rt.heap, *key)?, string_arg(&rt.heap, *item)?));
            }
        }
        _ => {
            return Err(RuntimeError::TypeMismatch {
                expected: "Соответствие",
                actual: ops::type_name(&rt.heap, value),
            })
        }
    }
    Ok(Some(out))
}

/// Splits a Windows/Unix command line into a program and arguments, honoring
/// double-quoted spans. Quotes are removed from argument values.
pub fn split_command_line(line: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for ch in line.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    result.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        result.push(current);
    }
    result
}

fn command_for_line(
    line: &str,
    dir: Option<&str>,
    env: Option<&[(String, String)]>,
) -> Result<Command, RuntimeError> {
    let trimmed = line.trim();
    let lower = trimmed.to_ascii_lowercase();
    let mut command = if cfg!(windows)
        && (lower.starts_with("cmd /c ")
            || lower.starts_with("cmd.exe /c ")
            || lower.starts_with("cmd /k ")
            || lower.starts_with("cmd.exe /k "))
    {
        let prefix_len = if lower.starts_with("cmd.exe ") {
            "cmd.exe ".len()
        } else {
            "cmd ".len()
        };
        let after_cmd = &trimmed[prefix_len..];
        let switch_end = after_cmd
            .find(char::is_whitespace)
            .ok_or_else(|| bsl("Не указана команда для cmd"))?;
        let rest = after_cmd[switch_end..].trim_start();
        let mut command = Command::new("cmd");
        command.arg(&after_cmd[..switch_end]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.raw_arg(rest);
        }
        #[cfg(not(windows))]
        {
            command.arg(rest);
        }
        command
    } else {
        let tokens = split_command_line(trimmed);
        if tokens.is_empty() {
            return Err(bsl("Пустая командная строка процесса"));
        }
        let mut command = Command::new(&tokens[0]);
        command.args(&tokens[1..]);
        command
    };
    if let Some(dir) = dir.filter(|dir| !dir.trim().is_empty()) {
        command.current_dir(crate::filesystem::os_path(dir));
    }
    if let Some(env) = env {
        command.env_clear();
        for (key, value) in env {
            command.env(key, value);
        }
    }
    Ok(command)
}

fn spawn_reader(
    mut reader: impl std::io::Read + Send + 'static,
    buffer: ProcessBufferHandle,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if let Ok(mut buf) = buffer.inner.lock() {
                        buf.bytes.extend_from_slice(&chunk[..n]);
                    }
                }
                Err(_) => break,
            }
        }
    })
}

fn start_process(state: &ProcessState) -> Result<(), RuntimeError> {
    let mut inner = state.inner.borrow_mut();
    if inner.started {
        return Ok(());
    }
    if inner.is_current {
        inner.started = true;
        return Ok(());
    }
    let mut command = command_for_line(
        &inner.command,
        inner.current_dir.as_deref(),
        inner.env.as_deref(),
    )?;
    if inner.redirect_output {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    }
    if inner.redirect_input {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().map_err(|error| {
        bsl(format!(
            "Не удалось запустить процесс '{}': {error}",
            inner.command
        ))
    })?;
    inner.pid = child.id();
    inner.name = split_command_line(&inner.command)
        .first()
        .map(|value| {
            std::path::Path::new(value)
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| value.clone())
        })
        .unwrap_or_else(|| inner.name.clone());
    if let Some(stdout) = child.stdout.take() {
        inner.stdout_reader = Some(spawn_reader(stdout, inner.stdout.clone()));
    }
    if let Some(stderr) = child.stderr.take() {
        inner.stderr_reader = Some(spawn_reader(stderr, inner.stderr.clone()));
    }
    if let Some(stdin) = child.stdin.take() {
        *inner.stdin.lock().unwrap_or_else(|p| p.into_inner()) = Some(stdin);
    }
    inner.child = Some(child);
    inner.started = true;
    Ok(())
}

fn readers_done(inner: &ProcessInner) -> bool {
    let done = |handle: &Option<JoinHandle<()>>| {
        handle
            .as_ref()
            .map(|handle| handle.is_finished())
            .unwrap_or(true)
    };
    done(&inner.stdout_reader) && done(&inner.stderr_reader)
}

fn join_reader_threads(state: &ProcessState) {
    let (stdout_reader, stderr_reader) = {
        let mut inner = state.inner.borrow_mut();
        (inner.stdout_reader.take(), inner.stderr_reader.take())
    };
    if let Some(handle) = stdout_reader {
        let _ = handle.join();
    }
    if let Some(handle) = stderr_reader {
        let _ = handle.join();
    }
}

fn output_buffer(owner: &ProcessState, kind: ProcessStreamKind) -> Option<ProcessBufferHandle> {
    match kind {
        ProcessStreamKind::Stdout => Some(owner.inner.borrow().stdout.clone()),
        ProcessStreamKind::Stderr => Some(owner.inner.borrow().stderr.clone()),
        ProcessStreamKind::Stdin => None,
    }
}

fn buffer_has_data(buffer: &ProcessBufferHandle) -> bool {
    let guard = buffer.inner.lock().unwrap_or_else(|p| p.into_inner());
    !guard.closed && guard.pos < guard.bytes.len()
}

fn refresh_exit(inner: &mut ProcessInner) {
    if inner.exited || inner.is_current {
        return;
    }
    if let Some(child) = inner.child.as_mut() {
        if let Ok(Some(status)) = child.try_wait() {
            inner.exited = true;
            inner.exit_code = Some(status.code().unwrap_or(-1) as i64);
        }
    }
}

pub(crate) fn new_process_object(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    if args.is_empty() || args.len() > 6 {
        return Err(RuntimeError::TypeMismatch {
            expected: "от 1 до 6 аргументов",
            actual: args.len().to_string(),
        });
    }
    let command = string_arg(&rt.heap, args[0])?;
    let current_dir = optional_string(&rt.heap, args.get(1).copied())?;
    let redirect_output = bool_arg(&rt.heap, args.get(2).copied(), false)?;
    let redirect_input = bool_arg(&rt.heap, args.get(3).copied(), false)?;
    let encoding = encoding_from_value(rt, args.get(4).copied())?;
    let env = env_from_value(rt, args.get(5).copied())?;
    let initial_name = split_command_line(&command)
        .first()
        .map(|value| {
            std::path::Path::new(value)
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| value.clone())
        })
        .unwrap_or_else(|| "process".to_string());
    let inner = ProcessInner {
        command,
        pid: 0,
        name: initial_name,
        encoding,
        redirect_output,
        redirect_input,
        started: false,
        exited: false,
        exit_code: None,
        child: None,
        stdout_reader: None,
        stderr_reader: None,
        stdout: ProcessBufferHandle::new(),
        stderr: ProcessBufferHandle::new(),
        stdin: Arc::new(Mutex::new(None)),
        is_current: false,
        current_dir,
        env,
    };
    let id = rt.heap.alloc(HeapObject::Process(Box::new(ProcessState {
        inner: Rc::new(RefCell::new(inner)),
    })));
    Ok(Value::obj(id))
}

pub(crate) fn run_application(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    let deref = rt.deref_args(args)?;
    if deref.is_empty() || deref.len() > 4 {
        return Err(RuntimeError::TypeMismatch {
            expected: "от 1 до 4 аргументов",
            actual: deref.len().to_string(),
        });
    }
    let command_line = string_arg(&rt.heap, deref[0])?;
    let dir = optional_string(&rt.heap, deref.get(1).copied())?;
    let wait = bool_arg(&rt.heap, deref.get(2).copied(), false)?;
    let mut command = command_for_line(&command_line, dir.as_deref(), None)?;
    let mut child = command.spawn().map_err(|error| {
        bsl(format!(
            "Не удалось запустить приложение '{}': {error}",
            command_line
        ))
    })?;
    if wait {
        let status = child.wait().map_err(|error| bsl(error.to_string()))?;
        let code = status.code().unwrap_or(-1) as i64;
        if let Some(ret_ref) = args.get(3).copied() {
            if ret_ref.tag() == ValueTag::Ref {
                let _ = rt.ref_set(ret_ref, Value::int(code));
            }
        }
        return Ok(Value::int(code));
    }
    // Fire-and-forget: reap the child in a detached thread so long-running
    // scripts do not accumulate zombie processes until they exit (audit
    // finding: the OS process table keeps `Z` entries while the parent
    // lives). Dropping the thread handle detaches it.
    std::thread::Builder::new()
        .name("bslco-process-reaper".to_string())
        .spawn(move || {
            let _ = child.wait();
        })
        .map_err(|error| bsl(format!("Не удалось создать поток reaper: {error}")))?;
    Ok(Value::undefined())
}

pub(crate) fn current_process(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    if !args.is_empty() {
        return Err(RuntimeError::TypeMismatch {
            expected: "0 аргументов",
            actual: args.len().to_string(),
        });
    }
    let id = rt
        .heap
        .alloc(HeapObject::Process(Box::new(current_process_object())));
    Ok(Value::obj(id))
}

fn process_value(rt: &mut Runtime, state: ProcessState) -> Value {
    let id = rt.heap.alloc(HeapObject::Process(Box::new(state)));
    Value::obj(id)
}

fn process_objects_matching_name(rt: &mut Runtime, name: &str) -> Vec<Value> {
    let mut values = Vec::new();
    #[cfg(windows)]
    {
        if let Some(entries) = windows_processes() {
            for (pid, exe_name) in entries {
                if ops::names_equal_ci(&exe_name, name) {
                    let state = process_snapshot(pid, exe_name, pid == std::process::id());
                    values.push(process_value(rt, state));
                }
            }
            return values;
        }
    }
    // Portable fallback: report the current process when the requested name
    // matches it. On Linux, /proc/<pid>/comm is consulted below.
    #[cfg(target_os = "linux")]
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let comm = std::fs::read_to_string(entry.path().join("comm"))
                .map(|text| text.trim().to_string())
                .unwrap_or_default();
            if ops::names_equal_ci(&comm, name) {
                let state = process_snapshot(pid, comm, pid == std::process::id());
                values.push(process_value(rt, state));
            }
        }
        return values;
    }
    let current = current_process_object();
    if ops::names_equal_ci(&current.inner.borrow().name, name) {
        values.push(process_value(rt, current));
    }
    values
}

pub(crate) fn find_processes_by_name(
    rt: &mut Runtime,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    if args.len() != 1 {
        return Err(RuntimeError::TypeMismatch {
            expected: "1 аргумент",
            actual: args.len().to_string(),
        });
    }
    let name = string_arg(&rt.heap, args[0])?;
    let values = process_objects_matching_name(rt, &name);
    Ok(rt.alloc_array(values))
}

pub(crate) fn find_process_by_id(rt: &mut Runtime, args: &[Value]) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    if args.len() != 1 {
        return Err(RuntimeError::TypeMismatch {
            expected: "1 аргумент",
            actual: args.len().to_string(),
        });
    }
    let pid = ops::index_to_i64(&rt.heap, args[0])? as u32;
    let exists = {
        #[cfg(windows)]
        {
            windows_processes()
                .map(|list| list.iter().any(|(candidate, _)| *candidate == pid))
                .unwrap_or(pid == std::process::id())
        }
        #[cfg(not(windows))]
        {
            if pid == std::process::id() {
                true
            } else {
                std::path::Path::new(&format!("/proc/{pid}")).exists()
            }
        }
    };
    if !exists {
        return Ok(Value::undefined());
    }
    if pid == std::process::id() {
        return Ok(process_value(rt, current_process_object()));
    }
    let name = {
        #[cfg(windows)]
        {
            windows_processes()
                .and_then(|list| list.into_iter().find(|(candidate, _)| *candidate == pid))
                .map(|(_, name)| name)
                .unwrap_or_else(|| format!("process{pid}"))
        }
        #[cfg(not(windows))]
        {
            std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .map(|text| text.trim().to_string())
                .unwrap_or_default()
        }
    };
    Ok(process_value(rt, process_snapshot(pid, name, false)))
}

#[cfg(windows)]
fn windows_processes() -> Option<Vec<(u32, String)>> {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    const TH32CS_SNAPPROCESS: u32 = 0x00000002;
    const INVALID_HANDLE_VALUE: Handle = !0usize as Handle;
    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
        fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        let mut result = Vec::new();
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let end = entry
                    .sz_exe_file
                    .iter()
                    .position(|&unit| unit == 0)
                    .unwrap_or(entry.sz_exe_file.len());
                let raw = String::from_utf16_lossy(&entry.sz_exe_file[..end]);
                let name = if let Some(stripped) = raw
                    .strip_suffix(".exe")
                    .or_else(|| raw.strip_suffix(".EXE"))
                {
                    stripped.to_string()
                } else {
                    raw
                };
                result.push((entry.th32_process_id, name));
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        Some(result)
    }
}

pub(crate) fn is_process_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "запустить"
            | "start"
            | "ожидатьзавершения"
            | "waitforexit"
            | "завершить"
            | "stop"
            | "записатьвыводв"
            | "writeoutputto"
    )
}

pub(crate) fn is_stream_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "прочитать"
            | "read"
            | "прочитатьстроку"
            | "readline"
            | "естьданные"
            | "hasdata"
            | "закрыть"
            | "close"
            | "записать"
            | "write"
            | "записатьстроку"
            | "writeline"
            | "записатьсимволы"
            | "writechars"
            | "очистить"
    )
}

pub(crate) fn process_get_property(
    rt: &mut Runtime,
    id: crate::value::ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let state = match rt.heap.get(id)? {
        HeapObject::Process(state) => (**state).clone(),
        _ => return Ok(None),
    };
    let lower = ops::lower_name(name);
    let value = match lower.as_str() {
        "идентификатор" | "pid" | "processid" => {
            let pid = state.inner.borrow().pid;
            Value::int(pid as i64)
        }
        "имя" | "name" => {
            let process_name = state.inner.borrow().name.clone();
            rt.alloc_string(&process_name)
        }
        "завершен" | "hasexited" => {
            let mut inner = state.inner.borrow_mut();
            refresh_exit(&mut inner);
            let value = inner.exited && readers_done(&inner);
            Value::bool(value)
        }
        "кодвозврата" | "exitcode" => {
            let mut inner = state.inner.borrow_mut();
            refresh_exit(&mut inner);
            let code = inner
                .exit_code
                .ok_or_else(|| bsl("Процесс ещё не завершён, код возврата недоступен"))?;
            Value::int(code)
        }
        "потоквывода" | "stdout" => {
            process_stream_value(rt, &state, ProcessStreamKind::Stdout)
        }
        "потокошибок" | "stderr" => {
            process_stream_value(rt, &state, ProcessStreamKind::Stderr)
        }
        "потокввода" | "stdin" => {
            process_stream_value(rt, &state, ProcessStreamKind::Stdin)
        }
        "аргументы" | "arguments" => {
            let command = state.inner.borrow().command.clone();
            rt.alloc_string(&command)
        }
        "кодировкавывода" | "outputencoding" => {
            let encoding = state.inner.borrow().encoding;
            let name = encoding_name(encoding);
            rt.alloc_enum_value("КодировкаТекста", name)
        }
        "таймаутчтения" | "readtimeout" => Value::int(0),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn process_stream_value(rt: &mut Runtime, owner: &ProcessState, kind: ProcessStreamKind) -> Value {
    let stream = ProcessStreamState {
        kind,
        owner: owner.clone(),
    };
    let id = rt.heap.alloc(HeapObject::ProcessStream(Box::new(stream)));
    Value::obj(id)
}

fn encoding_name(encoding: TextEncoding) -> &'static str {
    match encoding {
        TextEncoding::Utf8NoBom => "UTF8NoBOM",
        TextEncoding::Utf8 => "UTF8",
        TextEncoding::Ansi => "ANSI",
        TextEncoding::Oem => "OEM",
        TextEncoding::Utf16 => "UTF16",
        TextEncoding::Utf16Be => "UTF16",
        TextEncoding::Utf32 => "UTF16",
    }
}

pub(crate) fn process_set_property(
    _rt: &mut Runtime,
    _id: crate::value::ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    match ops::lower_name(name).as_str() {
        "таймаутчтения" | "readtimeout" => Ok(()),
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}

pub(crate) fn call_process_method(
    rt: &mut Runtime,
    id: crate::value::ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let state = match rt.heap.get(id)? {
        HeapObject::Process(state) => (**state).clone(),
        _ => return Err(bsl("Ожидался объект Процесс")),
    };
    let args = rt.deref_args(args)?;
    match ops::lower_name(name).as_str() {
        "запустить" | "start" => {
            if !args.is_empty() {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 аргументов",
                    actual: args.len().to_string(),
                });
            }
            start_process(&state)?;
            Ok(Value::undefined())
        }
        "ожидатьзавершения" | "waitforexit" => {
            if args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "от 0 до 1 аргументов",
                    actual: args.len().to_string(),
                });
            }
            let timeout = match args.first().copied() {
                None => None,
                Some(value)
                    if matches!(
                        value.tag(),
                        ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
                    ) =>
                {
                    None
                }
                Some(value) => Some(ops::index_to_i64(&rt.heap, value)?.max(0) as u64),
            };
            if state.inner.borrow().is_current {
                return Ok(Value::bool(true));
            }
            if let Some(timeout_ms) = timeout {
                let deadline = Instant::now() + Duration::from_millis(timeout_ms);
                loop {
                    let mut inner = state.inner.borrow_mut();
                    refresh_exit(&mut inner);
                    if inner.exited {
                        break;
                    }
                    drop(inner);
                    if Instant::now() >= deadline {
                        return Ok(Value::bool(false));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                join_reader_threads(&state);
                return Ok(Value::bool(true));
            }
            let child = {
                let mut inner = state.inner.borrow_mut();
                if inner.exited {
                    None
                } else if let Some(child) = inner.child.take() {
                    Some(child)
                } else {
                    None
                }
            };
            if let Some(mut child) = child {
                let status = child.wait().map_err(|error| bsl(error.to_string()))?;
                let mut inner = state.inner.borrow_mut();
                inner.exited = true;
                inner.exit_code = Some(status.code().unwrap_or(-1) as i64);
            }
            state.inner.borrow_mut().exited = true;
            join_reader_threads(&state);
            Ok(Value::bool(true))
        }
        "завершить" | "stop" => {
            if state.inner.borrow().is_current {
                return Ok(Value::undefined());
            }
            let mut inner = state.inner.borrow_mut();
            if let Some(child) = inner.child.as_mut() {
                let _ = child.kill();
            }
            Ok(Value::undefined())
        }
        "записатьвыводв" | "writeoutputto" => Ok(Value::undefined()),
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn call_stream_method(
    rt: &mut Runtime,
    id: crate::value::ObjId,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    enum StreamKind {
        Process(ProcessStreamState),
        Console(ConsoleStreamState),
    }
    let stream = match rt.heap.get(id)? {
        HeapObject::ProcessStream(state) => StreamKind::Process((**state).clone()),
        HeapObject::ConsoleStream(state) => StreamKind::Console(state.clone()),
        _ => return Err(bsl("Ожидался поток процесса")),
    };
    let args = rt.deref_args(args)?;
    let ProcessStreamState { kind, owner } = match &stream {
        StreamKind::Process(state) => state.clone(),
        StreamKind::Console(state) => {
            return match ops::lower_name(name).as_str() {
                "прочитать" | "read" | "прочитатьстроку" | "readline" => {
                    Ok(Value::undefined())
                }
                "естьданные" | "hasdata" => Ok(Value::bool(false)),
                "закрыть" | "close" => Ok(Value::undefined()),
                "записать"
                | "write"
                | "записатьстроку"
                | "writeline"
                | "записатьсимволы"
                | "writechars" => {
                    if let Some(value) = args.first().copied() {
                        let text = ops::value_to_string(&rt.heap, value)?;
                        if state.kind == 1 {
                            rt.write_output(&text);
                        } else if state.kind == 2 {
                            eprint!("{text}");
                        }
                    }
                    Ok(Value::undefined())
                }
                _ => Err(RuntimeError::UnknownMethod(name.to_string())),
            };
        }
    };
    match ops::lower_name(name).as_str() {
        "прочитать" | "read" => {
            let Some(buffer) = output_buffer(&owner, kind) else {
                return Ok(Value::undefined());
            };
            let mut guard = buffer.inner.lock().unwrap_or_else(|p| p.into_inner());
            if guard.closed || guard.pos >= guard.bytes.len() {
                return Ok(Value::undefined());
            }
            let data = guard.bytes[guard.pos..].to_vec();
            guard.pos = guard.bytes.len();
            drop(guard);
            let encoding = owner.inner.borrow().encoding;
            let text = crate::filesystem::decode_binary_text(&data, Some(encoding));
            Ok(rt.alloc_string(&text))
        }
        "прочитатьстроку" | "readline" => {
            let Some(buffer) = output_buffer(&owner, kind) else {
                return Ok(Value::undefined());
            };
            let stream_ended = {
                let mut inner = owner.inner.borrow_mut();
                refresh_exit(&mut inner);
                inner.exited && readers_done(&inner)
            };
            let line = {
                let mut guard = buffer.inner.lock().unwrap_or_else(|p| p.into_inner());
                if guard.closed || guard.pos >= guard.bytes.len() {
                    None
                } else if let Some(relative) =
                    guard.bytes[guard.pos..].iter().position(|&b| b == b'\n')
                {
                    let end = guard.pos + relative;
                    let mut bytes = guard.bytes[guard.pos..end].to_vec();
                    if bytes.last() == Some(&b'\r') {
                        bytes.pop();
                    }
                    guard.pos = end + 1;
                    Some(bytes)
                } else if stream_ended {
                    let mut bytes = guard.bytes[guard.pos..].to_vec();
                    guard.pos = guard.bytes.len();
                    if bytes.last() == Some(&b'\r') {
                        bytes.pop();
                    }
                    Some(bytes)
                } else {
                    None
                }
            };
            match line {
                Some(bytes) => {
                    let encoding = owner.inner.borrow().encoding;
                    let text = crate::filesystem::decode_binary_text(&bytes, Some(encoding));
                    Ok(rt.alloc_string(&text))
                }
                None => Ok(Value::undefined()),
            }
        }
        "естьданные" | "hasdata" => {
            let Some(buffer) = output_buffer(&owner, kind) else {
                return Ok(Value::bool(false));
            };
            Ok(Value::bool(buffer_has_data(&buffer)))
        }
        "закрыть" | "close" => {
            match kind {
                ProcessStreamKind::Stdin => {
                    let stdin = owner.inner.borrow().stdin.clone();
                    *stdin.lock().unwrap_or_else(|p| p.into_inner()) = None;
                }
                ProcessStreamKind::Stdout => {
                    let buffer = owner.inner.borrow().stdout.clone();
                    buffer
                        .inner
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .closed = true;
                }
                ProcessStreamKind::Stderr => {
                    let buffer = owner.inner.borrow().stderr.clone();
                    buffer
                        .inner
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .closed = true;
                }
            }
            Ok(Value::undefined())
        }
        "записать"
        | "write"
        | "записатьстроку"
        | "writeline"
        | "записатьсимволы"
        | "writechars" => {
            if kind != ProcessStreamKind::Stdin {
                return Err(bsl("Поток вывода процесса не поддерживает запись"));
            }
            let Some(value) = args.first().copied() else {
                return Err(RuntimeError::InsufficientArguments(name.to_string()));
            };
            let mut bytes = if value.tag() == ValueTag::Str {
                ops::decode_string(&rt.heap, value)?.into_bytes()
            } else if let Some(binary_id) = value.as_obj() {
                match rt.heap.get(binary_id)? {
                    HeapObject::BinaryData(data) => data.data.clone(),
                    _ => ops::value_to_string(&rt.heap, value)?.into_bytes(),
                }
            } else {
                ops::value_to_string(&rt.heap, value)?.into_bytes()
            };
            let lower = ops::lower_name(name);
            if matches!(lower.as_str(), "записатьстроку" | "writeline") {
                if cfg!(windows) {
                    bytes.extend_from_slice(b"\r\n");
                } else {
                    bytes.push(b'\n');
                }
            }
            let stdin = owner.inner.borrow().stdin.clone();
            let mut guard = stdin.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(child_stdin) = guard.as_mut() {
                child_stdin
                    .write_all(&bytes)
                    .map_err(|error| bsl(error.to_string()))?;
                child_stdin
                    .flush()
                    .map_err(|error| bsl(error.to_string()))?;
            }
            Ok(Value::undefined())
        }
        "очистить" => Ok(Value::undefined()),
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}

pub(crate) fn stream_get_property(
    _rt: &mut Runtime,
    id: crate::value::ObjId,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    match ops::lower_name(name).as_str() {
        "таймаутчтения" | "readtimeout" => return Ok(Some(Value::int(0))),
        "естьданные" | "hasdata" => {
            if let HeapObject::ProcessStream(state) = _rt.heap.get(id)? {
                let state = (**state).clone();
                let has_data = output_buffer(&state.owner, state.kind)
                    .map(|buffer| buffer_has_data(&buffer))
                    .unwrap_or(false);
                return Ok(Some(Value::bool(has_data)));
            }
        }
        _ => {}
    }
    Ok(None)
}

pub(crate) fn stream_set_property(
    _rt: &mut Runtime,
    _id: crate::value::ObjId,
    name: &str,
    _value: Value,
) -> Result<(), RuntimeError> {
    match ops::lower_name(name).as_str() {
        "таймаутчтения" | "readtimeout" => Ok(()),
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}

impl Runtime {
    pub(crate) fn builtin_pause(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "1 аргумент",
                actual: args.len().to_string(),
            });
        }
        let milliseconds = ops::index_to_i64(&self.heap, args[0])?;
        if milliseconds > 0 {
            std::thread::sleep(std::time::Duration::from_millis(milliseconds as u64));
        }
        Ok(Value::undefined())
    }

    pub(crate) fn builtin_environment_variables(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if !args.is_empty() {
            return Err(RuntimeError::TypeMismatch {
                expected: "0 аргументов",
                actual: args.len().to_string(),
            });
        }
        let pairs: Vec<(String, String)> = std::env::vars().collect();
        let map = self.alloc_map();
        let map_id = map.as_obj().ok_or(RuntimeError::InvalidHandle)?;
        for (key, value) in pairs {
            let key_value = self.alloc_string(&key);
            let value_value = self.alloc_string(&value);
            crate::collections::map_set(&mut self.heap, map_id, key_value, value_value)?;
        }
        Ok(map)
    }

    pub(crate) fn builtin_set_environment_variable(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.len() < 2 || args.len() > 3 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 2 до 3 аргументов",
                actual: args.len().to_string(),
            });
        }
        let variable = if args[0].tag() == ValueTag::Str {
            ops::decode_string(&self.heap, args[0])?
        } else {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, args[0]),
            });
        };
        let mut location = "Процесс".to_string();
        if let Some(location_arg) = args.get(2).copied() {
            if !matches!(
                location_arg.tag(),
                ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
            ) {
                let Some(id) = location_arg.as_obj() else {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "РасположениеПеременнойСреды",
                        actual: ops::type_name(&self.heap, location_arg),
                    });
                };
                match self.heap.get(id)? {
                    HeapObject::EnumValue {
                        enum_name,
                        value_name,
                    } if ops::names_equal_ci(enum_name, "РасположениеПеременнойСреды") =>
                    {
                        location = value_name.clone();
                    }
                    _ => {
                        return Err(RuntimeError::TypeMismatch {
                            expected: "РасположениеПеременнойСреды",
                            actual: ops::type_name(&self.heap, location_arg),
                        })
                    }
                }
            }
        }
        if !ops::names_equal_ci(&location, "Процесс") {
            return Err(RuntimeError::Bsl(format!(
                "Установка переменной среды на уровне '{location}' не поддерживается"
            )));
        }
        let value_arg = args[1];
        let value = if matches!(
            value_arg.tag(),
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
        ) {
            None
        } else if value_arg.tag() == ValueTag::Str {
            Some(ops::decode_string(&self.heap, value_arg)?)
        } else {
            return Err(RuntimeError::TypeMismatch {
                expected: "Строка",
                actual: ops::type_name(&self.heap, value_arg),
            });
        };
        match value {
            Some(value) => std::env::set_var(&variable, value),
            None => std::env::remove_var(&variable),
        }
        Ok(Value::undefined())
    }

    pub(crate) fn builtin_exit(
        &mut self,
        _name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "от 0 до 1 аргументов",
                actual: args.len().to_string(),
            });
        }
        if self.test_mode {
            return Err(RuntimeError::Bsl(
                "Завершение работы не поддерживается в тестовом режиме".to_string(),
            ));
        }
        let code = match args.first().copied() {
            None => 0,
            Some(value)
                if matches!(
                    value.tag(),
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null
                ) =>
            {
                0
            }
            Some(value) => ops::index_to_i64(&self.heap, value)? as i32,
        };
        self.exit_code = Some(code);
        Err(RuntimeError::Bsl("Завершение работы".to_string()))
    }
}
