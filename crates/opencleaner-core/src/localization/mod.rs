//! Localization service for the Rust rewrite of OpenCleaner.
//!
//! Port of the C# `LocalizationService`: a process-wide current language, two
//! compile-time embedded catalogues (French is the source language, English is
//! a complete translation), French-then-key fallback and `{name}` placeholder
//! substitution. Switching the language also reconfigures the shared size
//! formatter so byte units switch between `o/Ko/Mo/Go/To` and `B/KB/MB/GB/TB`.
//!
//! Typical use:
//! ```no_run
//! use opencleaner_core::localization::{t, tr, set_language, Language};
//!
//! set_language(Language::English);
//! assert_eq!(t("Settings.Save"), "Save");
//! assert_eq!(tr("Main.ReportExported", &[("0", "report.json")]),
//!            "Report exported: report.json");
//! ```

pub mod strings;
#[cfg(test)]
mod tests;

use std::sync::{OnceLock, RwLock};

use opencleaner_contracts::size;

pub use opencleaner_contracts::Language;

static CURRENT_LANGUAGE: OnceLock<RwLock<Language>> = OnceLock::new();

fn state() -> &'static RwLock<Language> {
    CURRENT_LANGUAGE.get_or_init(|| {
        // The C# service applies French units while constructing its singleton.
        size::configure_language(Language::French);
        RwLock::new(Language::French)
    })
}

/// Service namespace mirroring the C# `LocalizationService` singleton.
///
/// All functions are static, so callers can use either
/// `LocalizationService::t(key)` or the free [`t`] helper.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalizationService;

impl LocalizationService {
    pub const SUPPORTED_LANGUAGES: [Language; 2] = [Language::French, Language::English];
    pub const DEFAULT_LANGUAGE: Language = Language::French;

    pub fn current_language() -> Language {
        current_language()
    }

    pub fn set_language(language: Language) {
        set_language(language);
    }

    pub fn t(key: &str) -> String {
        t(key)
    }

    pub fn tr(key: &str, args: &[(&str, &str)]) -> String {
        tr(key, args)
    }

    pub fn keys() -> Vec<&'static str> {
        keys()
    }

    /// Mirror of C# `NormalizeLanguage`: anything other than "en" is French.
    pub fn normalize(code: &str) -> Language {
        Language::from_code(code)
    }
}

/// The language currently used for lookups.
pub fn current_language() -> Language {
    *state().read().expect("localization language lock poisoned")
}

/// Set the current language and reconfigure size units to match.
pub fn set_language(language: Language) {
    {
        let mut guard = state()
            .write()
            .expect("localization language lock poisoned");
        *guard = language;
    }
    size::configure_language(language);
}

/// Translate `key` in the current language (French, then the key, on fallback).
pub fn t(key: &str) -> String {
    strings::resolve(current_language(), key)
}

/// Translate `key` and replace `{name}` placeholders from `args`.
pub fn tr(key: &str, args: &[(&str, &str)]) -> String {
    strings::render(&t(key), args)
}

/// List every key of the current language's catalogue.
pub fn keys() -> Vec<&'static str> {
    strings::keys_for(current_language())
}
