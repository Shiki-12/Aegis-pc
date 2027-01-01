//! Fail-safe WebView2 memory hint for System Tray hide/show.
//! Uses ICoreWebView2_19::SetMemoryUsageTargetLevel when the installed runtime supports it.

use tauri::WebviewWindow;

pub fn set_main_webview_memory_target(window: &WebviewWindow, low: bool) {
    #[cfg(windows)]
    {
        let _ = window.with_webview(move |webview| {
            apply_windows_memory_target(&webview, low);
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (window, low);
    }
}

#[cfg(windows)]
fn apply_windows_memory_target(webview: &tauri::webview::PlatformWebview, low: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;

    unsafe {
        let controller = webview.controller();
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        let Ok(core19) = core.cast::<ICoreWebView2_19>() else {
            return;
        };
        let level = if low {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        let _ = core19.SetMemoryUsageTargetLevel(level);
    }
}
