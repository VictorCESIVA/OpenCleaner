//! Color math ported from `ColorMath.cs`.
//!
//! Everything here is pure: hex parsing/formatting, RGB <-> HSL conversion,
//! WCAG relative luminance/contrast and a small set of color manipulation
//! helpers used to derive the application palette.

use serde::{Deserialize, Serialize};

/// An 8-bit RGBA color. The C# original stores the same components as
/// `RgbaColor(byte R, byte G, byte B, byte A = 255)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn new_with_alpha(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const BLACK: Self = Self::new(0, 0, 0);
    pub const WHITE: Self = Self::new(255, 255, 255);

    /// Returns a copy with a different alpha channel.
    pub const fn with_alpha(self, a: u8) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a,
        }
    }
}

/// Hue (degrees), saturation and lightness, all normalized to `0..1` except
/// hue which is `0..360`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HslColor {
    pub h: f64,
    pub s: f64,
    pub l: f64,
}

impl HslColor {
    pub const fn new(h: f64, s: f64, l: f64) -> Self {
        Self { h, s, l }
    }
}

pub struct ColorMath;

impl ColorMath {
    /// Parses 3, 4, 6 or 8 hexadecimal digits (with an optional leading `#`).
    /// 8 digits are interpreted as ARGB, exactly like the C# implementation.
    pub fn try_parse(value: Option<&str>) -> Option<RgbaColor> {
        let trimmed = value?.trim();
        let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
        if !matches!(digits.len(), 3 | 4 | 6 | 8) {
            return None;
        }
        let bytes: Vec<u8> = digits
            .bytes()
            .map(|b| hex_digit(b).map(|v| v as u8))
            .collect::<Option<Vec<_>>>()?;

        Some(match digits.len() {
            3 => RgbaColor::new(bytes[0] * 17, bytes[1] * 17, bytes[2] * 17),
            4 => RgbaColor::new_with_alpha(
                bytes[0] * 17,
                bytes[1] * 17,
                bytes[2] * 17,
                bytes[3] * 17,
            ),
            6 => RgbaColor::new(byte_at(&bytes, 0), byte_at(&bytes, 2), byte_at(&bytes, 4)),
            // 8 digits: AARRGGBB
            _ => RgbaColor::new_with_alpha(
                byte_at(&bytes, 2),
                byte_at(&bytes, 4),
                byte_at(&bytes, 6),
                byte_at(&bytes, 0),
            ),
        })
    }

    /// Parses a hex color, panicking on malformed input. Used only with
    /// internally generated, known-valid color strings.
    pub fn parse(value: &str) -> RgbaColor {
        Self::try_parse(Some(value)).unwrap_or_else(|| panic!("'{value}' is not a valid hex color"))
    }

    /// Accepts only 3- or 6-digit hex and returns a canonical `#RRGGBB`.
    pub fn try_normalize_hex(value: Option<&str>) -> Option<String> {
        let trimmed = value?.trim();
        let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
        if !matches!(digits.len(), 3 | 6) {
            return None;
        }
        let color = Self::try_parse(Some(trimmed))?;
        Some(Self::format(color, false))
    }

    /// Formats a color as `#RRGGBB`, or `#AARRGGBB` when `include_alpha` is
    /// set (the alpha channel comes first, matching the C# original).
    pub fn format(color: RgbaColor, include_alpha: bool) -> String {
        if include_alpha {
            format!(
                "#{:02X}{:02X}{:02X}{:02X}",
                color.a, color.r, color.g, color.b
            )
        } else {
            format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
        }
    }

    pub fn to_hex(color: RgbaColor, include_alpha: bool) -> String {
        Self::format(color, include_alpha)
    }

    pub fn rgb_to_hsl(color: RgbaColor) -> HslColor {
        let r = color.r as f64 / 255.0;
        let g = color.g as f64 / 255.0;
        let b = color.b as f64 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let lightness = (max + min) / 2.0;
        let mut hue = 0.0;
        let mut saturation = 0.0;

        if delta > 0.0 {
            saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
            hue = if max == r {
                60.0 * (((g - b) / delta) % 6.0)
            } else if max == g {
                60.0 * ((b - r) / delta + 2.0)
            } else {
                60.0 * ((r - g) / delta + 4.0)
            };
            if hue < 0.0 {
                hue += 360.0;
            }
        }

        HslColor::new(hue, saturation, lightness)
    }

    pub fn hsl_to_rgb(hue: f64, saturation: f64, lightness: f64, alpha: u8) -> RgbaColor {
        let hue = ((hue % 360.0) + 360.0) % 360.0;
        let saturation = saturation.clamp(0.0, 1.0);
        let lightness = lightness.clamp(0.0, 1.0);

        let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
        let x = chroma * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
        let m = lightness - chroma / 2.0;

        let (r, g, b) = if hue < 60.0 {
            (chroma, x, 0.0)
        } else if hue < 120.0 {
            (x, chroma, 0.0)
        } else if hue < 180.0 {
            (0.0, chroma, x)
        } else if hue < 240.0 {
            (0.0, x, chroma)
        } else if hue < 300.0 {
            (x, 0.0, chroma)
        } else {
            (chroma, 0.0, x)
        };

        RgbaColor::new_with_alpha(to_byte(r + m), to_byte(g + m), to_byte(b + m), alpha)
    }

    pub fn relative_luminance(color: RgbaColor) -> f64 {
        0.2126 * linear_channel(color.r)
            + 0.7152 * linear_channel(color.g)
            + 0.0722 * linear_channel(color.b)
    }

    pub fn contrast_ratio(foreground: RgbaColor, background: RgbaColor) -> f64 {
        let first = Self::relative_luminance(foreground);
        let second = Self::relative_luminance(background);
        let lighter = first.max(second);
        let darker = first.min(second);
        (lighter + 0.05) / (darker + 0.05)
    }

    pub fn blend(first: RgbaColor, second: RgbaColor, first_weight: f64) -> RgbaColor {
        let first_weight = first_weight.clamp(0.0, 1.0);
        RgbaColor::new_with_alpha(
            blend_channel(first.r, second.r, first_weight),
            blend_channel(first.g, second.g, first_weight),
            blend_channel(first.b, second.b, first_weight),
            blend_channel(first.a, second.a, first_weight),
        )
    }

    pub fn blend_toward(color: RgbaColor, target: RgbaColor, amount: f64) -> RgbaColor {
        Self::blend(color, target, 1.0 - amount.clamp(0.0, 1.0))
    }

    pub fn with_lightness(color: RgbaColor, lightness: f64) -> RgbaColor {
        let hsl = Self::rgb_to_hsl(color);
        Self::hsl_to_rgb(hsl.h, hsl.s, lightness, color.a)
    }

    pub fn lighten(color: RgbaColor, amount: f64) -> RgbaColor {
        let lightness = Self::rgb_to_hsl(color).l + amount;
        Self::with_lightness(color, lightness)
    }

    pub fn darken(color: RgbaColor, amount: f64) -> RgbaColor {
        let lightness = Self::rgb_to_hsl(color).l - amount;
        Self::with_lightness(color, lightness)
    }

    pub fn readable_foreground(background: RgbaColor) -> RgbaColor {
        if Self::contrast_ratio(RgbaColor::BLACK, background)
            >= Self::contrast_ratio(RgbaColor::WHITE, background)
        {
            RgbaColor::BLACK
        } else {
            RgbaColor::WHITE
        }
    }

    /// Adjusts `foreground` (keeping its hue/saturation/alpha) until it
    /// reaches at least `target` contrast against `background`.
    pub fn ensure_contrast(foreground: RgbaColor, background: RgbaColor, target: f64) -> RgbaColor {
        let target = target.max(1.0);
        if Self::contrast_ratio(foreground, background) >= target {
            return foreground;
        }

        let hsl = Self::rgb_to_hsl(foreground);
        let endpoint =
            if Self::relative_luminance(foreground) >= Self::relative_luminance(background) {
                1.0
            } else {
                0.0
            };
        let candidate = Self::hsl_to_rgb(hsl.h, hsl.s, endpoint, foreground.a);

        if Self::contrast_ratio(candidate, background) < target {
            let alternate_endpoint = if endpoint == 1.0 { 0.0 } else { 1.0 };
            let alternate = Self::hsl_to_rgb(hsl.h, hsl.s, alternate_endpoint, foreground.a);
            return if Self::contrast_ratio(alternate, background)
                > Self::contrast_ratio(candidate, background)
            {
                alternate
            } else {
                candidate
            };
        }

        let mut low = hsl.l;
        let mut high = endpoint;
        for _ in 0..32 {
            let middle = (low + high) / 2.0;
            let probe = Self::hsl_to_rgb(hsl.h, hsl.s, middle, foreground.a);
            if Self::contrast_ratio(probe, background) >= target {
                high = middle;
            } else {
                low = middle;
            }
        }
        Self::hsl_to_rgb(hsl.h, hsl.s, high, foreground.a)
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn byte_at(bytes: &[u8], start: usize) -> u8 {
    bytes[start] * 16 + bytes[start + 1]
}

fn to_byte(value: f64) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round().clamp(0.0, 255.0) as u8
}

fn blend_channel(first: u8, second: u8, first_weight: f64) -> u8 {
    let value = first as f64 * first_weight + second as f64 * (1.0 - first_weight);
    value.round().clamp(0.0, 255.0) as u8
}

fn linear_channel(channel: u8) -> f64 {
    let value = channel as f64 / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_supported_hex_lengths() {
        assert_eq!(ColorMath::try_parse(Some("#fff")), Some(RgbaColor::WHITE));
        assert_eq!(ColorMath::try_parse(Some("000")), Some(RgbaColor::BLACK));
        assert_eq!(
            ColorMath::try_parse(Some("#123")),
            Some(RgbaColor::new(0x11, 0x22, 0x33))
        );
        assert_eq!(
            ColorMath::try_parse(Some("#1234")),
            Some(RgbaColor::new_with_alpha(0x11, 0x22, 0x33, 0x44))
        );
        assert_eq!(
            ColorMath::try_parse(Some("#112233")),
            Some(RgbaColor::new(0x11, 0x22, 0x33))
        );
        assert_eq!(
            ColorMath::try_parse(Some("#80112233")),
            Some(RgbaColor::new_with_alpha(0x11, 0x22, 0x33, 0x80))
        );
        assert_eq!(
            ColorMath::try_parse(Some("  #aBcDeF  ")),
            Some(RgbaColor::new(0xAB, 0xCD, 0xEF))
        );
        assert_eq!(ColorMath::try_parse(Some("#12")), None);
        assert_eq!(ColorMath::try_parse(Some("#12345")), None);
        assert_eq!(ColorMath::try_parse(Some("#GGHHII")), None);
        assert_eq!(ColorMath::try_parse(None), None);
    }

    #[test]
    fn normalizes_only_three_or_six_digit_hex() {
        assert_eq!(
            ColorMath::try_normalize_hex(Some("#abc")),
            Some("#AABBCC".to_owned())
        );
        assert_eq!(
            ColorMath::try_normalize_hex(Some("abcdef")),
            Some("#ABCDEF".to_owned())
        );
        assert_eq!(ColorMath::try_normalize_hex(Some("#1234")), None);
        assert_eq!(ColorMath::try_normalize_hex(Some("#80112233")), None);
        assert_eq!(ColorMath::try_normalize_hex(None), None);
    }

    #[test]
    fn formats_with_argb_alpha() {
        let color = RgbaColor::new_with_alpha(0x11, 0x22, 0x33, 0x80);
        assert_eq!(ColorMath::format(color, false), "#112233");
        assert_eq!(ColorMath::to_hex(color, true), "#80112233");
    }

    #[test]
    fn rgb_hsl_roundtrip() {
        assert_eq!(
            ColorMath::hsl_to_rgb(0.0, 1.0, 0.5, 255),
            RgbaColor::new(255, 0, 0)
        );
        let hsl = ColorMath::rgb_to_hsl(RgbaColor::new(255, 0, 0));
        assert!((hsl.h - 0.0).abs() < 1e-9);
        assert!((hsl.s - 1.0).abs() < 1e-9);
        assert!((hsl.l - 0.5).abs() < 1e-9);

        let gray = ColorMath::rgb_to_hsl(RgbaColor::new(128, 128, 128));
        assert!((gray.s).abs() < 1e-9);
        assert!((gray.l - 128.0 / 255.0).abs() < 1e-9);
    }

    #[test]
    fn luminance_contrast_and_readable_foreground() {
        assert!((ColorMath::relative_luminance(RgbaColor::BLACK)).abs() < 1e-12);
        assert!((ColorMath::relative_luminance(RgbaColor::WHITE) - 1.0).abs() < 1e-12);
        assert!(
            (ColorMath::contrast_ratio(RgbaColor::BLACK, RgbaColor::WHITE) - 21.0).abs() < 1e-9
        );
        assert_eq!(
            ColorMath::readable_foreground(RgbaColor::WHITE),
            RgbaColor::BLACK
        );
        assert_eq!(
            ColorMath::readable_foreground(RgbaColor::BLACK),
            RgbaColor::WHITE
        );
    }

    #[test]
    fn blend_and_lightness_helpers() {
        assert_eq!(
            ColorMath::blend(RgbaColor::BLACK, RgbaColor::WHITE, 0.5),
            RgbaColor::new(128, 128, 128)
        );
        assert_eq!(
            ColorMath::blend_toward(RgbaColor::BLACK, RgbaColor::WHITE, 0.0),
            RgbaColor::BLACK
        );
        assert_eq!(
            ColorMath::blend_toward(RgbaColor::BLACK, RgbaColor::WHITE, 1.0),
            RgbaColor::WHITE
        );
        let red = RgbaColor::new(255, 0, 0);
        assert_eq!(
            ColorMath::darken(red, 0.2),
            ColorMath::with_lightness(red, 0.3)
        );
        assert_eq!(
            ColorMath::lighten(red, 0.2),
            ColorMath::with_lightness(red, 0.7)
        );
    }

    #[test]
    fn ensure_contrast_reaches_target() {
        let background = RgbaColor::WHITE;
        let weak = RgbaColor::new(0x88, 0x88, 0x88);
        assert!(ColorMath::contrast_ratio(weak, background) < 4.5);

        let adjusted = ColorMath::ensure_contrast(weak, background, 4.5);
        assert!(ColorMath::contrast_ratio(adjusted, background) >= 4.5 - 1e-9);
        assert_eq!(adjusted.a, weak.a);

        let already = RgbaColor::BLACK;
        assert_eq!(
            ColorMath::ensure_contrast(already, background, 4.5),
            already
        );
    }
}
