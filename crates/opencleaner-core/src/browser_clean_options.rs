//! Options de nettoyage des navigateurs (Chrome, Edge, Brave).
//!
//! Port of the C# static `BrowserCleanOptions` bag. The original exposed
//! mutable static auto-properties; Rust has no writable statics, so the state
//! lives behind a `OnceLock<RwLock<..>>` and is reached through associated
//! functions (`BrowserCleanOptions::include_cache()`,
//! `BrowserCleanOptions::set_include_cache(true)`, …).

use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone, Copy)]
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

static OPTIONS: OnceLock<RwLock<Options>> = OnceLock::new();

fn store() -> &'static RwLock<Options> {
    OPTIONS.get_or_init(|| RwLock::new(Options::default()))
}

/// Global, thread-safe browser cleaning options, configured by the UI and read
/// by the browser cleaner plugins.
pub struct BrowserCleanOptions;

impl BrowserCleanOptions {
    pub fn include_cache() -> bool {
        store()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .include_cache
    }

    pub fn set_include_cache(value: bool) {
        store()
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .include_cache = value;
    }

    pub fn include_code_cache() -> bool {
        store()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .include_code_cache
    }

    pub fn set_include_code_cache(value: bool) {
        store()
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .include_code_cache = value;
    }

    pub fn include_gpu_cache() -> bool {
        store()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .include_gpu_cache
    }

    pub fn set_include_gpu_cache(value: bool) {
        store()
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .include_gpu_cache = value;
    }

    pub fn include_service_workers() -> bool {
        store()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .include_service_workers
    }

    pub fn set_include_service_workers(value: bool) {
        store()
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .include_service_workers = value;
    }

    pub fn include_cookies() -> bool {
        store()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .include_cookies
    }

    pub fn set_include_cookies(value: bool) {
        store()
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .include_cookies = value;
    }

    pub fn include_history() -> bool {
        store()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .include_history
    }

    pub fn set_include_history(value: bool) {
        store()
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .include_history = value;
    }

    pub fn include_favicons() -> bool {
        store()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .include_favicons
    }

    pub fn set_include_favicons(value: bool) {
        store()
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .include_favicons = value;
    }

    /// Restore every option to its original C# default. Mainly for tests.
    pub fn reset() {
        *store().write().unwrap_or_else(|e| e.into_inner()) = Options::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A single test keeps the global state deterministic when tests run in
    // parallel (the options bag is process-wide, just like the C# statics).
    #[test]
    fn defaults_setters_and_reset() {
        BrowserCleanOptions::reset();

        assert!(BrowserCleanOptions::include_cache());
        assert!(BrowserCleanOptions::include_code_cache());
        assert!(BrowserCleanOptions::include_gpu_cache());
        assert!(!BrowserCleanOptions::include_service_workers());
        assert!(!BrowserCleanOptions::include_cookies());
        assert!(!BrowserCleanOptions::include_history());
        assert!(!BrowserCleanOptions::include_favicons());

        BrowserCleanOptions::set_include_cache(false);
        BrowserCleanOptions::set_include_service_workers(true);
        BrowserCleanOptions::set_include_cookies(true);
        BrowserCleanOptions::set_include_history(true);
        BrowserCleanOptions::set_include_favicons(true);

        assert!(!BrowserCleanOptions::include_cache());
        assert!(BrowserCleanOptions::include_code_cache());
        assert!(BrowserCleanOptions::include_gpu_cache());
        assert!(BrowserCleanOptions::include_service_workers());
        assert!(BrowserCleanOptions::include_cookies());
        assert!(BrowserCleanOptions::include_history());
        assert!(BrowserCleanOptions::include_favicons());

        BrowserCleanOptions::reset();
        assert!(BrowserCleanOptions::include_cache());
        assert!(!BrowserCleanOptions::include_cookies());
    }
}
