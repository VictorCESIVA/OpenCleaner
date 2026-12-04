//! Windows special-folder path helpers.
//!
//! The original C# plugins build their scan targets from
//! `Environment.GetFolderPath(...)`, which always yields backslash-separated
//! absolute paths. We reproduce that by reading the same environment
//! variables and joining with `\\`. On non-Windows the helpers return `None`,
//! so every plugin naturally produces an empty target list (and reports
//! `IsAvailable = false`) while the crate still compiles everywhere.

/// Reads an environment variable, treating empty values as absent and
/// stripping trailing separators.
pub fn env(name: &str) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let value = std::env::var(name).ok()?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.trim_end_matches(['\\', '/']).to_owned())
    }
}

pub fn local_appdata() -> Option<String> {
    env("LOCALAPPDATA")
}

pub fn appdata() -> Option<String> {
    env("APPDATA")
}

pub fn user_profile() -> Option<String> {
    env("USERPROFILE")
}

pub fn program_files() -> Option<String> {
    env("ProgramFiles")
}

pub fn program_files_x86() -> Option<String> {
    env("ProgramFiles(x86)")
}

pub fn windows_dir() -> Option<String> {
    env("WINDIR").or_else(|| env("SystemRoot"))
}

/// Joins path segments with a single backslash, mirroring `Path.Combine`.
pub fn join(base: &str, segments: &[&str]) -> String {
    let mut result = base.trim_end_matches(['\\', '/']).to_owned();
    for segment in segments {
        let segment = segment.trim_matches(['\\', '/']);
        if segment.is_empty() {
            continue;
        }
        result.push('\\');
        result.push_str(segment);
    }
    result
}

/// Convenience: join an optional root with segments, returning `None` when the
/// root is absent.
pub fn join_opt(base: Option<String>, segments: &[&str]) -> Option<String> {
    base.map(|b| join(&b, segments))
}
