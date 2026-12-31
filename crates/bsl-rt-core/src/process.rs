//! Heap state for `Процесс` / `Поток` / `КонсольныйПоток` objects.

use std::cell::RefCell;
use std::fmt;
use std::process::{Child, ChildStdin};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::heap::TextEncoding;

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
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(ProcessBuffer {
                bytes: Vec::new(),
                pos: 0,
                closed: false,
            })),
        }
    }
}

impl Default for ProcessBufferHandle {
    fn default() -> Self {
        Self::new()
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
    pub child: Option<Child>,
    pub stdout_reader: Option<JoinHandle<()>>,
    pub stderr_reader: Option<JoinHandle<()>>,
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
