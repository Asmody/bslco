//! Standalone AOT build pipeline: BSL source -> optimized AIR -> LLVM IR ->
//! object files -> linked native executable.
//!
//! [`build_executable`] compiles the source through the shared frontend
//! ([`bsl_frontend::compile_file_air`]), emits deterministic LLVM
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

use bsl_frontend::{compile_file_air_with_sources, CompileError};

use crate::emit::{
    emit_program_core_with_script_path_and_sources, emit_test_program_core_with_sources, AotTarget,
    LlvmError, LlvmProgram,
};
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
        /// Set when the process could not be spawned at all.
        spawn_error: Option<String>,
        /// Process exit code; `None` with `spawn_error == None` means abnormal
        /// termination (signal/crash) without a normal exit code.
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
                spawn_error,
                status,
                stdout,
                stderr,
            } => {
                let rendered_args = args.join(" ");
                if let Some(error) = spawn_error {
                    write!(
                        f,
                        "failed to start command: {tool} {rendered_args}: {error}"
                    )
                } else if let Some(code) = status {
                    write!(
                        f,
                        "command failed with exit code {code}: {tool} {rendered_args}\nstdout: {stdout}\nstderr: {stderr}"
                    )
                } else {
                    write!(
                        f,
                        "command terminated abnormally without exit code: {tool} {rendered_args}\nstdout: {stdout}\nstderr: {stderr}"
                    )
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
        // Exclusive creation (never reuse a pre-existing directory) and
        // owner-only permissions: the directory holds `.ll` sources with the
        // script's string literals, which must not be readable by other
        // users on a shared machine (audit item 3.8).
        for _ in 0..3 {
            let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "bslco_build_{}_{}_{}",
                std::process::id(),
                id,
                nanos
            ));
            // 0700 applies to Unix; on Windows ACLs differ and a fresh
            // user-profile temp directory is already private.
            #[cfg(unix)]
            let created = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = fs::DirBuilder::new();
                builder.mode(0o700);
                builder.create(&path)
            };
            #[cfg(not(unix))]
            let created = fs::DirBuilder::new().create(&path);
            match created {
                Ok(()) => return Ok(Self { path }),
                Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(source) => {
                    return Err(LlvmBuildError::Io {
                        path: path.clone(),
                        source,
                    })
                }
            }
        }
        Err(LlvmBuildError::Toolchain(
            "не удалось создать уникальный временный каталог сборки".to_string(),
        ))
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

fn validate_host_target(target: AotTarget) -> Result<(), LlvmBuildError> {
    let host = AotTarget::host();
    if target != host {
        return Err(LlvmBuildError::Toolchain(format!(
            "cross-compilation is not supported in M4a: requested {:?} on host {:?}",
            target, host
        )));
    }
    Ok(())
}

fn entry_script_path(
    module_paths: &[PathBuf],
    entry_module: u32,
) -> Result<String, LlvmBuildError> {
    let path = module_paths.get(entry_module as usize).ok_or_else(|| {
        LlvmBuildError::Compile(CompileError::Build(format!(
            "Не найден путь модуля точки входа {entry_module}"
        )))
    })?;
    Ok(path
        .to_str()
        .map(str::to_string)
        .unwrap_or_else(|| path.to_string_lossy().into_owned()))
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
    validate_host_target(options.target)?;
    let (linked, air_modules, module_paths, entry_module, module_sources) =
        compile_file_air_with_sources(source).map_err(LlvmBuildError::Compile)?;
    let script_path = entry_script_path(&module_paths, entry_module)?;
    let sources: Vec<Option<&str>> = module_sources
        .iter()
        .map(|source| source.as_deref())
        .collect();
    let program = emit_program_core_with_script_path_and_sources(
        &linked,
        &air_modules,
        options.target,
        &script_path,
        &sources,
    )
    .map_err(LlvmBuildError::Emit)?;
    build_program_owned(program, output, options)
}

/// Builds a native executable that runs the entry module's exported methods
/// as a static AOT test suite.
pub fn build_test_executable(
    source: &Path,
    output: &Path,
    options: BuildOptions,
) -> Result<BuildOutput, LlvmBuildError> {
    validate_host_target(options.target)?;
    let (linked, air_modules, module_paths, entry_module, module_sources) =
        compile_file_air_with_sources(source).map_err(LlvmBuildError::Compile)?;
    let script_path = entry_script_path(&module_paths, entry_module)?;
    let sources: Vec<Option<&str>> = module_sources
        .iter()
        .map(|source| source.as_deref())
        .collect();
    let program = emit_test_program_core_with_sources(
        &linked,
        &air_modules,
        options.target,
        entry_module,
        &script_path,
        &sources,
    )
    .map_err(LlvmBuildError::Emit)?;
    build_program_owned(program, output, options)
}

/// Builds a native executable from an already-emitted [`LlvmProgram`].
///
/// This is the shared codegen/link stage used by [`build_executable`]; callers
/// that emit AIR/LLVM IR themselves (including differential tests that mutate
/// AIR before emission) can reuse the same toolchain discovery and linking
/// pipeline.
pub fn build_program(
    program: &LlvmProgram,
    output: &Path,
    options: BuildOptions,
) -> Result<BuildOutput, LlvmBuildError> {
    build_program_owned(program.clone(), output, options)
}

/// Owned variant used by the internal build pipeline so the generated
/// [`LlvmProgram`] can be moved into [`BuildOutput`] without cloning all IR.
fn build_program_owned(
    program: LlvmProgram,
    output: &Path,
    options: BuildOptions,
) -> Result<BuildOutput, LlvmBuildError> {
    let (executable, emitted_files) = build_program_artifacts(&program, output, options)?;
    Ok(BuildOutput {
        executable,
        program,
        emitted_files,
    })
}

fn build_program_artifacts(
    program: &LlvmProgram,
    output: &Path,
    options: BuildOptions,
) -> Result<(PathBuf, Vec<PathBuf>), LlvmBuildError> {
    validate_host_target(options.target)?;
    if program.target != options.target {
        return Err(LlvmBuildError::Toolchain(format!(
            "LLVM program target {:?} does not match requested build target {:?}",
            program.target, options.target
        )));
    }

    let toolchain = discover_toolchain()?;
    let runtime_lib = find_runtime_staticlib()?;

    let temp = TempDir::new()?;
    let emit_llvm = options.emit_llvm_dir.as_deref();
    let ir_dir = match emit_llvm {
        Some(dir) => {
            create_dir_all(dir)?;
            dir.to_path_buf()
        }
        None => temp.path().to_path_buf(),
    };
    let mut emitted_files = Vec::new();
    let mut ll_paths: Vec<PathBuf> = Vec::new();
    for module in &program.modules {
        let file_name = if module.file.ends_with(".ll") {
            module.file.clone()
        } else {
            format!("{}.ll", module.file)
        };
        let path = ir_dir.join(&file_name);
        write_file(&path, &module.ir)?;
        if emit_llvm.is_some() {
            emitted_files.push(path.clone());
        }
        ll_paths.push(path);
    }
    let main_ll_path = ir_dir.join("main.ll");
    write_file(&main_ll_path, &program.main_ir)?;
    if emit_llvm.is_some() {
        emitted_files.push(main_ll_path.clone());
    }
    ll_paths.push(main_ll_path);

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
    let temp_dir = temp.path();
    // Bound parallel clang processes by the machine's cores: a program with
    // hundreds of modules must not spawn hundreds of compilers at once
    // (audit item 3.8).
    let max_parallel = std::thread::available_parallelism()
        .map(|parallelism| parallelism.get())
        .unwrap_or(4)
        .max(1);
    let mut objects = Vec::with_capacity(ll_paths.len());
    for group in ll_paths
        .iter()
        .enumerate()
        .collect::<Vec<_>>()
        .chunks(max_parallel)
    {
        let results: Vec<Result<PathBuf, LlvmBuildError>> = std::thread::scope(|scope| {
            let clang = toolchain.clang.as_path();
            let handles: Vec<_> = group
                .iter()
                .map(|(index, ll_path)| {
                    let object_path = temp_dir.join(format!("unit_{index}.{object_extension}"));
                    let args = vec![
                        OsString::from("-c"),
                        OsString::from("-Wno-override-module"),
                        OsString::from(opt_flag),
                        ll_path.as_os_str().to_os_string(),
                        OsString::from("-o"),
                        object_path.as_os_str().to_os_string(),
                    ];
                    scope.spawn(move || -> Result<PathBuf, LlvmBuildError> {
                        run_tool(clang, &args, None)?;
                        if !object_path.is_file() {
                            return Err(LlvmBuildError::Toolchain(format!(
                                "clang reported success but did not produce object '{}'",
                                object_path.display()
                            )));
                        }
                        Ok(object_path)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| {
                    handle.join().unwrap_or_else(|_| {
                        Err(LlvmBuildError::Toolchain(
                            "clang compilation thread panicked".to_string(),
                        ))
                    })
                })
                .collect()
        });
        for result in results {
            objects.push(result?);
        }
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

    Ok((output.to_path_buf(), emitted_files))
}

struct LinkCommand {
    tool: PathBuf,
    args: Vec<OsString>,
    path_env: Option<OsString>,
}

fn link_command(
    linker: &LinkerKind,
    objects: &[PathBuf],
    runtime_lib: &Path,
    libpaths: &[PathBuf],
    system_libs: &[String],
    output: &Path,
) -> LinkCommand {
    match linker {
        LinkerKind::LldLink(tool) | LinkerKind::MsvcLink(tool) => {
            let mut args: Vec<OsString> = vec![
                prefixed_arg("/OUT:", output),
                OsString::from("/NOLOGO"),
                OsString::from("/SUBSYSTEM:CONSOLE"),
                OsString::from("/ENTRY:mainCRTStartup"),
            ];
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
            let path_env = if matches!(linker, LinkerKind::MsvcLink(_)) {
                msvc_path_env(tool)
            } else {
                None
            };
            LinkCommand {
                tool: tool.clone(),
                args,
                path_env,
            }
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
            LinkCommand {
                tool: tool.clone(),
                args,
                path_env: None,
            }
        }
    }
}

fn msvc_path_env(tool: &Path) -> Option<OsString> {
    let parent = tool.parent()?;
    if let Some(existing) = std::env::var_os("PATH") {
        let mut paths = vec![parent.to_path_buf()];
        paths.extend(std::env::split_paths(&existing));
        std::env::join_paths(paths).ok()
    } else {
        Some(parent.as_os_str().to_os_string())
    }
}

fn link_executable(
    linker: &LinkerKind,
    objects: &[PathBuf],
    runtime_lib: &Path,
    libpaths: &[PathBuf],
    system_libs: &[String],
    output: &Path,
) -> Result<(), LlvmBuildError> {
    let command = link_command(linker, objects, runtime_lib, libpaths, system_libs, output);
    let env = command.path_env.map(|value| ("PATH", value));
    run_tool(&command.tool, &command.args, env)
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
    let mut command = Command::new(tool);
    command.args(args);
    if let Some((key, value)) = env {
        command.env(key, value);
    }
    let result = match command.output() {
        Ok(output) => output,
        Err(error) => {
            return Err(LlvmBuildError::Command {
                tool: tool.display().to_string(),
                args: render_args(args),
                spawn_error: Some(error.to_string()),
                status: None,
                stdout: String::new(),
                stderr: String::new(),
            });
        }
    };
    if !result.status.success() {
        return Err(LlvmBuildError::Command {
            tool: tool.display().to_string(),
            args: render_args(args),
            spawn_error: None,
            status: result.status.code(),
            stdout: String::from_utf8_lossy(&result.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&result.stderr).into_owned(),
        });
    }
    Ok(())
}

fn render_args(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args_as_strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn linux_link_command_orders_objects_runtime_output_and_system_libs() {
        let linker = LinkerKind::ClangDriver(PathBuf::from("/usr/bin/clang"));
        let objects = vec![PathBuf::from("/tmp/module.o"), PathBuf::from("/tmp/main.o")];
        let runtime = Path::new("/tmp/libbsl_runtime.a");
        let libs = crate::toolchain::linux_system_libs();
        let command = link_command(
            &linker,
            &objects,
            runtime,
            &[],
            &libs,
            Path::new("/tmp/program"),
        );
        assert_eq!(command.tool, PathBuf::from("/usr/bin/clang"));
        assert_eq!(
            args_as_strings(&command.args),
            vec![
                "/tmp/module.o",
                "/tmp/main.o",
                "/tmp/libbsl_runtime.a",
                "-o",
                "/tmp/program",
                "-lm",
                "-ldl",
                "-lpthread",
                "-lutil",
                "-lgcc_s",
                "-lrt",
            ]
        );
        assert!(command.path_env.is_none());
    }

    #[test]
    fn lld_link_command_uses_explicit_libpaths_runtime_and_crt() {
        let linker = LinkerKind::LldLink(PathBuf::from("C:/LLVM/bin/lld-link.exe"));
        let objects = vec![PathBuf::from("C:/tmp/module.obj")];
        let runtime = Path::new("C:/tmp/bsl_runtime.lib");
        let libpaths = vec![
            PathBuf::from("C:/VS/lib/x64"),
            PathBuf::from("C:/WinSDK/ucrt/x64"),
            PathBuf::from("C:/WinSDK/um/x64"),
        ];
        let libs = vec!["kernel32.lib".to_string(), "ws2_32.lib".to_string()];
        let command = link_command(
            &linker,
            &objects,
            runtime,
            &libpaths,
            &libs,
            Path::new("C:/tmp/program.exe"),
        );
        assert_eq!(command.tool, PathBuf::from("C:/LLVM/bin/lld-link.exe"));
        assert_eq!(
            args_as_strings(&command.args),
            vec![
                "/OUT:C:/tmp/program.exe",
                "/NOLOGO",
                "/SUBSYSTEM:CONSOLE",
                "/ENTRY:mainCRTStartup",
                "/LIBPATH:C:/VS/lib/x64",
                "/LIBPATH:C:/WinSDK/ucrt/x64",
                "/LIBPATH:C:/WinSDK/um/x64",
                "C:/tmp/module.obj",
                "C:/tmp/bsl_runtime.lib",
                "kernel32.lib",
                "ws2_32.lib",
                "/defaultlib:msvcrt",
            ]
        );
        assert!(command.path_env.is_none());
    }

    #[test]
    fn command_error_display_distinguishes_spawn_and_abnormal_exit() {
        let spawn = LlvmBuildError::Command {
            tool: "clang".to_string(),
            args: vec!["-c".to_string()],
            spawn_error: Some("file not found".to_string()),
            status: None,
            stdout: String::new(),
            stderr: String::new(),
        };
        let text = spawn.to_string();
        assert!(text.starts_with("failed to start command: clang -c"));
        assert!(text.contains("file not found"));

        let abnormal = LlvmBuildError::Command {
            tool: "ld".to_string(),
            args: Vec::new(),
            spawn_error: None,
            status: None,
            stdout: String::new(),
            stderr: "killed".to_string(),
        };
        let text = abnormal.to_string();
        assert!(text.starts_with("command terminated abnormally without exit code: ld"));
        assert!(text.contains("killed"));

        let exited = LlvmBuildError::Command {
            tool: "ld".to_string(),
            args: Vec::new(),
            spawn_error: None,
            status: Some(3),
            stdout: String::new(),
            stderr: "bad input".to_string(),
        };
        let text = exited.to_string();
        assert!(text.starts_with("command failed with exit code 3: ld"));
        assert!(text.contains("bad input"));
    }

    #[test]
    fn run_tool_reports_missing_tool_as_spawn_failure() {
        let missing = std::env::temp_dir().join(format!(
            "bslco_missing_tool_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let error = run_tool(&missing, &[], None).expect_err("missing tool must fail");
        let text = error.to_string();
        assert!(text.starts_with("failed to start command"), "{text}");
    }
}
