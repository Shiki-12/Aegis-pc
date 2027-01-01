# AegisPC Linux Support Plan

> **Status:** Phase 5 In Progress (Phase 0-3 Complete; Phase 4 packaging landed, signed release blocked on secrets)
> **Scope:** Native Linux desktop support for AegisPC (Tauri v2 + Rust), while keeping Windows as the reference platform.
> **Branch:** `linux-support`
> **Next:** Configure GitHub Actions signing/attestation secrets for `.github/workflows/linux-release.yml`; Ubuntu/Debian desktop smoke test; remaining product decisions in §9

## 1. Goals & Non-Goals

### Goals
- Build, test, and package AegisPC natively on Linux (x86_64 first, Wayland + X11).
- Keep the Windows build intact: no Linux-only changes may regress Windows behavior.
- Remove Windows-only dependencies from the Linux dependency graph (`windows` crate, Win32/DWM code paths stay behind `cfg(target_os = "windows")`).
- Preserve the product's core safety model: read-only diagnostics by default, Human-in-the-Loop (HITL) approval for mutations, single-use approval tokens, audit logs, and rollback where feasible.
- Prefer native Linux interfaces (`/proc`, `/sys`, systemd D-Bus, logind, UPower, polkit, XDG paths) over translating PowerShell/Windows behavior.

### Non-Goals (for v1 Linux support)
- Running the GUI as `root` (WebKitGTK/Wayland sessions are not designed for root; instead use a small privileged helper).
- Byte-for-byte parity with Windows-only subsystems (Mica/DWM, Task Scheduler, Windows Restore Points, WMI, Win32 EStats, `EmptyWorkingSet`, PowerShell AST harness).
- Windows support removal or a single unified "lowest common denominator" command layer.
- Supporting every distribution/DE in the first release; initial targets are Fedora (Workstation/KDE) and Ubuntu LTS (GNOME), systemd-based, x86_64.

## 2. Current Baseline (Setup Completed)

The project now compiles and runs its Rust unit tests on Linux:

- `src-tauri/Cargo.toml`: `windows` and `window-vibrancy` moved to `[target.'cfg(target_os = "windows")'.dependencies]`.
- `src-tauri/src/monitor/processes.rs`: added a non-Windows `read_physical_memory_bytes()` implementation using `sysinfo` so the library compiles on Linux.
- `src-tauri/tauri.linux.conf.json`: platform bundle override (`deb`, `appimage`) so Linux builds do not request NSIS/MSI.
- Verified on Fedora 45 with Rust 1.100:
  - `cargo check --lib --bins --tests` passes for `src-tauri`.
  - `cargo test --lib` passes (`66 passed`).
  - `npx tsc --noEmit` and `npm run build` pass.
- `.env` was created locally from `.env.example` (ignored by git).

### Linux system prerequisites (Tauri v2)
Install the WebKitGTK/GTK development stack before building:

```bash
# Fedora
sudo dnf install webkit2gtk4.1-devel gtk3-devel libsoup3-devel \
  librsvg2-devel openssl-devel libayatana-appindicator-gtk3-devel

# Debian / Ubuntu
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

At runtime, tray icons use AppIndicator (`libayatana-appindicator3`); GNOME requires an AppIndicator extension (or a fallback tray behavior).

### Current Linux behavior (compilation stubs)
Most Windows modules already have `#[cfg(not(target_os = "windows"))]` stubs. On Linux today:
- Core telemetry partially works (`sysinfo`), but daemon memory uses `read_windows_memory()` returning `0`, performance memory/commit return `0`, and the system drive lookup prefers `C:\` (falls back to the first disk).
- Process list, hardware profile, network, thermal, startup/services, tools, elevation, autostart, hotkeys, credential protection, and notifications are stubbed, empty, or Windows-only.
- Frontend copy and several UI actions still assume Windows (`C:\...`, `.exe`, "Windows Live", "Restart as Administrator", etc.).

## 3. Architecture Strategy

### 3.1 Consolidate platform boundaries
Existing `#[cfg]` switches work for compilation but will become hard to maintain. Introduce a small platform layer and keep OS-specific code in clearly named modules:

```text
src-tauri/src/
├── platform/
│   ├── mod.rs          # PlatformInfo, Capabilities, shared traits/helpers
│   ├── paths.rs        # XDG / AppData path resolution (user vs elevated)
│   ├── privilege.rs    # is_elevated(), elevation mechanism, helper status
│   ├── autostart.rs    # Windows registry/task vs XDG autostart / systemd user
│   ├── hotkeys.rs      # Win32 RegisterHotKey vs X11/portal shortcuts
│   ├── shell.rs        # no-window execution vs argv-only safe command runner
│   ├── notify.rs       # native toast vs freedesktop notifications
│   └── ...
├── monitor/            # Keep public commands/DTOs; cfg-dispatch internals
├── tools/              # Agent & maintenance tools; platform-neutral names
└── helper/             # Linux privileged helper (Phase 3)
```

Rules:
- Public Tauri commands, JSON field names, and frontend contracts stay stable.
- New cross-platform fields are additive and optional/serde-defaulted.
- OS-specific crates only appear under `[target.'cfg(target_os = "windows")'.dependencies]` or `[target.'cfg(target_os = "linux")'.dependencies]`.
- No spawning through a shell (`sh -c`) with interpolated user/LLM input. Use argv arrays with validated arguments and timeouts.

### 3.2 Capability-driven frontend
Add platform info to `BootstrapStatus` / `PrivilegeStatus` (e.g. `platform: "linux" | "windows"`, `distro`, `sessionType: "wayland" | "x11"`, `elevationMethod`, `capabilities: { nativeMica, systemServices, winget, ... }`). The UI should decide what to show from capabilities, not `platform === "windows"` string checks or hardcoded labels. Keep existing fields like `isWindows11` / `supportsNativeMica` for backward compatibility.

### 3.3 Linux privilege model (critical design decision)
Do **not** run the Tauri/WebKitGTK GUI as root and do **not** implement "restart as root" via `pkexec aegis-pc` as the primary model. Instead:
1. GUI runs as the logged-in user.
2. Privileged actions go through a narrow privileged helper (D-Bus service `com.aegispc.Helper1`, bus name owned by root, started on demand via D-Bus activation) with explicit, typed methods (no generic "run command" RPC unless strictly validated and approval-token-bound).
3. Authorization uses polkit actions per risk level (e.g. `com.aegispc.helper.clean-system-cache`, `...control-service`), installed in `/usr/share/polkit-1/actions/`. The helper identifies the caller by D-Bus unique name/UID and validates arguments.
4. The existing HITL `approval_token` stays enforced in the Rust core before any helper call. Every mutation is audited.
5. Phase 1–2 work must remain fully functional read-only without the helper installed.

Fallback before the helper exists: `pkexec` only for one-shot well-tested subcommands, never for the GUI itself. `privilege::is_current_process_elevated()` on Linux becomes `geteuid() == 0` or "helper reachable + authorized"; do not infer admin from root GUI.

## 4. Windows → Linux Feature Mapping

| Area | Windows implementation | Linux implementation | Crates / interfaces | Phase |
| :--- | :--- | :--- | :--- | :--- |
| Paths & DB | `%APPDATA%\AegisPC` via `dirs` | XDG: config `~/.config/AegisPC`, data `~/.local/share/AegisPC` (`aegis.db`), cache `~/.cache/AegisPC`; set file modes `0600`/`0700` | `dirs` (already), std `PermissionsExt` | 1 |
| Privilege detection | `TokenElevation` | `geteuid() == 0`, session type, helper availability | `rustix` / `nix` | 1 |
| Elevation / restart as admin | `ShellExecuteW "runas"` | No root GUI restart; "Enable Admin Features" starts/authorizes helper via polkit; manual `pkexec` fallback for install | `zbus`, polkit | 3 |
| Single instance | Named mutex + Win32 focus | Already covered by `tauri-plugin-single-instance` D-Bus on Linux; remove Windows-only handover reliance on Linux | existing plugin | 1 |
| System tray | Win32 tray | Tauri tray via AppIndicator; document GNOME extension requirement | `tray-icon`/AppIndicator | 1 |
| Window glass / Mica | DWM + `window-vibrancy` | Transparent WebView + CSS glass; optional compositor blur (KDE KWin, Hyprland) best-effort; `supportsNativeMica=false`; fix UI corner logic via capability | tauri window APIs, optional D-Bus | 2 |
| Global hotkeys | `RegisterHotKey` message thread | X11: `global-hotkey`/XGrabKey; Wayland: XDG Desktop Portal `GlobalShortcuts` where supported; otherwise in-app shortcuts only | `global-hotkey`, `ashpd`/`zbus` | 2 |
| Notifications | Plugin + Windows toast XML | `tauri-plugin-notification` (notify-rust/D-Bus) already works; no toast XML path | existing plugin | 1 |
| Telemetry daemon | `GlobalMemoryStatusEx`, Drive `C:` | `sysinfo` + `/proc/meminfo` (`MemAvailable`), `/proc/uptime`, root mount `/`; refresh CPU; health thresholds unchanged | `sysinfo`, procfs parsing | 1 |
| Performance detail | Win32 memory/commit + GPU WMI | `/proc/meminfo` (MemTotal, MemAvailable, CommitLimit/Committed_AS), `/proc/diskstats` or sysinfo disks, GPU via `/sys/class/drm`, `nvidia-smi`, `lspci` | `sysinfo` + sysfs | 1–2 |
| Processes | `sysinfo` + Win32 metadata | Keep `sysinfo`; grouping/descriptions for Linux apps; exe path from `/proc/<pid>/exe`; `open_process_location` via DBus `FileManager1.ShowItems` or `xdg-open` on parent; protect critical Linux processes (see §5) | `sysinfo`, `zbus`/`xdg-open` | 1–2 |
| RAM trim | `EmptyWorkingSet` | No safe general equivalent. Optional Phase 4: cgroup v2 `memory.reclaim` for delegated user scopes, or `process_madvise(MADV_PAGEOUT)` where permitted. Do not use `/proc/sys/vm/drop_caches` by default | libc/rustix | 4 |
| Network connections | `GetExtendedTcpTable` / UDP table | Parse `/proc/net/tcp`, `tcp6`, `udp`, `udp6`, `unix`; map socket inode → PID via `/proc/<pid>/fd`; IPv4/IPv6; count per PID | std + proc parsing | 2 |
| Per-app bandwidth | Win32 TCP EStats / IO counters | Phase 2: approximate via `/proc/<pid>/io` + connection weights (parity fallback). Phase 4: optional eBPF/`bpftrace` agent for accurate per-socket bytes (requires privileges/kernel BTF) | sysinfo, optional eBPF | 2 / 4 |
| Thermal & power | WMI/ACPI/OpenHardwareMonitor + `GetSystemPowerStatus` | `sysinfo::Components` (`/sys/class/hwmon`, `/sys/class/thermal`), NVMe SMART via sysfs/`smartctl`, battery/AC via `/sys/class/power_supply` (or UPower D-Bus), power mode via `power-profiles-daemon` (`powerprofilesctl`), `tuned-adm`, or `cpupower` | sysinfo, sysfs, `zbus`, CLI queries | 2 |
| Hardware profile | Registry + CIM/PowerShell | `/etc/os-release`, `/sys/class/dmi/id/*`, `/proc/cpuinfo`, `/proc/meminfo`, `lsblk -J`/sysfs, `/sys/class/drm`, `lspci`/`lscpu` optional, `/sys/class/power_supply`, `ip -j` or netlink; `dmidecode` only when root | std/sysfs, optional CLI | 2 |
| Startup apps | Registry Run + Startup folder | XDG autostart: `~/.config/autostart/*.desktop`, `/etc/xdg/autostart/*.desktop`; enable/disable via `Hidden=true` override in user dir (no root needed for user entries); systemd user units (`~/.config/systemd/user`) | std/ini parsing | 2 |
| Services | Win32 SCM | systemd: D-Bus `org.freedesktop.systemd1` for list/show (`systemctl show` read-only fallback); mutations via helper + polkit; protect critical units (see §5) | `zbus` / `systemctl` argv | 2 (read) / 3 (control) |
| App autostart on boot | HKCU Run + Task Scheduler | Write `~/.config/autostart/com.aegispc.app.desktop` with `--minimized`; optional systemd user service if background helper desired; respect disabled state (`Hidden=true`) | desktop entry | 1–2 |
| Credential storage | DPAPI `v2:dpapi:` | Secret Service via `keyring` crate (GNOME Keyring/KWallet via D-Bus); prefix `v3:secret-service:`; fallback `0600` file only with explicit prefix and clear warning; keep reading legacy `v1`? (XOR is not secure — migrate on login or discard for Linux) | `keyring` | 2 |
| Path masking | `C:\Users\<USER>` | Also mask `/home/<user>`, `/root`, `/run/user/<uid>`; preserve existing Windows masking/tests | `sanitize_user_path` | 1 |
| Shell / AI diagnostics | PowerShell static guard + AST parser | Do not port PowerShell. Replace with native Rust read-only probes and optional `run_readonly_diag` using strict argv allowlist (`journalctl`, `systemctl show`, `ip`, `ss`, `lsblk`, `df`, `uname`, `lscpu`, `lspci`, `smartctl`), no shell metacharacters, no pipes/subshells, 15s timeout, secret-path denylist, UTF-8 truncation. Tool names become platform capability-mapped | `Command::new` argv only | 2–3 |
| Tier-2 AI actions | `run_pwsh_command` + winget/restore point/device | Linux action catalog: `clean_cache`, `terminate_user_process`, `disable_startup_item`, `set_power_profile`, `manage_systemd_unit`, `flush_dns` (systemd-resolved), `restart_network_manager` etc. All HITL + approval token + audit; no arbitrary shell initially | Rust actions + helper | 3 |
| Maintenance: cache cleaner | Win32/known AppData paths | XDG `~/.cache`, `~/.thumbnails`, trash, browser caches (never cookies/logins/passwords), user Flatpak cache, optional package caches via helper; move to trash or record manifest for rollback where safe | std/XDG | 2–3 |
| Crash & error timeline | Windows Event Log | `journalctl --since "48 hours ago" -p warning..emerg --output=json` (argv, timeout), `coredumpctl list`, sanitize paths, map common systemd/segfault codes | `journalctl` | 2 |
| Driver/firmware health | PnP/WHQL links | `fwupdmgr get-devices --json` read-only (if installed), `/sys` device info, vendor support links; no claim of "driver updates" if unavailable | `fwupdmgr` | 2–3 |
| Driver repairs | PnP device restart/rescan | Windows-specific actions hidden on Linux; Linux equivalents deferred (udevadm trigger/reload, module reload) only through helper | helper | 4 |
| Restore points / rollback | Windows System Restore | Snapshot modified config files before mutation into rollback store + `snapper`/`etckeeper`/btrfs integration if detected; never pretend a full system restore point exists | Rust + DB | 3 |
| Power plans | `powercfg` | `powerprofilesctl` (preferred), `tuned-adm profile`, or `cpupower frequency-set` with saved previous profile for rollback; unsupported if none present | CLI argv | 2 (read) / 3 (set) |
| Remote/Fleet lock screen | `LockWorkStation` | logind D-Bus `org.freedesktop.login1.Session.Lock` (via user session bus) — no root required; fallback `loginctl lock-session` | `zbus` | 3 |
| Fleet/remote features (HTTP/TCP/UDP, discovery, SSE) | Cross-platform already | Works as-is; verify firewall prompts/docs (ufw/firewalld) and bind behavior | existing | 1 |
| Updater & packaging | NSIS/MSI + signed updater | Bundles: AppImage (auto-update supported by Tauri updater), `.deb`, `.rpm` via Tauri; AppImage is primary auto-update channel; generate `latest.json` with `linux-x86_64`; include `.desktop`, PNG icons, AppStream metainfo, polkit policy/helper packaging | existing updater + tauri bundle | 4 |
| Double-click / installer UX | NSIS/MSI hooks | `.deb`/`.rpm` system integration; AppImage desktop integration via `tauri-plugin` or documented; no uninstaller exe (`updater::launch_uninstaller` becomes package-manager instructions) | packaging | 4 |

## 5. Linux Safety & Security Details

### Protected processes (deny termination by default)
Maintain a Linux denylist in `tools/denylist.rs` alongside the Windows one: `systemd` (PID 1), `init`, `kthreadd`, kernel threads (PID 2 / no exe), `systemd-journald`, `systemd-logind`, `systemd-udevd`, `dbus-daemon`, `polkitd`, `auditd`, `sshd`, `NetworkManager`, `Xorg`/`Xwayland`/compositor processes (`gnome-shell`, `plasmashell`, `kwin_wayland`), `pipewire`/`pulseaudio`, and the user's session manager. Also verify PID > 1, not self, and not ancestor of the GUI where feasible. Keep Windows list untouched and add unit tests.

### Protected systemd units (deny stop/disable by default)
`-.mount`/root mounts, `systemd-journald.service`, `systemd-logind.service`, `systemd-udevd.service`, `dbus.service`, `dbus-broker.service`, `polkit.service`, `NetworkManager.service`, `systemd-resolved.service`, `sshd.service`, display manager services, and AegisPC's own helper service.

### Denylist for Linux shell/command sandbox
Block device writes (`dd of=/dev/...`, `mkfs*`, `wipefs`, `parted`), recursive root deletion, `shutdown`/`reboot`/`poweroff`/`halt`, `systemctl mask/poweroff/reboot`, firewall flushing/disabling, credential/shadow files (`/etc/shadow`, `/etc/gshadow`, `~/.ssh`, keyrings, browser profile `Login Data`/`Cookies`), kernel params (`/proc/sys`, `/sys` writes), pipe-to-shell (`| sh`, `| bash`, `eval`, `$()`), and output redirection. Commands are executed without shell interpretation.

### Credential handling
Secret Service (keyring) is the Linux equivalent of DPAPI's user-bound protection. Never silently fall back to XOR; if keyring is unavailable, fail closed for storing tokens and tell the user, or use an explicitly marked plaintext fallback only with a warning. Restrict config files to `0600` in `0700` dirs. Never read `~/.ssh`, `.env`, browser credential stores, or `/etc/shadow` in diagnostics; redact tokens and user paths as today.

### Helper boundary
Expose only typed, argument-validated operations. Never expose `run_command(script: String)`. Helper validates target unit paths, cache directories, and process PIDs against allowlists; application of changes is audited in the local SQLite DB with the existing approval flow. The helper must check the D-Bus caller's UID and polkit result; it must not trust arguments from the GUI.

### Read-only first
Phases 1–2 must not require root or a running helper. Thermal/hardware data that needs root (e.g. `dmidecode`, full SMART) is optional and degraded gracefully with clear labels (`source: "sysfs"`, `needsAdmin: true`), never faked.

## 6. Phased Roadmap

### Phase 0 — Compile/setup baseline (DONE - commit `49b4fa4`)
- Windows-only crates isolated to Windows target.
- Linux compilation and tests pass.
- Linux bundle target config entry point added.
- Document setup + prerequisites.

**Exit criteria:** `cargo check --lib --bins --tests`, `cargo test --lib`, `npx tsc --noEmit`, `npm run build` pass on Linux; Windows CI remains green.

**Completed:** 2026-12-29

### Phase 1 — Platform core + basic telemetry (read-only) (DONE - commit `97c6d50`)
- Add `platform` module and `PlatformInfo`/`Capabilities`; include in bootstrap/privilege statuses.
- Fix daemon telemetry for Linux: memory (`sysinfo`), root disk `/`, CPU/uptime, health metrics.
- Fix performance memory/commit + disk selection; basic GPU list via `/sys/class/drm`/`nvidia-smi` (if present).
- Process list, protection denylist, path masking for `/home`, `open_process_location` via `xdg-open`.
- Tray/window smoke test, notification test, single-instance verification.
- UI: use capability fields; hide/disable Windows-only labels/actions; add Linux strings in `en` and `id`; run `verify-i18n.mjs`.
- Credentials: Secret Service storage with fail-closed behavior (or defer with explicit unsupported message for account sign-in).
- Add Linux CI job (Ubuntu with Tauri deps) for check/tests/build.

**Exit criteria:** On a clean Linux session, app builds, launches, shows live CPU/RAM/disk and process list, tray works, no Windows-only dependency is compiled, no root required.

**Completed:** 2026-12-29

### Phase 2 — Read-only parity for Monitor + Maintenance (DONE - commit `efea57c`)
- Network adapters + connection table from `/proc/net/*` + `ss -H -tunaipep`, per-PID counts via native socket byte counters, port hints (reuse service name table).
- Thermal/battery/power sensors from hwmon/thermal/power_supply; honest source diagnostics; GPU telemetry (DRM busy%, VRAM, hwmon temp/power/fan).
- Hardware profile via os-release/DMI/proc/sysfs/optional lspci/lsblk/smartctl.
- Startup apps from XDG `.desktop`; systemd services read-only via `systemctl list-units --output=json` + `list-unit-files` + `show`.
- Maintenance read-only: `journalctl` crash timeline, XDG cache/Trash scan, package manager detection (dnf/apt/pacman/zypper/flatpak) for installed/upgradeable list, `fwupdmgr` firmware device list, power profiles (`tuned-adm`, ACPI platform, cpufreq).
- Global hotkeys: X11 support (Ctrl+Shift+A/P with NumLock/CapsLock modifiers); Wayland graceful no-op.
- Floating pill fullscreen detection (X11 `_NET_WM_STATE_FULLSCREEN`); compositor blur best-effort (deferred).
- 8 new platform capabilities: 4 read-only (crashDiagnostics, hardwareDiagnostics, packageManager, powerProfiles), 4 mutation (all false for Phase 3).

**Exit criteria:** All Monitor/Details tabs show real Linux data without admin; Maintenance read-only scans work; unit tests cover parser fixtures; app degrades clearly when a source is unavailable.

**Completed:** 2026-12-30

**Verification:**
- `cargo check --lib --bins --tests`: clean (28 warnings, no errors)
- `cargo test --lib`: 81 tests passed
- `npx tsc --noEmit`: clean
- `node scripts/verify-i18n.mjs`: EN=1076, ID=1076, 0 leaks
- User confirmed app runs on Fedora 45 KDE Plasma 6.8.4 Wayland ThinkPad

### Phase 3 — HITL actions, helper, AI on Linux (DONE)
Done:
- User-owned cache cleanup enabled on Linux (`cache_cleanup = true`), symlink-safe traversal using `file_type()`/`symlink_metadata`, and non-elevated guard skipping `requires_admin` targets.
- XDG Trash emptying (`~/.local/share/Trash/{files,info}`) removing `.trashinfo` only when the matching trashed item was actually deleted.
- Remote/Fleet screen lock on Linux via `loginctl lock-session` (no root required).
- Privileged helper boundary (`src-tauri/src/platform/helper.rs`) with runtime status detection, 120s D-Bus method timeout, strict validators (`validate_systemd_unit_name`, `validate_systemd_action`, `validate_power_profile_name`, `validate_value_in_allowlist`, `validate_cache_target_id`, `resolve_power_plan_target`), and live typed `zbus` client calls.
- Privileged helper binary (`src-tauri/src/bin/aegispc-helper.rs`) implementing ONLY four typed `com.aegispc.Helper1` D-Bus methods (`ReadDmiMemory(interactive)`, `SetPowerProfile(profile)`, `ControlService(unit, action)`, `FlushDns()`). Every method verifies caller UID via `org.freedesktop.DBus.GetConnectionUnixUser`, checks polkit `CheckAuthorization`, re-validates inputs, and executes fixed absolute paths with `env_clear()` inside `tokio::task::spawn_blocking`. No generic shell/command RPC exists.
- Background DMI memory reads pass `interactive = false` to avoid unexpected polkit password dialogs on app startup; cached tickets or local polkit rules return full SMBIOS stick specs silently.
- Polkit policy, D-Bus activation service, bus config, and build/install docs under `packaging/linux/`.
- `system_services` and `power_profile_mutations` capabilities activate automatically when `aegispc-helper` and its polkit policy are installed.
- Linux rollback execution in `execute_rollback_session_impl` supports `power_plan` (via helper) and `startup_item` (via XDG autostart, capturing real `previousEnabled` state before disabling).
- Capability-aware AI agent tool schemas and Linux system prompts (`src-tauri/src/agent/tool_registry.rs`, `mod.rs`, `chat.rs`): exposes native read-only probes (`read_windows_event_logs`, `audit_startup_items`, `scan_reclaimable_cache`, `inspect_safe_folders`, `check_driver_health`, `check_winget_packages`, `get_thermal_and_power`) instead of `run_readonly_pwsh`, filters `propose_action_plan` by active capabilities, updates Linux reversibility/power-profile copy, and documents the Windows-only scope in `src-tauri/src/tools/pwsh_harness.rs`.
- Updated stale Phase 2 Linux strings in `src/i18n/en.ts` and `src/i18n/id.ts` (`servicesUnavailable`, `adminLinuxNote`, `readOnlyMaintenance`, `aboutStandardNote`).

**Verification:**
- `cargo check --lib --bins --tests`: passed (28 pre-existing warnings, 0 errors)
- `cargo build --bin aegispc-helper --features linux-helper`: passed
- `cargo test --lib`: 97 passed, 0 failed
- `cargo test --bin aegispc-helper --features linux-helper`: 1 passed, 0 failed
- `node scripts/verify-i18n.mjs`: EN=1076, ID=1076, 0 leaks
- `npx tsc --noEmit && npm run build`: passed
- `git diff --check`: clean

**Note on live polkit end-to-end test:** `aegispc-helper` builds and passes unit tests; installing it to `/usr/libexec/aegispc-helper` + `/usr/share/polkit-1/actions/` requires interactive `sudo` (see `packaging/linux/README.md`).

**Exit criteria:** A Tier-2 action cannot run without approval token; all Linux mutations go through helper or user-owned XDG files; audit/rollback verified; no generic root shell RPC exists.

### Phase 4 — Parity extras & packaging/release (IN PROGRESS)
Done so far:
- Linux Secret Service (`org.freedesktop.secrets`) credential protection (`src-tauri/src/platform/secret_service.rs`): random 256-bit master key stored in desktop keyring, AES-256-GCM envelope encryption (`v2:keyring:`) with fresh 96-bit nonces via `ring`, fail-closed when no Secret Service provider is running (never falls back to XOR or plaintext).
- Wired `secret_service` into `src-tauri/src/platform/mod.rs` and `src-tauri/src/account/mod.rs`: dynamic `credential_storage` capability gating, `load_session()` rejects non-`v2:keyring:` tokens on Linux, `ensure_valid_access_token()` fails closed on Linux decryption errors, and `clear_local_session()` deletes the keyring master key.
- Linux updater & uninstall flow (`src-tauri/src/updater.rs`): detects installed builds (`APPIMAGE`, `/usr/`, `/opt/`), selects Linux release assets (`.rpm`/`.deb`/`.appimage`, ignoring `.sig` and `.exe`), skips Windows elevated GUI relaunch on Linux, and returns localized package-manager / AppImage uninstall instructions from `launch_uninstaller()`.
- `fwupdmgr` LVFS firmware parsing polish (`src-tauri/src/tools/tier1_readonly.rs`): extracted `parse_fwupdmgr_updates_json()`, skips devices without pending releases, handles exit code `2` (no updates available), and provides `'fwupdmgr update'` / software-center guidance.
- Linux bundle configuration (`src-tauri/tauri.linux.conf.json`): configured `deb`, `rpm`, and `appimage` targets bundling `/usr/libexec/aegispc-helper`, polkit policy, D-Bus activation/config files, AppStream metainfo (`packaging/linux/com.aegispc.app.metainfo.xml`), and desktop entry (`packaging/linux/aegis-pc.desktop`); fixed bundle category to Tauri-valid `Utility` (initial `System` was rejected by the bundler).
- Gated `aegispc-helper` behind opt-in Cargo feature `linux-helper` (`required-features`) so Tauri does not auto-install a duplicate copy at `/usr/bin/aegispc-helper`; the RPM contains only `/usr/libexec/aegispc-helper`. Updated helper build/test commands in `packaging/linux/README.md`, `packaging/linux/install-helper.sh`, `.github/workflows/linux.yml`, and Phase 3 verification notes to pass `--features linux-helper`.
- Aligned AppStream metadata `launchable` with the installed Tauri desktop entry ID `AegisPC.desktop` (`/usr/share/applications/AegisPC.desktop`) and corrected uninstall copy/README user data paths to the real `~/.config/AegisPC` and `~/.local/share/AegisPC` locations.
- Helper install/removal scripts (`packaging/linux/install-helper.sh`, `packaging/linux/uninstall-helper.sh`) and updated `packaging/linux/README.md`.
- GitHub Actions Linux CI workflow (`.github/workflows/linux.yml`): builds and tests Rust lib + helper, checks frontend/i18n/TypeScript, and validates XML/AppStream/desktop/shell packaging metadata.
- Verified an unsigned local RPM with:
  - Command: `npm run tauri build -- --bundles rpm --config src-tauri/tauri.linux.conf.json --config '{"bundle":{"createUpdaterArtifacts":false}}'` (a valid `.env` is not required for building; signing key is only needed for signed updater artifacts).
  - Artifact: `src-tauri/target/release/bundle/rpm/AegisPC-1.0.0-1.x86_64.rpm` (8.88 MiB).
  - Payload verified via `rpm -qlvp`: `/usr/bin/aegis-pc`, `/usr/libexec/aegispc-helper` (`0755`, SHA-256 matched the built helper), `/usr/share/applications/AegisPC.desktop`, `/usr/share/metainfo/com.aegispc.app.metainfo.xml`, `/usr/share/polkit-1/actions/com.aegispc.helper.policy`, `/usr/share/dbus-1/system-services/com.aegispc.Helper1.service`, `/usr/share/dbus-1/system.d/com.aegispc.Helper1.conf`, icons, and bundled gstreamer asset library. No duplicate `/usr/bin/aegispc-helper` and no RPM scriptlets.
  - Packaging validators: `xmllint --noout`, `appstreamcli validate --no-net`, `desktop-file-validate`, `bash -n`, workflow YAML parse, `node scripts/verify-i18n.mjs`, `git diff --check` all passed.
  - Commit references: `e589305` (bundle/feature/metadata fixes), `cfffba6` (actual user data paths in uninstall copy).
- Fixed the Fedora KDE Wayland RPM startup crash (SIGABRT/coredump, PID 20764):
  - Root cause: `zbus`'s blocking API (`zbus::blocking::Connection` / `call_method`) internally calls `Runtime::block_on` on its own global Tokio runtime. Linux platform probes and keyring/helper calls invoked it from inside Tauri's Tokio runtime workers (for example `get_privilege_status` -> `spawn_blocking` -> `collect_platform_info` -> `collect_platform_capabilities` -> `secret_service::is_secret_service_available`), which panicked with `Cannot start a runtime from within a runtime`. With `panic = "abort"` in the release profile this aborted the whole process.
  - Fix: added `src-tauri/src/platform/dbus_blocking.rs` to dispatch every blocking `zbus` operation in `platform/secret_service.rs` and `platform/helper.rs` to a plain `std::thread` with no Tokio runtime context, so the same calls are safe from sync commands, async command workers, and `spawn_blocking` threads. Helper argument validators still run before dispatch.
  - Regression tests: `platform::dbus_blocking::tests::runs_outside_tokio_runtime_context` verifies the bridge executes outside any Tokio context from inside a runtime; `platform::tests::collect_platform_info_is_safe_from_tokio_blocking_pool` exercises the original startup crash path inside `spawn_blocking`.
  - Rebuilt the helper release binary with `--features linux-helper` before bundling and rebuilt the unsigned RPM at `src-tauri/target/release/bundle/rpm/AegisPC-1.0.0-1.x86_64.rpm` (8.89 MiB); extracted `/usr/libexec/aegispc-helper` SHA-256 matches the rebuilt helper binary. Reinstall over the crashed build with `sudo dnf reinstall <rpm-path>` (or `sudo rpm -Uvh --replacepkgs <rpm-path>`).
  - Verification after the fix: `cargo check --lib --bins --tests` 0 errors (28 pre-existing warnings), `cargo test --lib` 102 passed, `cargo test --bin aegispc-helper --features linux-helper` 1 passed, `node scripts/verify-i18n.mjs` EN=1076/ID=1076 0 leaks, `npx tsc --noEmit`, `npm run build`, and `git diff --check` passed.
- Rebuilt and validated unsigned Linux bundles from `linux-support` after restarting from an installed package (`.env` updated locally, still ignored by Git and not bundled):
  - Rebuilt helper first with `cargo build --release --bin aegispc-helper --features linux-helper` (SHA-256 `6777f5c34d8f0f76eafc5ec95919a08b245df6ca40830fa275e059d3e337af85`).
  - RPM: `src-tauri/target/release/bundle/rpm/AegisPC-1.0.0-1.x86_64.rpm` (8.89 MiB), bundled helper hash matched the rebuilt helper; package requires `libayatana-appindicator3.so.1`, `libgtk-3.so.0`, `libwebkit2gtk-4.1.so.0`; only `/usr/libexec/aegispc-helper` is included.
  - DEB: `src-tauri/target/release/bundle/deb/AegisPC_1.0.0_amd64.deb` (8.88 MiB). Removed duplicate auto-added dependencies from `deb.depends`, leaving only `polkitd | policykit-1`; Tauri supplies `libayatana-appindicator3-1`, `libwebkit2gtk-4.1-0`, and `libgtk-3-0` automatically (final control `Depends` has no duplicates). `control` and all `md5sums` validated with `ar`/`tar`; bundled helper hash matched; package payload includes desktop/metainfo/polkit/D-Bus files and bundled gstreamer asset.
  - AppImage: `src-tauri/target/release/bundle/appimage/AegisPC_1.0.0_amd64.AppImage` (105.23 MiB, executable, portable single file for `chmod +x` + double-click). Payload extracted and verified: AppRun, `.desktop`, icons, WebKitGTK libs; it intentionally does not install system helper/polkit/D-Bus files (use `sudo ./packaging/linux/install-helper.sh` if helper-backed actions are needed with AppImage). Documented this in `packaging/linux/README.md`.
  - `.env` handling: remains runtime-only (`dotenvy` loads cwd/parent `.env`); new local `.env` credentials are not embedded in RPM/DEB/AppImage. For cloud/OAuth/AI tests with the new env, launch from the repo root or export variables in the launcher environment rather than baking secrets into packages. Documented in `packaging/linux/README.md`.
  - Validation rerun after packaging changes: `cargo check --lib --bins --tests` 0 errors (28 pre-existing warnings), `cargo test --lib` 102 passed, `cargo test --bin aegispc-helper --features linux-helper` 1 passed, `node scripts/verify-i18n.mjs` EN=1076/ID=1076 0 leaks, `npx tsc --noEmit`, `npm run build`, `xmllint`, `appstreamcli validate --no-net`, `desktop-file-validate`, `bash -n`, and `git diff --check` passed.
  - `.deb` static validation only: the bundler generated the package on Fedora without `dpkg-deb`, and payload/control/md5sums were checked with `ar`/`tar`; live Ubuntu/Debian install, polkit/helper, tray, and Wayland/X11 smoke tests remain pending (can be deferred to CI or a lightweight Ubuntu container/VM, or tested later on a real Ubuntu system).
- Merged upstream `origin/main` through `b0e7fc0` (v1.1.0 strict client attestation, Aegis Auto managed AI, multi-provider gateway/admin controls, chat retry/error UX) into `linux-support` and reconciled Linux behavior:
  - Resolved conflicts in `package-lock.json`, `scripts/verify-i18n.mjs`, `src/i18n/en.ts`/`id.ts`, `HealthDashboard`, `RemoteMonitorView`, `AgentChatView`, and detail subtabs while preserving Linux capability gating, `formatMessage` placeholders, and platform-specific copy (`platform.liveTelemetry`, `platform.windowsLive`, `platform.simulationTitle`, etc.).
  - Added Linux-aware client metadata helpers in `platform/mod.rs` (`client_os_label`, `client_device_name`): Windows still sends `"Windows"`/`COMPUTERNAME`, while Linux reports `Linux (<distro>)` and the host name from `/proc/sys/kernel/hostname`. Wired into auth payloads (`google/exchange`, `login`, `verify-email`) and `/v1/client/register` `osInfo` so admin OS-family stats and attestation records classify Linux correctly.
  - Attestation storage now uses the XDG private config path helper (`platform::paths::config_dir`) and `write_private_file` (`0600`), encrypts `device_secret` through `protect_secret` (Linux Secret Service `v2:keyring:`, fail-closed without keyring), and preserves Linux keyring `Result` signatures during conflict resolution.
  - Fixed Linux custom AI provider key decryption: `agent/client.rs` now recognizes `v2:keyring:` ciphertext in `decrypt_stored_api_key` (previously only `v2:dpapi:`/`v1:`), and `ai_config.json` now uses private config paths and `0600` file permissions.
  - Wired compile-time attestation secret requirements for Linux: `src-tauri/build.rs` requires `AEGIS_CLIENT_APP_SECRET` or ignored root `.env.build.local` (`CLIENT_APP_SECRET=`). Documented the production requirement in `README.md` and `packaging/linux/README.md`. Both Linux workflows now read optional `secrets.AEGIS_CLIENT_APP_SECRET` and fall back to an explicit non-production compile/test placeholder only when the secret is not configured.
  - Updated Indonesian-locale allowlist line numbers in `scripts/verify-i18n.mjs` to the post-merge Rust lines (still limited to Windows OS locale parser tokens).
  - Verification with placeholder attestation secret: `cargo check --lib --bins --tests` passed; `cargo test --lib` passed 115 tests; `cargo test --bin aegispc-helper --features linux-helper` passed 1 test; `cargo test --manifest-path aegis-cloud/Cargo.toml` passed 37 upstream cloud tests; `node scripts/verify-i18n.mjs` passed EN=1127/ID=1127 with 0 leaks; `npx tsc --noEmit` passed; `npm run build` passed; workflow YAML parsed cleanly; `git diff --check` clean.
  - **Blocker for production AI verification:** the real production `CLIENT_APP_SECRET` used by `api.aegispc.web.id` is not present in the local `.env` or repository. Linux release packages must be rebuilt with that exact secret (via `AEGIS_CLIENT_APP_SECRET` or `.env.build.local`) before live signed-attestation cloud AI tests can succeed.
- Merged upstream `origin/main` `9ff27a1` (v1.2.0) into `linux-support` and reconciled Linux behavior:
  - Strict v1.2 signed handshake: registration `proof` and every signed auth/sync/AI request bind `APP_VERSION` and send `X-Aegis-App-Version`; Linux metadata helpers (`Linux (<distro>)` + `/proc/sys/kernel/hostname`) remain wired into auth, sync, and registration through the conflict resolution in `account/mod.rs` and `account/client_attestation.rs`.
  - Inherited v1.2 safety changes: `net_guard` outbound validation, SSRF-safe provider URLs, quota guard, fleet crypto/protocol v2, CSP and opener URL allowlist in `tauri.conf.json` / `capabilities/default.json`, safer cleanup/rollback, and plan replay protection. Linux adaptations in `agent/client.rs`, `remote/mod.rs`, `monitor/processes.rs`, `tools/denylist.rs`, and `tools/tier2_mutating.rs` were retained.
  - Desktop `.env` loading is debug-only (`dotenvy` under `#[cfg(debug_assertions)]`), desktop `XKIRO_*` provider fallback is gone, and `README.md` / `packaging/linux/README.md` document v1.2 compile-time attestation and runtime configuration requirements.
  - Onboarding tour step 4 copy is platform-aware: Windows keeps the existing `tour.step4Body`, Linux uses new `tour.step4BodyLinux` strings in both `src/i18n/en.ts` and `src/i18n/id.ts`.
  - Reconciled Linux regressions exposed by upstream tests: Linux cache cleanup still removes emptied child directories (`s == 0`) while Windows retains upstream `!is_root` behavior; rollback of unsupported categories returns an error as v1.2 requires, with repeat-guard coverage via an already rolled-back session; plan validation tests expect winget/PowerShell proposals to be blocked on Linux and allowed only on Windows.
  - Verification with placeholder attestation secret: `cargo check --lib --bins --tests` passed (29 pre-existing warnings, 0 errors), `cargo test --lib` 129 passed, `cargo test --bin aegispc-helper --features linux-helper` 1 passed, `cargo test --manifest-path aegis-cloud/Cargo.toml` 42 passed, `node scripts/verify-i18n.mjs` EN=1148/ID=1148 with 0 leaks, `npx tsc --noEmit`, `npm run build`, workflow YAML parse, shell syntax check, and `git diff --check` passed.
  - Rebuild Linux packages from v1.2.0 source with the matching production `CLIENT_APP_SECRET` (never commit it); stale v1.0.0 bundles under `src-tauri/target/release/bundle/` are not valid for production signed AI tests.
- Rebuilt production v1.2.0 Linux packages after the matching `CLIENT_APP_SECRET` was provided via the gitignored repository-root `.env.build.local` (permissions tightened to `0600` alongside `.env`; no secret value logged or committed):
  - Confirmed the release build script generated a 64-byte `CLIENT_SECRET_MASK` (production secret, not the test placeholder) and compiled both helper and desktop binary with it.
  - Rebuilt release helper `src-tauri/target/release/aegispc-helper` SHA-256 `32f8cdd73fdd3a474b1b8fb99b77a55ab62e96f796518ca630f27305e73b9879`.
  - Built unsigned bundles with `--config src-tauri/tauri.linux.conf.json --config '{"bundle":{"createUpdaterArtifacts":false}}'`:
    - `src-tauri/target/release/bundle/rpm/AegisPC-1.2.0-1.x86_64.rpm` (8.94 MiB, SHA-256 `06d6e9cc3e7f0cc52150b8df6696338f58f8b7d93f88b1d17d8f6fb6e4460bb8`)
    - `src-tauri/target/release/bundle/deb/AegisPC_1.2.0_amd64.deb` (8.93 MiB, SHA-256 `43c5a5457d4c86ad67a8cd5a5031231fff4edf1b7e3eb83a50e56367e49136fd`)
    - `src-tauri/target/release/bundle/appimage/AegisPC_1.2.0_amd64.AppImage` (105.26 MiB, SHA-256 `a8279e9732a1e37de732bc700316fb1d8f2e5bb90f169cf82dc083b5a7e60016`)
  - Validated RPM and DEB payloads contain `/usr/libexec/aegispc-helper` matching the rebuilt helper hash and contain no `.env` or `.env.build.local`; DEB control `Depends` has no duplicates; AppImage is executable, contains `AppRun`, and contains no `.env` files. Removed stale v1.0.0 bundles from `src-tauri/target/release/bundle/`.
  - Live production signed-attestation smoke test remains on the user: install the v1.2.0 RPM/DEB (or run the AppImage) and retry Aegis Chat / Aegis Cloud AI. Signed updater artifacts still require the release signing key in CI.

Remaining in Phase 4:
- Signed Linux artifacts still need repository secrets `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, and production `AEGIS_CLIENT_APP_SECRET`. The workflow is in `.github/workflows/linux-release.yml` and fails closed until those secrets exist. Unsigned local builds remain supported.
- User-side smoke tests: Fedora KDE Wayland RPM basic verification completed after the fix (clean launch with no new coredump, private `~/.config/AegisPC` and `~/.local/share/AegisPC`, `rpm -V` clean, clean `dnf remove`); remaining detailed UI/capability/keyring/polkit/rollback/language checklist and AppImage `chmod +x` + double-click test on Fedora. Ubuntu CI now builds and `apt`-installs the `.deb`; live Ubuntu/Debian desktop smoke tests are still pending.
- Live Secret Service account sign-in smoke test (GNOME Keyring / KWallet).
- Decision/evaluation for optional eBPF per-app network accuracy and cgroup v2 `memory.reclaim` (currently kept on safe `/proc/<pid>/io` estimate and `ram_trim = false`).
- Optional Arch/openSUSE distro support based on feedback.

**Exit criteria:** Signed Linux artifacts install/run/update on Fedora and Ubuntu; updater verifies signature; release checklist includes Linux smoke test on Wayland and X11.

### Phase 5 — Hardening, docs, release (IN PROGRESS)
Done so far:
- Security review of the helper, polkit client, argv runner, and parsers:
  - Helper commands now time out after 20 seconds, reject caller UID 0, and keep `env_clear()` plus fixed absolute binaries.
  - Helper/policy availability requires regular files (`is_file()`), not directories.
  - Known Linux diagnostic binaries resolve from `/usr/bin`, `/bin`, and `/usr/sbin` via `platform::argv` so a poisoned `PATH` cannot redirect `journalctl`, `systemctl`, `ss`, or similar tools.
  - `aegispc-helper.service` is a protected systemd unit.
  - Malformed helper/D-Bus/polkit errors are collapsed through `describe_helper_failure()` without panicking.
  - Tray/AppIndicator initialization is best-effort on Linux; missing tray support continues the desktop session and reports `capabilities.tray = false`.
- Failure-mode and parser tests cover missing helper/policy, protected units and argument injection, malformed `/proc`/`ss`/dmidecode/journal/package/desktop/os-release input, headless vs Wayland vs X11 session classification, missing display or Wayland global-hotkey disable, missing XDG autostart directories, and tray capability toggling. Linux autostart uses XDG files and does not require a systemd user session.
- Idle footprint on Fedora 45 KDE Wayland, installed production v1.2.0 RPM, window visible, 10 s sample after settle: total RSS 463.8 MB and CPU 13.90% across `aegis-pc` (172.9 MB / 4.20%), WebKitWebProcess (235.0 MB / 9.70%), WebKitNetworkProcess (51.6 MB), and the idle helper (4.2 MB / 0%). Windows reference remains tray RAM `< 40 MB` (ideal `< 25 MB`) and idle CPU `< 1.5%`. Linux window-visible WebKitGTK is above that reference. Tray-close sampling was not repeated after compositor window scripting proved unsafe for the desktop session. Safe idle reduction already landed: Secret Service availability is cached for 8 seconds. Daemon cadence stays 2 s with the window open and 5 s when closed, matching the Windows daemon. Crash probing stays at 30 s.
- Linux Helper Ready UI: About Computer, Settings, and Startup/Services show helper-ready badges/notes when `capabilities.systemServices` or `powerProfileMutations` is true. Windows UAC copy and elevation buttons are unchanged. The interactive DMI load button was not added; startup DMI probes still use `interactive=false`.
- Documentation: `docs/linux-user-runbook.md`, plus updates to `README.md`, `docs/architecture.md`, `docs/PRD.md`, `docs/README.md`, and `packaging/linux/README.md`.
- CI: `linux.yml` runs cloud tests and an Ubuntu job that builds, statically validates, and `apt`-installs the `.deb`. `linux-ci.yml` runs helper and cloud tests. `linux-release.yml` builds signed AppImage artifacts and `latest.json` with `linux-x86_64` only when production attestation and Tauri signing secrets are present. CI compile/test still falls back to `ci-placeholder-not-for-release`. Unsigned local bundles keep working with `createUpdaterArtifacts: false`.
- Verification with placeholder attestation secret: `node scripts/verify-i18n.mjs` EN=1152/ID=1152 with 0 leaks; `npx tsc --noEmit`; `npm run build`; `cargo check --lib --bins --tests`; `cargo test --lib` 147 passed; `cargo test --bin aegispc-helper --features linux-helper` 3 passed; `cargo test --manifest-path aegis-cloud/Cargo.toml` 42 passed; workflow YAML parse; `git diff --check`.

Still open / blocked:
- Signed Linux GitHub Release requires the user to configure `TAURI_SIGNING_PRIVATE_KEY`, optional key password, and production `AEGIS_CLIENT_APP_SECRET`. Do not invent signing keys.
- Ubuntu/Debian live desktop smoke test (GNOME/KDE, keyring, tray, Wayland/X11).
- Product decisions listed in §9: BYOK Custom AI provider, desktop AI route selection, eBPF bandwidth, cgroup RAM trim, Arch/openSUSE/X11 scope.
- Optional explicit "Load detailed RAM/DMI" action using `interactive=true`. Confirm before adding UI.
- Phase 5 source is verified locally and is not yet rebuilt into new production RPM/DEB/AppImage packages.

## 7. File-by-File Work Map

| File / Area | Work |
| :--- | :--- |
| `src-tauri/src/lib.rs` | Platform startup flow, helper initiation (Phase 3), remove Windows-only assumptions in setup, single-instance behavior, capability status fields. |
| `src-tauri/src/platform/*` (new) | Platform info/capabilities, paths, privilege, autostart, hotkeys, notify, process protection helpers. |
| `src-tauri/src/monitor/` | Linux implementations for performance/daemon memory+disk, processes, network, thermal, startup/services, hardware; keep DTOs/commands stable. |
| `src-tauri/src/monitor/app_icons.rs` | Linux icon lookup: `.desktop` icon theme lookup (`/usr/share/icons`, `~/.local/share/icons`, `~/.local/share/applications`) or fallback generic icons. |
| `src-tauri/src/tools/` | Add Linux read-only probes, Linux denylist/sanitization, platform-specific tier-2 actions, split shell harness; preserve Windows denylist/PowerShell tests. |
| `src-tauri/src/agent/tool_registry.rs`, `agent/chat.rs` | Capability-aware tool schemas and dispatch; avoid advertising PowerShell/winget on Linux; update prompt/action descriptions. |
| `src-tauri/src/privilege.rs`, `autostart.rs`, `hotkeys.rs` | Linux implementations/fallbacks; capability fields. |
| `src-tauri/src/account/mod.rs` | Secret Service credential storage; remove non-Windows insecure XOR fallback; file permissions. |
| `src-tauri/src/window_shell.rs`, `pill_window.rs` | Linux window effects fallback, tray, fullscreen detection, remove DWM assumptions via capability. |
| `src-tauri/src/remote/mod.rs`, `fleet/` | Linux lock-screen via logind; firewall docs; verify network discovery binding on Linux. |
| `src-tauri/src/updater.rs`, `Cargo.toml`, `tauri.linux.conf.json` | Linux artifacts/update manifest; target-specific deps; packaging assets (desktop/AppStream/polkit/helper systemd unit). |
| `src/` frontend (`components`, `i18n`, `services`) | Capability-driven UI, dynamic platform labels/paths, hide unavailable actions, Linux copy in `en`/`id`; avoid `.exe` and `C:\` hardcoding. |
| `.github/workflows/` | Linux CI build/test/packaging matrix; keep existing Windows release pipeline; add helper/polkit validation. |
| `docs/` | Keep architecture/PRD/database docs updated; Linux user runbook is `docs/linux-user-runbook.md`. |

## 8. Testing & Verification

- **Unit:** parser fixtures for `/proc/net/*`, `/proc/meminfo`, `/sys/class/*`, `/etc/os-release`, XDG `.desktop` files, path sanitization for POSIX/Windows, denylist, shell argument validation, and Tokio-context safety of blocking D-Bus bridges. Run on both OSes; platform-specific tests use `#[cfg]` or fixture injection.
- **Integration (Linux VM/container where possible):** daemon memory/disk values, process protection, startup toggle in temp HOME, systemd read-only queries, journal parsing, helper/polkit authorization (polkit mock or VM).
- **UI/build:** `node scripts/verify-i18n.mjs`, `npx tsc --noEmit`, `npm run build`, `cargo check --lib --bins --tests`, `cargo test --lib`, `cargo test --bin aegispc-helper --features linux-helper`, `cargo clippy` (new warnings budget), packaging smoke test for `deb`/`rpm`/AppImage, and RPM payload validation (`rpm -qlvp`, `rpm -qp --requires`).
- **Manual smoke matrix:** Fedora KDE (Wayland + X11), Ubuntu GNOME (Wayland + X11), non-admin user, missing tray extension, no polkit agent (must fail gracefully), no GPU/NVMe sensors (degraded labels).
- **Windows regression:** run existing Windows CI/tests for every PR; all new Linux changes guarded by `cfg(target_os = "linux")` or capability checks.

## 9. Open Decisions

1. Helper packaging: resolved as a separate `aegispc-helper` binary in the same Cargo package (so it shares the Tauri build), D-Bus/systemd activated, installed at `/usr/libexec/aegispc-helper`, and gated by opt-in `linux-helper` Cargo feature so Tauri does not auto-install it under `/usr/bin`.
2. Initial distro/DE support matrix: Fedora KDE Wayland is verified. Ubuntu/Debian desktop smoke tests, Arch/openSUSE, and dedicated X11 sign-off remain open.
3. Per-app bandwidth: accept `/proc/<pid>/io` estimate as v1 or require eBPF accuracy? Recommend shipping estimate with clear `source` label first.
4. RAM trim: keep unavailable with explanation, or implement optional cgroup v2 reclaim? Recommend optional Phase 4, never `drop_caches` by default.
5. Credentials: require Secret Service for account login (recommended) vs allow explicit insecure fallback; recommend fail-closed with user-visible explanation.
6. Packaging/updates: AppImage as auto-update channel; `.deb`/`.rpm` manual or repo-based updates (avoid self-updating system packages without polkit). Confirm with release process.
