//! Native Windows application icon extraction -> base64 PNG data URL.
//!
//! Uses `shell32` (`SHGetFileInfoW` / `ExtractIconExW`) + `user32` / `gdi32`
//! (`GetIconInfo` / `GetDIBits`) and a compact stored-DEFLATE PNG encoder so
//! Uninstall, Startup, Updates and Disk Space → Applications display real
//! Windows app logos with zero extra crate dependencies.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use base64::Engine;

static ICON_CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();

fn cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Extracts and caches a `data:image/png;base64,...` icon for a resolved file
/// path (stripping optional `,index` suffixes).
pub fn extract_data_url_for_path(raw_path: &str) -> Option<String> {
    let trimmed = raw_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let key = trimmed.to_lowercase();
    if let Ok(guard) = cache().lock() {
        if let Some(cached) = guard.get(&key) {
            return cached.clone();
        }
    }

    let result = extract_uncached(trimmed);
    if let Ok(mut guard) = cache().lock() {
        if guard.len() > 1024 {
            guard.clear();
        }
        guard.insert(key, result.clone());
    }
    result
}

#[cfg(not(windows))]
fn extract_uncached(_raw_path: &str) -> Option<String> {
    None
}

#[cfg(windows)]
fn extract_uncached(raw_path: &str) -> Option<String> {
    let (file_path, icon_index) = split_icon_location(raw_path);
    if !std::path::Path::new(&file_path).exists() {
        return None;
    }
    let (width, height, rgba) = extract_rgba_from_windows(&file_path, icon_index)?;
    let png = encode_rgba_png(width, height, &rgba);
    let b64 = base64::engine::general_purpose::STANDARD.encode(png);
    Some(format!("data:image/png;base64,{b64}"))
}

fn split_icon_location(raw: &str) -> (String, i32) {
    let clean = raw.trim().trim_matches('"');
    if let Some(pos) = clean.rfind(',') {
        let suffix = clean[pos + 1..].trim();
        if let Ok(idx) = suffix.parse::<i32>() {
            return (clean[..pos].trim().trim_matches('"').to_owned(), idx);
        }
    }
    (clean.to_owned(), 0)
}

#[cfg(windows)]
fn extract_rgba_from_windows(file_path: &str, icon_index: i32) -> Option<(u32, u32, Vec<u8>)> {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};

    #[repr(C)]
    struct ShFileInfoW {
        h_icon: *mut c_void,
        i_icon: i32,
        dw_attributes: u32,
        sz_display_name: [u16; 260],
        sz_type_name: [u16; 80],
    }

    #[repr(C)]
    struct IconInfo {
        f_icon: i32,
        x_hotspot: u32,
        y_hotspot: u32,
        hbm_mask: *mut c_void,
        hbm_color: *mut c_void,
    }

    #[repr(C)]
    struct Bitmap {
        bm_type: i32,
        bm_width: i32,
        bm_height: i32,
        bm_width_bytes: i32,
        bm_planes: u16,
        bm_bits_pixel: u16,
        bm_bits: *mut c_void,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHGetFileInfoW(
            psz_path: *const u16,
            dw_file_attributes: u32,
            psfi: *mut ShFileInfoW,
            cb_file_info: u32,
            u_flags: u32,
        ) -> usize;
        fn ExtractIconExW(
            lpsz_file: *const u16,
            n_icon_index: i32,
            phicon_large: *mut *mut c_void,
            phicon_small: *mut *mut c_void,
            n_icons: u32,
        ) -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetIconInfo(h_icon: *mut c_void, piconinfo: *mut IconInfo) -> i32;
        fn DestroyIcon(h_icon: *mut c_void) -> i32;
        fn GetDC(h_wnd: *mut c_void) -> *mut c_void;
        fn ReleaseDC(h_wnd: *mut c_void, h_dc: *mut c_void) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn GetObjectW(h: *mut c_void, c: i32, pv: *mut c_void) -> i32;
        fn GetDIBits(
            hdc: *mut c_void,
            hbm: *mut c_void,
            start: u32,
            c_lines: u32,
            lpv_bits: *mut c_void,
            lpbmi: *mut BitmapInfoHeader,
            usage: u32,
        ) -> i32;
        fn DeleteObject(ho: *mut c_void) -> i32;
    }

    const SHGFI_ICON: u32 = 0x0000_0100;
    const SHGFI_LARGEICON: u32 = 0x0000_0000;
    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;

    let wide: Vec<u16> = file_path.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        let mut h_icon: *mut c_void = std::ptr::null_mut();
        if icon_index != 0 {
            let mut large: *mut c_void = std::ptr::null_mut();
            let extracted = ExtractIconExW(
                wide.as_ptr(),
                icon_index,
                &mut large,
                std::ptr::null_mut(),
                1,
            );
            if extracted > 0 && !large.is_null() {
                h_icon = large;
            }
        }
        if h_icon.is_null() {
            let mut sfi: ShFileInfoW = zeroed();
            let res = SHGetFileInfoW(
                wide.as_ptr(),
                0,
                &mut sfi,
                size_of::<ShFileInfoW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if res != 0 {
                h_icon = sfi.h_icon;
            }
        }
        if h_icon.is_null() {
            return None;
        }

        let mut info: IconInfo = zeroed();
        if GetIconInfo(h_icon, &mut info) == 0 {
            DestroyIcon(h_icon);
            return None;
        }

        let out = (|| -> Option<(u32, u32, Vec<u8>)> {
            let bmp_handle = if !info.hbm_color.is_null() {
                info.hbm_color
            } else {
                info.hbm_mask
            };
            if bmp_handle.is_null() {
                return None;
            }
            let mut bm: Bitmap = zeroed();
            if GetObjectW(
                bmp_handle,
                size_of::<Bitmap>() as i32,
                (&mut bm as *mut Bitmap).cast(),
            ) == 0
            {
                return None;
            }
            let w = bm.bm_width.clamp(1, 256) as u32;
            let raw_h = if !info.hbm_color.is_null() {
                bm.bm_height
            } else {
                bm.bm_height / 2
            };
            let h = raw_h.clamp(1, 256) as u32;

            let hdc = GetDC(std::ptr::null_mut());
            if hdc.is_null() {
                return None;
            }

            let mut bmi = BitmapInfoHeader {
                bi_size: size_of::<BitmapInfoHeader>() as u32,
                bi_width: w as i32,
                bi_height: -(h as i32), // top-down
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: BI_RGB,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            };

            let mut bgra = vec![0u8; (w * h * 4) as usize];
            let got = GetDIBits(
                hdc,
                bmp_handle,
                0,
                h,
                bgra.as_mut_ptr().cast(),
                &mut bmi,
                DIB_RGB_COLORS,
            );

            // If all alpha bytes are 0 (common for legacy 24-bit icons), derive
            // opacity from the monochrome AND mask.
            let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
            if !has_alpha && !info.hbm_mask.is_null() && !info.hbm_color.is_null() {
                let mut mask_bgra = vec![0u8; (w * h * 4) as usize];
                let mut mask_bmi = BitmapInfoHeader {
                    bi_size: size_of::<BitmapInfoHeader>() as u32,
                    bi_width: w as i32,
                    bi_height: -(h as i32),
                    bi_planes: 1,
                    bi_bit_count: 32,
                    bi_compression: BI_RGB,
                    bi_size_image: 0,
                    bi_x_pels_per_meter: 0,
                    bi_y_pels_per_meter: 0,
                    bi_clr_used: 0,
                    bi_clr_important: 0,
                };
                if GetDIBits(
                    hdc,
                    info.hbm_mask,
                    0,
                    h,
                    mask_bgra.as_mut_ptr().cast(),
                    &mut mask_bmi,
                    DIB_RGB_COLORS,
                ) != 0
                {
                    for (px, m) in bgra.chunks_exact_mut(4).zip(mask_bgra.chunks_exact(4)) {
                        px[3] = if m[0] == 0 { 255 } else { 0 };
                    }
                }
            }

            ReleaseDC(std::ptr::null_mut(), hdc);
            if got == 0 {
                return None;
            }

            // Convert BGRA -> RGBA in place.
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            Some((w, h, bgra))
        })();

        if !info.hbm_color.is_null() {
            DeleteObject(info.hbm_color);
        }
        if !info.hbm_mask.is_null() {
            DeleteObject(info.hbm_mask);
        }
        DestroyIcon(h_icon);
        out
    }
}

/// Encodes an RGBA pixel buffer into a valid PNG using stored (uncompressed)
/// DEFLATE blocks. Fast, zero dependencies, and crisp for 32x32/48x48 icons.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw.push(0); // Filter type 0 (None)
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    // Zlib stream: CMF=0x78, FLG=0x01 + stored DEFLATE blocks (max 65535 bytes each) + Adler-32.
    let mut zlib = Vec::with_capacity(raw.len() + 32);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    while offset < raw.len() {
        let end = (offset + 65535).min(raw.len());
        let is_last = end == raw.len();
        let len = (end - offset) as u16;
        zlib.push(if is_last { 0x01 } else { 0x00 });
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..end]);
        offset = end;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type: RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_png_signature_and_chunks() {
        let rgba = [
            255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let png = encode_rgba_png(2, 2, &rgba);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.windows(4).any(|w| w == b"IHDR"));
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert!(png.ends_with(b"IEND\xae\x42\x60\x82"));
    }

    #[test]
    fn split_icon_location_handles_index_and_quotes() {
        assert_eq!(
            split_icon_location(r#""C:\Program Files\App\app.exe",0"#),
            (r"C:\Program Files\App\app.exe".to_owned(), 0)
        );
        assert_eq!(
            split_icon_location(r"C:\Windows\System32\shell32.dll,-154"),
            (r"C:\Windows\System32\shell32.dll".to_owned(), -154)
        );
    }

    #[cfg(windows)]
    #[test]
    fn extracts_icon_from_windows_notepad_or_explorer() {
        let explorer = std::env::var("WINDIR")
            .map(|w| format!("{w}\\explorer.exe"))
            .unwrap_or_else(|_| r"C:\Windows\explorer.exe".to_owned());
        let data_url = extract_data_url_for_path(&explorer);
        assert!(data_url
            .as_deref()
            .is_some_and(|s| s.starts_with("data:image/png;base64,")));
    }
}
