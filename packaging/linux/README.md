# AegisPC Linux Privileged Helper Packaging

AegisPC never runs its WebKitGTK GUI as `root`. Instead, privileged operations are
isolated behind a small D-Bus system service (`com.aegispc.Helper1`) authorized by
polkit.

## Files

- `com.aegispc.helper.policy` -> `/usr/share/polkit-1/actions/com.aegispc.helper.policy`
- `com.aegispc.Helper1.service` -> `/usr/share/dbus-1/system-services/com.aegispc.Helper1.service`
- `com.aegispc.Helper1.conf` -> `/usr/share/dbus-1/system.d/com.aegispc.Helper1.conf`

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

```bash
cd src-tauri
cargo build --release --bin aegispc-helper
sudo install -m 0755 target/release/aegispc-helper /usr/libexec/aegispc-helper
sudo install -m 0644 ../packaging/linux/com.aegispc.helper.policy /usr/share/polkit-1/actions/com.aegispc.helper.policy
sudo install -m 0644 ../packaging/linux/com.aegispc.Helper1.service /usr/share/dbus-1/system-services/com.aegispc.Helper1.service
sudo install -m 0644 ../packaging/linux/com.aegispc.Helper1.conf /usr/share/dbus-1/system.d/com.aegispc.Helper1.conf
sudo systemctl reload dbus
```

Once installed, AegisPC automatically switches `elevationMethod` from `polkit-helper-pending`
to `polkit-helper` and enables `systemServices`, `powerProfileMutations`, helper-backed DMI
memory reads, and DNS cache flushing. Never run the AegisPC GUI as `root`.

## What Works Without the Helper

- All Monitor and read-only Maintenance diagnostics (except root-only DMI stick details)
- XDG autostart enable/disable (`~/.config/autostart/*.desktop`)
- User-owned cache cleanup and XDG Trash emptying (symlink-safe)
- Session lock via `loginctl lock-session`
