//! Multi-window Floating Pill ("Dynamic Island" HUD) engine for Tauri v2.
//! - Uses the single Vite bundle (`index.html?window=pill`) for production `.exe` compatibility
//! - Transparent, frameless, always-on-top, skip-taskbar, non-resizable, zero OS shadow
//! - Explicit `Color(0, 0, 0, 0)` WebView2 background to prevent white corner artifacts
//! - ALL window-creating / resizing commands are `async fn` to avoid Tauri v2 Windows deadlocks
//! - Zero `MutexGuard` held across window API calls
//! - Physical -> Logical DPI conversion for accurate positioning on any monitor scale factor

use crate::window_shell::{ensure_main_window, MAIN_WINDOW_LABEL};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Position, Size, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

pub const PILL_WINDOW_LABEL: &str = "floating-pill";
pub const EVENT_PILL_BLUR: &str = "aegis://pill-blur";
pub const EVENT_PILL_CONFIG_CHANGED: &str = "aegis://pill-config-changed";
pub const EVENT_PILL_STATE_CHANGED: &str = "aegis://pill-state-changed";
pub const EVENT_NAVIGATE_TAB: &str = "aegis://navigate-tab";

pub const PILL_COLLAPSED_WIDTH: f64 = 286.0;
pub const PILL_COLLAPSED_HEIGHT: f64 = 42.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PillAnchor {
    TopCenter,
    TopRight,
    BottomRight,
    Free,
}

impl Default for PillAnchor {
    fn default() -> Self {
        Self::TopCenter
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PillConfig {
    pub enabled: bool,
    pub anchor: PillAnchor,
    pub slots: Vec<String>,
    pub auto_collapse: bool,
    #[serde(default = "default_true")]
    pub auto_hide_fullscreen: bool,
    pub last_x: Option<f64>,
    pub last_y: Option<f64>,
}

fn default_true() -> bool {
    true
}

impl Default for PillConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            anchor: PillAnchor::TopCenter,
            slots: vec!["clock".to_string(), "cpu".to_string(), "ram".to_string()],
            auto_collapse: true,
            auto_hide_fullscreen: true,
            last_x: None,
            last_y: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigateTabPayload {
    pub tab: String,
    pub sub_tab: Option<String>,
}

pub struct PillWindowState {
    pub config: Mutex<PillConfig>,
    pub last_collapsed_size: Mutex<(f64, f64)>,
    pub watcher_running: Arc<AtomicBool>,
}

impl Default for PillWindowState {
    fn default() -> Self {
        Self {
            config: Mutex::new(PillConfig::default()),
            last_collapsed_size: Mutex::new((PILL_COLLAPSED_WIDTH, PILL_COLLAPSED_HEIGHT)),
            watcher_running: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[cfg(target_os = "windows")]
fn is_other_app_fullscreen() -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
    };

    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN
                || state == QUNS_PRESENTATION_MODE
                || state == QUNS_BUSY
            {
                return true;
            }
        }

        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return false;
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return false;
        }

        let mut class_buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut class_buf);
        if len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
            if matches!(
                class_name.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return false;
            }
        }

        let mut win_rect = RECT::default();
        if GetWindowRect(hwnd, &mut win_rect).is_err() {
            return false;
        }

        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return false;
        }

        let mr = mi.rcMonitor;
        win_rect.left <= mr.left
            && win_rect.top <= mr.top
            && win_rect.right >= mr.right
            && win_rect.bottom >= mr.bottom
    }
}

#[cfg(target_os = "linux")]
fn is_other_app_fullscreen() -> bool {
    if !crate::hotkeys::linux_x11_hotkeys_available() {
        return false;
    }
    unsafe {
        use x11_dl::xlib;
        let Ok(xlib) = xlib::Xlib::open() else { return false };
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() { return false; }
        let result = (|| {
            let active_name = std::ffi::CString::new("_NET_ACTIVE_WINDOW").ok()?;
            let state_name = std::ffi::CString::new("_NET_WM_STATE").ok()?;
            let fullscreen_name = std::ffi::CString::new("_NET_WM_STATE_FULLSCREEN").ok()?;
            let root = (xlib.XDefaultRootWindow)(display);
            let active_atom = (xlib.XInternAtom)(display, active_name.as_ptr(), 1);
            let state_atom = (xlib.XInternAtom)(display, state_name.as_ptr(), 1);
            let fullscreen_atom = (xlib.XInternAtom)(display, fullscreen_name.as_ptr(), 1);
            let active = read_x11_window_property(&xlib, display, root, active_atom)?;
            let window = *active.first()?;
            if window == 0 { return Some(false); }
            let states = read_x11_window_property(&xlib, display, window, state_atom)?;
            Some(states.contains(&fullscreen_atom))
        })();
        (xlib.XCloseDisplay)(display);
        result.unwrap_or(false)
    }
}

#[cfg(target_os = "linux")]
unsafe fn read_x11_window_property(
    xlib: &x11_dl::xlib::Xlib,
    display: *mut x11_dl::xlib::Display,
    window: x11_dl::xlib::Window,
    property: x11_dl::xlib::Atom,
) -> Option<Vec<u64>> {
    if property == 0 { return None; }
    let mut actual_type = 0;
    let mut actual_format = 0;
    let mut item_count = 0;
    let mut bytes_after = 0;
    let mut data = std::ptr::null_mut();
    let status = (xlib.XGetWindowProperty)(
        display, window, property, 0, 1024, 0, x11_dl::xlib::AnyPropertyType as u64,
        &mut actual_type, &mut actual_format, &mut item_count, &mut bytes_after, &mut data,
    );
    if status != i32::from(x11_dl::xlib::Success) || data.is_null() { return None; }
    let result = if actual_format == 32 {
        // Xlib returns 32-bit property elements in native unsigned-long slots.
        std::slice::from_raw_parts(data.cast::<std::ffi::c_ulong>(), item_count as usize)
            .iter().map(|value| *value as u64).collect()
    } else {
        Vec::new()
    };
    (xlib.XFree)(data.cast());
    Some(result)
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn is_other_app_fullscreen() -> bool {
    false
}

fn spawn_fullscreen_autohide_watcher(app: &AppHandle) {
    let Some(state) = app.try_state::<PillWindowState>() else {
        return;
    };
    if state
        .watcher_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let flag = Arc::clone(&state.watcher_running);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut hidden_by_fullscreen = false;
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            let Some(window) = handle.get_webview_window(PILL_WINDOW_LABEL) else {
                break;
            };

            let auto_hide = handle
                .try_state::<PillWindowState>()
                .and_then(|s| s.config.lock().ok().map(|c| c.auto_hide_fullscreen))
                .unwrap_or(true);

            if !auto_hide {
                if hidden_by_fullscreen {
                    let _ = window.show();
                    hidden_by_fullscreen = false;
                }
                continue;
            }

            let is_fs = tokio::task::spawn_blocking(is_other_app_fullscreen)
                .await
                .unwrap_or(false);

            if is_fs && !hidden_by_fullscreen {
                let _ = window.hide();
                hidden_by_fullscreen = true;
            } else if !is_fs && hidden_by_fullscreen {
                let _ = window.show();
                hidden_by_fullscreen = false;
            }
        }
        flag.store(false, Ordering::SeqCst);
    });
}

/// Pure anchor coordinate calculator + monitor work-area clamping (in logical pixels).
pub fn compute_pill_position(
    anchor: PillAnchor,
    monitor_x: f64,
    monitor_y: f64,
    monitor_w: f64,
    monitor_h: f64,
    pill_w: f64,
    pill_h: f64,
    free_x: Option<f64>,
    free_y: Option<f64>,
) -> (f64, f64) {
    let raw_x = match anchor {
        PillAnchor::TopCenter => monitor_x + (monitor_w - pill_w) / 2.0,
        PillAnchor::TopRight | PillAnchor::BottomRight => monitor_x + monitor_w - pill_w - 16.0,
        PillAnchor::Free => free_x.unwrap_or(monitor_x + (monitor_w - pill_w) / 2.0),
    };

    let raw_y = match anchor {
        PillAnchor::TopCenter => monitor_y + 10.0,
        PillAnchor::TopRight => monitor_y + 16.0,
        PillAnchor::BottomRight => monitor_y + monitor_h - pill_h - 56.0,
        PillAnchor::Free => free_y.unwrap_or(monitor_y + 10.0),
    };

    let min_x = monitor_x + 4.0;
    let min_y = monitor_y + 4.0;
    let max_x = (monitor_x + monitor_w - pill_w - 4.0).max(min_x);
    let max_y = (monitor_y + monitor_h - pill_h - 4.0).max(min_y);

    (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

fn read_monitor_logical_bounds(
    window: Option<&WebviewWindow>,
    app: &AppHandle,
) -> (f64, f64, f64, f64) {
    let monitor = window
        .and_then(|w| w.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());

    if let Some(mon) = monitor {
        let scale = mon.scale_factor().max(1.0);
        let pos = mon.position();
        let size = mon.size();
        return (
            pos.x as f64 / scale,
            pos.y as f64 / scale,
            size.width as f64 / scale,
            size.height as f64 / scale,
        );
    }

    (0.0, 0.0, 1920.0, 1080.0)
}

fn attach_pill_events(window: &WebviewWindow) {
    let win_clone = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Focused(false) => {
            let auto_collapse = win_clone
                .app_handle()
                .try_state::<PillWindowState>()
                .and_then(|s| s.config.lock().ok().map(|c| c.auto_collapse))
                .unwrap_or(true);
            if auto_collapse {
                let _ = win_clone.emit(EVENT_PILL_BLUR, ());
            }
        }
        WindowEvent::Moved(pos) => {
            let scale = win_clone.scale_factor().unwrap_or(1.0).max(1.0);
            if let Some(state) = win_clone.app_handle().try_state::<PillWindowState>() {
                if let Ok(mut cfg) = state.config.lock() {
                    if cfg.anchor == PillAnchor::Free {
                        cfg.last_x = Some(pos.x as f64 / scale);
                        cfg.last_y = Some(pos.y as f64 / scale);
                    }
                }
            }
        }
        WindowEvent::CloseRequested { .. } => {
            if let Some(state) = win_clone.app_handle().try_state::<PillWindowState>() {
                if let Ok(mut cfg) = state.config.lock() {
                    cfg.enabled = false;
                }
            }
            let _ = win_clone
                .app_handle()
                .emit(EVENT_PILL_STATE_CHANGED, false);
        }
        _ => {}
    });
}

fn build_or_show_pill(app: &AppHandle) -> Result<WebviewWindow, String> {
    // Snapshot state and immediately release locks before any Tauri window call.
    let (config, init_w, init_h) = if let Some(state) = app.try_state::<PillWindowState>() {
        let cfg = state
            .config
            .lock()
            .map(|c| c.clone())
            .unwrap_or_default();
        let sz = state
            .last_collapsed_size
            .lock()
            .map(|s| *s)
            .unwrap_or((PILL_COLLAPSED_WIDTH, PILL_COLLAPSED_HEIGHT));
        (cfg, sz.0, sz.1)
    } else {
        (
            PillConfig::default(),
            PILL_COLLAPSED_WIDTH,
            PILL_COLLAPSED_HEIGHT,
        )
    };

    let (mon_x, mon_y, mon_w, mon_h) = read_monitor_logical_bounds(None, app);
    let (x, y) = compute_pill_position(
        config.anchor,
        mon_x,
        mon_y,
        mon_w,
        mon_h,
        init_w,
        init_h,
        config.last_x,
        config.last_y,
    );

    if let Some(existing) = app.get_webview_window(PILL_WINDOW_LABEL) {
        let _ = existing.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
        let _ = existing.set_size(Size::Logical(LogicalSize::new(init_w, init_h)));
        let _ = existing.set_position(Position::Logical(LogicalPosition::new(x, y)));
        let _ = existing.show();
        return Ok(existing);
    }

    let window = WebviewWindowBuilder::new(
        app,
        PILL_WINDOW_LABEL,
        WebviewUrl::App("index.html?window=pill".into()),
    )
    .title("AegisPC HUD")
    .inner_size(init_w, init_h)
    .position(x, y)
    .transparent(true)
    .background_color(tauri::window::Color(0, 0, 0, 0))
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .shadow(false)
    .visible(true)
    .focused(false)
    .build()
    .map_err(|e| format!("Failed to create Floating Pill window: {e}"))?;

    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
    let _ = window.show();
    attach_pill_events(&window);

    if let Some(state) = app.try_state::<PillWindowState>() {
        if let Ok(mut cfg) = state.config.lock() {
            cfg.enabled = true;
        }
    }
    let _ = app.emit(EVENT_PILL_STATE_CHANGED, true);
    spawn_fullscreen_autohide_watcher(app);

    Ok(window)
}

pub fn destroy_floating_pill(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(PILL_WINDOW_LABEL) {
        let _ = window.destroy();
    }
    if let Some(state) = app.try_state::<PillWindowState>() {
        if let Ok(mut cfg) = state.config.lock() {
            cfg.enabled = false;
        }
    }
    let _ = app.emit(EVENT_PILL_STATE_CHANGED, false);
}

#[tauri::command]
pub async fn toggle_floating_pill(
    app: AppHandle,
    enabled: Option<bool>,
) -> Result<bool, String> {
    let currently_open = app.get_webview_window(PILL_WINDOW_LABEL).is_some();
    let target = enabled.unwrap_or(!currently_open);

    if target {
        build_or_show_pill(&app)?;
        Ok(true)
    } else {
        destroy_floating_pill(&app);
        Ok(false)
    }
}

#[tauri::command]
pub fn get_pill_status(app: AppHandle) -> bool {
    app.get_webview_window(PILL_WINDOW_LABEL).is_some()
}

#[tauri::command]
pub fn get_pill_config(state: tauri::State<'_, PillWindowState>) -> PillConfig {
    state.config.lock().map(|c| c.clone()).unwrap_or_default()
}

#[tauri::command]
pub async fn update_pill_config(
    app: AppHandle,
    state: tauri::State<'_, PillWindowState>,
    config: PillConfig,
) -> Result<PillConfig, String> {
    let sanitized_slots: Vec<String> = if config.slots.is_empty() {
        vec!["clock".to_string(), "cpu".to_string(), "ram".to_string()]
    } else {
        config.slots.into_iter().take(4).collect()
    };

    let updated = PillConfig {
        slots: sanitized_slots,
        ..config
    };

    {
        if let Ok(mut guard) = state.config.lock() {
            *guard = updated.clone();
        }
    } // lock released before any window API call

    if let Some(window) = app.get_webview_window(PILL_WINDOW_LABEL) {
        if updated.anchor != PillAnchor::Free {
            let (mon_x, mon_y, mon_w, mon_h) = read_monitor_logical_bounds(Some(&window), &app);
            let scale = window.scale_factor().unwrap_or(1.0).max(1.0);
            let (cur_w, cur_h) = window
                .outer_size()
                .map(|s| (s.width as f64 / scale, s.height as f64 / scale))
                .unwrap_or((PILL_COLLAPSED_WIDTH, PILL_COLLAPSED_HEIGHT));
            let (x, y) = compute_pill_position(
                updated.anchor,
                mon_x,
                mon_y,
                mon_w,
                mon_h,
                cur_w,
                cur_h,
                updated.last_x,
                updated.last_y,
            );
            let _ = window.set_position(Position::Logical(LogicalPosition::new(x, y)));
        }
    }

    let _ = app.emit(EVENT_PILL_CONFIG_CHANGED, updated.clone());
    Ok(updated)
}

#[tauri::command]
pub async fn set_pill_expanded(
    app: AppHandle,
    state: tauri::State<'_, PillWindowState>,
    expanded: bool,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let Some(window) = app.get_webview_window(PILL_WINDOW_LABEL) else {
        return Ok(());
    };

    let target_w = width.clamp(160.0, 540.0);
    let target_h = height.clamp(34.0, 480.0);

    let cfg = {
        if !expanded {
            if let Ok(mut sz) = state.last_collapsed_size.lock() {
                *sz = (target_w, target_h);
            }
        }
        state
            .config
            .lock()
            .map(|c| c.clone())
            .unwrap_or_default()
    }; // locks released before any window call

    let (mon_x, mon_y, mon_w, mon_h) = read_monitor_logical_bounds(Some(&window), &app);

    let (free_x, free_y) = if cfg.anchor == PillAnchor::Free {
        let scale = window.scale_factor().unwrap_or(1.0).max(1.0);
        let cur_pos = window
            .outer_position()
            .map(|p| (p.x as f64 / scale, p.y as f64 / scale))
            .ok();
        let cur_size = window
            .outer_size()
            .map(|s| (s.width as f64 / scale, s.height as f64 / scale))
            .ok();
        if let (Some((px, py)), Some((cw, _ch))) = (cur_pos, cur_size) {
            let center_x = px + cw / 2.0;
            (Some(center_x - target_w / 2.0), Some(py))
        } else {
            (cfg.last_x, cfg.last_y)
        }
    } else {
        (cfg.last_x, cfg.last_y)
    };

    let (next_x, next_y) = compute_pill_position(
        cfg.anchor,
        mon_x,
        mon_y,
        mon_w,
        mon_h,
        target_w,
        target_h,
        free_x,
        free_y,
    );

    let _ = window.set_size(Size::Logical(LogicalSize::new(target_w, target_h)));
    let _ = window.set_position(Position::Logical(LogicalPosition::new(next_x, next_y)));

    if expanded {
        let _ = window.set_focus();
    }

    Ok(())
}

#[tauri::command]
pub async fn open_main_window_to_tab(
    app: AppHandle,
    tab: String,
    sub_tab: Option<String>,
) -> Result<(), String> {
    let existed = app.get_webview_window(MAIN_WINDOW_LABEL).is_some();
    ensure_main_window(&app).map_err(|e| format!("Failed to open main window: {e}"))?;

    let payload = NavigateTabPayload { tab, sub_tab };
    if existed {
        let _ = app.emit(EVENT_NAVIGATE_TAB, payload);
    } else {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(520)).await;
            let _ = handle.emit(EVENT_NAVIGATE_TAB, payload);
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{compute_pill_position, PillAnchor};

    #[test]
    fn computes_top_center_anchor_symmetrically() {
        let (x1, y1) = compute_pill_position(
            PillAnchor::TopCenter,
            0.0,
            0.0,
            1920.0,
            1080.0,
            280.0,
            40.0,
            None,
            None,
        );
        let (x2, y2) = compute_pill_position(
            PillAnchor::TopCenter,
            0.0,
            0.0,
            1920.0,
            1080.0,
            376.0,
            324.0,
            None,
            None,
        );
        assert!((x1 - 820.0).abs() < 0.01);
        assert!((x2 - 772.0).abs() < 0.01);
        assert!((y1 - 10.0).abs() < 0.01);
        assert!((y2 - 10.0).abs() < 0.01);
    }

    #[test]
    fn computes_top_right_and_bottom_right_anchors() {
        let (trx, try_) = compute_pill_position(
            PillAnchor::TopRight,
            0.0,
            0.0,
            1440.0,
            900.0,
            376.0,
            324.0,
            None,
            None,
        );
        assert!((trx - (1440.0 - 376.0 - 16.0)).abs() < 0.01);
        assert!((try_ - 16.0).abs() < 0.01);

        let (brx, bry) = compute_pill_position(
            PillAnchor::BottomRight,
            0.0,
            0.0,
            1440.0,
            900.0,
            376.0,
            324.0,
            None,
            None,
        );
        assert!((brx - (1440.0 - 376.0 - 16.0)).abs() < 0.01);
        assert!((bry - (900.0 - 324.0 - 56.0)).abs() < 0.01);
    }

    #[test]
    fn clamps_free_anchor_inside_monitor_bounds() {
        let (x, y) = compute_pill_position(
            PillAnchor::Free,
            0.0,
            0.0,
            1280.0,
            720.0,
            376.0,
            324.0,
            Some(1200.0),
            Some(-100.0),
        );
        assert!((x - (1280.0 - 376.0 - 4.0)).abs() < 0.01);
        assert!((y - 4.0).abs() < 0.01);
    }
}
