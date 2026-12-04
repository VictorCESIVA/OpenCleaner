//! Port of `ThemePalette.cs`. Builds the complete named color set used by the
//! UI from a dark/light flag and an accent id (or a custom accent hex).

use serde::{Deserialize, Serialize};

use super::catalog::ThemeCatalog;
use super::color_math::{ColorMath, RgbaColor};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub accent: String,
    pub accent_hover: String,
    pub accent_foreground: String,
    pub accent_soft: String,
    pub bg_main: String,
    pub bg_sidebar: String,
    pub bg_card: String,
    pub bg_hover: String,
    pub bg_selected: String,
    pub hero_start: String,
    pub hero_end: String,
    pub hero_border: String,
    pub hero_text: String,
    pub hero_muted: String,
    pub text_primary: String,
    pub text_second: String,
    pub border: String,
    pub risk_safe: String,
    pub risk_recommended: String,
    pub risk_expert: String,
    pub size_huge: String,
    pub size_large: String,
    pub size_med: String,
    pub size_small: String,
    pub warn_color: String,
}

impl ThemePalette {
    pub const MINIMUM_CONTRAST: f64 = 4.5;

    pub fn build(dark: bool, accent_id: Option<&str>, accent_hex: Option<&str>) -> Self {
        let preset = ThemeCatalog::find(accent_id);
        let accent_source = ColorMath::try_normalize_hex(accent_hex).unwrap_or_else(|| {
            if dark {
                preset.dark_accent.clone()
            } else {
                preset.light_accent.clone()
            }
        });

        let bg_main_hex = if dark { "#090909" } else { "#F7F7F7" };
        let bg_sidebar_hex = if dark { "#050505" } else { "#EFEFEF" };
        let bg_card_hex = if dark { "#121212" } else { "#FFFFFF" };
        let bg_hover_hex = if dark { "#1C1C1C" } else { "#E6E6E6" };
        let text_primary_hex = if dark { "#F5F5F5" } else { "#111111" };
        let text_second_hex = if dark { "#8A8A8A" } else { "#5C5C5C" };
        let border_hex = if dark { "#2A2A2A" } else { "#D6D6D6" };

        let mut accent = ColorMath::parse(&accent_source);
        let bg_main = ColorMath::parse(bg_main_hex);
        let mut accent_hsl = ColorMath::rgb_to_hsl(accent);
        let neutral_accent = accent_hsl.s < 0.08;
        let selected_saturation = if neutral_accent {
            0.0
        } else {
            (accent_hsl.s * if dark { 0.50 } else { 0.45 }).clamp(
                if dark { 0.18 } else { 0.12 },
                if dark { 0.40 } else { 0.30 },
            )
        };
        let selected_lightness = if neutral_accent {
            if dark {
                0.16
            } else {
                0.92
            }
        } else {
            if dark {
                0.18
            } else {
                0.90
            }
        };
        let bg_selected =
            ColorMath::hsl_to_rgb(accent_hsl.h, selected_saturation, selected_lightness, 255);

        for _ in 0..8 {
            accent = ColorMath::ensure_contrast(accent, bg_main, Self::MINIMUM_CONTRAST);
            accent = ColorMath::ensure_contrast(accent, bg_selected, Self::MINIMUM_CONTRAST);
            if ColorMath::contrast_ratio(accent, bg_main) >= Self::MINIMUM_CONTRAST
                && ColorMath::contrast_ratio(accent, bg_selected) >= Self::MINIMUM_CONTRAST
            {
                break;
            }
        }

        accent_hsl = ColorMath::rgb_to_hsl(accent);
        let bg_card = ColorMath::parse(bg_card_hex);
        let border = ColorMath::parse(border_hex);

        let hover_saturation = accent_hsl.s * if dark { 0.90 } else { 0.95 };
        let hover_lightness = (accent_hsl.l + if dark { 0.08 } else { -0.06 }).clamp(0.12, 0.92);
        let accent_hover =
            ColorMath::hsl_to_rgb(accent_hsl.h, hover_saturation, hover_lightness, 255);
        let accent_soft = accent.with_alpha(if dark { 0x14 } else { 0x12 });
        let accent_foreground = ColorMath::ensure_contrast(
            ColorMath::readable_foreground(accent),
            accent,
            Self::MINIMUM_CONTRAST,
        );

        let hero_saturation = accent_hsl.s * if dark { 0.55 } else { 0.35 };
        let hero_start = ColorMath::hsl_to_rgb(
            accent_hsl.h,
            hero_saturation,
            if dark { 0.19 } else { 0.93 },
            255,
        );
        let hero_end = ColorMath::hsl_to_rgb(
            accent_hsl.h,
            hero_saturation,
            if dark { 0.13 } else { 0.96 },
            255,
        );
        let hero_border = if dark {
            ColorMath::blend(accent, border, 0.45)
        } else {
            ColorMath::blend(accent, bg_card, 0.55)
        };

        let text_primary = ColorMath::parse(text_primary_hex);
        let hero_near_black = ColorMath::parse("#0B1117");
        let mut hero_text = if ColorMath::contrast_ratio(text_primary, hero_start)
            >= ColorMath::contrast_ratio(hero_near_black, hero_start)
        {
            text_primary
        } else {
            hero_near_black
        };
        hero_text = ColorMath::ensure_contrast(hero_text, hero_start, Self::MINIMUM_CONTRAST);
        let hero_muted = ColorMath::ensure_contrast(
            ColorMath::blend_toward(hero_text, hero_start, 0.72),
            hero_start,
            Self::MINIMUM_CONTRAST,
        );

        let hex = |color: RgbaColor| ColorMath::format(color, false);

        Self {
            is_dark: dark,
            accent: hex(accent),
            accent_hover: hex(accent_hover),
            accent_foreground: hex(accent_foreground),
            accent_soft: ColorMath::format(accent_soft, true),
            bg_main: bg_main_hex.to_owned(),
            bg_sidebar: bg_sidebar_hex.to_owned(),
            bg_card: bg_card_hex.to_owned(),
            bg_hover: bg_hover_hex.to_owned(),
            bg_selected: hex(bg_selected),
            hero_start: hex(hero_start),
            hero_end: hex(hero_end),
            hero_border: hex(hero_border),
            hero_text: hex(hero_text),
            hero_muted: hex(hero_muted),
            text_primary: text_primary_hex.to_owned(),
            text_second: text_second_hex.to_owned(),
            border: border_hex.to_owned(),
            risk_safe: if dark { "#85E0B4" } else { "#176649" }.to_owned(),
            risk_recommended: if dark { "#F4C27A" } else { "#805211" }.to_owned(),
            risk_expert: if dark { "#F5A0A4" } else { "#B7263B" }.to_owned(),
            size_huge: if dark { "#F5A0A4" } else { "#B7263B" }.to_owned(),
            size_large: if dark { "#F4C27A" } else { "#805211" }.to_owned(),
            size_med: if dark { "#E7D88A" } else { "#746418" }.to_owned(),
            size_small: if dark { "#85E0B4" } else { "#176649" }.to_owned(),
            warn_color: if dark { "#F4C27A" } else { "#805211" }.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_colors(p: &ThemePalette) -> Vec<&str> {
        vec![
            &p.accent,
            &p.accent_hover,
            &p.accent_foreground,
            &p.accent_soft,
            &p.bg_main,
            &p.bg_sidebar,
            &p.bg_card,
            &p.bg_hover,
            &p.bg_selected,
            &p.hero_start,
            &p.hero_end,
            &p.hero_border,
            &p.hero_text,
            &p.hero_muted,
            &p.text_primary,
            &p.text_second,
            &p.border,
            &p.risk_safe,
            &p.risk_recommended,
            &p.risk_expert,
            &p.size_huge,
            &p.size_large,
            &p.size_med,
            &p.size_small,
            &p.warn_color,
        ]
    }

    #[test]
    fn build_dark_and_light_from_default_preset() {
        let light = ThemePalette::build(false, None, None);
        assert!(!light.is_dark);
        assert_eq!(light.accent, "#171717");
        assert_eq!(light.bg_main, "#F7F7F7");
        assert_eq!(light.risk_safe, "#176649");

        let dark = ThemePalette::build(true, Some("neutral"), None);
        assert!(dark.is_dark);
        assert_eq!(dark.accent, "#F4F4F4");
        assert_eq!(dark.bg_main, "#090909");
        assert_eq!(dark.risk_safe, "#85E0B4");
        assert_eq!(
            dark.accent_soft,
            ColorMath::format(ColorMath::parse(&dark.accent).with_alpha(0x14), true)
        );
    }

    #[test]
    fn custom_hex_overrides_preset_when_valid() {
        let palette = ThemePalette::build(false, Some("mint"), Some("#123456"));
        assert_eq!(palette.accent, "#123456");

        // An invalid custom hex falls back to the chosen preset.
        let fallback = ThemePalette::build(false, Some("mint"), Some("nope"));
        assert_eq!(fallback.accent, "#176649");
    }

    #[test]
    fn accent_meets_minimum_contrast_and_all_colors_are_hex() {
        for dark in [false, true] {
            for preset in ThemeCatalog::presets() {
                let palette = ThemePalette::build(dark, Some(&preset.id), None);
                for color in all_colors(&palette) {
                    assert!(
                        ColorMath::try_parse(Some(color)).is_some(),
                        "{color} is not a hex color"
                    );
                }
                let accent = ColorMath::parse(&palette.accent);
                let bg_main = ColorMath::parse(&palette.bg_main);
                let bg_selected = ColorMath::parse(&palette.bg_selected);
                assert!(
                    ColorMath::contrast_ratio(accent, bg_main)
                        >= ThemePalette::MINIMUM_CONTRAST - 1e-9
                );
                assert!(
                    ColorMath::contrast_ratio(accent, bg_selected)
                        >= ThemePalette::MINIMUM_CONTRAST - 1e-9
                );
                assert!(
                    ColorMath::contrast_ratio(
                        ColorMath::parse(&palette.hero_text),
                        ColorMath::parse(&palette.hero_start)
                    ) >= ThemePalette::MINIMUM_CONTRAST - 1e-9
                );
            }
        }
    }
}
