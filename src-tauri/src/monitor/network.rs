//! Real-time Network adapter throughput (`sysinfo::Networks`) and active TCP/UDP
//! connections mapped to owning PID & process name via Win32 IP Helper (`GetExtendedTcpTable` / `GetExtendedUdpTable`).

use serde::Serialize;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::time::Instant;
use sysinfo::{Networks, System};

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
pub struct NetworkSnapshot {
    pub total_download_bps: u64,
    pub total_upload_bps: u64,
    pub total_received_bytes: u64,
    pub total_transmitted_bytes: u64,
    pub adapters: Vec<NetworkAdapterInfo>,
    pub connections: Vec<NetworkConnectionInfo>,
    pub established_count: usize,
    pub listening_count: usize,
}

pub fn collect_network(
    networks: &mut Networks,
    last_refresh: &mut Instant,
    sys: &System,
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
        .map(|(pid, p)| (pid.as_u32(), p.name().to_string_lossy().into_owned()))
        .collect();

    let connections = read_active_connections(&pid_names);
    let established_count = connections
        .iter()
        .filter(|c| c.state == "ESTABLISHED")
        .count();
    let listening_count = connections.iter().filter(|c| c.state == "LISTEN").count();

    NetworkSnapshot {
        total_download_bps,
        total_upload_bps,
        total_received_bytes,
        total_transmitted_bytes,
        adapters,
        connections,
        established_count,
        listening_count,
    }
}

pub fn count_connections_by_pid() -> HashMap<u32, usize> {
    let empty = HashMap::new();
    let mut counts = HashMap::new();
    for conn in read_active_connections(&empty) {
        *counts.entry(conn.pid).or_insert(0) += 1;
    }
    counts
}

pub fn port_service_hint(port: u16, protocol: &str) -> &'static str {
    match port {
        443 => "HTTPS (Web Terenkripsi)",
        80 => "HTTP (Web)",
        53 => "DNS (Resolusi Domain)",
        22 => "SSH (Remote Terminal)",
        21 => "FTP (Transfer Berkas)",
        25 | 587 | 465 => "SMTP (Email Keluar)",
        993 | 143 => "IMAP (Email Masuk)",
        3389 => "Remote Desktop (RDP)",
        445 => "SMB (Berbagi Berkas Windows)",
        135 | 139 => "RPC / NetBIOS Windows",
        3306 => "Database MySQL",
        5432 => "Database PostgreSQL",
        6379 => "Redis Cache",
        27017 => "Database MongoDB",
        1420 | 3000 | 4173 | 5173 | 8000 | 8080 | 8443 => "Server Pengembangan Lokal",
        5353 => "mDNS (Penemuan Perangkat Lokal)",
        1900 => "SSDP / UPnP Jaringan Lokal",
        123 => "NTP (Sinkronisasi Waktu)",
        3478..=3497 | 19302 => "WebRTC / Panggilan Suara & Video",
        _ if protocol == "UDP" => "Lalu Lintas UDP",
        _ => "Koneksi Aplikasi",
    }
}

#[cfg(target_os = "windows")]
fn read_active_connections(pid_names: &HashMap<u32, String>) -> Vec<NetworkConnectionInfo> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
        UDP_TABLE_OWNER_PID,
    };
    use windows::Win32::Networking::WinSock::AF_INET;

    let mut list = Vec::new();
    let af_inet = u32::from(AF_INET.0);

    // 1. Enumerate IPv4 TCP connections mapped to PID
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

    // 2. Enumerate IPv4 UDP endpoints mapped to PID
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
    list
}

#[cfg(not(target_os = "windows"))]
fn read_active_connections(_pid_names: &HashMap<u32, String>) -> Vec<NetworkConnectionInfo> {
    Vec::new()
}

fn resolve_pid_name(pid: u32, pid_names: &HashMap<u32, String>) -> String {
    if pid == 0 {
        return "System Idle".to_string();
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
    use super::port_service_hint;

    #[test]
    fn maps_common_ports_to_plain_language_hints() {
        assert_eq!(port_service_hint(443, "TCP"), "HTTPS (Web Terenkripsi)");
        assert_eq!(port_service_hint(53, "UDP"), "DNS (Resolusi Domain)");
        assert_eq!(port_service_hint(5173, "TCP"), "Server Pengembangan Lokal");
    }
}
