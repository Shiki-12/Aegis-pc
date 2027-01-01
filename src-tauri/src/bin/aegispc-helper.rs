//! AegisPC privileged Linux helper daemon (`com.aegispc.Helper1`).
//!
//! Security model:
//! - Activated on the system D-Bus as `root` via polkit/D-Bus activation.
//! - Exposes ONLY four narrow, typed operations (NO generic shell/command RPC):
//!   1. `ReadDmiMemory(interactive)` -> `(memory_stdout, array_stdout)`
//!   2. `SetPowerProfile(profile)` -> `String`
//!   3. `ControlService(unit, action)` -> `String`
//!   4. `FlushDns()` -> `String`
//! - Every method independently verifies caller identity and polkit authorization
//!   (`org.freedesktop.PolicyKit1.Authority.CheckAuthorization`) and re-validates
//!   all arguments before invoking fixed absolute executable paths with a cleared
//!   environment.

#[cfg(target_os = "linux")]
mod linux_helper {
    use aegis_pc_lib::platform::helper::{
        resolve_existing_abs_path, validate_power_profile_name, validate_systemd_action,
        validate_systemd_unit_name, validate_value_in_allowlist, HELPER_BUS_NAME,
        HELPER_OBJECT_PATH, POLKIT_ACTION_CONTROL_SERVICE, POLKIT_ACTION_FLUSH_DNS,
        POLKIT_ACTION_READ_DMI, POLKIT_ACTION_SET_POWER_PROFILE,
    };
    use std::collections::HashMap;
    use std::io::Read;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    use zbus::fdo;
    use zbus::message::Header;
    use zbus::zvariant::Value;
    use zbus::{interface, Connection};

    const DMIDECODE_PATHS: &[&str] = &["/usr/sbin/dmidecode", "/sbin/dmidecode", "/usr/bin/dmidecode"];
    const TUNED_ADM_PATHS: &[&str] = &["/usr/sbin/tuned-adm", "/usr/bin/tuned-adm"];
    const POWERPROFILESCTL_PATHS: &[&str] = &["/usr/bin/powerprofilesctl"];
    const SYSTEMCTL_PATHS: &[&str] = &["/usr/bin/systemctl", "/bin/systemctl"];
    const RESOLVECTL_PATHS: &[&str] = &["/usr/bin/resolvectl", "/bin/resolvectl"];
    const SYSTEMD_RESOLVE_PATHS: &[&str] = &["/usr/bin/systemd-resolve"];
    const NSCD_PATHS: &[&str] = &["/usr/sbin/nscd", "/usr/bin/nscd"];

    const ACPI_PROFILE_PATH: &str = "/sys/firmware/acpi/platform_profile";
    const ACPI_CHOICES_PATH: &str = "/sys/firmware/acpi/platform_profile_choices";

    const POLKIT_ALLOW_USER_INTERACTION: u32 = 1;
    const MAX_STDERR_CHARS: usize = 240;
    const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);

    pub(crate) fn caller_uid_is_allowed(uid: u32) -> bool {
        uid != 0
    }

    pub(crate) fn sanitize_cmd_stderr(raw: &[u8]) -> String {
        let trimmed = String::from_utf8_lossy(raw)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if trimmed.len() <= MAX_STDERR_CHARS {
            trimmed
        } else {
            let mut end = MAX_STDERR_CHARS;
            while !trimmed.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}...", &trimmed[..end])
        }
    }

    fn read_pipe(pipe: Option<impl Read>) -> Vec<u8> {
        let mut buf = Vec::new();
        if let Some(mut reader) = pipe {
            let _ = reader.read_to_end(&mut buf);
        }
        buf
    }

    fn run_fixed_cmd_blocking(
        path: &'static str,
        args: Vec<String>,
    ) -> std::result::Result<std::process::Output, String> {
        let mut child = Command::new(path)
            .args(&args)
            .env_clear()
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to execute {path}: {e}"))?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stdout_handle = std::thread::spawn(move || read_pipe(stdout));
        let stderr_handle = std::thread::spawn(move || read_pipe(stderr));
        let started = Instant::now();

        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() >= COMMAND_TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    return Err(format!(
                        "{path} timed out after {}s.",
                        COMMAND_TIMEOUT.as_secs()
                    ));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    return Err(format!("Failed to wait for {path}: {e}"));
                }
            }
        };

        Ok(std::process::Output {
            status,
            stdout: stdout_handle.join().unwrap_or_default(),
            stderr: stderr_handle.join().unwrap_or_default(),
        })
    }

    async fn run_fixed_cmd(
        path: &'static str,
        args: Vec<String>,
    ) -> std::result::Result<std::process::Output, String> {
        tokio::task::spawn_blocking(move || run_fixed_cmd_blocking(path, args))
            .await
            .map_err(|e| format!("Helper worker task failed for {path}: {e}"))?
    }

    async fn authorize_caller(
        connection: &Connection,
        header: &Header<'_>,
        action_id: &str,
        allow_interaction: bool,
    ) -> fdo::Result<u32> {
        let sender = header
            .sender()
            .ok_or_else(|| fdo::Error::AccessDenied("Missing D-Bus caller identity.".to_string()))?;
        let sender_name = sender.as_str();

        // Confirm the caller resolves to a valid UNIX UID on the system bus.
        let uid_reply = connection
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetConnectionUnixUser",
                &(sender_name,),
            )
            .await
            .map_err(|e| fdo::Error::AccessDenied(format!("Failed to resolve caller UID: {e}")))?;
        let caller_uid: u32 = uid_reply
            .body()
            .deserialize()
            .map_err(|e| fdo::Error::AccessDenied(format!("Invalid caller UID response: {e}")))?;
        if !caller_uid_is_allowed(caller_uid) {
            return Err(fdo::Error::AccessDenied(
                "Root callers are not accepted; the AegisPC GUI must run as a desktop user."
                    .to_string(),
            ));
        }

        let mut subject_details: HashMap<&str, Value<'_>> = HashMap::new();
        subject_details.insert("name", Value::from(sender_name));
        let subject = ("system-bus-name", subject_details);
        let details: HashMap<&str, &str> = HashMap::new();
        let flags = if allow_interaction {
            POLKIT_ALLOW_USER_INTERACTION
        } else {
            0
        };

        let auth_reply = connection
            .call_method(
                Some("org.freedesktop.PolicyKit1"),
                "/org/freedesktop/PolicyKit1/Authority",
                Some("org.freedesktop.PolicyKit1.Authority"),
                "CheckAuthorization",
                &(subject, action_id, details, flags, ""),
            )
            .await
            .map_err(|e| {
                fdo::Error::AccessDenied(format!("Polkit authorization check failed: {e}"))
            })?;

        let (is_authorized, _is_challenge, _details): (bool, bool, HashMap<String, String>) =
            auth_reply.body().deserialize().map_err(|e| {
                fdo::Error::AccessDenied(format!("Invalid polkit authorization response: {e}"))
            })?;

        if !is_authorized {
            return Err(fdo::Error::AccessDenied(format!(
                "Caller UID {caller_uid} is not authorized for '{action_id}'."
            )));
        }
        Ok(caller_uid)
    }

    struct HelperService;

    #[interface(name = "com.aegispc.Helper1")]
    impl HelperService {
        async fn read_dmi_memory(
            &self,
            interactive: bool,
            #[zbus(connection)] connection: &Connection,
            #[zbus(header)] header: Header<'_>,
        ) -> fdo::Result<(String, String)> {
            authorize_caller(connection, &header, POLKIT_ACTION_READ_DMI, interactive).await?;
            let dmidecode = resolve_existing_abs_path(DMIDECODE_PATHS)
                .ok_or_else(|| fdo::Error::Failed("dmidecode binary is not installed.".to_string()))?;

            let mem_out = run_fixed_cmd(dmidecode, vec!["-t".to_string(), "memory".to_string()])
                .await
                .map_err(fdo::Error::Failed)?;
            if !mem_out.status.success() {
                let stderr = sanitize_cmd_stderr(&mem_out.stderr);
                return Err(fdo::Error::Failed(if stderr.is_empty() {
                    "dmidecode -t memory failed.".to_string()
                } else {
                    format!("dmidecode -t memory failed: {stderr}")
                }));
            }
            let arr_out = run_fixed_cmd(dmidecode, vec!["-t".to_string(), "16".to_string()])
                .await
                .map_err(fdo::Error::Failed)?;
            let arr_text = if arr_out.status.success() {
                String::from_utf8_lossy(&arr_out.stdout).into_owned()
            } else {
                String::new()
            };

            Ok((
                String::from_utf8_lossy(&mem_out.stdout).into_owned(),
                arr_text,
            ))
        }

        async fn set_power_profile(
            &self,
            profile: &str,
            #[zbus(connection)] connection: &Connection,
            #[zbus(header)] header: Header<'_>,
        ) -> fdo::Result<String> {
            let clean_profile =
                validate_power_profile_name(profile).map_err(fdo::Error::InvalidArgs)?;
            authorize_caller(connection, &header, POLKIT_ACTION_SET_POWER_PROFILE, true).await?;

            let mut last_err = String::new();

            // 1. Prefer tuned-adm when available
            if let Some(tuned_adm) = resolve_existing_abs_path(TUNED_ADM_PATHS) {
                let out = run_fixed_cmd(
                    tuned_adm,
                    vec!["profile".to_string(), clean_profile.clone()],
                )
                .await
                .map_err(fdo::Error::Failed)?;
                if out.status.success() {
                    return Ok(format!("Switched tuned profile to '{clean_profile}'."));
                }
                let stderr = sanitize_cmd_stderr(&out.stderr);
                if !stderr.is_empty() {
                    last_err = format!("tuned-adm: {stderr}");
                }
            }

            // 2. Try powerprofilesctl
            if let Some(ppd) = resolve_existing_abs_path(POWERPROFILESCTL_PATHS) {
                let out =
                    run_fixed_cmd(ppd, vec!["set".to_string(), clean_profile.clone()])
                        .await
                        .map_err(fdo::Error::Failed)?;
                if out.status.success() {
                    return Ok(format!("Switched power profile to '{clean_profile}'."));
                }
                let stderr = sanitize_cmd_stderr(&out.stderr);
                if !stderr.is_empty() {
                    last_err = format!("powerprofilesctl: {stderr}");
                }
            }

            // 3. Fallback to kernel ACPI platform_profile only if value is in choices allowlist
            if Path::new(ACPI_CHOICES_PATH).exists() && Path::new(ACPI_PROFILE_PATH).exists() {
                let choices = std::fs::read_to_string(ACPI_CHOICES_PATH)
                    .map_err(|e| fdo::Error::Failed(format!("Failed to read ACPI choices: {e}")))?;
                let validated = validate_value_in_allowlist(&clean_profile, &choices)
                    .map_err(fdo::Error::InvalidArgs)?;
                std::fs::write(ACPI_PROFILE_PATH, format!("{validated}\n"))
                    .map_err(|e| fdo::Error::Failed(format!("Failed to write ACPI profile: {e}")))?;
                return Ok(format!("Switched ACPI platform profile to '{validated}'."));
            }

            // 4. Fallback to cpufreq scaling_governor only if value is in available governors list
            let gov_choices_path =
                "/sys/devices/system/cpu/cpu0/cpufreq/scaling_available_governors";
            if Path::new(gov_choices_path).exists() {
                let choices = std::fs::read_to_string(gov_choices_path).map_err(|e| {
                    fdo::Error::Failed(format!("Failed to read cpufreq governors: {e}"))
                })?;
                let validated = validate_value_in_allowlist(&clean_profile, &choices)
                    .map_err(fdo::Error::InvalidArgs)?;
                let mut updated = 0usize;
                if let Ok(entries) = std::fs::read_dir("/sys/devices/system/cpu") {
                    for entry in entries.flatten() {
                        let name = entry.file_name();
                        let name_str = name.to_string_lossy();
                        if name_str.len() <= 3
                            || !name_str.starts_with("cpu")
                            || !name_str[3..].chars().all(|c| c.is_ascii_digit())
                        {
                            continue;
                        }
                        let gov_path = entry.path().join("cpufreq/scaling_governor");
                        if gov_path.exists()
                            && std::fs::write(&gov_path, format!("{validated}\n")).is_ok()
                        {
                            updated += 1;
                        }
                    }
                }
                if updated > 0 {
                    return Ok(format!(
                        "Switched CPU scaling governor to '{validated}' across {updated} core(s)."
                    ));
                }
            }

            if last_err.is_empty() {
                Err(fdo::Error::Failed(format!(
                    "No supported Linux power-profile backend accepted '{clean_profile}'."
                )))
            } else {
                Err(fdo::Error::Failed(format!(
                    "No supported Linux power-profile backend accepted '{clean_profile}' ({last_err})."
                )))
            }
        }

        async fn control_service(
            &self,
            unit: &str,
            action: &str,
            #[zbus(connection)] connection: &Connection,
            #[zbus(header)] header: Header<'_>,
        ) -> fdo::Result<String> {
            let clean_unit =
                validate_systemd_unit_name(unit).map_err(fdo::Error::InvalidArgs)?;
            let clean_action =
                validate_systemd_action(action).map_err(fdo::Error::InvalidArgs)?;
            authorize_caller(connection, &header, POLKIT_ACTION_CONTROL_SERVICE, true).await?;

            let systemctl = resolve_existing_abs_path(SYSTEMCTL_PATHS)
                .ok_or_else(|| fdo::Error::Failed("systemctl binary is not installed.".to_string()))?;
            let out = run_fixed_cmd(
                systemctl,
                vec![clean_action.to_string(), "--".to_string(), clean_unit.clone()],
            )
            .await
            .map_err(fdo::Error::Failed)?;
            if out.status.success() {
                Ok(format!("Service '{clean_unit}' action '{clean_action}' completed."))
            } else {
                let stderr = sanitize_cmd_stderr(&out.stderr);
                Err(fdo::Error::Failed(format!(
                    "systemctl {clean_action} {clean_unit} failed: {stderr}"
                )))
            }
        }

        async fn flush_dns(
            &self,
            #[zbus(connection)] connection: &Connection,
            #[zbus(header)] header: Header<'_>,
        ) -> fdo::Result<String> {
            authorize_caller(connection, &header, POLKIT_ACTION_FLUSH_DNS, true).await?;

            if let Some(resolvectl) = resolve_existing_abs_path(RESOLVECTL_PATHS) {
                let out = run_fixed_cmd(resolvectl, vec!["flush-caches".to_string()])
                    .await
                    .map_err(fdo::Error::Failed)?;
                if out.status.success() {
                    return Ok("System DNS cache flushed via resolvectl.".to_string());
                }
            }
            if let Some(sd_resolve) = resolve_existing_abs_path(SYSTEMD_RESOLVE_PATHS) {
                let out = run_fixed_cmd(sd_resolve, vec!["--flush-caches".to_string()])
                    .await
                    .map_err(fdo::Error::Failed)?;
                if out.status.success() {
                    return Ok("System DNS cache flushed via systemd-resolve.".to_string());
                }
            }
            if let Some(nscd) = resolve_existing_abs_path(NSCD_PATHS) {
                let out = run_fixed_cmd(nscd, vec!["-i".to_string(), "hosts".to_string()])
                    .await
                    .map_err(fdo::Error::Failed)?;
                if out.status.success() {
                    return Ok("Host cache flushed via nscd.".to_string());
                }
            }

            Err(fdo::Error::Failed(
                "No supported DNS cache flush backend (resolvectl/systemd-resolve/nscd) succeeded."
                    .to_string(),
            ))
        }
    }

    pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
        let _connection = zbus::connection::Builder::system()?
            .name(HELPER_BUS_NAME)?
            .serve_at(HELPER_OBJECT_PATH, HelperService)?
            .build()
            .await?;

        let mut sigterm =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(err) = linux_helper::run().await {
        eprintln!("aegispc-helper failed: {err}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("aegispc-helper is only supported on Linux.");
    std::process::exit(1);
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::linux_helper::{caller_uid_is_allowed, sanitize_cmd_stderr};

    #[test]
    fn sanitizes_and_truncates_helper_stderr() {
        let short = sanitize_cmd_stderr(b"  line one\n\n  line two  \n");
        assert_eq!(short, "line one line two");

        let long_raw = "x".repeat(400);
        let truncated = sanitize_cmd_stderr(long_raw.as_bytes());
        assert!(truncated.ends_with("..."));
        assert_eq!(truncated.len(), 243);
    }

    #[test]
    fn sanitizes_invalid_utf8_and_empty_helper_stderr() {
        assert_eq!(sanitize_cmd_stderr(b""), "");
        let invalid = sanitize_cmd_stderr(&[0xff, b'o', b'k', b'\n', 0xfe]);
        assert!(invalid.contains("ok"));
        assert!(!invalid.contains('\n'));
    }

    #[test]
    fn rejects_root_helper_callers() {
        assert!(!caller_uid_is_allowed(0));
        assert!(caller_uid_is_allowed(1000));
        assert!(caller_uid_is_allowed(u32::MAX));
    }
}
