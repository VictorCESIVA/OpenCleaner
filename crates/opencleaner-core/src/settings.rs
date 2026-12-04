//! Local application preferences (theme, alert threshold, update behavior).
//! Port of `Settings/AppPreferences.cs` and `PreferencesStore`.
//!
//! The JSON keys use PascalCase so the files stay compatible with the
//! original C# application. No personal data is persisted here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;
use crate::theming::{ColorMath, ThemeCatalog};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct AppPreferences {
    pub dark_theme: bool,
    pub language: String,
    pub low_space_threshold_percent: i32,
    pub background_update_download: bool,
    pub accent: String,
    pub accent_hex: Option<String>,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            dark_theme: true,
            language: "fr".to_owned(),
            low_space_threshold_percent: Self::DEFAULT_LOW_SPACE_PERCENT,
            background_update_download: true,
            accent: ThemeCatalog::DEFAULT_ID.to_owned(),
            accent_hex: None,
        }
    }
}

impl AppPreferences {
    pub const MINIMUM_LOW_SPACE_PERCENT: i32 = 5;
    pub const MAXIMUM_LOW_SPACE_PERCENT: i32 = 25;
    pub const DEFAULT_LOW_SPACE_PERCENT: i32 = 10;

    /// Clamps the threshold, resolves the language and the accent. A valid
    /// custom hex forces the `custom` accent id; an unknown id falls back to
    /// `neutral`.
    pub fn normalize(&self) -> Self {
        let normalized_hex = ColorMath::try_normalize_hex(self.accent_hex.as_deref());
        let has_custom_hex = normalized_hex.is_some();

        let mut accent = self.accent.trim().to_lowercase();
        if has_custom_hex {
            accent = ThemeCatalog::CUSTOM_ID.to_owned();
        } else if !ThemeCatalog::is_known(Some(&accent)) {
            accent = ThemeCatalog::DEFAULT_ID.to_owned();
        }

        let language = if self.language.trim().eq_ignore_ascii_case("en") {
            "en"
        } else {
            "fr"
        };

        Self {
            language: language.to_owned(),
            low_space_threshold_percent: self.low_space_threshold_percent.clamp(
                Self::MINIMUM_LOW_SPACE_PERCENT,
                Self::MAXIMUM_LOW_SPACE_PERCENT,
            ),
            accent,
            accent_hex: normalized_hex,
            ..self.clone()
        }
    }
}

pub struct PreferencesStore;

impl PreferencesStore {
    pub fn default_path() -> PathBuf {
        paths::preferences_path()
    }

    /// Loads and normalizes preferences. Any I/O or JSON error silently falls
    /// back to the defaults, like the C# `PreferencesStore.Load`.
    pub fn load(path: Option<&Path>) -> AppPreferences {
        let file = path
            .map(Path::to_path_buf)
            .unwrap_or_else(Self::default_path);
        let Ok(text) = std::fs::read_to_string(&file) else {
            return AppPreferences::default().normalize();
        };
        match serde_json::from_str::<AppPreferences>(&text) {
            Ok(preferences) => preferences.normalize(),
            Err(_) => AppPreferences::default().normalize(),
        }
    }

    /// Normalizes, writes to a temporary file and renames it into place.
    /// Returns `false` instead of propagating any I/O error.
    pub fn save(preferences: &AppPreferences, path: Option<&Path>) -> bool {
        let file = path
            .map(Path::to_path_buf)
            .unwrap_or_else(Self::default_path);
        if let Some(parent) = file.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return false;
            }
        }

        let Ok(json) = serde_json::to_string(&preferences.normalize()) else {
            return false;
        };
        let mut temp_name = file.as_os_str().to_os_string();
        temp_name.push(".tmp");
        let temp = PathBuf::from(temp_name);
        if std::fs::write(&temp, json).is_err() {
            let _ = std::fs::remove_file(&temp);
            return false;
        }
        // `std::fs::rename` fails if the destination exists on Windows; the C#
        // original uses `File.Move(..., overwrite: true)`.
        let _ = std::fs::remove_file(&file);
        if std::fs::rename(&temp, &file).is_ok() {
            true
        } else {
            let _ = std::fs::remove_file(&temp);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("oc-{name}-{}-{nanos}.json", std::process::id()))
    }

    #[test]
    fn defaults_match_the_csharp_record() {
        let p = AppPreferences::default().normalize();
        assert!(p.dark_theme);
        assert_eq!(p.language, "fr");
        assert_eq!(p.low_space_threshold_percent, 10);
        assert!(p.background_update_download);
        assert_eq!(p.accent, "neutral");
        assert_eq!(p.accent_hex, None);
    }

    #[test]
    fn normalize_resolves_language_and_clamps_threshold() {
        let p = AppPreferences {
            language: " EN ".to_owned(),
            low_space_threshold_percent: 99,
            ..AppPreferences::default()
        }
        .normalize();
        assert_eq!(p.language, "en");
        assert_eq!(p.low_space_threshold_percent, 25);

        let p = AppPreferences {
            language: "de".to_owned(),
            low_space_threshold_percent: -5,
            ..AppPreferences::default()
        }
        .normalize();
        assert_eq!(p.language, "fr");
        assert_eq!(p.low_space_threshold_percent, 5);
    }

    #[test]
    fn normalize_resolves_accent_and_custom_hex() {
        let known = AppPreferences {
            accent: " MINT ".to_owned(),
            accent_hex: Some("not-hex".to_owned()),
            ..AppPreferences::default()
        }
        .normalize();
        assert_eq!(known.accent, "mint");
        assert_eq!(known.accent_hex, None);

        let custom = AppPreferences {
            accent: "mint".to_owned(),
            accent_hex: Some("#abc".to_owned()),
            ..AppPreferences::default()
        }
        .normalize();
        assert_eq!(custom.accent, "custom");
        assert_eq!(custom.accent_hex.as_deref(), Some("#AABBCC"));

        // 8-digit hex with alpha is not a valid custom accent.
        let invalid = AppPreferences {
            accent: "mint".to_owned(),
            accent_hex: Some("#80112233".to_owned()),
            ..AppPreferences::default()
        }
        .normalize();
        assert_eq!(invalid.accent, "mint");
        assert_eq!(invalid.accent_hex, None);
    }

    #[test]
    fn save_and_load_roundtrip_with_pascal_case_keys() {
        let path = temp_path("prefs");
        let prefs = AppPreferences {
            dark_theme: false,
            language: "EN".to_owned(),
            low_space_threshold_percent: 99,
            background_update_download: false,
            accent: "mint".to_owned(),
            accent_hex: None,
        };
        assert!(PreferencesStore::save(&prefs, Some(&path)));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"DarkTheme\""));
        assert!(text.contains("\"AccentHex\""));

        let loaded = PreferencesStore::load(Some(&path));
        assert_eq!(loaded.dark_theme, false);
        assert_eq!(loaded.language, "en");
        assert_eq!(loaded.low_space_threshold_percent, 25);
        assert!(!loaded.background_update_download);
        assert_eq!(loaded.accent, "mint");
        assert_eq!(loaded, prefs.normalize());
        assert!(!path.with_extension("json.tmp").exists());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn load_handles_missing_and_corrupt_files() {
        let path = temp_path("missing");
        assert_eq!(
            PreferencesStore::load(Some(&path)),
            AppPreferences::default()
        );

        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(
            PreferencesStore::load(Some(&path)),
            AppPreferences::default()
        );
        let _ = std::fs::remove_file(&path);
    }
}
