//! Browser clean options.
//!
//! NOTE: `opencleaner-core` may gain its own `browser_clean_options` module at
//! any moment (it is being written in parallel with this crate). To avoid a
//! hard compile-time dependency on that module, the plugins crate owns an
//! equivalent global with the exact same defaults as the C#
//! `OpenCleaner.Core.BrowserCleanOptions`. The UI/CLI can toggle these flags
//! before calling `analyze` on the browser plugin.

use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Options {
    include_cache: bool,
    include_code_cache: bool,
    include_gpu_cache: bool,
    include_service_workers: bool,
    include_cookies: bool,
    include_history: bool,
    include_favicons: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            include_cache: true,
            include_code_cache: true,
            include_gpu_cache: true,
            include_service_workers: false,
            include_cookies: false,
            include_history: false,
            include_favicons: false,
        }
    }
}

fn global() -> &'static RwLock<Options> {
    static OPTIONS: OnceLock<RwLock<Options>> = OnceLock::new();
    OPTIONS.get_or_init(|| RwLock::new(Options::default()))
}

fn read() -> Options {
    global()
        .read()
        .expect("browser options lock poisoned")
        .clone()
}

fn write(f: impl FnOnce(&mut Options)) {
    let mut guard = global().write().expect("browser options lock poisoned");
    f(&mut guard);
}

pub fn include_cache() -> bool {
    read().include_cache
}
pub fn set_include_cache(value: bool) {
    write(|o| o.include_cache = value);
}

pub fn include_code_cache() -> bool {
    read().include_code_cache
}
pub fn set_include_code_cache(value: bool) {
    write(|o| o.include_code_cache = value);
}

pub fn include_gpu_cache() -> bool {
    read().include_gpu_cache
}
pub fn set_include_gpu_cache(value: bool) {
    write(|o| o.include_gpu_cache = value);
}

pub fn include_service_workers() -> bool {
    read().include_service_workers
}
pub fn set_include_service_workers(value: bool) {
    write(|o| o.include_service_workers = value);
}

pub fn include_cookies() -> bool {
    read().include_cookies
}
pub fn set_include_cookies(value: bool) {
    write(|o| o.include_cookies = value);
}

pub fn include_history() -> bool {
    read().include_history
}
pub fn set_include_history(value: bool) {
    write(|o| o.include_history = value);
}

pub fn include_favicons() -> bool {
    read().include_favicons
}
pub fn set_include_favicons(value: bool) {
    write(|o| o.include_favicons = value);
}

/// Restores every flag to the shipped defaults. Handy for tests.
pub fn reset() {
    write(|o| *o = Options::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_csharp() {
        // Check the immutable default table rather than the shared global:
        // other tests in this module mutate the global concurrently.
        let d = Options::default();
        assert!(d.include_cache);
        assert!(d.include_code_cache);
        assert!(d.include_gpu_cache);
        assert!(!d.include_service_workers);
        assert!(!d.include_cookies);
        assert!(!d.include_history);
        assert!(!d.include_favicons);
    }

    #[test]
    fn setters_roundtrip() {
        reset();
        set_include_cookies(true);
        set_include_history(true);
        set_include_cache(false);
        assert!(include_cookies());
        assert!(include_history());
        assert!(!include_cache());
        reset();
    }
}
