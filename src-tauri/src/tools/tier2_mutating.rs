//! Tier-2 Gated Mutating Tools.
//! Every action validates inputs strictly, respects Protected Process/Device denylists,
//! logs sanitized audit trails to SQLite (`aegis.db`), and records rollback snapshots where reversible.

use crate::db::{DbState, NewRollbackSession};
use crate::i18n::{tr, tr_owned};
use crate::monitor::hidden_command;
use crate::privilege::is_current_process_elevated;
use crate::tools::denylist::sanitize_user_path;
use crate::tools::tier1_readonly::{
    build_whitelisted_cache_targets, get_power_plans_impl, is_critical_device_class, PowerPlanInfo,
};
use serde::Serialize;
use std::path::Path;
use std::time::Instant;
use uuid::Uuid;

pub fn requires_approval_token() -> bool {
    true
}

pub fn issue_placeholder_token() -> String {
    Uuid::new_v4().to_string()
}

pub fn list_tier2_tools() -> Vec<&'static str> {
    vec![
        "clean_temp_cache",
        "restart_problem_device",
        "rescan_hardware_devices",
        "winget_upgrade_package",
        "winget_repair_package",
        "set_power_profile",
        "create_windows_restore_point",
        "execute_rollback_session",
    ]
}

/// Strictly validates a winget package ID to prevent command injection.
/// Allows only ASCII alphanumeric, dot (`.`), hyphen (`-`), and underscore (`_`).
pub fn validate_winget_package_id(id: &str) -> Result<String, String> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("Invalid winget package ID (empty or too long).".to_string());
    }
    if trimmed.contains("..") {
        return Err("Winget package ID contains forbidden sequence ('..').".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
    {
        return Err(
            "Winget package ID contains unsafe characters (only letters, digits, dot, -, _ are allowed)."
                .to_string(),
        );
    }
    Ok(trimmed.to_string())
}

fn validate_device_instance_id(id: &str) -> Result<String, String> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.len() > 260 {
        return Err("Invalid device Instance ID.".to_string());
    }
    if !trimmed.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(c, '\\' | '&' | '_' | '-' | '.' | '{' | '}' | '#')
    }) {
        return Err("Device Instance ID contains unsafe characters.".to_string());
    }
    Ok(trimmed.to_string())
}

// ---------------------------------------------------------------------------
// 1. Safe Storage & Junk Cleaner (Mutating Executor)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanTargetSummary {
    pub id: String,
    pub label: String,
    pub freed_mb: f64,
    pub deleted_files: u64,
    pub skipped_locked_files: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanCacheResult {
    pub freed_mb: f64,
    pub deleted_files: u64,
    pub skipped_locked_files: u64,
    pub target_summaries: Vec<CleanTargetSummary>,
}

fn is_reparse_or_symlink(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

fn clean_dir_contents_safe(dir: &Path, is_root: bool) -> (u64, u64, u64) {
    if !dir.exists() {
        return (0, 0, 0);
    }
    // Elevated cleanup must never follow a redirected root junction / symlink.
    if is_reparse_or_symlink(dir) {
        return (0, 0, 1);
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0, 1);
    };

    let mut freed_bytes = 0u64;
    let mut deleted = 0u64;
    let mut skipped = 0u64;

    for entry in entries.flatten() {
        let path = entry.path();
        if is_reparse_or_symlink(&path) {
            skipped = skipped.saturating_add(1);
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            skipped = skipped.saturating_add(1);
            continue;
        };
        if meta.file_type().is_symlink() {
            skipped = skipped.saturating_add(1);
            continue;
        }
        if meta.is_file() {
            let len = meta.len();
            if std::fs::remove_file(&path).is_ok() {
                freed_bytes = freed_bytes.saturating_add(len);
                deleted = deleted.saturating_add(1);
            } else {
                skipped = skipped.saturating_add(1);
            }
        } else if meta.is_dir() {
            let (b, d, s) = clean_dir_contents_safe(&path, false);
            freed_bytes = freed_bytes.saturating_add(b);
            deleted = deleted.saturating_add(d);
            skipped = skipped.saturating_add(s);
            // Preserve upstream Windows behavior; on Linux remove emptied child
            // directories (never the whitelisted root passed with is_root = true).
            #[cfg(target_os = "windows")]
            {
                if !is_root {
                    let _ = std::fs::remove_dir(&path);
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                if s == 0 {
                    let _ = std::fs::remove_dir(&path);
                }
            }
        }
    }

    (freed_bytes, deleted, skipped)
}

#[cfg(target_os = "windows")]
fn empty_recycle_bin_silent() -> (u64, u64, bool) {
    use windows::Win32::UI::Shell::{
        SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
        SHERB_NOSOUND, SHQUERYRBINFO,
    };

    let mut before = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    let _ = unsafe { SHQueryRecycleBinW(None, &mut before) };
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    let res = unsafe { SHEmptyRecycleBinW(None, None, flags) };
    if res.is_ok() {
        (
            before.i64Size.max(0) as u64,
            before.i64NumItems.max(0) as u64,
            true,
        )
    } else {
        (0, 0, false)
    }
}

#[cfg(not(target_os = "windows"))]
fn empty_xdg_trash_in(trash_base: &Path) -> (u64, u64, u64, bool) {
    let trash_files = trash_base.join("files");
    let trash_info = trash_base.join("info");

    if !trash_files.exists() {
        return (0, 0, 0, true);
    }
    if let Ok(meta) = std::fs::symlink_metadata(&trash_files) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return (0, 0, 1, false);
        }
    }
    let Ok(entries) = std::fs::read_dir(&trash_files) else {
        return (0, 0, 1, false);
    };

    let mut freed_bytes = 0u64;
    let mut deleted = 0u64;
    let mut skipped = 0u64;

    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let Ok(file_type) = entry.file_type() else {
            skipped = skipped.saturating_add(1);
            continue;
        };

        let removed = if file_type.is_symlink() {
            // In XDG Trash, a trashed symlink itself can be unlinked without touching its target.
            if std::fs::remove_file(&path).is_ok() {
                deleted = deleted.saturating_add(1);
                true
            } else {
                skipped = skipped.saturating_add(1);
                false
            }
        } else if file_type.is_file() {
            let len = std::fs::symlink_metadata(&path).map(|m| m.len()).unwrap_or(0);
            if std::fs::remove_file(&path).is_ok() {
                freed_bytes = freed_bytes.saturating_add(len);
                deleted = deleted.saturating_add(1);
                true
            } else {
                skipped = skipped.saturating_add(1);
                false
            }
        } else if file_type.is_dir() {
            let (b, d, s) = clean_dir_contents_safe(&path, false);
            freed_bytes = freed_bytes.saturating_add(b);
            deleted = deleted.saturating_add(d);
            skipped = skipped.saturating_add(s);
            if s == 0 && std::fs::remove_dir(&path).is_ok() {
                true
            } else {
                if s == 0 {
                    skipped = skipped.saturating_add(1);
                }
                false
            }
        } else {
            skipped = skipped.saturating_add(1);
            false
        };

        // Only remove the matching .trashinfo metadata when the trashed entry itself was deleted.
        if removed && trash_info.is_dir() {
            let mut info_name = name;
            info_name.push(".trashinfo");
            let info_path = trash_info.join(info_name);
            if std::fs::symlink_metadata(&info_path)
                .map(|m| m.file_type().is_file())
                .unwrap_or(false)
            {
                let _ = std::fs::remove_file(&info_path);
            }
        }
    }

    (freed_bytes, deleted, skipped, true)
}

#[cfg(not(target_os = "windows"))]
fn empty_recycle_bin_silent() -> (u64, u64, bool) {
    // XDG Trash specification: ~/.local/share/Trash/{files,info}
    let Some(data_dir) = dirs::data_local_dir() else {
        return (0, 0, false);
    };
    let (freed, deleted, _skipped, ok) = empty_xdg_trash_in(&data_dir.join("Trash"));
    (freed, deleted, ok)
}

pub fn clean_temp_cache_impl(db: &DbState, target_ids: Vec<String>) -> CleanCacheResult {
    let start = Instant::now();
    let whitelist = build_whitelisted_cache_targets();
    let mut total_bytes = 0u64;
    let mut total_deleted = 0u64;
    let mut total_skipped = 0u64;
    let mut summaries = Vec::new();

    let is_elevated = is_current_process_elevated();
    for def in whitelist {
        if !target_ids.iter().any(|id| id == def.id) {
            continue;
        }
        if def.requires_admin && !is_elevated {
            total_skipped = total_skipped.saturating_add(1);
            summaries.push(CleanTargetSummary {
                id: def.id.to_string(),
                label: def.label.to_string(),
                freed_mb: 0.0,
                deleted_files: 0,
                skipped_locked_files: 1,
            });
            continue;
        }
        let (bytes, deleted, skipped) = if def.is_recycle_bin {
            let (b, c, ok) = empty_recycle_bin_silent();
            if ok {
                (b, c, 0)
            } else {
                (0, 0, 1)
            }
        } else {
            let mut sb = 0u64;
            let mut sd = 0u64;
            let mut ss = 0u64;
            for p in &def.paths {
                let (b, d, s) = clean_dir_contents_safe(p, true);
                sb = sb.saturating_add(b);
                sd = sd.saturating_add(d);
                ss = ss.saturating_add(s);
            }
            (sb, sd, ss)
        };

        let mb = ((bytes as f64 / 1_048_576.0) * 10.0).round() / 10.0;
        total_bytes = total_bytes.saturating_add(bytes);
        total_deleted = total_deleted.saturating_add(deleted);
        total_skipped = total_skipped.saturating_add(skipped);
        summaries.push(CleanTargetSummary {
            id: def.id.to_string(),
            label: def.label.to_string(),
            freed_mb: mb,
            deleted_files: deleted,
            skipped_locked_files: skipped,
        });
    }

    let total_mb = ((total_bytes as f64 / 1_048_576.0) * 10.0).round() / 10.0;
    let summary_text = tr_owned(
        format!(
            "Freed {:.1} MB ({} files deleted, {} active files skipped)",
            total_mb, total_deleted, total_skipped
        ),
        format!(
            "Dibebaskan {:.1} MB ({} file dihapus, {} file aktif dilewati)",
            total_mb, total_deleted, total_skipped
        ),
    );

    let _ = db.insert_rollback_session(NewRollbackSession {
        trigger_title: tr(
            "Safe Cache & Temporary Files Cleanup",
            "Pembersihan Cache & File Sementara Aman",
        )
        .to_string(),
        category: "cleaner".to_string(),
        summary_before_after: summary_text.clone(),
        saved_ram_mb: 0.0,
        saved_disk_mb: total_mb,
        actions_count: summaries.len() as i64,
        snapshot_payload_json: serde_json::json!({ "targets": target_ids }).to_string(),
        restore_point_name: None,
        can_rollback: false,
    });

    let _ = db.insert_audit_log(
        "USER",
        "clean_temp_cache",
        "TIER_2",
        &format!("targets={:?}", target_ids),
        &summary_text,
        true,
        start.elapsed().as_millis() as i64,
    );

    CleanCacheResult {
        freed_mb: total_mb,
        deleted_files: total_deleted,
        skipped_locked_files: total_skipped,
        target_summaries: summaries,
    }
}

// ---------------------------------------------------------------------------
// 2. Safe Hardware Device Restart / Rescan & Windows Update Launcher
// ---------------------------------------------------------------------------

pub fn restart_problem_device_impl(
    db: &DbState,
    instance_id: &str,
    device_class: &str,
) -> Result<String, String> {
    if !is_current_process_elevated() {
        return Err(tr(
            "Administrator Mode is required to restart hardware devices.",
            "Mode Administrator diperlukan untuk me-restart perangkat hardware.",
        )
        .to_string());
    }
    let clean_id = validate_device_instance_id(instance_id)?;
    if is_critical_device_class(device_class, &clean_id) {
        return Err(tr(
            "Critical system devices (Storage / PCI / Root Bus) are protected and cannot be restarted here.",
            "Perangkat vital sistem (Storage / PCI / Root Bus) dilindungi dan tidak bisa di-restart dari sini.",
        )
        .to_string());
    }

    let start = Instant::now();
    let out = hidden_command("pnputil")
        .args(["/restart-device", &clean_id])
        .output()
        .map_err(|e| format!("Failed to run pnputil: {e}"))?;

    let success = out.status.success();
    let msg = sanitize_user_path(&format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout).trim(),
        if success { "" } else { " (failed / device is in use)" }
    ));

    let _ = db.insert_audit_log(
        "USER",
        "restart_problem_device",
        "TIER_2",
        &format!("instance_id={clean_id}"),
        &msg,
        success,
        start.elapsed().as_millis() as i64,
    );

    if success {
        Ok(if msg.is_empty() {
            "Device restarted successfully.".to_string()
        } else {
            msg
        })
    } else {
        Err(if msg.is_empty() {
            "Windows refused to restart that device.".to_string()
        } else {
            msg
        })
    }
}

pub fn rescan_hardware_devices_impl(db: &DbState) -> Result<String, String> {
    if !is_current_process_elevated() {
        return Err("Administrator mode is required to rescan hardware devices.".to_string());
    }
    let start = Instant::now();
    let out = hidden_command("pnputil")
        .args(["/scan-devices"])
        .output()
        .map_err(|e| format!("Failed to run pnputil /scan-devices: {e}"))?;
    let success = out.status.success();
    let msg = if success {
        "Hardware device rescan completed.".to_string()
    } else {
        "Hardware device rescan returned a non-zero status.".to_string()
    };
    let _ = db.insert_audit_log(
        "USER",
        "rescan_hardware_devices",
        "TIER_2",
        "cmd=pnputil /scan-devices",
        &msg,
        success,
        start.elapsed().as_millis() as i64,
    );
    Ok(msg)
}

pub fn open_windows_update_optional_drivers_impl() -> Result<(), String> {
    hidden_command("explorer")
        .arg("ms-settings:windowsupdate-optionalupdates")
        .spawn()
        .map_err(|e| format!("Failed to open Windows Update: {e}"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. Winget Upgrade & Repair
// ---------------------------------------------------------------------------

pub fn winget_upgrade_package_impl(db: &DbState, raw_id: &str) -> Result<String, String> {
    let package_id = validate_winget_package_id(raw_id)?;
    let start = Instant::now();
    let out = hidden_command("winget")
        .args([
            "upgrade",
            "--id",
            &package_id,
            "--exact",
            "--silent",
            "--accept-package-agreements",
            "--accept-source-agreements",
        ])
        .output()
        .map_err(|e| format!("Failed to run winget: {e}"))?;

    let success = out.status.success();
    let result_msg = if success {
        format!("{package_id} was successfully updated via winget.")
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let snippet = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.lines().last().unwrap_or("Non-zero exit code")
        };
        format!("Update for {package_id} failed: {}", sanitize_user_path(snippet))
    };

    if success {
        let msg = tr_owned(
            format!("{package_id} was successfully updated via Winget."),
            format!("{package_id} berhasil diperbarui lewat Winget."),
        );
        let _ = db.insert_rollback_session(NewRollbackSession {
            trigger_title: tr_owned(
                format!("App Update: {package_id}"),
                format!("Update Aplikasi: {package_id}"),
            ),
            category: "winget".to_string(),
            summary_before_after: msg.clone(),
            saved_ram_mb: 0.0,
            saved_disk_mb: 0.0,
            actions_count: 1,
            snapshot_payload_json: serde_json::json!({ "packageId": package_id, "action": "upgrade" }).to_string(),
            restore_point_name: None,
            can_rollback: false,
        });
    }

    let _ = db.insert_audit_log(
        "USER",
        "winget_upgrade_package",
        "TIER_2",
        &format!("package_id={package_id}"),
        &result_msg,
        success,
        start.elapsed().as_millis() as i64,
    );

    if success {
        Ok(result_msg)
    } else {
        Err(result_msg)
    }
}

pub fn winget_repair_package_impl(db: &DbState, raw_id: &str) -> Result<String, String> {
    let package_id = validate_winget_package_id(raw_id)?;
    let start = Instant::now();
    let out = hidden_command("winget")
        .args([
            "repair",
            "--id",
            &package_id,
            "--exact",
            "--silent",
            "--accept-package-agreements",
            "--accept-source-agreements",
        ])
        .output()
        .map_err(|e| format!("Failed to run winget repair: {e}"))?;

    let success = out.status.success();
    let result_msg = if success {
        format!("Repair for {package_id} completed.")
    } else {
        format!("Package {package_id} does not support automatic repair or needs to be closed first.")
    };

    let _ = db.insert_audit_log(
        "USER",
        "winget_repair_package",
        "TIER_2",
        &format!("package_id={package_id}"),
        &result_msg,
        success,
        start.elapsed().as_millis() as i64,
    );

    if success {
        Ok(result_msg)
    } else {
        Err(result_msg)
    }
}

// ---------------------------------------------------------------------------
// 4. Power Plan Switcher (with SQLite Rollback GUID)
// ---------------------------------------------------------------------------

pub fn set_power_profile_impl(
    db: &DbState,
    actor: &str,
    guid_or_mode: &str,
    record_rollback: bool,
) -> Result<PowerPlanInfo, String> {
    let start = Instant::now();
    let plans = get_power_plans_impl();
    let prev_active = plans.iter().find(|p| p.active).cloned();

    let target = crate::platform::helper::resolve_power_plan_target(&plans, guid_or_mode)
        .cloned()
        .ok_or_else(|| {
            tr_owned(
                format!("Power profile '{guid_or_mode}' is not available on this device."),
                format!("Profil daya '{guid_or_mode}' tidak tersedia pada perangkat ini."),
            )
        })?;

    #[cfg(target_os = "windows")]
    let apply_result: Result<(), String> = hidden_command("powercfg")
        .args(["/setactive", &target.guid])
        .output()
        .map_err(|e| format!("Failed to run powercfg: {e}"))
        .and_then(|out| {
            if out.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "Windows failed to activate Power Plan {}.",
                    target.friendly_name
                ))
            }
        });

    #[cfg(target_os = "linux")]
    let apply_result: Result<(), String> =
        crate::platform::helper::call_set_power_profile(&target.guid).map(|_| ());

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    let apply_result: Result<(), String> =
        Err("Power profile switching is not supported on this platform.".to_string());

    if let Err(msg) = apply_result {
        let _ = db.insert_audit_log(
            actor,
            "set_power_profile",
            "TIER_2",
            &format!("target={}", target.guid),
            &msg,
            false,
            start.elapsed().as_millis() as i64,
        );
        return Err(msg);
    }

    let prev_label = prev_active
        .as_ref()
        .map(|p| p.friendly_name.clone())
        .unwrap_or_else(|| "Previous".to_string());
    let summary = format!("{prev_label} -> {}", target.friendly_name);

    if record_rollback && prev_active.as_ref().map(|p| p.guid.as_str()) != Some(&target.guid) {
        if let Some(prev) = prev_active {
            let _ = db.insert_rollback_session(NewRollbackSession {
                trigger_title: tr_owned(
                    format!("Power Plan Change: {}", target.friendly_name),
                    format!("Perubahan Power Plan: {}", target.friendly_name),
                ),
                category: "power_plan".to_string(),
                summary_before_after: summary.clone(),
                saved_ram_mb: 0.0,
                saved_disk_mb: 0.0,
                actions_count: 1,
                snapshot_payload_json: serde_json::json!({
                    "previousGuid": prev.guid,
                    "previousName": prev.friendly_name,
                    "newGuid": target.guid,
                })
                .to_string(),
                restore_point_name: None,
                can_rollback: true,
            });
        }
    }

    let _ = db.insert_audit_log(
        actor,
        "set_power_profile",
        "TIER_2",
        &format!("mode={guid_or_mode}"),
        &summary,
        true,
        start.elapsed().as_millis() as i64,
    );

    Ok(PowerPlanInfo {
        active: true,
        ..target
    })
}

// ---------------------------------------------------------------------------
// 5. Manual Windows System Restore Point
// ---------------------------------------------------------------------------

pub fn create_windows_restore_point_impl(
    db: &DbState,
    raw_description: &str,
) -> Result<String, String> {
    if !is_current_process_elevated() {
        return Err(tr(
            "Administrator Mode is required to create a Windows System Restore Point.",
            "Mode Administrator diperlukan untuk membuat Windows Restore Point.",
        )
        .to_string());
    }
    let clean_desc: String = raw_description
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        .take(64)
        .collect();
    let description = if clean_desc.is_empty() {
        "AegisPC Manual Checkpoint".to_string()
    } else {
        clean_desc
    };

    let start = Instant::now();
    let script = format!(
        r#"
$ErrorActionPreference = 'Stop'
Checkpoint-Computer -Description '{description}' -RestorePointType 'MODIFY_SETTINGS'
"#
    );

    let out = hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|e| format!("Failed to invoke Checkpoint-Computer: {e}"))?;

    if out.status.success() {
        let msg = tr_owned(
            format!("Windows Restore Point '{description}' created successfully."),
            format!("Windows Restore Point '{description}' berhasil dibuat."),
        );
        let _ = db.insert_rollback_session(NewRollbackSession {
            trigger_title: format!("Restore Point: {description}"),
            category: "restore_point".to_string(),
            summary_before_after: tr(
                "Windows system checkpoint saved for full recovery via System Restore.",
                "Checkpoint sistem Windows tersimpan untuk pemulihan penuh via System Restore.",
            )
            .to_string(),
            saved_ram_mb: 0.0,
            saved_disk_mb: 0.0,
            actions_count: 1,
            snapshot_payload_json: serde_json::json!({ "description": description }).to_string(),
            restore_point_name: Some(description.clone()),
            can_rollback: false,
        });
        let _ = db.insert_audit_log(
            "USER",
            "create_windows_restore_point",
            "TIER_2",
            &format!("description={description}"),
            &msg,
            true,
            start.elapsed().as_millis() as i64,
        );
        Ok(msg)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
        let friendly = if stderr.contains("disabled") || stderr.contains("protection") {
            tr(
                "System Protection is disabled on drive C:. Enable it in Control Panel -> System -> System Protection.",
                "System Protection sedang nonaktif pada drive C:. Aktifkan lewat Control Panel -> System -> System Protection.",
            )
        } else if stderr.contains("1440") || stderr.contains("frequency") || stderr.contains("24") {
            tr(
                "Windows limits Restore Point creation to once every 24 hours. Your previous Restore Point is still safe.",
                "Windows membatasi pembuatan Restore Point maksimal 1 kali setiap 24 jam. Restore Point sebelumnya masih aman.",
            )
        } else {
            tr(
                "Failed to create Restore Point. Ensure System Protection is enabled on C: and free disk space is available.",
                "Gagal membuat Restore Point. Pastikan System Protection di C: aktif dan ruang Disk mencukupi.",
            )
        };
        let _ = db.insert_audit_log(
            "USER",
            "create_windows_restore_point",
            "TIER_2",
            &format!("description={description}"),
            friendly,
            false,
            start.elapsed().as_millis() as i64,
        );
        Err(friendly.to_string())
    }
}

// ---------------------------------------------------------------------------
// 6. Rollback Executor (Backed by SQLite `rollback_sessions`)
// ---------------------------------------------------------------------------

pub fn execute_rollback_session_impl(db: &DbState, session_id: &str) -> Result<String, String> {
    let start = Instant::now();
    let Some(session) = db.get_rollback_session(session_id)? else {
        return Err("Rollback session not found in local database.".to_string());
    };
    if session.rolled_back {
        return Err("This session has already been rolled back.".to_string());
    }
    if !session.can_rollback {
        return Err("This session is permanent (cache cleanup) or has no automatic snapshot.".to_string());
    }

    let message = match session.category.as_str() {
        "power_plan" => {
            let parsed: serde_json::Value =
                serde_json::from_str(&session.snapshot_payload_json).unwrap_or_default();
            let Some(prev_guid) = parsed.get("previousGuid").and_then(|v| v.as_str()) else {
                return Err("Previous Power Plan GUID was not found in the snapshot.".to_string());
            };
            let prev_name = parsed
                .get("previousName")
                .and_then(|v| v.as_str())
                .unwrap_or("Previous Power Profile");
            #[cfg(target_os = "windows")]
            {
                let out = hidden_command("powercfg")
                    .args(["/setactive", prev_guid])
                    .output()
                    .map_err(|e| format!("Failed to restore Power Plan: {e}"))?;
                if !out.status.success() {
                    return Err("Windows failed to restore the previous Power Plan.".to_string());
                }
            }
            #[cfg(target_os = "linux")]
            {
                crate::platform::helper::call_set_power_profile(prev_guid)?;
            }
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            {
                return Err("Power profile rollback is not supported on this platform.".to_string());
            }
            tr_owned(
                format!("Power profile restored to {prev_name}."),
                format!("Profil daya berhasil dikembalikan ke {prev_name}."),
            )
        }
        "startup_item" => {
            let parsed: serde_json::Value =
                serde_json::from_str(&session.snapshot_payload_json).unwrap_or_default();
            let Some(item_id) = parsed.get("itemId").and_then(|v| v.as_str()) else {
                return Err("Startup item identifier was not found in the snapshot.".to_string());
            };
            let prev_enabled = parsed
                .get("previousEnabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            crate::monitor::startup_services::toggle_startup_app_impl(item_id, prev_enabled)?;
            tr_owned(
                format!(
                    "Startup entry '{item_id}' restored to {}.",
                    if prev_enabled { "enabled" } else { "disabled" }
                ),
                format!(
                    "Entri startup '{item_id}' dikembalikan ke {}.",
                    if prev_enabled { "aktif" } else { "nonaktif" }
                ),
            )
        }
        _ => {
            return Err(tr(
                "Automatic restore is not available for this session. No system changes were reverted.",
                "Pemulihan otomatis tidak tersedia untuk sesi ini. Tidak ada perubahan sistem yang dikembalikan.",
            )
            .to_string());
        }
    };

    db.mark_session_rolled_back(session_id)?;
    let _ = db.insert_audit_log(
        "USER",
        "execute_rollback_session",
        "TIER_2",
        &format!("session_id={session_id}, category={}", session.category),
        &message,
        true,
        start.elapsed().as_millis() as i64,
    );
    Ok(message)
}

// ---------------------------------------------------------------------------
// Tauri Commands (Tier-2 Mutating)
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn clean_temp_cache(
    db: tauri::State<'_, DbState>,
    target_ids: Vec<String>,
) -> Result<CleanCacheResult, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || clean_temp_cache_impl(&db_cloned, target_ids))
        .await
        .map_err(|e| format!("Clean cache task error: {e}"))
}

#[tauri::command]
pub async fn restart_problem_device(
    db: tauri::State<'_, DbState>,
    instance_id: String,
    device_class: String,
) -> Result<String, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        restart_problem_device_impl(&db_cloned, &instance_id, &device_class)
    })
    .await
    .map_err(|e| format!("Restart device task error: {e}"))?
}

#[tauri::command]
pub async fn rescan_hardware_devices(db: tauri::State<'_, DbState>) -> Result<String, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || rescan_hardware_devices_impl(&db_cloned))
        .await
        .map_err(|e| format!("Rescan devices task error: {e}"))?
}

#[tauri::command]
pub async fn open_windows_update_optional_drivers() -> Result<(), String> {
    tokio::task::spawn_blocking(open_windows_update_optional_drivers_impl)
        .await
        .map_err(|e| format!("Open Windows Update error: {e}"))?
}

#[tauri::command]
pub async fn winget_upgrade_package(
    db: tauri::State<'_, DbState>,
    package_id: String,
) -> Result<String, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || winget_upgrade_package_impl(&db_cloned, &package_id))
        .await
        .map_err(|e| format!("Winget upgrade task error: {e}"))?
}

#[tauri::command]
pub async fn winget_repair_package(
    db: tauri::State<'_, DbState>,
    package_id: String,
) -> Result<String, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || winget_repair_package_impl(&db_cloned, &package_id))
        .await
        .map_err(|e| format!("Winget repair task error: {e}"))?
}

#[tauri::command]
pub async fn set_power_profile(
    db: tauri::State<'_, DbState>,
    mode_or_guid: String,
) -> Result<PowerPlanInfo, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        set_power_profile_impl(&db_cloned, "USER", &mode_or_guid, true)
    })
    .await
    .map_err(|e| format!("Power profile task error: {e}"))?
}

#[tauri::command]
pub async fn create_windows_restore_point(
    db: tauri::State<'_, DbState>,
    description: String,
) -> Result<String, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || create_windows_restore_point_impl(&db_cloned, &description))
        .await
        .map_err(|e| format!("Restore point task error: {e}"))?
}

#[tauri::command]
pub async fn execute_rollback_session(
    db: tauri::State<'_, DbState>,
    session_id: String,
) -> Result<String, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || execute_rollback_session_impl(&db_cloned, &session_id))
        .await
        .map_err(|e| format!("Rollback task error: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::{clean_dir_contents_safe, validate_winget_package_id};
    #[cfg(not(target_os = "windows"))]
    use super::empty_xdg_trash_in;

    #[test]
    fn validates_winget_package_ids_strictly() {
        assert!(validate_winget_package_id("Figma.Figma").is_ok());
        assert!(validate_winget_package_id("Microsoft.VisualStudioCode").is_ok());
        assert!(validate_winget_package_id("7zip.7zip-x64_2").is_ok());

        // Reject shell injection vectors
        assert!(validate_winget_package_id("foo;whoami").is_err());
        assert!(validate_winget_package_id("foo & calc").is_err());
        assert!(validate_winget_package_id("foo|bar").is_err());
        assert!(validate_winget_package_id("foo bar").is_err());
        assert!(validate_winget_package_id("..\\evil").is_err());
        assert!(validate_winget_package_id("").is_err());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn clean_dir_skips_symlinks_without_touching_targets() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("aegis_clean_test_{}", uuid::Uuid::new_v4()));
        let cache = base.join("cache");
        let outside = base.join("outside");
        let subdir = cache.join("sub");
        std::fs::create_dir_all(&subdir).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let regular = cache.join("temp.bin");
        let nested = subdir.join("nested.bin");
        let secret = outside.join("keep.txt");
        std::fs::write(&regular, b"12345").unwrap();
        std::fs::write(&nested, b"abcdef").unwrap();
        std::fs::write(&secret, b"important").unwrap();
        symlink(&outside, cache.join("link_to_outside")).unwrap();
        symlink(&secret, cache.join("link_to_secret")).unwrap();

        let (freed, deleted, skipped) = clean_dir_contents_safe(&cache, true);
        assert_eq!(freed, 11);
        assert_eq!(deleted, 2);
        assert_eq!(skipped, 2);
        assert!(!regular.exists());
        assert!(!nested.exists());
        assert!(!subdir.exists());
        assert!(cache.exists(), "root cache dir must remain");
        assert!(secret.exists(), "symlink target must never be touched");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn empty_xdg_trash_removes_only_matching_trashinfo() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("aegis_trash_test_{}", uuid::Uuid::new_v4()));
        let files = base.join("files");
        let info = base.join("info");
        let outside = base.join("outside");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::create_dir_all(&info).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let target = outside.join("keep.txt");
        std::fs::write(&target, b"stay").unwrap();
        std::fs::write(files.join("old.txt"), b"hello").unwrap();
        std::fs::write(info.join("old.txt.trashinfo"), b"[Trash Info]\n").unwrap();
        symlink(&target, files.join("old_link")).unwrap();
        std::fs::write(info.join("old_link.trashinfo"), b"[Trash Info]\n").unwrap();
        // Unrelated metadata (e.g. item that was not deleted) must be preserved
        std::fs::write(info.join("other.txt.trashinfo"), b"[Trash Info]\n").unwrap();

        let (freed, deleted, skipped, ok) = empty_xdg_trash_in(&base);
        assert!(ok);
        assert_eq!(freed, 5);
        assert_eq!(deleted, 2);
        assert_eq!(skipped, 0);
        assert!(!files.join("old.txt").exists());
        assert!(!info.join("old.txt.trashinfo").exists());
        assert!(!files.join("old_link").exists());
        assert!(!info.join("old_link.trashinfo").exists());
        assert!(info.join("other.txt.trashinfo").exists());
        assert!(target.exists(), "target of trashed symlink must remain");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rollback_executor_enforces_missing_permanent_and_repeat_guards() {
        let db = crate::db::DbState::init_in_memory().expect("open in-memory db");

        assert!(super::execute_rollback_session_impl(&db, "missing-id").is_err());

        let perm = db
            .insert_rollback_session(crate::db::NewRollbackSession {
                trigger_title: "Cache Cleanup".to_string(),
                category: "cleaner".to_string(),
                summary_before_after: "Freed 10 MB".to_string(),
                saved_ram_mb: 0.0,
                saved_disk_mb: 10.0,
                actions_count: 1,
                snapshot_payload_json: "{}".to_string(),
                restore_point_name: None,
                can_rollback: false,
            })
            .expect("insert permanent session");
        assert!(super::execute_rollback_session_impl(&db, &perm.id).is_err());

        let bad_startup = db
            .insert_rollback_session(crate::db::NewRollbackSession {
                trigger_title: "Broken Startup Snapshot".to_string(),
                category: "startup_item".to_string(),
                summary_before_after: "bad snapshot".to_string(),
                saved_ram_mb: 0.0,
                saved_disk_mb: 0.0,
                actions_count: 1,
                snapshot_payload_json: "{}".to_string(),
                restore_point_name: None,
                can_rollback: true,
            })
            .expect("insert malformed startup session");
        assert!(super::execute_rollback_session_impl(&db, &bad_startup.id).is_err());

        let bad_power = db
            .insert_rollback_session(crate::db::NewRollbackSession {
                trigger_title: "Broken Power Snapshot".to_string(),
                category: "power_plan".to_string(),
                summary_before_after: "bad snapshot".to_string(),
                saved_ram_mb: 0.0,
                saved_disk_mb: 0.0,
                actions_count: 1,
                snapshot_payload_json: "{}".to_string(),
                restore_point_name: None,
                can_rollback: true,
            })
            .expect("insert malformed power session");
        assert!(super::execute_rollback_session_impl(&db, &bad_power.id).is_err());

        let unsupported = db
            .insert_rollback_session(crate::db::NewRollbackSession {
                trigger_title: "Unsupported Snapshot".to_string(),
                category: "other".to_string(),
                summary_before_after: "a -> b".to_string(),
                saved_ram_mb: 0.0,
                saved_disk_mb: 0.0,
                actions_count: 1,
                snapshot_payload_json: "{}".to_string(),
                restore_point_name: None,
                can_rollback: true,
            })
            .expect("insert unsupported session");
        // v1.2 must never claim success for a category it did not restore.
        assert!(super::execute_rollback_session_impl(&db, &unsupported.id).is_err());

        let rolled = db
            .insert_rollback_session(crate::db::NewRollbackSession {
                trigger_title: "Already Rolled Back".to_string(),
                category: "other".to_string(),
                summary_before_after: "a -> b".to_string(),
                saved_ram_mb: 0.0,
                saved_disk_mb: 0.0,
                actions_count: 1,
                snapshot_payload_json: "{}".to_string(),
                restore_point_name: None,
                can_rollback: true,
            })
            .expect("insert rolled-back session");
        db.mark_session_rolled_back(&rolled.id).expect("mark rolled back");
        let err = super::execute_rollback_session_impl(&db, &rolled.id)
            .expect_err("repeating rollback must fail");
        assert!(err.contains("already been rolled back"));
    }

    #[test]
    fn cleanup_refuses_reparse_or_missing_roots_safely() {
        let missing = std::path::Path::new(r"C:\Windows\Temp\aegis-missing-cleanup-root-xyz");
        let (bytes, deleted, skipped) = super::clean_dir_contents_safe(missing, true);
        assert_eq!((bytes, deleted, skipped), (0, 0, 0));
    }
}
