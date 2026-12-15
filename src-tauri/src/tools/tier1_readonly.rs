//! Tier-1 Read-Only Diagnostic Tools placeholder (whitelisted, zero system mutation).

pub fn list_tier1_tools() -> Vec<&'static str> {
    vec![
        "get_system_metrics",
        "list_top_processes",
        "read_windows_event_log",
    ]
}
