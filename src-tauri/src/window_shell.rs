//! Native Windows Glassmorphism shell:
//! - Clears previous DWM effects before switching material (prevents DWM state locks)
//! - Detects Windows 11 (build >= 22000) vs Windows 10 for Mica / Soft Blur fallback
//! - Supports dynamic `opacity` (15..=95) and `glassTheme` (light | dark)
//! - Low-RAM destroy-on-close tray lifecycle

use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

pub const MAIN_WINDOW_LABEL: &str = "main";
pub const TRAY_ID: &str = "aegis-tray";
pub const MENU_STATUS_ID: &str = "tray-status-header";
pub const MENU_OPEN_ID: &str = "tray-open";
pub const MENU_BOOST_ID: &str = "tray-focus-boost";
pub const MENU_AUDIT_ID: &str = "tray-deep-audit";
pub const MENU_PILL_ID: &str = "tray-toggle-pill";
pub const MENU_REMOTE_ID: &str = "tray-remote";
pub const MENU_DETAILS_ID: &str = "tray-details";
pub const MENU_SETTINGS_ID: &str = "tray-settings";
pub const MENU_ADMIN_ID: &str = "tray-restart-admin";
pub const MENU_QUIT_ID: &str = "tray-quit";
pub const EVENT_DEEP_AUDIT: &str = "aegis://trigger-deep-audit";
pub const EVENT_APPEARANCE_CHANGED: &str = "aegis://appearance-changed";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowMaterial {
    Acrylic,
    Mica,
    Solid,
}

impl WindowMaterial {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "acrylic" => Ok(Self::Acrylic),
            "mica" => Ok(Self::Mica),
            "solid" => Ok(Self::Solid),
            other => Err(format!("Unsupported window material: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfaceContrast {
    Soft,
    Balanced,
    High,
}

impl SurfaceContrast {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "soft" => Ok(Self::Soft),
            "balanced" => Ok(Self::Balanced),
            "high" => Ok(Self::High),
            other => Err(format!("Unsupported surface contrast: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GlassTheme {
    Light,
    Dark,
}

impl GlassTheme {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "light" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            other => Err(format!("Unsupported glass theme: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceConfig {
    pub material: WindowMaterial,
    pub opacity: u8,
    pub contrast: SurfaceContrast,
    pub glass_theme: GlassTheme,
    pub supports_native_mica: bool,
    pub is_windows_11: bool,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        let win11 = is_windows_11();
        Self {
            material: WindowMaterial::Acrylic,
            opacity: 68,
            contrast: SurfaceContrast::Balanced,
            glass_theme: GlassTheme::Dark,
            supports_native_mica: win11,
            is_windows_11: win11,
        }
    }
}

impl AppearanceConfig {
    /// Maps `opacity` (`15..=95`) proportionally into DWM tint alpha (`25..=225`).
    pub fn mapped_dwm_alpha(&self) -> u8 {
        let clamped = self.opacity.clamp(15, 95);
        let t = f32::from(clamped - 15) / 80.0;
        (25.0 + t * 200.0).round() as u8
    }

    pub fn tint_rgb(&self) -> (u8, u8, u8) {
        match self.glass_theme {
            GlassTheme::Light => (245, 248, 255),
            GlassTheme::Dark => (14, 16, 22),
        }
    }
}

/// Reads Windows `CurrentBuildNumber` from registry (`>= 22000` indicates Windows 11).
#[cfg(target_os = "windows")]
pub fn is_windows_11() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
        REG_VALUE_TYPE,
    };

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }

        let mut value_type = REG_VALUE_TYPE::default();
        let mut buf = [0u16; 32];
        let mut byte_len = (buf.len() * 2) as u32;
        let query = RegQueryValueExW(
            hkey,
            w!("CurrentBuildNumber"),
            None,
            Some(&mut value_type),
            Some(buf.as_mut_ptr().cast()),
            Some(&mut byte_len),
        );
        let _ = RegCloseKey(hkey);

        if query.is_err() || value_type != REG_SZ {
            return false;
        }

        let char_len = (byte_len as usize / 2).min(buf.len());
        let text = String::from_utf16_lossy(&buf[..char_len]);
        let build = text.trim_end_matches('\0').trim().parse::<u32>().unwrap_or(0);
        build >= 22_000
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_windows_11() -> bool {
    false
}

pub struct WindowShellState {
    pub appearance: Mutex<AppearanceConfig>,
    pub is_quitting: AtomicBool,
    pub pending_deep_audit: AtomicBool,
    pub standard_fallback_active: AtomicBool,
    pub tray_status_item: Mutex<Option<MenuItem<tauri::Wry>>>,
    pub tray_pill_item: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
}

impl Default for WindowShellState {
    fn default() -> Self {
        Self {
            appearance: Mutex::new(AppearanceConfig::default()),
            is_quitting: AtomicBool::new(false),
            pending_deep_audit: AtomicBool::new(false),
            standard_fallback_active: AtomicBool::new(false),
            tray_status_item: Mutex::new(None),
            tray_pill_item: Mutex::new(None),
        }
    }
}

#[cfg(target_os = "windows")]
fn apply_native_rounded_corners(window: &WebviewWindow) {
    if !is_windows_11() {
        return;
    }
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWCP_ROUND, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWM_WINDOW_CORNER_PREFERENCE,
    };

    if let Ok(raw_hwnd) = window.hwnd() {
        let hwnd = HWND(raw_hwnd.0);
        let preference: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        // SAFETY: `hwnd` is a valid top-level window handle and `preference` is stack-allocated.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const preference).cast(),
                std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            )
        };
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_native_rounded_corners(_window: &WebviewWindow) {}

/// Clears every previous DWM backdrop before applying the new material, ensuring Windows 10
/// and Windows 11 never lock into a stale material state.
#[cfg(target_os = "windows")]
pub fn apply_native_appearance(
    window: &WebviewWindow,
    requested: &AppearanceConfig,
) -> AppearanceConfig {
    use window_vibrancy::{
        apply_acrylic, apply_blur, apply_mica, clear_acrylic, clear_blur, clear_mica,
    };

    // Prevent WebView2 from painting an opaque white `#FFFFFF` backing behind transparent CSS.
    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
    apply_native_rounded_corners(window);
    let _ = clear_acrylic(window);
    let _ = clear_mica(window);
    let _ = clear_blur(window);

    let win11 = is_windows_11();
    let mut normalized = requested.clone();
    normalized.opacity = requested.opacity.clamp(15, 95);
    normalized.supports_native_mica = win11;
    normalized.is_windows_11 = win11;

    let (r, g, b) = normalized.tint_rgb();
    let alpha = normalized.mapped_dwm_alpha();
    let is_dark = normalized.glass_theme == GlassTheme::Dark;

    match normalized.material {
        WindowMaterial::Acrylic => {
            if apply_acrylic(window, Some((r, g, b, alpha))).is_err() {
                // Graceful fallback to Win10 DWM blur if Acrylic fails
                let _ = apply_blur(window, Some((r, g, b, alpha)));
            }
        }
        WindowMaterial::Mica => {
            if win11 {
                if apply_mica(window, Some(is_dark)).is_err() {
                    let soft_alpha = alpha.saturating_sub(18).max(24);
                    let _ = apply_blur(window, Some((r, g, b, soft_alpha)));
                }
            } else {
                // Windows 10 does not support native Win11 Mica; use native DWM Gaussian Blur
                // with exact theme tint (`(14, 16, 22)` in Dark Smoked Glass).
                let soft_alpha = if is_dark {
                    alpha.max(115)
                } else {
                    alpha.saturating_sub(20).max(20)
                };
                let _ = apply_blur(window, Some((r, g, b, soft_alpha)));
            }
        }
        WindowMaterial::Solid => {
            // All DWM vibrancy effects already cleared above.
        }
    }

    normalized
}

#[cfg(not(target_os = "windows"))]
pub fn apply_native_appearance(
    _window: &WebviewWindow,
    requested: &AppearanceConfig,
) -> AppearanceConfig {
    AppearanceConfig {
        material: requested.material,
        opacity: requested.opacity.clamp(15, 95),
        contrast: requested.contrast,
        glass_theme: requested.glass_theme,
        supports_native_mica: false,
        is_windows_11: false,
    }
}

pub fn attach_close_to_tray_handler(window: &WebviewWindow) {
    let win_clone = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            let is_quitting = win_clone
                .app_handle()
                .try_state::<WindowShellState>()
                .map(|s| s.is_quitting.load(Ordering::SeqCst))
                .unwrap_or(false);

            if !is_quitting {
                api.prevent_close();
                let _ = win_clone.destroy();
            }
        }
    });
}

pub fn ensure_main_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let desired = app
        .try_state::<WindowShellState>()
        .and_then(|s| s.appearance.lock().ok().map(|c| c.clone()))
        .unwrap_or_default();

    if let Some(existing) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        let effective = apply_native_appearance(&existing, &desired);
        update_stored_appearance(app, effective);
        return Ok(existing);
    }

    let window = WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::App("index.html".into()))
        .title("AegisPC")
        .inner_size(1240.0, 820.0)
        .min_inner_size(820.0, 620.0)
        .center()
        .transparent(true)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .decorations(false)
        .shadow(false)
        .resizable(true)
        .visible(true)
        .build()?;

    attach_close_to_tray_handler(&window);
    let effective = apply_native_appearance(&window, &desired);
    update_stored_appearance(app, effective);
    let _ = window.set_focus();
    Ok(window)
}

pub fn update_stored_appearance(app: &AppHandle, config: AppearanceConfig) {
    if let Some(state) = app.try_state::<WindowShellState>() {
        if let Ok(mut guard) = state.appearance.lock() {
            *guard = config;
        }
    }
}

fn tray_admin_active() -> bool {
    cfg!(target_os = "windows") && crate::privilege::is_current_process_elevated()
}

pub fn update_tray_live_status(app: &AppHandle, cpu_pct: u8, ram_pct: u8) {
    let mode = if tray_admin_active() {
        "Admin"
    } else {
        "Standard"
    };
    let header_text = format!("AegisPC • {mode} (CPU {cpu_pct}% | RAM {ram_pct}%)");
    let tooltip_text = if crate::i18n::active_lang().is_id() {
        format!("AegisPC ({mode}) — CPU {cpu_pct}% • RAM {ram_pct}% • Klik untuk buka")
    } else {
        format!("AegisPC ({mode}) — CPU {cpu_pct}% • RAM {ram_pct}% • Click to open")
    };

    if let Some(state) = app.try_state::<WindowShellState>() {
        if let Ok(guard) = state.tray_status_item.lock() {
            if let Some(ref item) = *guard {
                let _ = item.set_text(header_text);
            }
        }
        if let Ok(guard) = state.tray_pill_item.lock() {
            if let Some(ref item) = *guard {
                let pill_open = app
                    .get_webview_window(crate::pill_window::PILL_WINDOW_LABEL)
                    .is_some();
                let _ = item.set_checked(pill_open);
            }
        }
    }

    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tooltip_text));
    }
}

fn build_tray_menu(
    app: &AppHandle,
) -> tauri::Result<(Menu<tauri::Wry>, MenuItem<tauri::Wry>, CheckMenuItem<tauri::Wry>, &'static str)> {
    use crate::i18n::tr;
    let is_admin = tray_admin_active();
    let mode_label = if is_admin { "Admin" } else { tr("Standard Mode", "Mode Standar") };
    let pill_open = app
        .get_webview_window(crate::pill_window::PILL_WINDOW_LABEL)
        .is_some();

    let status_item = MenuItem::with_id(
        app,
        MENU_STATUS_ID,
        format!("AegisPC • {mode_label}"),
        false,
        None::<&str>,
    )?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let open_item = MenuItem::with_id(
        app,
        MENU_OPEN_ID,
        tr("Open AegisPC", "Buka AegisPC"),
        true,
        Some("Ctrl+Shift+A"),
    )?;
    let boost_item = MenuItem::with_id(
        app,
        MENU_BOOST_ID,
        tr("Focus Boost — Free RAM", "Focus Boost — Bebaskan RAM"),
        true,
        Some("Ctrl+Shift+B"),
    )?;
    let supports_ram_trim = crate::platform::collect_platform_capabilities().ram_trim;
    let audit_item = MenuItem::with_id(
        app,
        MENU_AUDIT_ID,
        tr("Run Deep Audit", "Jalankan Audit Mendalam"),
        true,
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let pill_item = CheckMenuItem::with_id(
        app,
        MENU_PILL_ID,
        "Floating Pill (HUD)",
        true,
        pill_open,
        Some("Ctrl+Shift+P"),
    )?;
    let remote_item = MenuItem::with_id(app, MENU_REMOTE_ID, "Remote Monitor", true, None::<&str>)?;
    let details_item = MenuItem::with_id(app, MENU_DETAILS_ID, "System Details", true, None::<&str>)?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let settings_item = MenuItem::with_id(
        app,
        MENU_SETTINGS_ID,
        tr("Settings & Legal", "Pengaturan & Legal"),
        true,
        None::<&str>,
    )?;
    let admin_item = MenuItem::with_id(
        app,
        MENU_ADMIN_ID,
        tr("Restart as Administrator", "Jalankan Ulang sebagai Administrator"),
        true,
        None::<&str>,
    )?;
    let sep4 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(
        app,
        MENU_QUIT_ID,
        tr("Quit AegisPC", "Keluar dari AegisPC"),
        true,
        None::<&str>,
    )?;

    // Keep unsupported actions out of the native menu instead of allowing a silent failure.
    if !supports_ram_trim {
        let _ = boost_item.set_enabled(false);
        let _ = boost_item.set_text(tr("Focus Boost — Unavailable", "Focus Boost — Tidak Tersedia"));
    }

    // Windows-only UAC restart action; Linux uses the future helper flow and never restarts the GUI as root.
    let menu = if is_admin || !cfg!(target_os = "windows") {
        Menu::with_items(
            app,
            &[
                &status_item,
                &sep1,
                &open_item,
                &boost_item,
                &audit_item,
                &sep2,
                &pill_item,
                &remote_item,
                &details_item,
                &sep3,
                &settings_item,
                &sep4,
                &quit_item,
            ],
        )?
    } else {
        Menu::with_items(
            app,
            &[
                &status_item,
                &sep1,
                &open_item,
                &boost_item,
                &audit_item,
                &sep2,
                &pill_item,
                &remote_item,
                &details_item,
                &sep3,
                &settings_item,
                &admin_item,
                &sep4,
                &quit_item,
            ],
        )?
    };
    Ok((menu, status_item, pill_item, mode_label))
}

pub fn rebuild_tray_menu_labels(app: &AppHandle) {
    if let Ok((menu, status_item, pill_item, mode_label)) = build_tray_menu(app) {
        if let Some(state) = app.try_state::<WindowShellState>() {
            if let Ok(mut g) = state.tray_status_item.lock() {
                *g = Some(status_item);
            }
            if let Ok(mut g) = state.tray_pill_item.lock() {
                *g = Some(pill_item);
            }
        }
        if let Some(tray) = app.tray_by_id(TRAY_ID) {
            let _ = tray.set_menu(Some(menu));
            let tip = if crate::i18n::active_lang().is_id() {
                format!("AegisPC ({mode_label}) — Klik untuk buka")
            } else {
                format!("AegisPC ({mode_label}) — Click to open")
            };
            let _ = tray.set_tooltip(Some(tip));
        }
    }
}

pub fn init_system_tray(app: &AppHandle) -> tauri::Result<()> {
    let (menu, status_item, pill_item, mode_label) = build_tray_menu(app)?;

    if let Some(state) = app.try_state::<WindowShellState>() {
        if let Ok(mut g) = state.tray_status_item.lock() {
            *g = Some(status_item);
        }
        if let Ok(mut g) = state.tray_pill_item.lock() {
            *g = Some(pill_item);
        }
    }

    let initial_tooltip = if crate::i18n::active_lang().is_id() {
        format!("AegisPC ({mode_label}) — Klik untuk buka")
    } else {
        format!("AegisPC ({mode_label}) — Click to open")
    };

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip(initial_tooltip)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            MENU_OPEN_ID => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = ensure_main_window(&handle);
                });
            }
            MENU_BOOST_ID => {
                if crate::platform::collect_platform_capabilities().ram_trim {
                    crate::hotkeys::trigger_focus_boost_with_notification(app);
                }
            }
            MENU_PILL_ID => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Ok(open) = crate::pill_window::toggle_floating_pill(handle.clone(), None).await {
                        if let Some(state) = handle.try_state::<WindowShellState>() {
                            if let Ok(g) = state.tray_pill_item.lock() {
                                if let Some(ref item) = *g {
                                    let _ = item.set_checked(open);
                                }
                            }
                        }
                    }
                });
            }
            MENU_REMOTE_ID => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::pill_window::open_main_window_to_tab(handle, "remote".to_string(), None).await;
                });
            }
            MENU_DETAILS_ID => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::pill_window::open_main_window_to_tab(handle, "details".to_string(), None).await;
                });
            }
            MENU_SETTINGS_ID => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::pill_window::open_main_window_to_tab(handle, "settings".to_string(), None).await;
                });
            }
            MENU_ADMIN_ID => {
                if cfg!(target_os = "windows") && crate::privilege::launch_elevated_instance().is_ok() {
                    crate::hotkeys::stop_global_hotkeys();
                    crate::pill_window::destroy_floating_pill(app);
                    if let Some(remote) = app.try_state::<crate::remote::RemoteMonitorState>() {
                        remote.shutdown_cleanly();
                    }
                    if let Some(fleet) = app.try_state::<crate::fleet::FleetState>() {
                        fleet.shutdown_cleanly();
                    }
                    if let Some(state) = app.try_state::<WindowShellState>() {
                        state.is_quitting.store(true, Ordering::SeqCst);
                    }
                    app.exit(0);
                }
            }
            MENU_AUDIT_ID => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(state) = handle.try_state::<WindowShellState>() {
                        state.pending_deep_audit.store(true, Ordering::SeqCst);
                    }
                    let existed = handle.get_webview_window(MAIN_WINDOW_LABEL).is_some();
                    if ensure_main_window(&handle).is_ok() && existed {
                        let _ = handle.emit(EVENT_DEEP_AUDIT, ());
                    }
                });
            }
            MENU_QUIT_ID => {
                crate::hotkeys::stop_global_hotkeys();
                crate::pill_window::destroy_floating_pill(app);
                if let Some(remote) = app.try_state::<crate::remote::RemoteMonitorState>() {
                    remote.shutdown_cleanly();
                }
                if let Some(fleet) = app.try_state::<crate::fleet::FleetState>() {
                    fleet.shutdown_cleanly();
                }
                if let Some(state) = app.try_state::<WindowShellState>() {
                    state.is_quitting.store(true, Ordering::SeqCst);
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let handle = tray.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(win) = handle.get_webview_window(MAIN_WINDOW_LABEL) {
                        if win.is_focused().unwrap_or(false) {
                            let _ = win.destroy();
                            return;
                        }
                    }
                    let _ = ensure_main_window(&handle);
                });
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    match builder.build(app) {
        Ok(_) => {
            crate::platform::set_tray_ready(true);
            Ok(())
        }
        Err(err) => {
            crate::platform::set_tray_ready(false);
            // Missing AppIndicator/tray support must not abort the desktop session on Linux.
            if cfg!(target_os = "linux") {
                eprintln!("AegisPC tray unavailable; continuing without a tray icon: {err}");
                Ok(())
            } else {
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AppearanceConfig, GlassTheme, SurfaceContrast, WindowMaterial};

    #[test]
    fn parses_materials_contrast_and_glass_theme() {
        assert_eq!(WindowMaterial::parse("acrylic"), Ok(WindowMaterial::Acrylic));
        assert_eq!(WindowMaterial::parse(" MICA "), Ok(WindowMaterial::Mica));
        assert_eq!(WindowMaterial::parse("Solid"), Ok(WindowMaterial::Solid));
        assert!(WindowMaterial::parse("blur").is_err());

        assert_eq!(SurfaceContrast::parse("soft"), Ok(SurfaceContrast::Soft));
        assert_eq!(SurfaceContrast::parse("BALANCED"), Ok(SurfaceContrast::Balanced));
        assert_eq!(SurfaceContrast::parse("high"), Ok(SurfaceContrast::High));
        assert!(SurfaceContrast::parse("ultra").is_err());

        assert_eq!(GlassTheme::parse("light"), Ok(GlassTheme::Light));
        assert_eq!(GlassTheme::parse("DARK"), Ok(GlassTheme::Dark));
        assert!(GlassTheme::parse("sepia").is_err());
    }

    #[test]
    fn maps_opacity_15_to_95_proportionally_to_dwm_alpha() {
        let min_cfg = AppearanceConfig {
            opacity: 5,
            ..AppearanceConfig::default()
        };
        let mid_cfg = AppearanceConfig {
            opacity: 55,
            ..AppearanceConfig::default()
        };
        let max_cfg = AppearanceConfig {
            opacity: 99,
            ..AppearanceConfig::default()
        };
        assert_eq!(min_cfg.mapped_dwm_alpha(), 25);
        assert_eq!(mid_cfg.mapped_dwm_alpha(), 125);
        assert_eq!(max_cfg.mapped_dwm_alpha(), 225);
    }
}
