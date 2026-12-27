//! Standalone AOT build pipeline: BSL source -> optimized AIR -> LLVM IR ->
//! object files -> linked native executable.
//!
//! [`build_executable`] compiles the source through the shared conformance
//! frontend ([`bsl_conformance::compile_file_air`]), emits deterministic LLVM
//! IR for every module plus the generated `main.ll`, compiles each unit to an
//! object with `clang -c`, and links the objects with the `bsl-runtime` static
//! library and platform system libraries. Temporary build files are removed
//! automatically; an optional emit directory keeps the generated `.ll` files.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use bsl_conformance::{compile_file_air, CompileError};

use crate::emit::{emit_program_core, AotTarget, LlvmError, LlvmProgram};
use crate::toolchain::{discover_toolchain, find_runtime_staticlib, LinkerKind};

/// Options controlling [`build_executable`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildOptions {
    /// Target triple/ABI. M4a only supports the host target.
    pub target: AotTarget,
    /// If set, write generated `.ll` files (modules and `main.ll`) here.
    pub emit_llvm_dir: Option<PathBuf>,
    /// Ask clang to optimize object code (`-O2` vs `-O0`).
    pub optimize: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            target: AotTarget::host(),
            emit_llvm_dir: None,
            optimize: true,
        }
    }
}

/// Result of a successful [`build_executable`] invocation.
#[derive(Debug, Clone)]
pub struct BuildOutput {
    /// Path to the linked executable (same path as the requested output).
    pub executable: PathBuf,
    /// Generated LLVM program metadata and IR retained for inspection/tests.
    pub program: LlvmProgram,
    /// Written `.ll` files when `emit_llvm_dir` was requested.
    pub emitted_files: Vec<PathBuf>,
}

/// Errors produced by the build pipeline with actionable diagnostics.
#[derive(Debug)]
pub enum LlvmBuildError {
    /// BSL frontend (module loading/binding/lowering) failed.
    Compile(CompileError),
    /// AIR -> LLVM IR emission failed (e.g. statically unsupported AIR).
    Emit(LlvmError),
    /// Toolchain discovery or configuration problem.
    Toolchain(String),
    /// Runtime static library missing or misconfigured.
    RuntimeLibrary(String),
    /// Filesystem error while writing/creating build artifacts.
    Io { path: PathBuf, source: io::Error },
    /// External clang/linker invocation failed.
    Command {
        tool: String,
        args: Vec<String>,
        status: Option<i32>,
        stdout: String,
        stderr: String,
    },
}

impl fmt::Display for LlvmBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => write!(f, "compile error: {error}"),
            Self::Emit(error) => write!(f, "LLVM emission error: {error}"),
            Self::Toolchain(message) => write!(f, "toolchain error: {message}"),
            Self::RuntimeLibrary(message) => write!(f, "runtime static library error: {message}"),
            Self::Io { path, source } => {
                write!(f, "I/O error for '{}': {source}", path.display())
            }
            Self::Command {
                tool,
                args,
                status,
                stdout,
                stderr,
            } => {
                let rendered_args = args.join(" ");
                match status {
                    Some(code) => write!(
                        f,
                        "command failed with exit code {code}: {tool} {rendered_args}\nstdout: {stdout}\nstderr: {stderr}"
                    ),
                    None => write!(
                        f,
                        "failed to start command: {tool} {rendered_args}\n{stderr}"
                    ),
                }
            }
        }
    }
}

impl std::error::Error for LlvmBuildError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Compile(error) => Some(error),
            Self::Emit(error) => Some(error),
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Result<Self, LlvmBuildError> {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "bslc_build_{}_{}_{}",
            std::process::id(),
            id,
            nanos
        ));
        fs::create_dir_all(&path).map_err(|source| LlvmBuildError::Io {
            path: path.clone(),
            source,
        })?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Builds a native executable from a BSL source file.
///
/// The source is compiled through the shared frontend into optimized AIR,
/// emitted to LLVM IR (all modules plus generated `main.ll`), compiled to
/// object files with clang, and linked with the discovered platform linker,
/// `bsl-runtime` static library and system libraries.
pub fn build_executable(
    source: &Path,
    output: &Path,
    options: BuildOptions,
) -> Result<BuildOutput, LlvmBuildError> {
    let host = AotTarget::host();
    if options.target != host {
        return Err(LlvmBuildError::Toolchain(format!(
            "cross-compilation is not supported in M4a: requested {:?} on host {:?}",
            options.target, host
        )));
    }

    let (linked, air_modules) = compile_file_air(source).map_err(LlvmBuildError::Compile)?;
    let program =
        emit_program_core(&linked, &air_modules, options.target).map_err(LlvmBuildError::Emit)?;

    let toolchain = discover_toolchain()?;
    let runtime_lib = find_runtime_staticlib()?;

    let temp = TempDir::new()?;
    let mut ll_units: Vec<(String, PathBuf)> = Vec::new();
    for module in &program.modules {
        let file_name = if module.file.ends_with(".ll") {
            module.file.clone()
        } else {
            format!("{}.ll", module.file)
        };
        let path = temp.path().join(&file_name);
        write_file(&path, &module.ir)?;
        ll_units.push((file_name, path));
    }
    let main_ll_path = temp.path().join("main.ll");
    write_file(&main_ll_path, &program.main_ir)?;
    ll_units.push(("main.ll".to_string(), main_ll_path));

    let mut emitted_files = Vec::new();
    if let Some(emit_dir) = &options.emit_llvm_dir {
        create_dir_all(emit_dir)?;
        for module in &program.modules {
            let file_name = if module.file.ends_with(".ll") {
                module.file.clone()
            } else {
                format!("{}.ll", module.file)
            };
            let path = emit_dir.join(&file_name);
            write_file(&path, &module.ir)?;
            emitted_files.push(path);
        }
        let main_path = emit_dir.join("main.ll");
        write_file(&main_path, &program.main_ir)?;
        emitted_files.push(main_path);
    }

    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            create_dir_all(parent)?;
        }
    }

    let object_extension = if options.target == AotTarget::WindowsX64Msvc {
        "obj"
    } else {
        "o"
    };
    let opt_flag = if options.optimize { "-O2" } else { "-O0" };
    let mut objects = Vec::with_capacity(ll_units.len());
    for (index, (_, ll_path)) in ll_units.iter().enumerate() {
        let object_path = temp.path().join(format!("unit_{index}.{object_extension}"));
        let args = vec![
            OsString::from("-c"),
            OsString::from("-Wno-override-module"),
            OsString::from(opt_flag),
            ll_path.as_os_str().to_os_string(),
            OsString::from("-o"),
            object_path.as_os_str().to_os_string(),
        ];
        run_tool(&toolchain.clang, &args, None)?;
        if !object_path.is_file() {
            return Err(LlvmBuildError::Toolchain(format!(
                "clang reported success but did not produce object '{}'",
                object_path.display()
            )));
        }
        objects.push(object_path);
    }

    link_executable(
        &toolchain.linker,
        &objects,
        &runtime_lib,
        &toolchain.libpaths,
        &toolchain.system_libs,
        output,
    )?;
    if !output.is_file() {
        return Err(LlvmBuildError::Toolchain(format!(
            "linker reported success but did not produce executable '{}'",
            output.display()
        )));
    }

    Ok(BuildOutput {
        executable: output.to_path_buf(),
        program,
        emitted_files,
    })
}

fn link_executable(
    linker: &LinkerKind,
    objects: &[PathBuf],
    runtime_lib: &Path,
    libpaths: &[PathBuf],
    system_libs: &[String],
    output: &Path,
) -> Result<(), LlvmBuildError> {
    match linker {
        LinkerKind::LldLink(tool) | LinkerKind::MsvcLink(tool) => {
            let mut args: Vec<OsString> = Vec::new();
            args.push(prefixed_arg("/OUT:", output));
            args.push(OsString::from("/NOLOGO"));
            args.push(OsString::from("/SUBSYSTEM:CONSOLE"));
            args.push(OsString::from("/ENTRY:mainCRTStartup"));
            for libpath in libpaths {
                args.push(prefixed_arg("/LIBPATH:", libpath));
            }
            for object in objects {
                args.push(object.as_os_str().to_os_string());
            }
            args.push(runtime_lib.as_os_str().to_os_string());
            for lib in system_libs {
                args.push(OsString::from(lib));
            }
            args.push(OsString::from("/defaultlib:msvcrt"));

            // MSVC link.exe may need sibling DLLs (mspdbcore.dll etc.) on PATH.
            let mut path_env = None;
            if matches!(linker, LinkerKind::MsvcLink(_)) {
                if let Some(parent) = tool.parent() {
                    if let Some(existing) = std::env::var_os("PATH") {
                        let mut paths = vec![parent.to_path_buf()];
                        paths.extend(std::env::split_paths(&existing));
                        if let Ok(joined) = std::env::join_paths(paths) {
                            path_env = Some(("PATH", joined));
                        }
                    } else {
                        path_env = Some(("PATH", parent.as_os_str().to_os_string()));
                    }
                }
            }
            run_tool(tool, &args, path_env)
        }
        LinkerKind::ClangDriver(tool) => {
            let mut args: Vec<OsString> = Vec::new();
            for object in objects {
                args.push(object.as_os_str().to_os_string());
            }
            args.push(runtime_lib.as_os_str().to_os_string());
            args.push(OsString::from("-o"));
            args.push(output.as_os_str().to_os_string());
            for lib in system_libs {
                args.push(OsString::from(lib));
            }
            run_tool(tool, &args, None)
        }
    }
}

fn prefixed_arg(prefix: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(prefix);
    arg.push(path.as_os_str());
    arg
}

fn run_tool(
    tool: &Path,
    args: &[OsString],
    env: Option<(&str, OsString)>,
) -> Result<(), LlvmBuildError> {
    let rendered_tool = tool.display().to_string();
    let rendered_args: Vec<String> = args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let mut command = Command::new(tool);
    command.args(args);
    if let Some((key, value)) = env {
        command.env(key, value);
    }
    let result = match command.output() {
        Ok(output) => output,
        Err(error) => {
            return Err(LlvmBuildError::Command {
                tool: rendered_tool,
                args: rendered_args,
                status: None,
                stdout: String::new(),
                stderr: error.to_string(),
            });
        }
    };
    if !result.status.success() {
        return Err(LlvmBuildError::Command {
            tool: rendered_tool,
            args: rendered_args,
            status: result.status.code(),
            stdout: String::from_utf8_lossy(&result.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&result.stderr).into_owned(),
        });
    }
    Ok(())
}

fn write_file(path: &Path, content: &str) -> Result<(), LlvmBuildError> {
    fs::write(path, content).map_err(|source| LlvmBuildError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn create_dir_all(path: &Path) -> Result<(), LlvmBuildError> {
    fs::create_dir_all(path).map_err(|source| LlvmBuildError::Io {
        path: path.to_path_buf(),
        source,
    })
}
