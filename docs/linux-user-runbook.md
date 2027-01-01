# AegisPC Linux User Runbook

This runbook covers installing, running, updating, and troubleshooting AegisPC on Linux.
Windows remains the reference platform. Linux support is native, capability-driven, and
never runs the WebKitGTK desktop app as root.

## Supported systems

| Target | Status |
| :--- | :--- |
| Fedora 45, KDE Plasma, Wayland, x86_64 | Verified with the v1.2.0 RPM |
| Ubuntu / Debian, GNOME or KDE, x86_64 | Packages build; live `.deb` install is covered in CI, desktop smoke tests still pending |
| Other systemd distributions (Arch, openSUSE) | Not in the v1 support matrix |
| X11 sessions | Expected to work; not yet signed off on a dedicated host |
| Headless / TTY sessions | Not supported for the desktop GUI |

Initial Linux support assumes a systemd-based x86_64 desktop with WebKitGTK 4.1.

## What you need

Runtime packages typically pulled in by the RPM/DEB:

- WebKitGTK 4.1
- GTK 3
- Ayatana AppIndicator (`libayatana-appindicator3`)
- polkit, if you want helper-backed privileged actions
- A Secret Service provider (GNOME Keyring, KWallet, or equivalent) for account sign-in

GNOME needs an AppIndicator/KStatusNotifier extension for the tray icon. If the tray
cannot start, AegisPC continues without it.

Never launch the GUI with `sudo`. Privileged operations go through the optional
`aegispc-helper` D-Bus service and polkit.

## Install

Download the matching v1.2.0 artifact from GitHub Releases when a signed Linux release
is published. Until then, local unsigned bundles live under
`src-tauri/target/release/bundle/`.

### Fedora RPM

```bash
sudo dnf install ./AegisPC-1.2.0-1.x86_64.rpm
```

The RPM installs:

- `/usr/bin/aegis-pc`
- `/usr/libexec/aegispc-helper`
- polkit policy, D-Bus activation, and bus configuration
- desktop entry, icons, and AppStream metadata

### Ubuntu / Debian DEB

```bash
sudo apt install ./AegisPC_1.2.0_amd64.deb
```

### AppImage

```bash
chmod +x AegisPC_1.2.0_amd64.AppImage
./AegisPC_1.2.0_amd64.AppImage
```

The AppImage does not install the system helper. To enable helper-backed actions:

```bash
sudo ./packaging/linux/install-helper.sh
```

Build the helper first if you are installing from a source checkout:

```bash
cd src-tauri
cargo build --release --bin aegispc-helper --features linux-helper
cd ..
sudo ./packaging/linux/install-helper.sh
```

## First run

1. Start AegisPC from the application menu or the package binary.
2. Confirm the window opens as your desktop user.
3. Open About Computer. If the helper and polkit policy are installed, the badge
   should read Helper rather than Standard.
4. Account sign-in requires a running Secret Service keyring. If none is available,
   sign-in stays disabled and no plaintext fallback is used.
5. User data is stored in `~/.config/AegisPC` and `~/.local/share/AegisPC`.

Read-only monitoring, process inspection, XDG autostart toggles, user cache cleanup,
Trash emptying, and session lock work without the helper.

Helper-backed actions, each gated by polkit `auth_admin_keep`:

- detailed DMI/SMBIOS memory reads
- power profile changes
- start/stop/restart of non-protected systemd services
- DNS cache flush

Automatic hardware probes request DMI data with interaction disabled, so startup does
not pop an unexpected password dialog.

## Differences from Windows

| Area | Windows | Linux |
| :--- | :--- | :--- |
| Desktop runtime | WebView2 | WebKitGTK 4.1 |
| Privilege model | Optional UAC restart as Administrator | GUI stays unprivileged; polkit helper for four typed actions |
| Credential storage | DPAPI | Secret Service + AES-256-GCM envelope (`v2:keyring:`) |
| App data | `%APPDATA%\AegisPC` | XDG `~/.config/AegisPC` and `~/.local/share/AegisPC` |
| Startup apps | Registry / Startup folder | XDG autostart |
| Services | Service Control Manager | systemd, mutations through the helper |
| Crash timeline | Event Viewer | `journalctl` |
| Package updates | winget | Read-only dnf/apt/pacman/zypper/flatpak scans |
| RAM trim / Focus Boost | `EmptyWorkingSet` | Unavailable |
| Restore points | System Restore | Local rollback snapshots only |
| Auto-update channel | Signed NSIS/MSI | AppImage is the planned signed updater channel; RPM/DEB update through the package manager |
| Global hotkeys | Win32 | X11 when available; Wayland is in-app shortcuts only |
| Window chrome | Native Mica/DWM | CSS glass fallback |

## Updates

- AppImage: in-app updates require a signed `latest.json` with a `linux-x86_64`
  entry and the matching `.AppImage.sig`. Local unsigned builds disable updater
  artifacts.
- RPM: `sudo dnf upgrade ./AegisPC-*.rpm` or the distro repository once published.
- DEB: `sudo apt install ./AegisPC_*_amd64.deb`.

Do not self-update a system package by replacing files under `/usr`.

## Uninstall

```bash
# Fedora
sudo dnf remove aegis-pc

# Ubuntu / Debian
sudo apt remove aegis-pc
```

AppImage: delete the file. Optional helper removal:

```bash
sudo ./packaging/linux/uninstall-helper.sh
```

Optional user data: remove `~/.config/AegisPC` and `~/.local/share/AegisPC`.

## Troubleshooting

### Window does not open / WebKitGTK errors

Install WebKitGTK 4.1 and GTK 3. On Wayland, confirm you are in a graphical session
(`echo $XDG_SESSION_TYPE`). Headless TTY sessions cannot host the desktop GUI.

If the window is blank, retry from a terminal and capture the WebKitGTK error. Do not
retry with `sudo`.

### Tray icon missing

Install Ayatana AppIndicator. On GNOME, enable an AppIndicator extension. AegisPC
keeps running if the tray fails to initialize; use the application menu to reopen it.

### Wayland global shortcuts

X11 can register Ctrl+Shift+A / Ctrl+Shift+P. Wayland currently falls back to in-app
shortcuts because a desktop portal global-shortcut backend is not wired yet.

### polkit prompt never appears, or actions fail

- Confirm `/usr/libexec/aegispc-helper` and
  `/usr/share/polkit-1/actions/com.aegispc.helper.policy` exist.
- Confirm a polkit authentication agent is running in the desktop session.
- Inactive or remote sessions are denied by policy.
- Root callers are rejected. The GUI must run as the logged-in user.
- If the helper or policy is missing, AegisPC stays in read-only / user-owned mode.

### Account sign-in disabled

A Secret Service provider must own `org.freedesktop.secrets`. Unlock the login
keyring, then restart AegisPC. There is no XOR or plaintext credential fallback.

### AppImage helper actions unavailable

Install the helper separately with `packaging/linux/install-helper.sh`.

### Cloud AI attestation errors

Release builds must be compiled with the production `CLIENT_APP_SECRET`. A binary
built with the CI placeholder cannot talk to production Aegis Cloud. Never paste the
production secret into logs, issues, or packages.

## Build notes for developers

See `packaging/linux/README.md` for helper packaging, compile-time attestation, and
unsigned local bundle commands. Production rebuilds must use the gitignored
`.env.build.local` or `AEGIS_CLIENT_APP_SECRET`. Compile checks may use
`ci-placeholder-not-for-release`.
