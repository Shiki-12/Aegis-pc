//! Native Win32 / X11 global hotkeys on a dedicated thread.
//! - `Ctrl+Shift+A`: Toggle show / hide main AegisPC window
//! - `Ctrl+Shift+P`: Toggle Floating Pill (Dynamic HUD)
//! - `Ctrl+Shift+B`: Windows-only Focus Boost (Safe RAM Trim + notification)
//! Wayland does not expose global key grabs, so startup gracefully remains a no-op there.

use crate::monitor::processes::run_safe_ram_trim_impl;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::pill_window::toggle_floating_pill;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::window_shell::{ensure_main_window, MAIN_WINDOW_LABEL};
#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU32, Ordering};
#[cfg(any(target_os = "windows", target_os = "linux"))]
use tauri::Manager;
use tauri::AppHandle;

pub const HOTKEY_TOGGLE_MAIN_ID: i32 = 1;
pub const HOTKEY_TOGGLE_PILL_ID: i32 = 2;
pub const HOTKEY_FOCUS_BOOST_ID: i32 = 3;

static HOTKEY_THREAD_ID: AtomicU32 = AtomicU32::new(0);
#[cfg(target_os = "linux")]
static LINUX_HOTKEYS_STOP: AtomicBool = AtomicBool::new(false);

pub fn linux_x11_hotkeys_available() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    linux_x11_hotkeys_available_from_env(
        std::env::var("DISPLAY").ok().as_deref(),
        std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
    )
}

/// X11 global grabs need a display and a non-Wayland session. Headless and
/// Wayland sessions keep in-app shortcuts only.
pub fn linux_x11_hotkeys_available_from_env(
    display: Option<&str>,
    session_type: Option<&str>,
) -> bool {
    display.map(|value| !value.trim().is_empty()).unwrap_or(false)
        && session_type
            .map(|value| !value.eq_ignore_ascii_case("wayland"))
            .unwrap_or(true)
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn dispatch_global_hotkey(app: &AppHandle, id: i32) {
    match id {
        HOTKEY_TOGGLE_MAIN_ID => {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Some(win) = handle.get_webview_window(MAIN_WINDOW_LABEL) {
                    if win.is_focused().unwrap_or(false) {
                        let _ = win.destroy();
                    } else {
                        let _ = ensure_main_window(&handle);
                    }
                } else {
                    let _ = ensure_main_window(&handle);
                }
            });
        }
        HOTKEY_TOGGLE_PILL_ID => {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = toggle_floating_pill(handle, None).await;
            });
        }
        #[cfg(target_os = "windows")]
        HOTKEY_FOCUS_BOOST_ID => trigger_focus_boost_with_notification(app),
        _ => {}
    }
}

pub fn trigger_focus_boost_with_notification(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let res = tokio::task::spawn_blocking(run_safe_ram_trim_impl).await;
        if let Ok(Ok(trim)) = res {
            let body = if trim.freed_mb >= 10.0 {
                if crate::i18n::active_lang().is_id() {
                    format!(
                        "+{:.0} MB RAM dibebaskan ({} Process pengguna).",
                        trim.freed_mb, trim.trimmed_processes
                    )
                } else {
                    format!(
                        "+{:.0} MB RAM freed ({} user processes).",
                        trim.freed_mb, trim.trimmed_processes
                    )
                }
            } else if crate::i18n::active_lang().is_id() {
                format!(
                    "RAM sudah optimal ({} Process diperiksa).",
                    trim.trimmed_processes
                )
            } else {
                format!(
                    "RAM is already optimal ({} processes checked).",
                    trim.trimmed_processes
                )
            };
            use tauri_plugin_notification::NotificationExt;
            let _ = handle
                .notification()
                .builder()
                .title("AegisPC Focus Boost")
                .body(body)
                .show();
        }
    });
}

#[cfg(target_os = "windows")]
pub fn start_global_hotkeys(app: AppHandle) {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

    std::thread::Builder::new()
        .name("aegis-global-hotkeys".to_string())
        .spawn(move || unsafe {
            let tid = GetCurrentThreadId();
            HOTKEY_THREAD_ID.store(tid, Ordering::SeqCst);

            let mods = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
            let r_a = RegisterHotKey(None, HOTKEY_TOGGLE_MAIN_ID, mods, u32::from(b'A')).is_ok();
            let r_p = RegisterHotKey(None, HOTKEY_TOGGLE_PILL_ID, mods, u32::from(b'P')).is_ok();
            let r_b = RegisterHotKey(None, HOTKEY_FOCUS_BOOST_ID, mods, u32::from(b'B')).is_ok();

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_HOTKEY {
                    match msg.wParam.0 as i32 {
                        HOTKEY_TOGGLE_MAIN_ID => {
                            dispatch_global_hotkey(&app, HOTKEY_TOGGLE_MAIN_ID);
                        }
                        HOTKEY_TOGGLE_PILL_ID => {
                            dispatch_global_hotkey(&app, HOTKEY_TOGGLE_PILL_ID);
                        }
                        HOTKEY_FOCUS_BOOST_ID => {
                            dispatch_global_hotkey(&app, HOTKEY_FOCUS_BOOST_ID);
                        }
                        _ => {}
                    }
                }
            }

            if r_a {
                let _ = UnregisterHotKey(None, HOTKEY_TOGGLE_MAIN_ID);
            }
            if r_p {
                let _ = UnregisterHotKey(None, HOTKEY_TOGGLE_PILL_ID);
            }
            if r_b {
                let _ = UnregisterHotKey(None, HOTKEY_FOCUS_BOOST_ID);
            }
            HOTKEY_THREAD_ID.store(0, Ordering::SeqCst);
        })
        .ok();
}

#[cfg(target_os = "windows")]
pub fn stop_global_hotkeys() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};

    let tid = HOTKEY_THREAD_ID.swap(0, Ordering::SeqCst);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(target_os = "linux")]
pub fn start_global_hotkeys(app: AppHandle) {
    if !linux_x11_hotkeys_available() || LINUX_HOTKEYS_STOP.load(Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("aegis-x11-hotkeys".to_string())
        .spawn(move || unsafe {
            use x11_dl::xlib;
            let Ok(xlib) = xlib::Xlib::open() else { return };
            let display = (xlib.XOpenDisplay)(std::ptr::null());
            if display.is_null() { return; }
            let root = (xlib.XDefaultRootWindow)(display);
            let keys = [
                (x11_dl::keysym::XK_a, HOTKEY_TOGGLE_MAIN_ID),
                (x11_dl::keysym::XK_p, HOTKEY_TOGGLE_PILL_ID),
            ];
            let modifiers = xlib::ControlMask | xlib::ShiftMask;
            // NumLock and CapsLock variants keep the shortcuts usable regardless
            // of keyboard lock state. Focus Boost is never grabbed on Linux.
            let variants = [0, xlib::Mod2Mask, xlib::LockMask, xlib::Mod2Mask | xlib::LockMask];
            let mut grabbed = Vec::new();
            for (keysym, id) in keys {
                let keycode = (xlib.XKeysymToKeycode)(display, keysym as u64);
                if keycode == 0 { continue; }
                for extra in variants {
                    (xlib.XGrabKey)(display, i32::from(keycode), modifiers | extra, root, 0, xlib::GrabModeAsync, xlib::GrabModeAsync);
                }
                grabbed.push((keycode, id));
            }
            (xlib.XSync)(display, 0);
            while !LINUX_HOTKEYS_STOP.load(Ordering::SeqCst) {
                if (xlib.XPending)(display) == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    continue;
                }
                let mut event: xlib::XEvent = std::mem::zeroed();
                (xlib.XNextEvent)(display, &mut event);
                if event.type_ == xlib::KeyPress {
                    let key = event.key;
                    if let Some((_, id)) = grabbed.iter().find(|(code, _)| u32::from(*code) == key.keycode) {
                        dispatch_global_hotkey(&app, *id);
                    }
                }
            }
            for (keycode, _) in grabbed {
                for extra in variants {
                    (xlib.XUngrabKey)(display, i32::from(keycode), modifiers | extra, root);
                }
            }
            (xlib.XCloseDisplay)(display);
        })
        .ok();
}

#[cfg(target_os = "linux")]
pub fn stop_global_hotkeys() {
    LINUX_HOTKEYS_STOP.store(true, Ordering::SeqCst);
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn start_global_hotkeys(_app: AppHandle) {}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn stop_global_hotkeys() {}

#[cfg(test)]
mod tests {
    use super::linux_x11_hotkeys_available_from_env;

    #[test]
    fn disables_global_hotkeys_without_display_or_on_wayland() {
        assert!(!linux_x11_hotkeys_available_from_env(None, Some("x11")));
        assert!(!linux_x11_hotkeys_available_from_env(Some(""), Some("x11")));
        assert!(!linux_x11_hotkeys_available_from_env(Some(":0"), Some("wayland")));
        assert!(!linux_x11_hotkeys_available_from_env(Some(":0"), Some("Wayland")));
        assert!(linux_x11_hotkeys_available_from_env(Some(":0"), Some("x11")));
        assert!(linux_x11_hotkeys_available_from_env(Some(":1"), None));
    }
}
