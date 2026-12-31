# AegisPC Linux Privileged Helper Packaging

AegisPC never runs its WebKitGTK GUI as `root`. Instead, privileged operations are
isolated behind a small D-Bus system service (`com.aegispc.Helper1`) authorized by
polkit.

## Files

- `com.aegispc.helper.policy` -> `/usr/share/polkit-1/actions/com.aegispc.helper.policy`
- `com.aegispc.Helper1.service` -> `/usr/share/dbus-1/system-services/com.aegispc.Helper1.service`
- `com.aegispc.Helper1.conf` -> `/usr/share/dbus-1/system.d/com.aegispc.Helper1.conf`
- `com.aegispc.app.metainfo.xml` -> `/usr/share/metainfo/com.aegispc.app.metainfo.xml`
- `aegis-pc.desktop` -> desktop template for `.deb`/`.rpm` bundles
- `install-helper.sh` / `uninstall-helper.sh` -> explicit helper install/removal scripts

## Actions (No Generic Root Shell RPC)

- `com.aegispc.helper.read-dmi-memory`: typed SMBIOS/DMI memory stick read
- `com.aegispc.helper.set-power-profile`: switch to a validated power profile
- `com.aegispc.helper.control-service`: `start`, `stop`, or `restart` a non-protected `.service` unit
- `com.aegispc.helper.flush-dns`: flush the system DNS resolver cache

All mutations require `auth_admin_keep` for active local sessions and deny remote/inactive callers.
The Rust frontend core validates inputs before any helper call and enforces HITL approval tokens
plus audit logging. The helper binary itself must independently re-validate caller UID, polkit
authorization, and all arguments.

## Build & Install (Development / Packaging)

When building `.deb` or `.rpm` bundles with `src-tauri/tauri.linux.conf.json`, compile the
privileged helper first so `/usr/libexec/aegispc-helper` is included in the bundle:

```bash
cd src-tauri
cargo build --release --bin aegispc-helper --features linux-helper
cd ..
npm run tauri build -- --config src-tauri/tauri.linux.conf.json
```

For local development installation without building a `.deb`/`.rpm`:

```bash
cd src-tauri
cargo build --release --bin aegispc-helper --features linux-helper
cd ..
sudo ./packaging/linux/install-helper.sh
```

To remove the privileged helper and polkit policy:

```bash
sudo ./packaging/linux/uninstall-helper.sh
```

## Uninstalling AegisPC

- **RPM (Fedora):** `sudo dnf remove aegis-pc`
- **DEB (Ubuntu/Debian):** `sudo apt remove aegis-pc`
- **AppImage:** delete the `.AppImage` file (AegisPC never deletes itself automatically)
- **Optional user data:** remove `~/.config/com.aegispc.app` and `~/.local/share/com.aegispc.app` if desired
- **Optional helper:** run `sudo ./packaging/linux/uninstall-helper.sh`

Once installed, AegisPC automatically switches `elevationMethod` from `polkit-helper-pending`
to `polkit-helper` and enables `systemServices`, `powerProfileMutations`, helper-backed DMI
memory reads, and DNS cache flushing. Never run the AegisPC GUI as `root`.

## What Works Without the Helper

- All Monitor and read-only Maintenance diagnostics (except root-only DMI stick details)
- XDG autostart enable/disable (`~/.config/autostart/*.desktop`)
- User-owned cache cleanup and XDG Trash emptying (symlink-safe)
- Session lock via `loginctl lock-session`
