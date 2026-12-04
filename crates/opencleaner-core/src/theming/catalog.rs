//! Port of `ThemeCatalog.cs`: the built-in accent presets and lookup helpers.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemePreset {
    pub id: String,
    pub display_name_key: String,
    pub dark_accent: String,
    pub light_accent: String,
}

impl ThemePreset {
    pub fn new(id: &str, display_name_key: &str, dark_accent: &str, light_accent: &str) -> Self {
        Self {
            id: id.to_owned(),
            display_name_key: display_name_key.to_owned(),
            dark_accent: dark_accent.to_owned(),
            light_accent: light_accent.to_owned(),
        }
    }
}

pub struct ThemeCatalog;

impl ThemeCatalog {
    pub const DEFAULT_ID: &'static str = "neutral";
    pub const CUSTOM_ID: &'static str = "custom";

    /// The seven built-in presets, in the original order.
    pub fn presets() -> &'static [ThemePreset] {
        static PRESETS: OnceLock<Vec<ThemePreset>> = OnceLock::new();
        PRESETS.get_or_init(|| {
            vec![
                ThemePreset::new("neutral", "Theme.Neutral", "#F4F4F4", "#171717"),
                ThemePreset::new("mint", "Theme.Mint", "#34D399", "#176649"),
                ThemePreset::new("azure", "Theme.Azure", "#8EC5FF", "#145B9C"),
                ThemePreset::new("violet", "Theme.Violet", "#C3B1FF", "#5B3FA6"),
                ThemePreset::new("teal", "Theme.Teal", "#7EDCD6", "#0C5F60"),
                ThemePreset::new("rose", "Theme.Rose", "#FFB0C8", "#9E2A52"),
                ThemePreset::new("graphite", "Theme.Graphite", "#B8C4D4", "#44556B"),
            ]
        })
    }

    /// Case-insensitive lookup; unknown (or empty) ids fall back to the first
    /// preset, matching `ThemeCatalog.Find`.
    pub fn find(id: Option<&str>) -> &'static ThemePreset {
        let presets = Self::presets();
        let Some(id) = id.map(str::trim).filter(|s| !s.is_empty()) else {
            return &presets[0];
        };
        presets
            .iter()
            .find(|preset| preset.id.eq_ignore_ascii_case(id))
            .unwrap_or(&presets[0])
    }

    /// True only for actual presets: `custom` is deliberately not a preset.
    pub fn is_known(id: Option<&str>) -> bool {
        let Some(id) = id.map(str::trim).filter(|s| !s.is_empty()) else {
            return false;
        };
        Self::presets()
            .iter()
            .any(|preset| preset.id.eq_ignore_ascii_case(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_seven_presets_in_order() {
        let presets = ThemeCatalog::presets();
        assert_eq!(presets.len(), 7);
        let ids: Vec<&str> = presets.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["neutral", "mint", "azure", "violet", "teal", "rose", "graphite"]
        );
    }

    #[test]
    fn find_is_case_insensitive_and_falls_back_to_neutral() {
        assert_eq!(ThemeCatalog::find(None).id, "neutral");
        assert_eq!(ThemeCatalog::find(Some("  ")).id, "neutral");
        assert_eq!(ThemeCatalog::find(Some("MINT")).id, "mint");
        assert_eq!(ThemeCatalog::find(Some(" graphite ")).id, "graphite");
        assert_eq!(ThemeCatalog::find(Some("does-not-exist")).id, "neutral");
    }

    #[test]
    fn known_ids_exclude_custom_and_unknown() {
        assert!(ThemeCatalog::is_known(Some("neutral")));
        assert!(ThemeCatalog::is_known(Some("Azure")));
        assert!(!ThemeCatalog::is_known(Some(ThemeCatalog::CUSTOM_ID)));
        assert!(!ThemeCatalog::is_known(Some("nope")));
        assert!(!ThemeCatalog::is_known(None));
    }

    #[test]
    fn presets_have_expected_accents() {
        let neutral = ThemeCatalog::find(Some(ThemeCatalog::DEFAULT_ID));
        assert_eq!(neutral.dark_accent, "#F4F4F4");
        assert_eq!(neutral.light_accent, "#171717");
        let mint = ThemeCatalog::find(Some("mint"));
        assert_eq!(mint.dark_accent, "#34D399");
        assert_eq!(mint.light_accent, "#176649");
    }
}
