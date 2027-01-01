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

## AppImage

Make the AppImage executable and run it directly (for example `chmod +x AegisPC_*.AppImage` then
double-click it). The AppImage bundles the desktop entry and icons but cannot register system-wide
files, so the privileged helper/polkit/D-Bus policy is not installed inside it. To use helper-backed
actions with the AppImage, install the helper separately with `sudo ./packaging/linux/install-helper.sh`.

## Compile-time client attestation secret (v1.1.0+, strict v1.2.0 handshake)

Aegis Cloud AI endpoints require signed client attestation. At compile time, `src-tauri/build.rs`
reads `AEGIS_CLIENT_APP_SECRET` (or `CLIENT_APP_SECRET=` from a repository-root `.env.build.local`,
which is gitignored) and obfuscates it into the binary. This value must match the server's
`CLIENT_APP_SECRET` or approved `/v1/ai/*` requests will fail signature verification.

AegisPC v1.2.0 enforces a strict signed handshake: registration `proof` and every signed
auth/sync/AI request bind `APP_VERSION` (`env!("CARGO_PKG_VERSION")`) and send
`X-Aegis-App-Version`. Linux packages must be rebuilt from the matching `1.2.0` source and secret;
older binaries or binaries built with a placeholder secret receive `UPGRADE_REQUIRED` or
`CLIENT_ATTESTATION_REQUIRED` from the production cloud.

```bash
# Either export the real shared secret in your build environment:
export AEGIS_CLIENT_APP_SECRET='<matching-production-client-app-secret>'

# Or create the ignored local build file once:
printf 'CLIENT_APP_SECRET=%s\n' '<matching-production-client-app-secret>' > .env.build.local
```

Rules:
- Never commit `.env.build.local` or paste the production secret into CI logs, docs, or packages.
- Production `.rpm`/`.deb`/`.AppImage` builds must use the real production secret via the environment
  or `.env.build.local`; otherwise Linux cannot authenticate with production Aegis Cloud AI.
- For compile/test checks only (no release artifact), CI falls back to an explicit non-production
  placeholder (`ci-placeholder-not-for-release`) when the repository secret is not configured.
  A binary built with that placeholder cannot use production Aegis Cloud AI until rebuilt.
- Add the repository secret `AEGIS_CLIENT_APP_SECRET` in GitHub Actions for CI/release builds.

## Local `.env` and packaged builds (v1.2.0)

Linux packages (`.rpm`, `.deb`, `.AppImage`) do not embed `.env`, because it can contain private API
keys. Starting with v1.2.0, release builds never load `.env` from the working directory: `dotenvy`
runs only in debug builds (`npm run tauri dev` from the repository root). Packaged builds use the
Aegis Cloud URL from preferences, in-app Settings for account/AI configuration, and the Secret
Service keyring for stored keys. The old `XKIRO_*` environment provider fallback was removed, so
`Aegis Auto` and BYOK custom providers configured in Settings are the only desktop AI paths.

Do not copy `.env` into packages or commit it. `CLIENT_APP_SECRET` for client attestation is a
compile-time build input (`AEGIS_CLIENT_APP_SECRET` / `.env.build.local`), not a runtime `.env`
value.

For local self-hosted `aegis-cloud` development, keep `ALLOW_PRIVATE_PROVIDER_URLS=false` in
production (SSRF guard blocks private provider endpoints) and set server-side `CLIENT_APP_SECRET`
plus `ENCRYPTION_MASTER_KEY` (32-byte hex/base64) in the cloud service environment. The desktop
client only embeds the matching `CLIENT_APP_SECRET` at compile time.

## Uninstalling AegisPC

- **RPM (Fedora):** `sudo dnf remove aegis-pc`
- **DEB (Ubuntu/Debian):** `sudo apt remove aegis-pc`
- **AppImage:** delete the `.AppImage` file (AegisPC never deletes itself automatically)
- **Optional user data:** remove `~/.config/AegisPC` and `~/.local/share/AegisPC` if desired
- **Optional helper:** run `sudo ./packaging/linux/uninstall-helper.sh`

Once installed, AegisPC automatically switches `elevationMethod` from `polkit-helper-pending`
to `polkit-helper` and enables `systemServices`, `powerProfileMutations`, helper-backed DMI
memory reads, and DNS cache flushing. Never run the AegisPC GUI as `root`.

## What Works Without the Helper

- All Monitor and read-only Maintenance diagnostics (except root-only DMI stick details)
- XDG autostart enable/disable (`~/.config/autostart/*.desktop`)
- User-owned cache cleanup and XDG Trash emptying (symlink-safe)
- Session lock via `loginctl lock-session`
