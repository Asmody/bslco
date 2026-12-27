//! Minimal external toolchain discovery for the LLVM backend.
//!
//! Task 3 only needs `clang` for syntax/object checks of emitted IR. The
//! complete Windows/Linux build and linker discovery pipeline is added in the
//! build task, keeping the `BSLC_CLANG` override and standard locations in one
//! place.

use std::path::PathBuf;

/// Finds a usable `clang` executable.
///
/// Search order: the `BSLC_CLANG` environment variable, the standard Windows
/// LLVM installation path, then `PATH`. Returns `None` when no candidate is
/// present; callers that only need syntax validation may skip cleanly.
pub fn find_clang() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("BSLC_CLANG") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }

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

    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        #[cfg(windows)]
        let names = ["clang.exe", "clang"];
        #[cfg(not(windows))]
        let names = ["clang"];
        for name in names {
            let candidate = directory.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
