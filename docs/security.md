# Security Model — AegisPC v1.5.1

This page describes controls that are implemented in the current code. Desktop release builds are **v1.5.1**. The cloud minimum accepted desktop version is still **1.2.0**.

## 1. Four-layer client gate

### Layer 1 — Request identity at the public API

Managed AI calls must carry desktop attestation headers:

- `X-Aegis-Device-Id`
- `X-Aegis-Timestamp`
- `X-Aegis-Nonce`
- `X-Aegis-Signature`
- `X-Aegis-App-Version`

The public API hostname is served through Cloudflare DNS/SSL and then Caddy. `aegis-cloud` honors `CF-Connecting-IP` only when the immediate proxy address belongs to the Cloudflare range list in `rate_limit.rs`. Unsigned `/v1/ai/*` requests are rejected by the Axum attestation check with `403`.

### Layer 2 — Proof-of-work registration

A new client device performs:

1. `POST /v1/client/challenge` — the server returns a challenge. Difficulty is 16 leading zero bits. The challenge expires after 120 seconds.
2. The client solves the proof of work and proves possession of the compile-time client secret.
3. `POST /v1/client/register` — the server stores a per-device secret, encrypted at rest. `platform` may be `windows` (default) or `android`.

The desktop stores that device secret with Win32 DPAPI (`v2:dpapi:`). Handshake endpoints are limited to 30 requests per IP per minute.

### Layer 3 — Per-request HMAC

Each signed request uses HMAC-SHA256. The signing key is derived from the compile-time client secret and the device secret. The canonical payload includes method, path, timestamp, nonce, body hash, and app version.

- Release builds do not read `.env`. `src-tauri/build.rs` loads `CLIENT_APP_SECRET` from the process environment or from gitignored `.env.build.local`, then stores it XOR-obfuscated in the binary.
- Timestamp skew window is 90 seconds.
- Nonces are retained for 190 seconds so a captured request cannot be replayed inside the timestamp window.
- Signature comparison is constant-time.
- A revoked device is rejected even if the HMAC is otherwise valid.

### Layer 4 — Minimum version gate

`MIN_REQUIRED_CLIENT_VERSION` is `"1.2.0"`. A request whose `X-Aegis-App-Version` is present and older than 1.2.0 receives **426** `UPGRADE_REQUIRED`.

The global gate applies that version check whenever the version header is present. Strict HMAC attestation is required for:

- `/v1/ai/*`
- `/v1/client/register` after the challenge
- `/v1/account/sync` and `/v1/sync`
- `/v1/chat/*` when an `Authorization` header is present
- desktop Google code exchange, and desktop email login or verification when attestation headers are present

Browser requests that send no app-version header are not treated as outdated desktop clients. v1.5.1 satisfies the 1.2.0 minimum.

## 2. Zero-knowledge Cloud Remote

Cloud Remote pairing stores X25519 public keys on the account devices. The relay forwards nonce, ciphertext, and sequence numbers. It does not decrypt telemetry, RPC, snapshots, or device messages.

Specification implemented in `src-tauri/src/relay/e2ee.rs`:

- Public keys: raw 32-byte X25519, Standard Base64 (44 characters).
- Shared secret: X25519 Diffie-Hellman.
- Session key: HKDF-SHA256, salt `"aegis-e2ee-v1"`, info `"{desktop_device_id}:{mobile_device_id}"`.
- Envelope plaintext: `{ "ts": unix_ms, "seq": u64, "body": JSON }`.
- Cipher: AES-256-GCM, 12-byte nonce, ciphertext includes the 16-byte tag, both Standard Base64.
- Replay window: reject `|now - ts| > 120000` ms, or a `seq` that is not strictly increasing per peer.
- Desktop outbound `seq`: `max(last_seq + 1, unix_ms)`, persisted to `relay_seq.json`.

**Cloud Monitoring** and **Allow Remote Control** default to off. Mutating remote actions require the control flag. Phone-to-PC `send_message` is allowed when Cloud Monitoring is on and the phone is paired.

Mobile Google sign-in uses `GET /v1/auth/google/start?platform=mobile` and the web OAuth client. Desktop loopback PKCE is unchanged.

## 3. Cloud hardening

- Provider API keys are not loaded from `.env`. They are entered in the admin console and stored with AES-256-GCM.
- Provider base URLs must be public HTTPS. Private, loopback, link-local, and metadata addresses are rejected. Response sizes are capped.
- Passwords use Argon2id. OTP codes are stored as hashes, expire, and lock after five wrong attempts. Each email is limited to five OTP sends per hour.
- SQLite access uses bound parameters.
- `ADMIN_EMAILS` is trimmed and case-insensitive. If the list is empty, no account is an admin.
- Admin mutations write `admin_audit_logs`.
- The admin console is a separate private web app. This repository documents the admin HTTP API; it does not embed admin passwords, operator emails, or a private admin hostname.
- JWTs are HS256 and last 30 days. Password reset advances `sessions_valid_after` so older tokens stop working.
- Sync payloads reject sensitive keys such as API keys, secrets, passwords, and tokens.
- The service binds to loopback by default and is intended to sit behind Caddy TLS.
- Chat titles, pending tasks, and message bodies are AES-256-GCM encrypted at rest.

## 4. Desktop hardening

- Cloud JWTs and the device secret are protected with Win32 DPAPI (`v2:dpapi:`).
- Tier-2 actions require a single-use `approval_token` verified in Rust. The token is not returned by the chat run-status commands.
- Protected Windows processes cannot be terminated by a hallucinated plan.
- `run_readonly_pwsh` uses the Rust static checker and the PowerShell AST parser, a 15 second timeout, and `CREATE_NO_WINDOW`.
- Paths are rewritten to `C:\Users\<USER>\...`. Tokens and secrets in tool output are replaced with `<REDACTED>`.
- In-app updates require a `minisign` signature published with `latest.json`.
- The recommended installer is per-machine NSIS. The MSI is the managed-deployment package.
- Remote control defaults to off. Remote actions still honor the process denylist and write an audit record.
- Cloud Remote identity keys are stored in `%APPDATA%\AegisPC\relay_keys.json` with Win32 DPAPI.
- Incoming phone messages are length-sanitized (`title` ≤ 80, `body` ≤ 500) before toast display or SQLite storage.

## 5. What judges and operators should not expect

- The desktop does not need a user-supplied cloud API key for managed AI. Guest quota is enforced by the cloud.
- BYOK keys stay on the PC and are sent only to the endpoint the user configured.
- Simulation Mode injects three judge scenarios and does not require a live incident on the tester's PC.
- Android companion notifications are local notifications raised from a live WebSocket event (`device_message` or `approval_needed`). Delivery after the companion process is killed is outside the current Flutter local-notification path.
