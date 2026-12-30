//! External toolchain and runtime-library discovery for the LLVM backend.
//!
//! On Windows, compiling `.ll` files only needs `clang`, but linking needs an
//! x64 linker (`lld-link.exe` preferred, `link.exe` fallback) plus explicit
//! MSVC and Windows SDK library directories because clang cannot auto-discover
//! Visual Studio 18 Build Tools. On Linux, clang's driver links the executable
//! against the standard system libraries. Every discovery step has an
//! environment override (`BSLCO_CLANG`, `BSLCO_LINK`, `BSLCO_MSVC_LIB`,
//! `BSLCO_WINSDK_LIB`, `BSLCO_RUNTIME_STATICLIB`) and reports actionable errors
//! through [`LlvmBuildError`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};
// Only the Windows toolchain discovery (vswhere/MSVC) spawns processes.
#[cfg(windows)]
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use crate::build::LlvmBuildError;
use crate::emit::AotTarget;

/// Linker selected for the final executable link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkerKind {
    /// `lld-link.exe` (LLVM COFF linker).
    LldLink(PathBuf),
    /// MSVC `link.exe`.
    MsvcLink(PathBuf),
    /// Clang driver used on non-MSVC targets (Linux).
    ClangDriver(PathBuf),
}

/// Resolved local build toolchain for the host target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolchain {
    pub clang: PathBuf,
    pub linker: LinkerKind,
    pub libpaths: Vec<PathBuf>,
    pub system_libs: Vec<String>,
    pub target: AotTarget,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ToolchainEnvKey {
    clang: Option<OsString>,
    link: Option<OsString>,
    msvc_lib: Option<OsString>,
    winsdk_lib: Option<OsString>,
    program_files: Option<OsString>,
    program_files_x86: Option<OsString>,
    windows_sdk_dir: Option<OsString>,
    windows_sdk_version: Option<OsString>,
    path: Option<OsString>,
}

impl ToolchainEnvKey {
    fn current() -> Self {
        Self {
            clang: std::env::var_os("BSLCO_CLANG"),
            link: std::env::var_os("BSLCO_LINK"),
            msvc_lib: std::env::var_os("BSLCO_MSVC_LIB"),
            winsdk_lib: std::env::var_os("BSLCO_WINSDK_LIB"),
            program_files: std::env::var_os("ProgramFiles"),
            program_files_x86: std::env::var_os("ProgramFiles(x86)"),
            windows_sdk_dir: std::env::var_os("WindowsSdkDir"),
            windows_sdk_version: std::env::var_os("WindowsSDKVersion"),
            path: std::env::var_os("PATH"),
        }
    }
}

static TOOLCHAIN_CACHE: Mutex<Option<(ToolchainEnvKey, Toolchain)>> = Mutex::new(None);

/// Finds a usable `clang` executable.
///
/// Search order: the `BSLCO_CLANG` environment variable, the standard Windows
/// LLVM installation path, then `PATH`. Returns `None` when no candidate is
/// present; callers that only need syntax validation may skip cleanly.
fn env_clang_path() -> Option<PathBuf> {
    std::env::var_os("BSLCO_CLANG").map(PathBuf::from)
}

fn find_clang_without_env() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut candidates = vec![
            PathBuf::from(r"C:\Program Files\LLVM\bin\clang.exe"),
            PathBuf::from(r"C:\Program Files (x86)\LLVM\bin\clang.exe"),
        ];
        if let Some(program_files) = std::env::var_os("ProgramFiles") {
            candidates.push(
                PathBuf::from(program_files)
                    .join("LLVM")
                    .join("bin")
                    .join("clang.exe"),
            );
        }
        for candidate in candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    find_in_path(clang_executable_names())
}

pub fn find_clang() -> Option<PathBuf> {
    if let Some(path) = env_clang_path() {
        if path.is_file() {
            return Some(path);
        }
    }
    find_clang_without_env()
}

fn clang_executable_names() -> &'static [&'static str] {
    #[cfg(windows)]
    {
        &["clang.exe", "clang"]
    }
    #[cfg(not(windows))]
    {
        &["clang"]
    }
}

/// Discovers the host build toolchain (clang, linker, library paths and
/// required system libraries).
pub fn discover_toolchain() -> Result<Toolchain, LlvmBuildError> {
    let key = ToolchainEnvKey::current();
    {
        let guard = TOOLCHAIN_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((cached_key, toolchain)) = guard.as_ref() {
            if cached_key == &key {
                return Ok(toolchain.clone());
            }
        }
    }
    let target = AotTarget::host();
    let clang = find_toolchain_clang()?;
    let toolchain = match target {
        AotTarget::WindowsX64Msvc => discover_windows_toolchain(clang, target)?,
        AotTarget::LinuxX64Gnu => discover_linux_toolchain(clang, target)?,
    };
    let mut guard = TOOLCHAIN_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = Some((key, toolchain.clone()));
    Ok(toolchain)
}

/// Returns the runtime static-library file name for a target.
pub fn runtime_staticlib_name(target: AotTarget) -> &'static str {
    match target {
        AotTarget::WindowsX64Msvc => "bsl_runtime.lib",
        AotTarget::LinuxX64Gnu => "libbsl_runtime.a",
    }
}

/// Finds the `bsl-runtime` static library used for linking.
///
/// `BSLCO_RUNTIME_STATICLIB` overrides discovery and must point to an existing
/// file. Otherwise the library is searched next to the running executable: its
/// own directory (installed layout) and the `target/{debug,release}` tree
/// around it (cargo run, cargo test). Release builds stop there — a script
/// built from an untrusted directory must never link a library planted in that
/// directory or any of its ancestors. Development builds (`debug_assertions`)
/// additionally search `target/{debug,release}` under the current directory,
/// its ancestors, `CARGO_TARGET_DIR`, and the compiled crate's manifest
/// directory.
pub fn find_runtime_staticlib() -> Result<PathBuf, LlvmBuildError> {
    static CACHE: OnceLock<PathBuf> = OnceLock::new();
    if let Some(value) = std::env::var_os("BSLCO_RUNTIME_STATICLIB") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Ok(path);
        }
        return Err(LlvmBuildError::RuntimeLibrary(format!(
            "BSLCO_RUNTIME_STATICLIB points to missing file '{}'; build the runtime with              `cargo build -p bsl-runtime` or fix/unset the override",
            path.display()
        )));
    }
    if let Some(found) = CACHE.get() {
        return Ok(found.clone());
    }
    let target = AotTarget::host();
    let name = runtime_staticlib_name(target);
    let candidates = runtime_staticlib_candidates(name, cfg!(debug_assertions));
    if let Some(found) = candidates.iter().find(|candidate| candidate.is_file()) {
        return Ok(CACHE.get_or_init(|| found.clone()).clone());
    }
    let searched = candidates
        .iter()
        .map(|candidate| candidate.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(LlvmBuildError::RuntimeLibrary(format!(
        "runtime static library '{name}' not found (searched: {searched}); build it with \
         `cargo build -p bsl-runtime` or set BSLCO_RUNTIME_STATICLIB"
    )))
}

fn runtime_staticlib_candidates(name: &str, dev_search: bool) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let exe_path = std::env::current_exe().ok();
    let prefer_release = exe_path
        .as_ref()
        .map(|path| {
            path.components()
                .any(|component| component.as_os_str() == "release")
        })
        .unwrap_or(false);
    let profiles: [&str; 2] = if prefer_release {
        ["release", "debug"]
    } else {
        ["debug", "release"]
    };

    // `CARGO_TARGET_DIR` is honored for development runs only: a relative
    // value resolves against the current directory, which a release build
    // must not trust.
    let target_dir_override = dev_search.then(|| {
        std::env::var_os("CARGO_TARGET_DIR").map(|value| {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                std::env::current_dir()
                    .map(|cwd| cwd.join(&path))
                    .unwrap_or(path)
            }
        })
    });
    let add_under = |root: &Path, candidates: &mut Vec<PathBuf>| {
        if let Some(Some(target_dir)) = &target_dir_override {
            for profile in profiles {
                push_unique(candidates, target_dir.join(profile).join(name));
            }
        }
        for profile in profiles {
            push_unique(candidates, root.join("target").join(profile).join(name));
        }
    };

    // The running executable: next to it (installed layout), plus the
    // `target/{debug,release}` directory it lives in when run by cargo.
    if let Some(exe) = &exe_path {
        if let Some(dir) = exe.parent() {
            push_unique(&mut candidates, dir.join(name));
        }
        for ancestor in exe.ancestors() {
            if ancestor
                .file_name()
                .map(|name| name == "debug" || name == "release")
                .unwrap_or(false)
            {
                push_unique(&mut candidates, ancestor.join(name));
            }
        }
    }

    // Development-only discovery: these roots trust the working tree.
    if dev_search {
        if let Some(exe) = &exe_path {
            for ancestor in exe.ancestors() {
                if ancestor.is_dir() {
                    add_under(ancestor, &mut candidates);
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            for ancestor in cwd.ancestors() {
                add_under(ancestor, &mut candidates);
            }
        }
        if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR") {
            let manifest = PathBuf::from(manifest_dir);
            for ancestor in manifest.ancestors() {
                add_under(ancestor, &mut candidates);
            }
        }
    }
    candidates
}

#[cfg(test)]
mod staticlib_discovery_tests {
    use super::*;

    #[test]
    fn release_search_ignores_the_current_directory_tree() {
        let name = runtime_staticlib_name(AotTarget::host());
        let candidates = runtime_staticlib_candidates(name, false);
        let cwd = std::env::current_dir().unwrap();
        for candidate in &candidates {
            assert!(
                !candidate.starts_with(&cwd),
                "release build must not search the current directory tree: {}",
                candidate.display(),
            );
        }
    }

    #[test]
    fn dev_search_includes_the_current_directory_tree() {
        let name = runtime_staticlib_name(AotTarget::host());
        let candidates = runtime_staticlib_candidates(name, true);
        let cwd = std::env::current_dir().unwrap();
        let covered = candidates
            .iter()
            .any(|candidate| candidate.starts_with(&cwd));
        assert!(
            covered,
            "development build must search the current directory tree"
        );
    }
}

fn push_unique(candidates: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !candidates.contains(&candidate) {
        candidates.push(candidate);
    }
}

fn find_toolchain_clang() -> Result<PathBuf, LlvmBuildError> {
    if let Some(path) = env_clang_path() {
        if path.is_file() {
            return Ok(path);
        }
        return Err(LlvmBuildError::Toolchain(format!(
            "BSLCO_CLANG points to missing file '{}'",
            path.display()
        )));
    }
    if let Some(clang) = find_clang_without_env() {
        return Ok(clang);
    }
    Err(LlvmBuildError::Toolchain(
        "clang not found in PATH or standard locations; install LLVM or set BSLCO_CLANG"
            .to_string(),
    ))
}

#[cfg(windows)]
fn discover_windows_toolchain(
    clang: PathBuf,
    target: AotTarget,
) -> Result<Toolchain, LlvmBuildError> {
    let msvc_lib = discover_msvc_lib()?;
    let (ucrt_lib, um_lib) = discover_winsdk_libs()?;
    let linker = discover_linker(&clang)?;
    let mut libpaths = vec![msvc_lib, ucrt_lib, um_lib];
    libpaths.dedup();
    Ok(Toolchain {
        clang,
        linker,
        libpaths,
        system_libs: vec![
            "kernel32.lib".to_string(),
            "ntdll.lib".to_string(),
            "userenv.lib".to_string(),
            "ws2_32.lib".to_string(),
            "dbghelp.lib".to_string(),
            "synchronization.lib".to_string(),
            "advapi32.lib".to_string(),
            "bcrypt.lib".to_string(),
        ],
        target,
    })
}

#[cfg(not(windows))]
fn discover_windows_toolchain(
    clang: PathBuf,
    target: AotTarget,
) -> Result<Toolchain, LlvmBuildError> {
    let _ = clang;
    let _ = target;
    Err(LlvmBuildError::Toolchain(
        "Windows MSVC target discovery is only available on Windows hosts".to_string(),
    ))
}

#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn linux_system_libs() -> Vec<String> {
    // Rust staticlib native dependencies on x86_64-unknown-linux-gnu plus
    // libgcc_s for unwinding; clang's driver supplies libc and startup files.
    // `-lrt` is kept for older glibc toolchains.
    vec![
        "-lm".to_string(),
        "-ldl".to_string(),
        "-lpthread".to_string(),
        "-lutil".to_string(),
        "-lgcc_s".to_string(),
        "-lrt".to_string(),
    ]
}

#[cfg(not(windows))]
fn discover_linux_toolchain(
    clang: PathBuf,
    target: AotTarget,
) -> Result<Toolchain, LlvmBuildError> {
    Ok(Toolchain {
        linker: LinkerKind::ClangDriver(clang.clone()),
        clang,
        libpaths: Vec::new(),
        system_libs: linux_system_libs(),
        target,
    })
}

#[cfg(windows)]
fn discover_linux_toolchain(
    clang: PathBuf,
    target: AotTarget,
) -> Result<Toolchain, LlvmBuildError> {
    let _ = clang;
    let _ = target;
    Err(LlvmBuildError::Toolchain(
        "Linux target discovery is only available on non-Windows hosts".to_string(),
    ))
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    find_in_path_dirs(names, &dirs)
}

fn find_in_path_dirs(names: &[&str], dirs: &[PathBuf]) -> Option<PathBuf> {
    for directory in dirs {
        for name in names {
            let candidate = directory.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(windows)]
fn discover_linker(clang: &Path) -> Result<LinkerKind, LlvmBuildError> {
    if let Some(value) = std::env::var_os("BSLCO_LINK") {
        let path = PathBuf::from(value);
        if !path.is_file() {
            return Err(LlvmBuildError::Toolchain(format!(
                "BSLCO_LINK points to missing file '{}'",
                path.display()
            )));
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
            .to_lowercase();
        if name.contains("lld-link") {
            return Ok(LinkerKind::LldLink(path));
        }
        if name == "link.exe" || name == "link" {
            return Ok(LinkerKind::MsvcLink(path));
        }
        return Err(LlvmBuildError::Toolchain(format!(
            "BSLCO_LINK '{}' is not recognized as lld-link.exe or link.exe",
            path.display()
        )));
    }

    let mut lld_candidates = Vec::new();
    if let Some(parent) = clang.parent() {
        lld_candidates.push(parent.join("lld-link.exe"));
    }
    for dir in sdk_or_llvm_bin_dirs() {
        lld_candidates.push(dir.join("lld-link.exe"));
    }
    for candidate in lld_candidates {
        if candidate.is_file() {
            return Ok(LinkerKind::LldLink(candidate));
        }
    }
    if let Some(lld) = find_in_path(&["lld-link.exe", "lld-link"]) {
        return Ok(LinkerKind::LldLink(lld));
    }

    if let Some(link) = msvc_link_from_visual_studio() {
        return Ok(LinkerKind::MsvcLink(link));
    }
    if let Some(link) = find_in_path(&["link.exe"]) {
        return Ok(LinkerKind::MsvcLink(link));
    }
    Err(LlvmBuildError::Toolchain(
        "linker not found: install LLVM's lld-link.exe or MSVC link.exe, or set BSLCO_LINK"
            .to_string(),
    ))
}

#[cfg(windows)]
fn sdk_or_llvm_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from(r"C:\Program Files\LLVM\bin"),
        PathBuf::from(r"C:\Program Files (x86)\LLVM\bin"),
    ];
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        push_unique(
            &mut dirs,
            PathBuf::from(program_files).join("LLVM").join("bin"),
        );
    }
    dirs
}

#[cfg(windows)]
fn discover_msvc_lib() -> Result<PathBuf, LlvmBuildError> {
    if let Some(value) = std::env::var_os("BSLCO_MSVC_LIB") {
        let path = PathBuf::from(value);
        if !path.is_dir() {
            return Err(LlvmBuildError::Toolchain(format!(
                "BSLCO_MSVC_LIB directory does not exist: '{}'",
                path.display()
            )));
        }
        let resolved = if path.join("x64").is_dir() {
            path.join("x64")
        } else {
            path
        };
        if !msvc_lib_directory_ok(&resolved) {
            return Err(LlvmBuildError::Toolchain(format!(
                "BSLCO_MSVC_LIB '{}' does not look like an MSVC x64 library directory \
                 (msvcrt.lib/libcmt.lib not found)",
                resolved.display()
            )));
        }
        return Ok(resolved);
    }

    let roots = visual_studio_roots();
    for root in &roots {
        for version in msvc_version_dirs(root) {
            let lib = version.join("lib").join("x64");
            if msvc_lib_directory_ok(&lib) {
                return Ok(lib);
            }
        }
    }
    let searched = roots
        .iter()
        .map(|root| root.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(LlvmBuildError::Toolchain(format!(
        "MSVC x64 libraries not found (searched vswhere and standard Visual Studio roots: \
         {searched}); install VS Build Tools with the C++ x64 toolset or set BSLCO_MSVC_LIB"
    )))
}

#[cfg(windows)]
fn msvc_lib_directory_ok(path: &Path) -> bool {
    path.is_dir() && (path.join("msvcrt.lib").is_file() || path.join("libcmt.lib").is_file())
}

#[cfg(windows)]
fn msvc_link_from_visual_studio() -> Option<PathBuf> {
    for root in visual_studio_roots() {
        for version in msvc_version_dirs(&root) {
            let link = version
                .join("bin")
                .join("Hostx64")
                .join("x64")
                .join("link.exe");
            if link.is_file() {
                return Some(link);
            }
        }
    }
    None
}

#[cfg(windows)]
fn visual_studio_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for vswhere in vswhere_candidates() {
        if !vswhere.is_file() {
            continue;
        }
        let output = Command::new(&vswhere)
            .args(["-all", "-products", "*", "-property", "installationPath"])
            .output();
        if let Ok(output) = output {
            if output.status.success() {
                for line in String::from_utf8_lossy(&output.stdout).lines() {
                    let line = line.trim();
                    if !line.is_empty() {
                        let path = PathBuf::from(line);
                        if path.is_dir() {
                            push_unique(&mut roots, path);
                        }
                    }
                }
            }
        }
    }

    for base_env in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Some(program_files) = std::env::var_os(base_env) else {
            continue;
        };
        let base = PathBuf::from(program_files).join("Microsoft Visual Studio");
        let Ok(entries) = std::fs::read_dir(&base) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        versions.sort();
        for version in versions {
            let Ok(editions) = std::fs::read_dir(&version) else {
                continue;
            };
            let mut editions: Vec<PathBuf> = editions
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect();
            editions.sort();
            for edition in editions {
                if edition.join("VC").join("Tools").join("MSVC").is_dir() {
                    push_unique(&mut roots, edition);
                }
            }
        }
    }
    roots
}

#[cfg(windows)]
fn vswhere_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for base_env in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(program_files) = std::env::var_os(base_env) {
            candidates.push(
                PathBuf::from(program_files)
                    .join("Microsoft Visual Studio")
                    .join("Installer")
                    .join("vswhere.exe"),
            );
        }
    }
    candidates
}

#[cfg(windows)]
fn msvc_version_dirs(root: &Path) -> Vec<PathBuf> {
    let base = root.join("VC").join("Tools").join("MSVC");
    let Ok(entries) = std::fs::read_dir(&base) else {
        return Vec::new();
    };
    let mut versions: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    versions.sort_by(|left, right| {
        let left_key = version_key(left.file_name().and_then(|name| name.to_str()));
        let right_key = version_key(right.file_name().and_then(|name| name.to_str()));
        right_key.cmp(&left_key).then_with(|| right.cmp(left))
    });
    versions
}

#[cfg_attr(not(windows), allow(dead_code))]
fn version_key(name: Option<&str>) -> Vec<u64> {
    let Some(name) = name else {
        return Vec::new();
    };
    name.split(|ch: char| !ch.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u64>().ok())
        .collect()
}

#[cfg(windows)]
fn discover_winsdk_libs() -> Result<(PathBuf, PathBuf), LlvmBuildError> {
    if let Some(value) = std::env::var_os("BSLCO_WINSDK_LIB") {
        let path = PathBuf::from(value);
        if !path.is_dir() {
            return Err(LlvmBuildError::Toolchain(format!(
                "BSLCO_WINSDK_LIB directory does not exist: '{}'",
                path.display()
            )));
        }
        if let Some(found) = resolve_winsdk_path(&path) {
            return Ok(found);
        }
        return Err(LlvmBuildError::Toolchain(format!(
            "BSLCO_WINSDK_LIB '{}' does not contain Windows SDK x64 ucrt/um libraries \
             (expected <dir>/ucrt/x64 and <dir>/um/x64, or the Windows Kits/10/Lib root, \
             or a ucrt/x64 / um/x64 directory)",
            path.display()
        )));
    }

    let mut bases = Vec::new();
    for base_env in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(program_files) = std::env::var_os(base_env) {
            push_unique(
                &mut bases,
                PathBuf::from(program_files)
                    .join("Windows Kits")
                    .join("10")
                    .join("Lib"),
            );
        }
    }
    if let Some(sdk_dir) = std::env::var_os("WindowsSdkDir") {
        let sdk_dir = PathBuf::from(sdk_dir);
        push_unique(&mut bases, sdk_dir.join("Lib"));
        if let Some(version) = std::env::var_os("WindowsSDKVersion") {
            let version = version.to_string_lossy();
            let version = version.trim().trim_end_matches('\\');
            if !version.is_empty() {
                push_unique(&mut bases, sdk_dir.join("Lib").join(version));
            }
        }
    }
    for base in &bases {
        if let Some(found) = resolve_winsdk_path(base) {
            return Ok(found);
        }
    }
    Err(LlvmBuildError::Toolchain(format!(
        "Windows SDK x64 ucrt/um libraries not found (searched: {}); install the Windows 10/11 \
         SDK or set BSLCO_WINSDK_LIB",
        bases
            .iter()
            .map(|base| base.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    )))
}

#[cfg(windows)]
fn resolve_winsdk_path(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let direct_ucrt = path.join("ucrt").join("x64");
    let direct_um = path.join("um").join("x64");
    if direct_ucrt.is_dir() && direct_um.is_dir() {
        return Some((direct_ucrt, direct_um));
    }
    // A `.../ucrt/x64` directory contains ucrt.lib.
    if path.join("ucrt.lib").is_file() {
        let um = path.parent()?.parent()?.join("um").join("x64");
        if um.is_dir() {
            return Some((path.to_path_buf(), um));
        }
    }
    // A `.../um/x64` directory contains kernel32.lib.
    if path.join("kernel32.lib").is_file() {
        let ucrt = path.parent()?.parent()?.join("ucrt").join("x64");
        if ucrt.is_dir() {
            return Some((ucrt, path.to_path_buf()));
        }
    }
    // The Windows Kits/10/Lib root: choose the newest version directory.
    let entries = std::fs::read_dir(path).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|candidate| candidate.is_dir())
        .collect();
    versions.sort_by(|left, right| {
        let left_key = version_key(left.file_name().and_then(|name| name.to_str()));
        let right_key = version_key(right.file_name().and_then(|name| name.to_str()));
        right_key.cmp(&left_key)
    });
    for version in versions {
        let ucrt = version.join("ucrt").join("x64");
        let um = version.join("um").join("x64");
        if ucrt.is_dir() && um.is_dir() {
            return Some((ucrt, um));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // Serializes tests that mutate process-global environment variables.
    // Any future lib test reading these variables or discover_toolchain's
    // cache must take this lock.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvVarGuard {
        key: &'static str,
        previous: Option<OsString>,
    }

    impl EnvVarGuard {
        fn set(key: &'static str, value: impl AsRef<std::ffi::OsStr>) -> Self {
            let previous = std::env::var_os(key);
            std::env::set_var(key, value);
            Self { key, previous }
        }
    }

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            match &self.previous {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    #[test]
    fn toolchain_env_key_tracks_override_changes() {
        let _lock = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let baseline = ToolchainEnvKey::current();
        for (name, value) in [
            ("BSLCO_CLANG", "C:/override/clang.exe"),
            ("BSLCO_LINK", "C:/override/lld-link.exe"),
            ("BSLCO_MSVC_LIB", "C:/override/msvc/lib"),
            ("BSLCO_WINSDK_LIB", "C:/override/winsdk/lib"),
            ("ProgramFiles", "C:/override/Program Files"),
            ("ProgramFiles(x86)", "C:/override/Program Files (x86)"),
            ("WindowsSdkDir", "C:/override/Windows Kits/10"),
            ("WindowsSDKVersion", "10.0.99999.0"),
            ("PATH", "C:/override/bin"),
        ] {
            let _guard = EnvVarGuard::set(name, value);
            let current = ToolchainEnvKey::current();
            assert_ne!(
                baseline, current,
                "setting {name} override must change the cache key"
            );
        }
    }

    #[test]
    fn changed_clang_override_bypasses_cached_toolchain() {
        let _lock = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let fake = Toolchain {
            clang: PathBuf::from("fake-clang"),
            linker: LinkerKind::ClangDriver(PathBuf::from("fake-clang")),
            libpaths: Vec::new(),
            system_libs: Vec::new(),
            target: AotTarget::host(),
        };
        let previous_cache = {
            let mut cache = TOOLCHAIN_CACHE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let previous = cache.clone();
            *cache = Some((ToolchainEnvKey::current(), fake));
            previous
        };
        let _guard = EnvVarGuard::set("BSLCO_CLANG", "C:/definitely/missing/bslco-clang.exe");
        let result = discover_toolchain();
        {
            let mut cache = TOOLCHAIN_CACHE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *cache = previous_cache;
        }
        let error = result.expect_err("changed BSLCO_CLANG must bypass cached toolchain");
        assert!(
            error
                .to_string()
                .contains("BSLCO_CLANG points to missing file"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn linux_system_libs_cover_runtime_native_dependencies() {
        let libs = linux_system_libs();
        for expected in ["-lm", "-ldl", "-lpthread", "-lutil", "-lgcc_s", "-lrt"] {
            assert!(
                libs.iter().any(|lib| lib == expected),
                "missing {expected}: {libs:?}"
            );
        }
    }

    #[test]
    fn version_key_orders_numeric_components() {
        assert_eq!(version_key(Some("10.0.26100.0")), vec![10, 0, 26100, 0]);
        assert_eq!(version_key(Some("14.50.35717")), vec![14, 50, 35717]);
        assert!(version_key(Some("10.0.26100.0")) > version_key(Some("10.0.22621.0")));
        assert_eq!(version_key(None), Vec::<u64>::new());
    }

    #[test]
    fn only_clang_names_are_accepted_not_cc_fallback() {
        let dir = std::env::temp_dir().join(format!(
            "bslco_clang_discovery_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let cc_name = if cfg!(windows) { "cc.exe" } else { "cc" };
        std::fs::write(dir.join(cc_name), b"").expect("write cc");
        assert_eq!(
            find_in_path_dirs(clang_executable_names(), std::slice::from_ref(&dir)),
            None,
            "a cc/gcc executable must not be accepted as clang"
        );

        let clang_name = clang_executable_names()[0];
        std::fs::write(dir.join(clang_name), b"").expect("write clang");
        assert_eq!(
            find_in_path_dirs(clang_executable_names(), std::slice::from_ref(&dir)),
            Some(dir.join(clang_name))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
