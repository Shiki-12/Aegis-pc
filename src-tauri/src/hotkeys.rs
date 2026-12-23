//! Native lightweight Win32 global hotkeys (`RegisterHotKey` + dedicated message thread).
//! - `Ctrl+Shift+A`: Toggle show / hide main AegisPC window
//! - `Ctrl+Shift+P`: Toggle Floating Pill (Dynamic HUD)
//! - `Ctrl+Shift+B`: Instant Focus Boost (Safe RAM Trim + Windows notification)
//! Zero external plugin bloat; gracefully ignores conflicts if another app owns a shortcut.

use crate::monitor::processes::run_safe_ram_trim_impl;
use crate::pill_window::toggle_floating_pill;
use crate::window_shell::{ensure_main_window, MAIN_WINDOW_LABEL};
use std::sync::atomic::{AtomicU32, Ordering};
use tauri::{AppHandle, Manager};

pub const HOTKEY_TOGGLE_MAIN_ID: i32 = 1;
pub const HOTKEY_TOGGLE_PILL_ID: i32 = 2;
pub const HOTKEY_FOCUS_BOOST_ID: i32 = 3;

static HOTKEY_THREAD_ID: AtomicU32 = AtomicU32::new(0);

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
                            let handle = app.clone();
                            tauri::async_runtime::spawn(async move {
                                if let Some(win) = handle.get_webview_window(MAIN_WINDOW_LABEL) {
                                    let is_focused = win.is_focused().unwrap_or(false);
                                    if is_focused {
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
                        HOTKEY_FOCUS_BOOST_ID => {
                            trigger_focus_boost_with_notification(&app);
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

#[cfg(not(target_os = "windows"))]
pub fn start_global_hotkeys(_app: AppHandle) {}

#[cfg(not(target_os = "windows"))]
pub fn stop_global_hotkeys() {}
