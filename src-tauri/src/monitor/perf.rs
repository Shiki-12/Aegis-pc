//! Lightweight built-in Performance Diagnostic Logger (`PerfDiagnostics`).
//! Tracks collector execution timings (`lastMs`, `avgMs`, `samples`) and AegisPC's own
//! process tree memory usage (Rust core + child WebView2 processes).

use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use sysinfo::{ProcessesToUpdate, System};

const MAX_SAMPLES: usize = 20;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectorTiming {
    pub name: String,
    pub last_ms: f64,
    pub avg_ms: f64,
    pub samples: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfDiagnosticsSnapshot {
    pub aegis_rss_mb: f64,
    pub webview2_rss_mb: f64,
    pub total_rss_mb: f64,
    pub webview2_process_count: usize,
    pub icon_cache_entries: usize,
    pub collectors: Vec<CollectorTiming>,
}

struct TimingStore {
    series: HashMap<String, VecDeque<f64>>,
}

impl TimingStore {
    fn new() -> Self {
        Self {
            series: HashMap::new(),
        }
    }

    fn record(&mut self, name: &str, ms: f64) {
        let queue = self
            .series
            .entry(name.to_string())
            .or_insert_with(|| VecDeque::with_capacity(MAX_SAMPLES));
        if queue.len() >= MAX_SAMPLES {
            queue.pop_front();
        }
        queue.push_back((ms * 100.0).round() / 100.0);
    }

    fn snapshot(&self) -> Vec<CollectorTiming> {
        let mut list: Vec<CollectorTiming> = self
            .series
            .iter()
            .map(|(name, q)| {
                let last_ms = q.back().copied().unwrap_or(0.0);
                let avg_ms = if q.is_empty() {
                    0.0
                } else {
                    ((q.iter().sum::<f64>() / q.len() as f64) * 100.0).round() / 100.0
                };
                CollectorTiming {
                    name: name.clone(),
                    last_ms,
                    avg_ms,
                    samples: q.len(),
                }
            })
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }
}

fn global_store() -> &'static Mutex<TimingStore> {
    static STORE: OnceLock<Mutex<TimingStore>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(TimingStore::new()))
}

pub fn record_timing(name: &str, duration: std::time::Duration) {
    let ms = duration.as_secs_f64() * 1000.0;
    if let Ok(mut guard) = global_store().lock() {
        guard.record(name, ms);
    }
}

pub fn collect_perf_diagnostics() -> PerfDiagnosticsSnapshot {
    let collectors = global_store()
        .lock()
        .map(|g| g.snapshot())
        .unwrap_or_default();

    let self_pid = std::process::id();
    let mut aegis_rss_bytes: u64 = 0;
    let mut webview2_rss_bytes: u64 = 0;
    let mut webview2_count = 0usize;

    if let Ok(mut sys) = System::new() {
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            super::processes::process_refresh_kind(),
        );
        // Collect all PIDs belonging to AegisPC process tree (Rust host + child msedgewebview2.exe)
        let mut owned_pids = std::collections::HashSet::new();
        owned_pids.insert(self_pid);

        // Two-pass BFS-like propagation for child processes
        for _ in 0..3 {
            let mut added = false;
            for (pid, proc_info) in sys.processes() {
                let p = pid.as_u32();
                if owned_pids.contains(&p) {
                    continue;
                }
                if let Some(parent) = proc_info.parent() {
                    if owned_pids.contains(&parent.as_u32()) {
                        owned_pids.insert(p);
                        added = true;
                    }
                }
            }
            if !added {
                break;
            }
        }

        for (pid, proc_info) in sys.processes() {
            let p = pid.as_u32();
            if p == self_pid {
                aegis_rss_bytes = proc_info.memory();
            } else if owned_pids.contains(&p) {
                let name = proc_info.name().to_string_lossy().to_ascii_lowercase();
                if name.contains("webview") {
                    webview2_rss_bytes = webview2_rss_bytes.saturating_add(proc_info.memory());
                    webview2_count += 1;
                }
            }
        }
    }

    const MIB: f64 = 1_048_576.0;
    let aegis_rss_mb = ((aegis_rss_bytes as f64 / MIB) * 10.0).round() / 10.0;
    let webview2_rss_mb = ((webview2_rss_bytes as f64 / MIB) * 10.0).round() / 10.0;
    let total_rss_mb = (((aegis_rss_bytes + webview2_rss_bytes) as f64 / MIB) * 10.0).round() / 10.0;

    PerfDiagnosticsSnapshot {
        aegis_rss_mb,
        webview2_rss_mb,
        total_rss_mb,
        webview2_process_count: webview2_count,
        icon_cache_entries: super::app_icons::icon_cache_count(),
        collectors,
    }
}

#[cfg(test)]
mod tests {
    use super::TimingStore;

    #[test]
    fn records_and_averages_collector_timings() {
        let mut store = TimingStore::new();
        store.record("telemetry", 10.0);
        store.record("telemetry", 20.0);
        store.record("telemetry", 30.0);
        let snap = store.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].name, "telemetry");
        assert_eq!(snap[0].samples, 3);
        assert!((snap[0].last_ms - 30.0).abs() < 0.01);
        assert!((snap[0].avg_ms - 20.0).abs() < 0.01);
    }
}
