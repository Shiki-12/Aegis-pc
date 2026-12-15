//! Native daemon placeholder: telemetry loop (`sysinfo`) and Windows Event Log reader.

use serde::Serialize;
use sysinfo::System;
use windows::Win32::Foundation::HANDLE;

#[derive(Debug, Clone, Serialize)]
pub struct DaemonStatus {
    pub running: bool,
    pub sample_interval_secs: u64,
    pub telemetry_supported: bool,
    pub win32_handle_bytes: usize,
}

pub fn default_status() -> DaemonStatus {
    let _sys_size = std::mem::size_of::<System>();
    DaemonStatus {
        running: false,
        sample_interval_secs: 5,
        telemetry_supported: cfg!(target_os = "windows"),
        win32_handle_bytes: std::mem::size_of::<HANDLE>(),
    }
}
