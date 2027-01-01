//! Real-time Network adapter throughput (`sysinfo::Networks`), active TCP/UDP
//! connections (`GetExtendedTcpTable` / `GetExtendedUdpTable`), and 2-layer
//! Per-App Bandwidth Leaderboard:
//! - Layer 1 (Admin): Win32 TCP EStats (`SetPerTcpConnectionEStats` / `GetPerTcpConnectionEStats`)
//! - Layer 2 (Standard Non-Admin): `GetProcessIoCounters` (`OtherTransferCount`) delta +
//!   ESTABLISHED connection weighting normalized to total adapter throughput.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::time::Instant;
use sysinfo::{Networks, System};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TcpConnKey {
    pub local_addr: u32,
    pub local_port: u32,
    pub remote_addr: u32,
    pub remote_port: u32,
}

#[derive(Default)]
pub struct NetworkBandwidthTracker {
    prev_estats: HashMap<TcpConnKey, (u64, u64)>,
    estats_enabled: HashSet<TcpConnKey>,
    prev_io_other: HashMap<u32, u64>,
    session_app_bytes: HashMap<String, (u64, u64)>,
    pub last_app_bps: HashMap<String, u64>,
    #[cfg(target_os = "linux")]
    prev_socket_bytes: HashMap<String, (u64, u64)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAdapterInfo {
    pub name: String,
    pub ipv4_list: Vec<String>,
    pub mac_address: String,
    pub download_bps: u64,
    pub upload_bps: u64,
    pub total_received_bytes: u64,
    pub total_transmitted_bytes: u64,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkConnectionInfo {
    pub pid: u32,
    pub process_name: String,
    pub protocol: String,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: String,
    pub service_hint: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppNetworkUsage {
    pub app_key: String,
    pub friendly_name: String,
    pub process_name: String,
    pub process_count: usize,
    pub download_bps: u64,
    pub upload_bps: u64,
    pub total_bps: u64,
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub session_total_mb: f64,
    pub active_connections: usize,
    pub share_percent: f32,
    pub category_label: String,
    pub plain_status: String,
    pub icon_key: Option<String>,
    pub icon_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppNetworkLeaderboard {
    pub measurement_mode: String, // "EXACT_ESTATS" | "ESTIMATED_STANDARD"
    pub estats_tracked_connections: usize,
    pub total_download_bps: u64,
    pub total_upload_bps: u64,
    pub apps: Vec<AppNetworkUsage>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSnapshot {
    pub measurement_mode: String,
    pub estats_tracked_connections: usize,
    pub total_download_bps: u64,
    pub total_upload_bps: u64,
    pub total_received_bytes: u64,
    pub total_transmitted_bytes: u64,
    pub adapters: Vec<NetworkAdapterInfo>,
    pub connections: Vec<NetworkConnectionInfo>,
    pub app_usage: Vec<AppNetworkUsage>,
    pub established_count: usize,
    pub listening_count: usize,
}

#[derive(Clone)]
struct RawTcpRow {
    key: TcpConnKey,
    state: u32,
    owning_pid: u32,
}

pub fn collect_network(
    networks: &mut Networks,
    last_refresh: &mut Instant,
    sys: &System,
    tracker: &mut NetworkBandwidthTracker,
) -> NetworkSnapshot {
    let elapsed = last_refresh.elapsed().as_secs_f64().max(0.25);
    *last_refresh = Instant::now();
    networks.refresh(true);

    let mut adapters = Vec::new();
    let mut total_download_bps: u64 = 0;
    let mut total_upload_bps: u64 = 0;
    let mut total_received_bytes: u64 = 0;
    let mut total_transmitted_bytes: u64 = 0;

    for (iface_name, data) in networks.iter() {
        let iface_str = iface_name.to_string_lossy().into_owned();
        let dl_bps = (data.received() as f64 / elapsed).round() as u64;
        let ul_bps = (data.transmitted() as f64 / elapsed).round() as u64;
        let rx_total = data.total_received();
        let tx_total = data.total_transmitted();

        let ipv4_list: Vec<String> = data
            .ip_networks()
            .iter()
            .filter_map(|ip| match ip.addr {
                std::net::IpAddr::V4(v4) if !v4.is_loopback() => Some(v4.to_string()),
                _ => None,
            })
            .collect();

        let is_loopback = iface_str.to_ascii_lowercase().contains("loopback");
        if !is_loopback {
            total_download_bps = total_download_bps.saturating_add(dl_bps);
            total_upload_bps = total_upload_bps.saturating_add(ul_bps);
            total_received_bytes = total_received_bytes.saturating_add(rx_total);
            total_transmitted_bytes = total_transmitted_bytes.saturating_add(tx_total);
        }

        let is_active = !ipv4_list.is_empty() || dl_bps > 0 || ul_bps > 0;
        adapters.push(NetworkAdapterInfo {
            name: iface_str,
            ipv4_list,
            mac_address: data.mac_address().to_string(),
            download_bps: dl_bps,
            upload_bps: ul_bps,
            total_received_bytes: rx_total,
            total_transmitted_bytes: tx_total,
            is_active,
        });
    }

    adapters.sort_by(|a, b| {
        (b.is_active, b.download_bps + b.upload_bps, b.total_received_bytes)
            .cmp(&(a.is_active, a.download_bps + a.upload_bps, a.total_received_bytes))
    });

    let pid_names: HashMap<u32, String> = sys
        .processes()
        .iter()
        .filter(|(_, p)| super::processes::is_real_process(p))
        .map(|(pid, p)| (pid.as_u32(), super::processes::resolve_process_name(p)))
        .collect();
    let app_exe_paths: HashMap<String, String> = sys
        .processes()
        .iter()
        .filter(|(_, p)| super::processes::is_real_process(p))
        .filter_map(|(_, p)| {
            let key = normalize_app_key(&super::processes::resolve_process_name(p));
            let path = p.exe()?.to_string_lossy().into_owned();
            Some((key, path))
        })
        .collect();

    let (connections, tcp_rows) = read_active_connections_and_tcp(&pid_names);
    let established_count = connections
        .iter()
        .filter(|c| c.state == "ESTABLISHED")
        .count();
    let listening_count = connections.iter().filter(|c| c.state == "LISTEN").count();

    let mut udp_by_pid: HashMap<u32, usize> = HashMap::new();
    for conn in &connections {
        if conn.protocol == "UDP" && conn.pid > 4 {
            *udp_by_pid.entry(conn.pid).or_insert(0) += 1;
        }
    }

    let (measurement_mode, estats_tracked_connections, pid_dl_ul_bps) = compute_per_pid_bandwidth(
        &tcp_rows,
        &udp_by_pid,
        &pid_names,
        total_download_bps,
        total_upload_bps,
        elapsed,
        tracker,
    );

    let mut established_by_pid: HashMap<u32, usize> = HashMap::new();
    for conn in &connections {
        if conn.state == "ESTABLISHED" {
            *established_by_pid.entry(conn.pid).or_insert(0) += 1;
        }
    }

    let mut app_usage = aggregate_app_network_usage(
        &pid_names,
        &pid_dl_ul_bps,
        &established_by_pid,
        elapsed,
        total_download_bps.saturating_add(total_upload_bps),
        &mut tracker.session_app_bytes,
    );

    // Register real `.exe` paths for lazy batch icon fetching (keeps routine polling IPC tiny).
    for app in app_usage.iter_mut().take(20) {
        if let Some(exe_path) = app_exe_paths.get(&app.app_key) {
            super::app_icons::register_app_exe_path(&app.app_key, exe_path);
            app.icon_key = Some(app.app_key.clone());
        }
    }

    tracker.last_app_bps = app_usage
        .iter()
        .map(|a| (a.app_key.clone(), a.total_bps))
        .collect();

    NetworkSnapshot {
        measurement_mode,
        estats_tracked_connections,
        total_download_bps,
        total_upload_bps,
        total_received_bytes,
        total_transmitted_bytes,
        adapters,
        connections,
        app_usage,
        established_count,
        listening_count,
    }
}

pub fn count_connections_by_pid() -> HashMap<u32, usize> {
    let empty = HashMap::new();
    let mut counts = HashMap::new();
    let (conns, _) = read_active_connections_and_tcp(&empty);
    for conn in conns {
        *counts.entry(conn.pid).or_insert(0) += 1;
    }
    counts
}

fn compute_per_pid_bandwidth(
    tcp_rows: &[RawTcpRow],
    udp_by_pid: &HashMap<u32, usize>,
    pid_names: &HashMap<u32, String>,
    total_dl_bps: u64,
    total_ul_bps: u64,
    elapsed: f64,
    tracker: &mut NetworkBandwidthTracker,
) -> (String, usize, HashMap<u32, (u64, u64)>) {
    // Layer 1: Exact Win32 TCP EStats (works when running as Administrator)
    if let Some(mut exact_map) = try_read_tcp_estats(tcp_rows, elapsed, tracker) {
        let tracked = tracker.estats_enabled.len();

        // Supplement QUIC / HTTP3 / Discord / Game UDP traffic using residual adapter throughput
        let tcp_dl_sum: u64 = exact_map.values().map(|v| v.0).sum();
        let tcp_ul_sum: u64 = exact_map.values().map(|v| v.1).sum();
        let residual_dl = total_dl_bps.saturating_sub(tcp_dl_sum);
        let residual_ul = total_ul_bps.saturating_sub(tcp_ul_sum);

        if (residual_dl > 2_000 || residual_ul > 2_000) && !udp_by_pid.is_empty() {
            let mut udp_weights: HashMap<u32, f64> = HashMap::new();
            for (&pid, &udp_count) in udp_by_pid {
                if pid <= 4 || !pid_names.contains_key(&pid) {
                    continue;
                }
                let io_delta = read_process_other_io_delta(pid, &mut tracker.prev_io_other);
                if io_delta > 0 {
                    udp_weights.insert(pid, io_delta as f64 + udp_count as f64 * 64.0);
                }
            }
            let total_w: f64 = udp_weights.values().sum();
            if total_w > 0.0 {
                for (pid, w) in udp_weights {
                    let ratio = w / total_w;
                    let entry = exact_map.entry(pid).or_insert((0, 0));
                    entry.0 = entry.0.saturating_add((residual_dl as f64 * ratio).round() as u64);
                    entry.1 = entry.1.saturating_add((residual_ul as f64 * ratio).round() as u64);
                }
            }
        }

        return ("EXACT_ESTATS".to_string(), tracked, exact_map);
    }

    // Layer 2: Non-Admin fallback using `GetProcessIoCounters` (`OtherTransferCount`) delta +
    // ESTABLISHED TCP / active UDP weighting normalized to total adapter throughput.
    let mut pid_conn_counts: HashMap<u32, usize> = HashMap::new();
    for row in tcp_rows {
        if row.state == 5 {
            *pid_conn_counts.entry(row.owning_pid).or_insert(0) += 1;
        }
    }
    for (&pid, &udp_c) in udp_by_pid {
        *pid_conn_counts.entry(pid).or_insert(0) += udp_c.min(2);
    }

    let mut weights: HashMap<u32, f64> = HashMap::new();
    let mut current_io_seen = HashSet::new();
    for (&pid, &est_count) in &pid_conn_counts {
        if pid <= 4 || !pid_names.contains_key(&pid) {
            continue;
        }
        current_io_seen.insert(pid);
        let io_delta = read_process_other_io_delta(pid, &mut tracker.prev_io_other);
        let weight = if io_delta > 0 {
            io_delta as f64 + (est_count as f64 * 128.0)
        } else {
            est_count as f64 * 64.0
        };
        if weight > 0.0 {
            weights.insert(pid, weight);
        }
    }
    tracker
        .prev_io_other
        .retain(|pid, _| current_io_seen.contains(pid));

    let total_weight: f64 = weights.values().sum();
    let mut result = HashMap::new();
    if total_weight > 0.0 {
        for (pid, w) in weights {
            let ratio = w / total_weight;
            let dl = (total_dl_bps as f64 * ratio).round() as u64;
            let ul = (total_ul_bps as f64 * ratio).round() as u64;
            result.insert(pid, (dl, ul));
        }
    }

    ("ESTIMATED_STANDARD".to_string(), 0, result)
}

#[cfg(target_os = "windows")]
fn try_read_tcp_estats(
    tcp_rows: &[RawTcpRow],
    elapsed: f64,
    tracker: &mut NetworkBandwidthTracker,
) -> Option<HashMap<u32, (u64, u64)>> {
    use crate::privilege::is_current_process_elevated;
    use windows::Win32::NetworkManagement::IpHelper::{
        GetPerTcpConnectionEStats, SetPerTcpConnectionEStats, TcpConnectionEstatsData,
        MIB_TCPROW_LH, MIB_TCPROW_LH_0, TCP_ESTATS_DATA_ROD_v0, TCP_ESTATS_DATA_RW_v0,
    };

    if !is_current_process_elevated() {
        return None;
    }

    let mut active_keys = HashSet::new();
    let mut pid_bps: HashMap<u32, (u64, u64)> = HashMap::new();
    let mut any_success = false;

    for row in tcp_rows {
        if row.state != 5 || row.owning_pid <= 4 {
            continue;
        }
        active_keys.insert(row.key.clone());

        let mib_row = MIB_TCPROW_LH {
            Anonymous: MIB_TCPROW_LH_0 { dwState: row.state },
            dwLocalAddr: row.key.local_addr,
            dwLocalPort: row.key.local_port,
            dwRemoteAddr: row.key.remote_addr,
            dwRemotePort: row.key.remote_port,
        };

        if !tracker.estats_enabled.contains(&row.key) {
            let rw = TCP_ESTATS_DATA_RW_v0 {
                EnableCollection: true.into(),
            };
            let rw_bytes = unsafe {
                std::slice::from_raw_parts(
                    (&raw const rw).cast::<u8>(),
                    std::mem::size_of::<TCP_ESTATS_DATA_RW_v0>(),
                )
            };
            let status = unsafe {
                SetPerTcpConnectionEStats(
                    &mib_row,
                    TcpConnectionEstatsData,
                    rw_bytes,
                    0,
                    0,
                )
            };
            if status == 0 {
                tracker.estats_enabled.insert(row.key.clone());
            } else {
                continue;
            }
        }

        let mut rod = TCP_ESTATS_DATA_ROD_v0::default();
        let rod_bytes = unsafe {
            std::slice::from_raw_parts_mut(
                (&raw mut rod).cast::<u8>(),
                std::mem::size_of::<TCP_ESTATS_DATA_ROD_v0>(),
            )
        };
        let status = unsafe {
            GetPerTcpConnectionEStats(
                &mib_row,
                TcpConnectionEstatsData,
                None,
                0,
                None,
                0,
                Some(rod_bytes),
                0,
            )
        };

        if status == 0 {
            any_success = true;
            let (prev_in, prev_out) = tracker
                .prev_estats
                .insert(row.key.clone(), (rod.DataBytesIn, rod.DataBytesOut))
                .unwrap_or((rod.DataBytesIn, rod.DataBytesOut));
            let delta_in = rod.DataBytesIn.saturating_sub(prev_in);
            let delta_out = rod.DataBytesOut.saturating_sub(prev_out);
            let dl_bps = (delta_in as f64 / elapsed).round() as u64;
            let ul_bps = (delta_out as f64 / elapsed).round() as u64;

            let entry = pid_bps.entry(row.owning_pid).or_insert((0, 0));
            entry.0 = entry.0.saturating_add(dl_bps);
            entry.1 = entry.1.saturating_add(ul_bps);
        }
    }

    tracker.estats_enabled.retain(|k| active_keys.contains(k));
    tracker.prev_estats.retain(|k, _| active_keys.contains(k));

    if any_success {
        Some(pid_bps)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn try_read_tcp_estats(
    _tcp_rows: &[RawTcpRow],
    elapsed: f64,
    tracker: &mut NetworkBandwidthTracker,
) -> Option<HashMap<u32, (u64, u64)>> {
    // Linux exposes TCP byte counters directly through `ss -e -i`; unlike the
    // Windows EStats path, no administrator rights or per-socket setup is needed.
    let output = super::hidden_command("ss")
        .args(["-H", "-tunaipep"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let sockets = parse_linux_ss_output(&text);
    if sockets.is_empty() {
        return None;
    }

    let mut active_keys = HashSet::new();
    let mut pid_bps: HashMap<u32, (u64, u64)> = HashMap::new();
    let mut saw_counter = false;

    for socket in sockets {
        let (Some(sent), Some(received)) = (socket.bytes_sent, socket.bytes_received) else {
            continue;
        };
        saw_counter = true;
        let key = format!(
            "{}:{}>{}:{}",
            socket.local_addr, socket.local_port, socket.remote_addr, socket.remote_port
        );
        active_keys.insert(key.clone());
        let (prev_sent, prev_received) = tracker
            .prev_socket_bytes
            .insert(key, (sent, received))
            .unwrap_or((sent, received));
        // A zero delta is the normal first observation, not a fabricated rate.
        let upload = (sent.saturating_sub(prev_sent) as f64 / elapsed).round() as u64;
        let download = (received.saturating_sub(prev_received) as f64 / elapsed).round() as u64;
        if socket.owning_pid > 4 {
            let entry = pid_bps.entry(socket.owning_pid).or_insert((0, 0));
            entry.0 = entry.0.saturating_add(download);
            entry.1 = entry.1.saturating_add(upload);
        }
    }

    tracker
        .prev_socket_bytes
        .retain(|key, _| active_keys.contains(key));
    tracker.estats_enabled.clear();
    if saw_counter {
        Some(pid_bps)
    } else {
        None
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn try_read_tcp_estats(
    _tcp_rows: &[RawTcpRow],
    _elapsed: f64,
    _tracker: &mut NetworkBandwidthTracker,
) -> Option<HashMap<u32, (u64, u64)>> {
    None
}

#[cfg(target_os = "windows")]
fn read_process_other_io_delta(pid: u32, prev_map: &mut HashMap<u32, u64>) -> u64 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        GetProcessIoCounters, OpenProcess, IO_COUNTERS, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return 0;
        };
        let mut counters = IO_COUNTERS::default();
        let ok = GetProcessIoCounters(handle, &mut counters).is_ok();
        let _ = CloseHandle(handle);

        if !ok {
            return 0;
        }
        let current = counters.OtherTransferCount;
        let prev = prev_map.insert(pid, current).unwrap_or(current);
        current.saturating_sub(prev)
    }
}

#[cfg(target_os = "linux")]
fn read_process_other_io_delta(pid: u32, prev_map: &mut HashMap<u32, u64>) -> u64 {
    // `rchar` + `wchar` includes socket traffic and is readable for the user's
    // own processes without root. Other users' procfs I/O files fail closed.
    let raw = match std::fs::read_to_string(format!("/proc/{pid}/io")) {
        Ok(raw) => raw,
        Err(_) => return 0,
    };
    let mut current = 0u64;
    for line in raw.lines() {
        if let Some(value) = line.strip_prefix("rchar:").or_else(|| line.strip_prefix("wchar:")) {
            current = current.saturating_add(value.trim().parse::<u64>().unwrap_or(0));
        }
    }
    let previous = prev_map.insert(pid, current).unwrap_or(current);
    current.saturating_sub(previous)
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn read_process_other_io_delta(_pid: u32, _prev_map: &mut HashMap<u32, u64>) -> u64 {
    0
}

pub fn aggregate_app_network_usage(
    pid_names: &HashMap<u32, String>,
    pid_dl_ul_bps: &HashMap<u32, (u64, u64)>,
    established_by_pid: &HashMap<u32, usize>,
    elapsed_secs: f64,
    adapter_total_bps: u64,
    session_app_bytes: &mut HashMap<String, (u64, u64)>,
) -> Vec<AppNetworkUsage> {
    struct Acc {
        process_name: String,
        pids: HashSet<u32>,
        dl_bps: u64,
        ul_bps: u64,
        active_connections: usize,
    }

    let mut grouped: HashMap<String, Acc> = HashMap::new();

    for (&pid, &conns) in established_by_pid {
        if conns == 0 {
            continue;
        }
        let Some(name) = pid_names.get(&pid) else {
            continue;
        };
        let app_key = normalize_app_key(name);
        let (dl, ul) = pid_dl_ul_bps.get(&pid).copied().unwrap_or((0, 0));

        let acc = grouped.entry(app_key).or_insert_with(|| Acc {
            process_name: name.clone(),
            pids: HashSet::new(),
            dl_bps: 0,
            ul_bps: 0,
            active_connections: 0,
        });
        acc.pids.insert(pid);
        acc.dl_bps = acc.dl_bps.saturating_add(dl);
        acc.ul_bps = acc.ul_bps.saturating_add(ul);
        acc.active_connections += conns;
    }

    // Also include PIDs with EStats bandwidth even if connection just transitioned
    for (&pid, &(dl, ul)) in pid_dl_ul_bps {
        if dl == 0 && ul == 0 {
            continue;
        }
        let Some(name) = pid_names.get(&pid) else {
            continue;
        };
        let app_key = normalize_app_key(name);
        if !grouped.contains_key(&app_key) {
            let mut pids = HashSet::new();
            pids.insert(pid);
            grouped.insert(
                app_key,
                Acc {
                    process_name: name.clone(),
                    pids,
                    dl_bps: dl,
                    ul_bps: ul,
                    active_connections: *established_by_pid.get(&pid).unwrap_or(&0),
                },
            );
        }
    }

    let denom_bps = grouped
        .values()
        .map(|a| a.dl_bps.saturating_add(a.ul_bps))
        .sum::<u64>()
        .max(adapter_total_bps)
        .max(1);

    let mut result: Vec<AppNetworkUsage> = grouped
        .into_iter()
        .map(|(app_key, acc)| {
            let total_bps = acc.dl_bps.saturating_add(acc.ul_bps);
            let dl_bytes_add = (acc.dl_bps as f64 * elapsed_secs).round() as u64;
            let ul_bytes_add = (acc.ul_bps as f64 * elapsed_secs).round() as u64;
            let sess = session_app_bytes.entry(app_key.clone()).or_insert((0, 0));
            sess.0 = sess.0.saturating_add(dl_bytes_add);
            sess.1 = sess.1.saturating_add(ul_bytes_add);

            let download_mbps = (((acc.dl_bps as f64 * 8.0) / 1_000_000.0) * 100.0).round() / 100.0;
            let upload_mbps = (((acc.ul_bps as f64 * 8.0) / 1_000_000.0) * 100.0).round() / 100.0;
            let session_total_mb =
                ((((sess.0.saturating_add(sess.1)) as f64) / 1_048_576.0) * 100.0).round() / 100.0;
            let share_percent = if total_bps > 0 {
                ((total_bps as f64 / denom_bps as f64) * 1000.0).round() as f32 / 10.0
            } else {
                0.0
            };

            let (friendly_name, category_label) = describe_network_app(&acc.process_name);
            let plain_status = classify_network_status(download_mbps, upload_mbps, acc.active_connections);

            AppNetworkUsage {
                app_key,
                friendly_name,
                process_name: acc.process_name,
                process_count: acc.pids.len(),
                download_bps: acc.dl_bps,
                upload_bps: acc.ul_bps,
                total_bps,
                download_mbps,
                upload_mbps,
                session_total_mb,
                active_connections: acc.active_connections,
                share_percent: share_percent.clamp(0.0, 100.0),
                category_label,
                plain_status,
                icon_key: None,
                icon_data_url: None,
            }
        })
        .collect();

    result.sort_by(|a, b| {
        b.total_bps
            .cmp(&a.total_bps)
            .then_with(|| b.active_connections.cmp(&a.active_connections))
    });
    result
}

pub fn normalize_app_key(process_name: &str) -> String {
    process_name
        .trim()
        .to_ascii_lowercase()
        .trim_end_matches(".exe")
        .to_string()
}

fn describe_network_app(name: &str) -> (String, String) {
    let key = normalize_app_key(name);
    match key.as_str() {
        "chrome" => ("Google Chrome".to_string(), "Browser".to_string()),
        "msedge" => ("Microsoft Edge".to_string(), "Browser".to_string()),
        "firefox" => ("Mozilla Firefox".to_string(), "Browser".to_string()),
        "brave" => ("Brave Browser".to_string(), "Browser".to_string()),
        "opera" => ("Opera Browser".to_string(), "Browser".to_string()),
        "discord" => ("Discord".to_string(), "Komunikasi".to_string()),
        "slack" => ("Slack".to_string(), "Komunikasi".to_string()),
        "zoom" => ("Zoom Workplace".to_string(), "Komunikasi".to_string()),
        "teams" | "ms-teams" => ("Microsoft Teams".to_string(), "Komunikasi".to_string()),
        "whatsapp" => ("WhatsApp Desktop".to_string(), "Komunikasi".to_string()),
        "telegram" => ("Telegram".to_string(), "Komunikasi".to_string()),
        "spotify" => ("Spotify".to_string(), "Media".to_string()),
        "obs64" => ("OBS Studio".to_string(), "Streaming".to_string()),
        "steam" | "steamwebhelper" => ("Steam".to_string(), "Game / Launcher".to_string()),
        "epicgameslauncher" => ("Epic Games".to_string(), "Game / Launcher".to_string()),
        "code" => ("Visual Studio Code".to_string(), "Pengembangan".to_string()),
        "node" => ("Node.js".to_string(), "Pengembangan".to_string()),
        "cargo" | "rustc" => ("Rust Toolchain".to_string(), "Pengembangan".to_string()),
        "figma" | "figma_agent" => ("Figma".to_string(), "Desain".to_string()),
        "onedrive" | "onedriveupdater" => ("OneDrive".to_string(), "Sinkronisasi Cloud".to_string()),
        "googledrivefs" => ("Google Drive".to_string(), "Cloud Sync".to_string()),
        "svchost" | "system" | "msmpeng" | "tiworker" | "backgroundtaskhost" => {
            (name.trim_end_matches(".exe").to_string(), "System".to_string())
        }
        _ => (name.trim_end_matches(".exe").to_string(), "Application".to_string()),
    }
}

fn classify_network_status(dl_mbps: f64, ul_mbps: f64, active_conns: usize) -> String {
    if dl_mbps >= 10.0 {
        "Downloading fast".to_string()
    } else if ul_mbps >= 4.0 {
        "Heavy upload".to_string()
    } else if dl_mbps >= 1.5 || ul_mbps >= 0.8 {
        "Active stream / call".to_string()
    } else if dl_mbps >= 0.08 || ul_mbps >= 0.05 {
        "Background sync".to_string()
    } else if active_conns > 0 {
        "Standby".to_string()
    } else {
        "Idle".to_string()
    }
}

pub fn port_service_hint(port: u16, protocol: &str) -> &'static str {
    match port {
        443 => "HTTPS (Encrypted Web)",
        80 => "HTTP (Web)",
        53 => "DNS (Domain Resolution)",
        22 => "SSH (Remote Terminal)",
        21 => "FTP (File Transfer)",
        25 | 587 | 465 => "SMTP (Outgoing Mail)",
        993 | 143 => "IMAP (Incoming Mail)",
        3389 => "Remote Desktop (RDP)",
        445 => "SMB (Windows File Sharing)",
        135 | 139 => "Windows RPC / NetBIOS",
        3306 => "MySQL Database",
        5432 => "PostgreSQL Database",
        6379 => "Redis Cache",
        27017 => "MongoDB Database",
        1420 | 3000 | 4173 | 5173 | 8000 | 8080 | 8443 | 19420 => "Dev Server / Aegis",
        5353 => "mDNS (Local Device Discovery)",
        1900 => "SSDP / UPnP Local Network",
        123 => "NTP (Time Sync)",
        3478..=3497 | 19302 => "WebRTC / Voice & Video Call",
        _ if protocol == "UDP" => "UDP Traffic",
        _ => "App Connection",
    }
}

#[cfg(target_os = "windows")]
fn read_active_connections_and_tcp(
    pid_names: &HashMap<u32, String>,
) -> (Vec<NetworkConnectionInfo>, Vec<RawTcpRow>) {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
        UDP_TABLE_OWNER_PID,
    };
    use windows::Win32::Networking::WinSock::AF_INET;

    let mut list = Vec::new();
    let mut raw_tcp = Vec::new();
    let af_inet = u32::from(AF_INET.0);

    unsafe {
        let mut size: u32 = 0;
        let _ = GetExtendedTcpTable(
            None,
            &mut size,
            false,
            af_inet,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        );
        if size > 0 {
            let mut buffer = vec![0u8; size as usize];
            let status = GetExtendedTcpTable(
                Some(buffer.as_mut_ptr().cast()),
                &mut size,
                false,
                af_inet,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            );
            if status == 0 {
                let table = &*(buffer.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>());
                let count = table.dwNumEntries as usize;
                let rows_ptr = table.table.as_ptr();
                let max_fit = (buffer.len().saturating_sub(4))
                    / std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
                let safe_count = count.min(max_fit);

                for idx in 0..safe_count {
                    let row = *rows_ptr.add(idx);
                    let pid = row.dwOwningPid;
                    let local_port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
                    let remote_port = u16::from_be((row.dwRemotePort & 0xFFFF) as u16);
                    let local_ip = Ipv4Addr::from(u32::from_be(row.dwLocalAddr)).to_string();
                    let remote_ip = Ipv4Addr::from(u32::from_be(row.dwRemoteAddr)).to_string();
                    let state = tcp_state_name(row.dwState).to_string();
                    let hint_port = if remote_port > 0 { remote_port } else { local_port };

                    raw_tcp.push(RawTcpRow {
                        key: TcpConnKey {
                            local_addr: row.dwLocalAddr,
                            local_port: row.dwLocalPort,
                            remote_addr: row.dwRemoteAddr,
                            remote_port: row.dwRemotePort,
                        },
                        state: row.dwState,
                        owning_pid: pid,
                    });

                    list.push(NetworkConnectionInfo {
                        pid,
                        process_name: resolve_pid_name(pid, pid_names),
                        protocol: "TCP".to_string(),
                        local_addr: local_ip,
                        local_port,
                        remote_addr: remote_ip,
                        remote_port: if state == "LISTEN" { 0 } else { remote_port },
                        state,
                        service_hint: port_service_hint(hint_port, "TCP").to_string(),
                    });
                }
            }
        }
    }

    unsafe {
        let mut size: u32 = 0;
        let _ = GetExtendedUdpTable(None, &mut size, false, af_inet, UDP_TABLE_OWNER_PID, 0);
        if size > 0 {
            let mut buffer = vec![0u8; size as usize];
            let status = GetExtendedUdpTable(
                Some(buffer.as_mut_ptr().cast()),
                &mut size,
                false,
                af_inet,
                UDP_TABLE_OWNER_PID,
                0,
            );
            if status == 0 {
                let table = &*(buffer.as_ptr().cast::<MIB_UDPTABLE_OWNER_PID>());
                let count = table.dwNumEntries as usize;
                let rows_ptr = table.table.as_ptr();
                let max_fit = (buffer.len().saturating_sub(4))
                    / std::mem::size_of::<MIB_UDPROW_OWNER_PID>();
                let safe_count = count.min(max_fit);

                for idx in 0..safe_count {
                    let row = *rows_ptr.add(idx);
                    let pid = row.dwOwningPid;
                    let local_port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
                    let local_ip = Ipv4Addr::from(u32::from_be(row.dwLocalAddr)).to_string();

                    list.push(NetworkConnectionInfo {
                        pid,
                        process_name: resolve_pid_name(pid, pid_names),
                        protocol: "UDP".to_string(),
                        local_addr: local_ip,
                        local_port,
                        remote_addr: "*".to_string(),
                        remote_port: 0,
                        state: "BOUND".to_string(),
                        service_hint: port_service_hint(local_port, "UDP").to_string(),
                    });
                }
            }
        }
    }

    list.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "ESTABLISHED" => 0,
            "LISTEN" => 1,
            "BOUND" => 2,
            _ => 3,
        };
        rank(&a.state)
            .cmp(&rank(&b.state))
            .then_with(|| a.process_name.cmp(&b.process_name))
    });
    list.truncate(220);
    (list, raw_tcp)
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone)]
struct LinuxSocketRow {
    protocol: &'static str,
    local_addr: String,
    local_port: u16,
    remote_addr: String,
    remote_port: u16,
    state: String,
    owning_pid: u32,
    socket_inode: Option<u64>,
    bytes_sent: Option<u64>,
    bytes_received: Option<u64>,
}

#[cfg(target_os = "linux")]
fn linux_tcp_state_code(state: &str) -> u32 {
    match state {
        "ESTABLISHED" => 5,
        "SYN_SENT" => 3,
        "SYN_RECEIVED" => 4,
        "FIN_WAIT1" => 6,
        "FIN_WAIT2" => 7,
        "TIME_WAIT" => 11,
        "CLOSE_WAIT" => 8,
        "LAST_ACK" => 10,
        "LISTEN" => 2,
        "CLOSING" => 9,
        _ => 1,
    }
}

#[cfg(target_os = "linux")]
fn linux_ss_state_name(state: &str, protocol: &str) -> String {
    let normalized = match state {
        "ESTAB" => "ESTABLISHED",
        "SYN-SENT" => "SYN_SENT",
        "SYN-RECV" => "SYN_RECEIVED",
        "FIN-WAIT-1" => "FIN_WAIT1",
        "FIN-WAIT-2" => "FIN_WAIT2",
        "TIME-WAIT" => "TIME_WAIT",
        "CLOSE-WAIT" => "CLOSE_WAIT",
        "LAST-ACK" => "LAST_ACK",
        other => other,
    };
    if protocol == "UDP" && normalized == "UNCONN" {
        "BOUND".to_string()
    } else {
        normalized.to_string()
    }
}

#[cfg(target_os = "linux")]
fn parse_linux_socket_endpoint(raw: &str) -> Option<(String, u16)> {
    let endpoint = raw.trim();
    if endpoint.is_empty() {
        return None;
    }
    let (host_with_scope, port) = endpoint.rsplit_once(':')?;
    let host_with_scope = host_with_scope.split('%').next().unwrap_or(host_with_scope);
    if port == "*" {
        return Some((host_with_scope.trim_matches(['[', ']']).to_string(), 0));
    }
    let port = port.parse::<u16>().ok()?;
    let host = host_with_scope.trim_matches(['[', ']']);
    if host == "*" {
        return Some(("0.0.0.0".to_string(), port));
    }
    if host.parse::<std::net::IpAddr>().is_err() {
        return None;
    }
    Some((host.to_string(), port))
}

#[cfg(target_os = "linux")]
fn parse_linux_users_pid(line: &str) -> u32 {
    let Some(start) = line.find("users:((") else {
        return 0;
    };
    let users = &line[start..];
    let mut pids = users
        .split("pid=")
        .skip(1)
        .filter_map(|part| {
            part.split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|value| value.parse::<u32>().ok())
        });
    // The first owner is used for the row; the raw socket key still lets byte
    // counters be attributed even when a socket has more than one owner.
    pids.next().unwrap_or(0)
}

#[cfg(target_os = "linux")]
fn parse_linux_counter(line: &str, key: &str) -> Option<u64> {
    line.split_whitespace()
        .find_map(|part| part.strip_prefix(key)?.parse::<u64>().ok())
}

#[cfg(target_os = "linux")]
fn parse_linux_ss_output(raw: &str) -> Vec<LinuxSocketRow> {
    let mut rows: Vec<LinuxSocketRow> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        let is_socket = matches!(fields.first(), Some(&"tcp") | Some(&"udp"))
            || (matches!(fields.first(), Some(&"ESTAB") | Some(&"LISTEN") | Some(&"UNCONN") | Some(&"TIME-WAIT") | Some(&"CLOSE-WAIT"))
                && fields.len() >= 5
                && (fields[3].contains(':') || fields[4].contains(':')));
        if !is_socket {
            if let Some(last) = rows.last_mut() {
                if last.protocol == "TCP" {
                    if last.bytes_sent.is_none() {
                        last.bytes_sent = parse_linux_counter(trimmed, "bytes_sent:");
                    }
                    if last.bytes_received.is_none() {
                        last.bytes_received = parse_linux_counter(trimmed, "bytes_received:");
                    }
                }
            }
            continue;
        }
        if fields.len() < 5 {
            continue;
        }
        let has_protocol = matches!(fields[0], "tcp" | "udp");
        let (protocol, state_index, local_index, remote_index) = if has_protocol {
            (if fields[0] == "tcp" { "TCP" } else { "UDP" }, 1, 4, 5)
        } else {
            ("TCP", 0, 3, 4)
        };
        let Some((local_addr, local_port)) = parse_linux_socket_endpoint(fields[local_index]) else {
            continue;
        };
        let Some((remote_addr, remote_port)) = parse_linux_socket_endpoint(fields[remote_index]) else {
            continue;
        };
        rows.push(LinuxSocketRow {
            protocol,
            local_addr,
            local_port,
            remote_addr,
            remote_port,
            state: linux_ss_state_name(fields[state_index], protocol),
            owning_pid: parse_linux_users_pid(trimmed),
            socket_inode: parse_linux_counter(trimmed, "ino:"),
            bytes_sent: None,
            bytes_received: None,
        });
    }
    rows
}

#[cfg(target_os = "linux")]
fn parse_proc_net_hex_address(raw: &str, ipv6: bool) -> Option<String> {
    let mut octets = Vec::new();
    if ipv6 {
        if raw.len() != 32 {
            return None;
        }
        for chunk in raw.as_bytes().chunks(8) {
            let text = std::str::from_utf8(chunk).ok()?;
            let value = u32::from_str_radix(text, 16).ok()?;
            octets.extend(value.to_le_bytes());
        }
        return Some(std::net::Ipv6Addr::from(<[u8; 16]>::try_from(octets).ok()?).to_string());
    }
    if raw.len() != 8 {
        return None;
    }
    let value = u32::from_str_radix(raw, 16).ok()?;
    Some(std::net::Ipv4Addr::from(value.to_le_bytes()).to_string())
}

#[cfg(target_os = "linux")]
fn read_linux_proc_socket_table(path: &str, protocol: &'static str, ipv6: bool) -> Vec<LinuxSocketRow> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 10 {
                return None;
            }
            let (local_raw, local_port) = fields[1].split_once(':')?;
            let (remote_raw, remote_port) = fields[2].split_once(':')?;
            let local_addr = parse_proc_net_hex_address(local_raw, ipv6)?;
            let remote_addr = parse_proc_net_hex_address(remote_raw, ipv6)?;
            let local_port = u16::from_str_radix(local_port, 16).ok()?;
            let remote_port = u16::from_str_radix(remote_port, 16).ok()?;
            let state = if protocol == "UDP" {
                if fields[3] == "01" { "ESTABLISHED" } else { "BOUND" }
            } else {
                match fields[3] {
                    "01" => "ESTABLISHED",
                    "02" => "SYN_SENT",
                    "03" => "SYN_RECEIVED",
                    "04" => "FIN_WAIT1",
                    "05" => "FIN_WAIT2",
                    "06" => "TIME_WAIT",
                    "07" => "CLOSE",
                    "08" => "CLOSE_WAIT",
                    "09" => "LAST_ACK",
                    "0A" => "LISTEN",
                    "0B" => "CLOSING",
                    _ => "UNKNOWN",
                }
            };
            Some(LinuxSocketRow {
                protocol,
                local_addr,
                local_port,
                remote_addr,
                remote_port,
                state: state.to_string(),
                // Procfs deliberately has no PID. A restricted inode map is
                // added below only when `ss` is unavailable.
                owning_pid: 0,
                socket_inode: fields.get(9).and_then(|value| value.parse::<u64>().ok()),
                bytes_sent: None,
                bytes_received: None,
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn linux_socket_inode_map() -> HashMap<u64, u32> {
    // This fallback scans only numeric fd links and never reads file contents.
    // It is used solely when iproute2 is unavailable.
    let mut by_inode = HashMap::new();
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return by_inode;
    };
    for process in processes.flatten() {
        let name = process.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(fds) = std::fs::read_dir(process.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = std::fs::read_link(fd.path()) else {
                continue;
            };
            let text = target.to_string_lossy();
            let Some(inode) = text
                .strip_prefix("socket:[")
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|s| s.parse::<u64>().ok())
            else {
                continue;
            };
            by_inode.entry(inode).or_insert(pid);
        }
    }
    by_inode
}

#[cfg(target_os = "linux")]
fn read_linux_proc_connections() -> Vec<LinuxSocketRow> {
    let mut rows = Vec::new();
    rows.extend(read_linux_proc_socket_table("/proc/net/tcp", "TCP", false));
    rows.extend(read_linux_proc_socket_table("/proc/net/tcp6", "TCP", true));
    rows.extend(read_linux_proc_socket_table("/proc/net/udp", "UDP", false));
    rows.extend(read_linux_proc_socket_table("/proc/net/udp6", "UDP", true));
    rows
}

#[cfg(target_os = "linux")]
fn read_active_connections_and_tcp(
    pid_names: &HashMap<u32, String>,
) -> (Vec<NetworkConnectionInfo>, Vec<RawTcpRow>) {
    let mut rows = super::hidden_command("ss")
        .args(["-H", "-tunaipep"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| parse_linux_ss_output(&String::from_utf8_lossy(&out.stdout)))
        .filter(|rows| !rows.is_empty())
        .unwrap_or_else(read_linux_proc_connections);

    let needs_inode_resolution = rows.iter().any(|row| row.owning_pid == 0);
    if needs_inode_resolution && !rows.is_empty() {
        // The normal `ss -p` path already resolves accessible owners. Avoid a
        // procfs-wide scan for every poll unless procfs was the only source.
        if rows.iter().all(|row| row.bytes_sent.is_none()) {
            let inode_owners = linux_socket_inode_map();
            for row in &mut rows {
                if row.owning_pid == 0 {
                    row.owning_pid = row
                        .socket_inode
                        .and_then(|inode| inode_owners.get(&inode).copied())
                        .unwrap_or(0);
                }
            }
        }
    }

    let mut list = Vec::with_capacity(rows.len());
    let mut raw_tcp = Vec::with_capacity(rows.len());
    for row in rows.drain(..) {
        let key_local_addr = row_key_addr(&row.local_addr);
        let key_remote_addr = row_key_addr(&row.remote_addr);
        let hint_port = if row.remote_port > 0 {
            row.remote_port
        } else {
            row.local_port
        };
        list.push(NetworkConnectionInfo {
            pid: row.owning_pid,
            process_name: resolve_pid_name(row.owning_pid, pid_names),
            protocol: row.protocol.to_string(),
            local_addr: row.local_addr,
            local_port: row.local_port,
            remote_addr: row.remote_addr,
            remote_port: if row.state == "LISTEN" { 0 } else { row.remote_port },
            state: row.state.clone(),
            service_hint: port_service_hint(hint_port, row.protocol).to_string(),
        });
        if row.protocol == "TCP" {
            raw_tcp.push(RawTcpRow {
                key: TcpConnKey {
                    local_addr: key_local_addr,
                    local_port: u32::from(row.local_port).to_be(),
                    remote_addr: key_remote_addr,
                    remote_port: u32::from(row.remote_port).to_be(),
                },
                state: linux_tcp_state_code(&row.state),
                owning_pid: row.owning_pid,
            });
        }
    }
    list.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "ESTABLISHED" => 0,
            "LISTEN" => 1,
            "BOUND" => 2,
            _ => 3,
        };
        rank(&a.state)
            .cmp(&rank(&b.state))
            .then_with(|| a.process_name.cmp(&b.process_name))
    });
    list.truncate(220);
    (list, raw_tcp)
}

#[cfg(target_os = "linux")]
fn row_key_addr(addr: &str) -> u32 {
    addr.parse::<Ipv4Addr>()
        .map(|ip| u32::from_be(u32::from(ip)))
        .unwrap_or(0)
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn read_active_connections_and_tcp(
    _pid_names: &HashMap<u32, String>,
) -> (Vec<NetworkConnectionInfo>, Vec<RawTcpRow>) {
    (Vec::new(), Vec::new())
}

fn resolve_pid_name(pid: u32, pid_names: &HashMap<u32, String>) -> String {
    if pid == 0 {
        return if cfg!(target_os = "windows") {
            "System Idle".to_string()
        } else {
            "Kernel / Unavailable owner".to_string()
        };
    }
    if pid == 4 {
        return "System".to_string();
    }
    pid_names
        .get(&pid)
        .cloned()
        .unwrap_or_else(|| format!("PID {pid}"))
}

fn tcp_state_name(code: u32) -> &'static str {
    match code {
        1 => "CLOSED",
        2 => "LISTEN",
        3 => "SYN_SENT",
        4 => "SYN_RCVD",
        5 => "ESTABLISHED",
        6 => "FIN_WAIT1",
        7 => "FIN_WAIT2",
        8 => "CLOSE_WAIT",
        9 => "CLOSING",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "UNKNOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::{aggregate_app_network_usage, port_service_hint};
    use std::collections::HashMap;

    #[test]
    fn maps_common_ports_to_plain_language_hints() {
        assert_eq!(port_service_hint(443, "TCP"), "HTTPS (Encrypted Web)");
        assert_eq!(port_service_hint(53, "UDP"), "DNS (Domain Resolution)");
        assert_eq!(port_service_hint(5173, "TCP"), "Dev Server / Aegis");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_ss_socket_rows_and_indented_tcp_counters() {
        let fixture = concat!(
            "tcp ESTAB 0 0 192.168.1.14%enp2s0:47910 43.169.32.91:443 users:((\"chrome\",pid=5242,fd=25)) uid:1000 ino:976162\n",
            "\t ts cubic bytes_sent:18916452 bytes_received:82734246 cwnd:84\n",
            "tcp LISTEN 0 4096 127.0.0.53%lo:53 0.0.0.0:* ino:10735\n",
            "\t cubic cwnd:10\n",
            "udp UNCONN 0 0 *:1716 *:* users:((\"one\",pid=2195,fd=20),(\"two\",pid=2196,fd=21))\n"
        );
        let rows = super::parse_linux_ss_output(fixture);
        assert_eq!(rows.len(), 3, "rows={rows:#?}");
        assert_eq!(rows[0].owning_pid, 5242);
        assert_eq!(rows[0].local_addr, "192.168.1.14");
        assert_eq!(rows[0].local_port, 47910);
        assert_eq!(rows[0].state, "ESTABLISHED");
        assert_eq!(rows[0].bytes_sent, Some(18_916_452));
        assert_eq!(rows[0].bytes_received, Some(82_734_246));
        assert_eq!(rows[1].state, "LISTEN");
        assert_eq!(rows[1].remote_port, 0);
        assert_eq!(rows[1].socket_inode, Some(10735));
        assert_eq!(rows[2].state, "BOUND");
        assert_eq!(rows[2].owning_pid, 2195);
        assert_eq!(rows[2].local_port, 1716);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_proc_net_little_endian_addresses_and_states() {
        assert_eq!(
            super::parse_proc_net_hex_address("0100007F", false).as_deref(),
            Some("127.0.0.1")
        );
        assert_eq!(
            super::parse_proc_net_hex_address("00000000000000000000000001000000", true).as_deref(),
            Some("::1")
        );
        assert_eq!(super::parse_proc_net_hex_address("invalid", false), None);
        assert_eq!(super::parse_proc_net_hex_address("0100007", false), None);
        assert_eq!(super::parse_proc_net_hex_address("ZZ00007F", false), None);
        assert_eq!(super::parse_proc_net_hex_address("00", true), None);
        assert_eq!(super::linux_tcp_state_code("ESTABLISHED"), 5);
        assert_eq!(super::linux_ss_state_name("UNCONN", "UDP"), "BOUND");
        assert_eq!(super::linux_ss_state_name("TIME-WAIT", "TCP"), "TIME_WAIT");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn ignores_malformed_ss_rows_and_truncated_counters() {
        let fixture = concat!(
            "not a socket line\n",
            "tcp ESTAB 0 0 missing-ports\n",
            "tcp ESTAB 0 0 999.1.1.1:80 1.1.1.1:443\n",
            "udp UNCONN 0 0 *:53 *:*\n",
            "\t bytes_sent:not-a-number bytes_received:12\n",
            "tcp LISTEN 0 1 127.0.0.1:22 0.0.0.0:* ino:9\n"
        );
        let rows = super::parse_linux_ss_output(fixture);
        assert_eq!(rows.len(), 2, "rows={rows:#?}");
        assert_eq!(rows[0].local_port, 53);
        assert_eq!(rows[1].local_port, 22);
        assert_eq!(rows[1].bytes_sent, None);
        assert!(super::parse_linux_ss_output("").is_empty());
        assert_eq!(super::parse_linux_users_pid("no users here"), 0);
        assert_eq!(super::parse_linux_socket_endpoint("no-port"), None);
        assert_eq!(super::parse_linux_socket_endpoint("[::1]:https"), None);
    }

    #[test]
    fn aggregates_and_sorts_app_network_usage() {
        let mut names = HashMap::new();
        names.insert(101, "chrome.exe".to_string());
        names.insert(102, "chrome.exe".to_string());
        names.insert(201, "discord.exe".to_string());

        let mut bps = HashMap::new();
        bps.insert(101, (1_000_000, 100_000));
        bps.insert(102, (500_000, 50_000));
        bps.insert(201, (200_000, 150_000));

        let mut conns = HashMap::new();
        conns.insert(101, 4);
        conns.insert(102, 2);
        conns.insert(201, 3);

        let mut session = HashMap::new();
        let ranked = aggregate_app_network_usage(&names, &bps, &conns, 1.0, 2_000_000, &mut session);

        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].app_key, "chrome");
        assert_eq!(ranked[0].process_count, 2);
        assert_eq!(ranked[0].download_bps, 1_500_000);
        assert_eq!(ranked[0].active_connections, 6);
        assert_eq!(ranked[1].app_key, "discord");
        assert!(ranked[0].share_percent > ranked[1].share_percent);
    }
}
