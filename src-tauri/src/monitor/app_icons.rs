//! Real Windows `.exe` icon extractor with global session cache.
//! - Uses Win32 `SHGetFileInfoW`, `GetIconInfo`, and `GetDIBits`
//! - Outputs transparent `data:image/png;base64,...` (max 32x32)
//! - Guarantees zero GDI handle leaks (`DeleteObject`, `DestroyIcon` on every path)
//! - Never panics on empty, inaccessible, or missing paths

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const MAX_ICON_DIM: usize = 32;

fn icon_cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn exe_path_registry() -> &'static Mutex<HashMap<String, String>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn register_app_exe_path(app_key: &str, exe_path: &str) {
    let key = app_key.trim().to_ascii_lowercase();
    let path = exe_path.trim().trim_matches('"');
    if key.is_empty() || path.is_empty() {
        return;
    }
    if let Ok(mut reg) = exe_path_registry().lock() {
        reg.entry(key).or_insert_with(|| path.to_string());
    }
}

pub fn icon_cache_count() -> usize {
    icon_cache().lock().map(|c| c.len()).unwrap_or(0)
}

/// Resolves cached real `.exe` icons for a batch of `iconKey` values (app keys or exe paths).
/// Extracted only once per session; missing/inaccessible keys are omitted cleanly.
pub fn get_app_icons_batch_impl(keys: &[String]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let registry_snapshot = exe_path_registry()
        .lock()
        .map(|r| r.clone())
        .unwrap_or_default();

    for raw_key in keys.iter().take(40) {
        let key = raw_key.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        let target_path = if key.contains('\\') || key.contains('/') || key.ends_with(".exe") {
            raw_key.trim()
        } else if let Some(registered) = registry_snapshot.get(&key) {
            registered.as_str()
        } else {
            continue;
        };
        if let Some(uri) = extract_exe_icon_data_url(target_path) {
            out.insert(raw_key.clone(), uri);
        }
    }
    out
}

fn normalize_cache_key(exe_path: &str) -> String {
    exe_path.trim().trim_matches('"').to_ascii_lowercase()
}

/// Extracts a transparent PNG data URI for a Windows `.exe` path, caching the result
/// (including `None` misses) for the lifetime of the process so repeated polls cost 0 CPU/IO.
pub fn extract_exe_icon_data_url(exe_path: &str) -> Option<String> {
    let key = normalize_cache_key(exe_path);
    if key.is_empty() {
        return None;
    }

    if let Ok(cache) = icon_cache().lock() {
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
    }

    let extracted = extract_exe_icon_uncached(exe_path.trim().trim_matches('"'));

    if let Ok(mut cache) = icon_cache().lock() {
        cache.insert(key, extracted.clone());
    }

    extracted
}

#[cfg(target_os = "windows")]
fn extract_exe_icon_uncached(exe_path: &str) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    if exe_path.is_empty() || !Path::new(exe_path).exists() {
        return None;
    }

    let mut wide_path: Vec<u16> = std::ffi::OsStr::new(exe_path).encode_wide().collect();
    wide_path.push(0);

    unsafe {
        let mut sfi = SHFILEINFOW::default();
        let ret = SHGetFileInfoW(
            PCWSTR(wide_path.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ret == 0 || sfi.hIcon.is_invalid() {
            return None;
        }
        let hicon = sfi.hIcon;

        let result = (|| -> Option<String> {
            let mut icon_info = ICONINFO::default();
            if GetIconInfo(hicon, &mut icon_info).is_err() {
                return None;
            }

            let hbm_color = icon_info.hbmColor;
            let hbm_mask = icon_info.hbmMask;

            let inner = (|| -> Option<String> {
                if hbm_color.is_invalid() {
                    return None;
                }

                let mut bm = BITMAP::default();
                if GetObjectW(
                    HGDIOBJ(hbm_color.0),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some((&raw mut bm).cast()),
                ) == 0
                {
                    return None;
                }

                let width = bm.bmWidth;
                let height = bm.bmHeight.abs();
                if width <= 0 || height <= 0 || width > 512 || height > 512 {
                    return None;
                }

                let hdc = CreateCompatibleDC(None);
                if hdc.is_invalid() {
                    return None;
                }

                let rgba_out = (|| -> Option<Vec<u8>> {
                    let mut bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: width,
                            biHeight: -height, // top-down bitmap
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };

                    let pixel_count = (width as usize).checked_mul(height as usize)?;
                    let byte_len = pixel_count.checked_mul(4)?;
                    let mut bgra = vec![0u8; byte_len];

                    let scan_lines = GetDIBits(
                        hdc,
                        hbm_color,
                        0,
                        height as u32,
                        Some(bgra.as_mut_ptr().cast()),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    );
                    if scan_lines == 0 {
                        return None;
                    }

                    // Convert BGRA -> RGBA and detect if the icon has real alpha channel data.
                    let mut has_nonzero_alpha = false;
                    for px in bgra.chunks_exact_mut(4) {
                        px.swap(0, 2); // B <-> R
                        if px[3] != 0 {
                            has_nonzero_alpha = true;
                        }
                    }

                    // Legacy icons sometimes store all-zero alpha; derive alpha from `hbmMask`.
                    if !has_nonzero_alpha && !hbm_mask.is_invalid() {
                        let mut mask_bgra = vec![0u8; byte_len];
                        let mut mask_bmi = bmi;
                        let mask_lines = GetDIBits(
                            hdc,
                            hbm_mask,
                            0,
                            height as u32,
                            Some(mask_bgra.as_mut_ptr().cast()),
                            &mut mask_bmi,
                            DIB_RGB_COLORS,
                        );
                        if mask_lines > 0 {
                            for (px, mask_px) in
                                bgra.chunks_exact_mut(4).zip(mask_bgra.chunks_exact(4))
                            {
                                // In Win32 AND mask: white (0xFF) = transparent, black (0x00) = opaque.
                                px[3] = if mask_px[0] > 127 { 0 } else { 255 };
                            }
                        } else {
                            for px in bgra.chunks_exact_mut(4) {
                                px[3] = 255;
                            }
                        }
                    }

                    Some(bgra)
                })();

                let _ = DeleteDC(hdc);

                let rgba = rgba_out?;
                let (out_w, out_h, out_rgba) = downscale_rgba_if_needed(
                    width as usize,
                    height as usize,
                    &rgba,
                    MAX_ICON_DIM,
                );
                encode_rgba_to_png_data_url(out_w, out_h, &out_rgba)
            })();

            if !hbm_color.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(hbm_color.0));
            }
            if !hbm_mask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
            }

            inner
        })();

        let _ = DestroyIcon(hicon);
        result
    }
}

#[cfg(target_os = "linux")]
fn extract_exe_icon_uncached(exe_path: &str) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use std::path::{Path, PathBuf};

    let exe = Path::new(exe_path);
    if !exe.is_file() {
        return None;
    }
    let exe_name = exe.file_name()?.to_string_lossy().into_owned();
    let exe_lower = exe_name.to_ascii_lowercase();

    // 1. Resolve matching .desktop entry to get the icon theme name.
    let mut icon_name: Option<String> = None;
    let mut app_dirs: Vec<PathBuf> = Vec::new();
    if let Some(data_home) = dirs::data_dir() {
        app_dirs.push(data_home.join("applications"));
    }
    let data_dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| {
        "/usr/local/share:/usr/share:/var/lib/flatpak/exports/share".to_string()
    });
    for base in data_dirs.split(':').filter(|s| !s.trim().is_empty()) {
        app_dirs.push(PathBuf::from(base).join("applications"));
    }
    for dir in &app_dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let mut exec_basename: Option<String> = None;
            let mut icon_value: Option<String> = None;
            let mut in_entry = false;
            for line in raw.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    in_entry = line == "[Desktop Entry]";
                    continue;
                }
                if !in_entry || line.starts_with('#') {
                    continue;
                }
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                match key.trim() {
                    "Exec" if exec_basename.is_none() => {
                        let val = value.trim();
                        let token = if let Some(rest) = val.strip_prefix('"') {
                            rest.split('"').next().unwrap_or("")
                        } else {
                            val.split_whitespace().next().unwrap_or("")
                        };
                        if !token.is_empty() {
                            exec_basename = Path::new(token)
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned());
                        }
                    }
                    "Icon" if icon_value.is_none() => {
                        let trimmed = value.trim();
                        if !trimmed.is_empty() {
                            icon_value = Some(trimmed.to_string());
                        }
                    }
                    _ => {}
                }
            }
            let matches = exec_basename
                .as_deref()
                .map(|b| b.eq_ignore_ascii_case(&exe_lower))
                .unwrap_or(false);
            if matches {
                if let Some(icon) = icon_value {
                    if icon.starts_with('/') {
                        if let Ok(bytes) = std::fs::read(&icon) {
                            let mime = if icon.ends_with(".svg") {
                                "image/svg+xml"
                            } else {
                                "image/png"
                            };
                            return Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
                        }
                    } else {
                        icon_name = Some(icon);
                        break;
                    }
                }
            }
        }
        if icon_name.is_some() {
            break;
        }
    }

    let candidates: Vec<String> = icon_name
        .into_iter()
        .chain(std::iter::once(exe_name.clone()))
        .collect();

    let mut icon_roots: Vec<PathBuf> = Vec::new();
    if let Some(data_home) = dirs::data_dir() {
        icon_roots.push(data_home.join("icons"));
    }
    for base in data_dirs.split(':').filter(|s| !s.trim().is_empty()) {
        icon_roots.push(PathBuf::from(base).join("icons"));
    }
    icon_roots.push(PathBuf::from("/usr/share/icons"));
    icon_roots.push(PathBuf::from("/usr/share/pixmaps"));

    match resolve_linux_icon_file(&candidates, &icon_roots) {
        Some((path, mime)) => std::fs::read(path)
            .ok()
            .map(|bytes| format!("data:{mime};base64,{}", STANDARD.encode(bytes))),
        None => None,
    }
}

#[cfg(target_os = "linux")]
fn resolve_linux_icon_file(
    names: &[String],
    roots: &[std::path::PathBuf],
) -> Option<(std::path::PathBuf, &'static str)> {
    let sizes = ["32x32", "48x48", "64x64", "scalable", "256x256", "512x512"];
    let themes = ["hicolor", "Adwaita", "breeze", "Papirus"];
    for raw_name in names {
        let name = raw_name.trim();
        if name.is_empty() {
            continue;
        }
        let base = name.trim_end_matches(".png").trim_end_matches(".svg");
        for root in roots {
            // Direct /usr/share/pixmaps/<name>.png
            for ext in ["png", "svg"] {
                let direct = root.join(format!("{base}.{ext}"));
                if direct.is_file() {
                    return Some((
                        direct,
                        if ext == "svg" { "image/svg+xml" } else { "image/png" },
                    ));
                }
            }
            for theme in themes {
                for size in sizes {
                    for ext in ["png", "svg"] {
                        let candidate = root
                            .join(theme)
                            .join(size)
                            .join("apps")
                            .join(format!("{base}.{ext}"));
                        if candidate.is_file() {
                            return Some((
                                candidate,
                                if ext == "svg" { "image/svg+xml" } else { "image/png" },
                            ));
                        }
                    }
                }
            }
        }
    }
    None
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn extract_exe_icon_uncached(_exe_path: &str) -> Option<String> {
    None
}

fn downscale_rgba_if_needed(
    src_w: usize,
    src_h: usize,
    src: &[u8],
    max_dim: usize,
) -> (u32, u32, Vec<u8>) {
    if src_w <= max_dim && src_h <= max_dim {
        return (src_w as u32, src_h as u32, src.to_vec());
    }

    let scale = (max_dim as f32 / src_w.max(src_h) as f32).min(1.0);
    let dst_w = ((src_w as f32 * scale).round() as usize).max(1);
    let dst_h = ((src_h as f32 * scale).round() as usize).max(1);
    let mut out = vec![0u8; dst_w * dst_h * 4];

    // Simple box-average downsampling for crisp small icons
    for y in 0..dst_h {
        let sy0 = (y * src_h) / dst_h;
        let sy1 = (((y + 1) * src_h) / dst_h).max(sy0 + 1).min(src_h);
        for x in 0..dst_w {
            let sx0 = (x * src_w) / dst_w;
            let sx1 = (((x + 1) * src_w) / dst_w).max(sx0 + 1).min(src_w);

            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            let mut a = 0u32;
            let mut count = 0u32;

            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let idx = (sy * src_w + sx) * 4;
                    let pa = src[idx + 3] as u32;
                    r += src[idx] as u32 * pa;
                    g += src[idx + 1] as u32 * pa;
                    b += src[idx + 2] as u32 * pa;
                    a += pa;
                    count += 1;
                }
            }

            let dst_idx = (y * dst_w + x) * 4;
            if a > 0 {
                out[dst_idx] = (r / a).min(255) as u8;
                out[dst_idx + 1] = (g / a).min(255) as u8;
                out[dst_idx + 2] = (b / a).min(255) as u8;
                out[dst_idx + 3] = (a / count.max(1)).min(255) as u8;
            }
        }
    }

    (dst_w as u32, dst_h as u32, out)
}

fn encode_rgba_to_png_data_url(width: u32, height: u32, rgba: &[u8]) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let mut png_bytes = Vec::with_capacity((width * height * 2) as usize);
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }

    Some(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(png_bytes)
    ))
}

#[cfg(test)]
mod tests {
    use super::{downscale_rgba_if_needed, encode_rgba_to_png_data_url, extract_exe_icon_data_url};

    #[test]
    fn returns_none_safely_for_empty_or_missing_paths() {
        assert_eq!(extract_exe_icon_data_url(""), None);
        assert_eq!(extract_exe_icon_data_url("   "), None);
        assert_eq!(
            extract_exe_icon_data_url("C:\\nonexistent\\definitely_missing_aegis_app.exe"),
            None
        );
        // Calling a second time hits cache cleanly without panicking
        assert_eq!(
            extract_exe_icon_data_url("c:\\nonexistent\\definitely_missing_aegis_app.exe"),
            None
        );
    }

    #[test]
    fn downscales_and_encodes_transparent_png_data_url() {
        let src_rgba = vec![255u8; 64 * 64 * 4];
        let (w, h, out) = downscale_rgba_if_needed(64, 64, &src_rgba, 32);
        assert_eq!((w, h), (32, 32));
        assert_eq!(out.len(), 32 * 32 * 4);
        let uri = encode_rgba_to_png_data_url(w, h, &out).expect("should encode PNG");
        assert!(uri.starts_with("data:image/png;base64,"));
    }
}
