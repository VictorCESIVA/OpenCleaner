//! Unit tests for the localization catalogue and the service global state.

use std::sync::Mutex;

use opencleaner_contracts::size;

use super::{current_language, keys, set_language, t, tr, Language, LocalizationService};
use crate::localization::strings;

/// Serializes the tests that mutate the process-wide language / size units.
static GLOBAL_STATE: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    GLOBAL_STATE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

#[test]
fn french_is_the_default_language() {
    let _guard = lock();
    assert_eq!(Language::default(), Language::French);
    assert_eq!(LocalizationService::DEFAULT_LANGUAGE, Language::French);
    set_language(Language::French);
    assert_eq!(current_language(), Language::French);
    assert_eq!(t("Settings.Save"), "Enregistrer");
    assert_eq!(t("Size.Kilobyte"), "Ko");
}

#[test]
fn switching_to_english_translates_strings() {
    let _guard = lock();
    set_language(Language::English);
    assert_eq!(current_language(), Language::English);
    assert_eq!(t("Settings.Save"), "Save");
    assert_eq!(t("Cleanup.Title"), "Back up before deleting?");
    assert_eq!(t("Size.Kilobyte"), "KB");
    set_language(Language::French);
}

#[test]
fn unknown_key_falls_back_to_key() {
    let _guard = lock();
    set_language(Language::English);
    assert_eq!(t("does.not.exist"), "does.not.exist");
    assert_eq!(tr("does.not.exist", &[("name", "x")]), "does.not.exist");
    set_language(Language::French);

    // French fallback: a primary catalogue missing a key that French does have.
    let empty = strings::catalog_from_pairs(Language::English, &[]);
    assert_eq!(strings::resolve_in(&empty, "Settings.Save"), "Enregistrer");
    assert_eq!(
        strings::resolve_in(&empty, "does.not.exist"),
        "does.not.exist"
    );
    assert_eq!(strings::resolve_in(&empty, ""), "");
}

#[test]
fn placeholder_substitution() {
    let rendered = strings::render(
        "Hello {name}, you have {count} files.",
        &[("name", "Alice"), ("count", "3")],
    );
    assert_eq!(rendered, "Hello Alice, you have 3 files.");

    // Numeric placeholders inherited from the C# catalogues.
    assert_eq!(
        strings::render("{0}/{1} done", &[("0", "1"), ("1", "2")]),
        "1/2 done"
    );
    // Unknown placeholders and unclosed braces are preserved verbatim.
    assert_eq!(strings::render("{missing}", &[("name", "x")]), "{missing}");
    assert_eq!(
        strings::render("start {oops", &[("name", "x")]),
        "start {oops"
    );

    let _guard = lock();
    set_language(Language::English);
    assert_eq!(
        tr("Main.ReportExported", &[("0", "report.json")]),
        "Report exported: report.json"
    );
    set_language(Language::French);
}

#[test]
fn catalogues_have_identical_key_sets() {
    let (missing_in_en, extra_in_en) = strings::key_diff(Language::French, Language::English);
    assert!(
        missing_in_en.is_empty() && extra_in_en.is_empty(),
        "catalogue key mismatch: missing in EN: {missing_in_en:?}; extra in EN: {extra_in_en:?}"
    );

    let fr_keys = strings::keys_for(Language::French);
    let en_keys = strings::keys_for(Language::English);
    assert_eq!(fr_keys.len(), 1080);
    assert_eq!(en_keys.len(), 1080);
    assert!(fr_keys.contains(&"Size.Byte"));
    assert!(fr_keys.contains(&"Smart.Review"));
}

#[test]
fn size_units_switch_with_language() {
    let _guard = lock();
    set_language(Language::French);
    assert_eq!(size::format(0), "0 o");
    assert_eq!(size::format(1024), "1 Ko");

    set_language(Language::English);
    assert_eq!(size::format(0), "0 B");
    assert_eq!(size::format(1024), "1 KB");

    set_language(Language::French);
}

#[test]
fn keys_helper_lists_current_catalogue() {
    let _guard = lock();
    set_language(Language::English);
    let all = keys();
    assert_eq!(all.len(), 1080);
    assert!(all.contains(&"Settings.Save"));
    assert!(all.contains(&"Cleanup.Title"));
    set_language(Language::French);
}
