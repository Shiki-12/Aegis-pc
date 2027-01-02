# Aegis Cloud API Reference

**Base URL:** `https://api.aegispc.web.id`  
**Implementation:** `aegis-cloud/src/main.rs` and the modules it routes to.  
**Service version reported by `/health`:** the `aegis-cloud` package version, currently **1.2.0**.

Unless noted, JSON errors use `{ "ok": false, "error": "...", "errorCode": "..." }` when a stable code exists.

Body limits: ordinary JSON **1 MB**, account sync and chat **512 KB**, managed AI **8 MB**.

## Health and public config

| Method | Path | Auth | Purpose |
| :--- | :--- | :--- | :--- |
| `GET` | `/health` | Public | `ok`, `service`, `version`, `aiGatewayReady`, `googleAuthReady`, `googleWebAuthReady`, `emailAuthReady` |
| `GET` | `/v1/auth/config` | Public | Safe public OAuth client ids and auth readiness. Does not return secrets. |

## Auth and account

| Method | Path | Auth | Purpose |
| :--- | :--- | :--- | :--- |
| `GET` | `/v1/auth/google/start` | Public; `platform=mobile` uses the web OAuth client | Start Google OAuth |
| `GET` | `/v1/auth/google/callback` | Public | Finish Google OAuth and redirect |
| `POST` | `/v1/auth/google/exchange` | Desktop attestation | Exchange a loopback PKCE code for a JWT |
| `POST` | `/v1/auth/google/web-signin` | Public web Google token | Portal sign-in |
| `POST` | `/v1/auth/register` | Public | Start email registration |
| `POST` | `/v1/auth/verify-email` | Public, plus attestation when the desktop sends those headers | Verify the 6-digit OTP |
| `POST` | `/v1/auth/resend-otp` | Public | Resend OTP, subject to cooldown and hourly cap |
| `POST` | `/v1/auth/login` | Public, plus attestation when the desktop sends those headers | Email and password login |
| `POST` | `/v1/auth/forgot-password` | Public | Start password reset |
| `POST` | `/v1/auth/reset-password` | Public | Finish password reset and invalidate older sessions |
| `GET` | `/v1/account/me` | Bearer JWT | Profile, tier, quota, devices, sync revision |
| `DELETE` | `/v1/account/me` | Bearer JWT | Delete the signed-in account |
| `GET` | `/v1/account/overview` | Bearer JWT | Account overview |
| `GET` | `/v1/account/devices` | Bearer JWT | List linked devices |
| `DELETE` | `/v1/account/devices/{device_id}` | Bearer JWT | Remove a linked device |
| `GET` / `PUT` | `/v1/account/sync` | Bearer JWT + desktop attestation | Download or upload sanitized sync data |
| `GET` / `PUT` | `/v1/sync` | Same as `/v1/account/sync` | Compatibility alias |

Sync bodies are capped separately from ordinary JSON bodies. Sensitive keys are rejected.

## Devices, Cloud Remote, and chat sync

These routes require a signed-in Bearer JWT. Chat routes also require desktop attestation when the `Authorization` header is present. Device registration is capped at 3 devices per account.

| Method | Path | Purpose |
| :--- | :--- | :--- |
| `GET` | `/v1/devices` | List account devices, pairing state, and `maxDevices` |
| `POST` | `/v1/devices/register` | Register or refresh this desktop or phone |
| `PATCH` / `DELETE` | `/v1/devices/{device_id}` | Update Cloud Remote flags or remove a device |
| `POST` | `/v1/relay/pair/init` | Create a one-time `XXXX-XXXX` pairing code (`ttlSeconds` 300) |
| `POST` | `/v1/relay/pair/claim` | Phone claims a pairing code |
| `DELETE` | `/v1/relay/pair/{pairing_id}` | Revoke a pairing |
| `POST` | `/v1/relay/snapshot` | Store an E2EE widget snapshot |
| `GET` | `/v1/relay/snapshot/{desktop_device_id}` | Read the latest snapshot ciphertext |
| `GET` | `/v1/relay/status/{desktop_device_id}` | Desktop relay presence |
| `GET` | `/v1/relay/ws` | E2EE WebSocket relay for telemetry, RPC, and events |
| `GET` / `POST` | `/v1/chat/sessions` | List or upsert encrypted chat sessions |
| `PATCH` / `DELETE` | `/v1/chat/sessions/{id}` | Update or delete a chat session |
| `GET` / `POST` | `/v1/chat/sessions/{id}/messages` | List or append encrypted chat messages |

A fourth device registration returns `409` `DEVICE_LIMIT_REACHED`. A device already linked to another account returns `409` `DEVICE_OWNED`. If Cloud Relay is disabled, relay routes return `503` `RELAY_DISABLED`.

## Client attestation

| Method | Path | Auth | Purpose |
| :--- | :--- | :--- | :--- |
| `POST` | `/v1/client/challenge` | Public, rate-limited | Issue a short-lived PoW challenge |
| `POST` | `/v1/client/register` | Client proof | Register the device and return the device secret material used for later HMAC signing. Optional `platform`: `windows` or `android`. |

## Managed AI gateway

| Method | Path | Auth | Purpose |
| :--- | :--- | :--- | :--- |
| `GET` | `/v1/ai/quota` | Signed desktop client; JWT when signed in | Remaining daily quota |
| `POST` | `/v1/ai/chat/completions` | Signed desktop client; JWT when signed in | Managed chat completion routed by Aegis Auto |

Successful AI responses may include `x-aegis-quota-remaining` and `x-aegis-routed-provider`.

| HTTP | Code | Meaning |
| :--- | :--- | :--- |
| `403` | `CLIENT_ATTESTATION_REQUIRED`, `INVALID_CLIENT_SIGNATURE`, `CLIENT_REVOKED` | Missing, invalid, or revoked desktop signature |
| `409` | `DEVICE_LIMIT_REACHED` | Account already has 3 devices |
| `426` | `UPGRADE_REQUIRED` | Client version is below `1.2.0` |
| `429` | `RATE_LIMITED` or quota exhaustion | Per-IP limit or daily quota reached |
| `503` | `AI_GATEWAY_DISABLED` | Master AI kill switch is on |
| `503` | `AI_NO_ACTIVE_PROVIDER` | No enabled route target |
| `503` | `GUEST_AI_DISABLED` | Guest managed AI is paused |
| `503` | `RELAY_DISABLED` | Cloud relay kill switch is on |

Default quotas are 5 guest requests per day and 45 signed-in requests per day. Admins can override those limits at runtime.

## WebSocket `/v1/relay/ws`

Connect with a Bearer JWT in the `Authorization` header or `?token=`, plus `deviceId` as a query parameter or `X-Aegis-Device-Id`. The device must belong to the signed-in account. A desktop whose Cloud Monitoring flag is off receives `403` `CLOUD_REMOTE_DISABLED`.

### Frames the server may send

| `type` | Meaning |
| :--- | :--- |
| `peer_status` | `{ deviceId, status: "online" \| "offline" }` |
| `viewer_state` | `{ active, viewerCount }` sent to the watched desktop |
| `pair_completed` | Desktop receives `pairingId`, `mobileDeviceId`, `mobileName`, `mobilePublicKey` |
| `e2ee_telemetry` | Forwarded E2EE envelope |
| `e2ee_rpc_request` / `e2ee_rpc_response` | Forwarded E2EE RPC envelope |
| `e2ee_event` | Forwarded E2EE event envelope (`device_message`, `approval_needed`, and similar) |
| `peer_offline` | RPC target is not connected; includes `requestId` and `targetDeviceId` |
| `relay_disabled` | Relay was turned off while the socket was open |

### Frames the client may send

| `type` | Meaning |
| :--- | :--- |
| `watch_device` | `{ targetDeviceId, active }` — only if the two devices are paired |
| `e2ee_telemetry` | Desktop telemetry envelope for current watchers |
| `e2ee_rpc_request` | Phone → desktop RPC |
| `e2ee_rpc_response` | Desktop → phone RPC result |
| `e2ee_event` | Device message or approval event |

Every E2EE frame carries `fromDeviceId`, `toDeviceId` when directed, `nonce`, `ciphertext`, and `seq`. The relay checks that `fromDeviceId` matches the connected device and that the pair is active. It does not decrypt the envelope.

### E2EE RPC body

After decryption, the desktop executes `action` from `src-tauri/src/relay/rpc.rs`:

| Action | Control flag required | Notes |
| :--- | :--- | :--- |
| `ping_sync` | No | Desktop name, app version, Cloud Remote flags |
| `remote_scan` | No | `scope`: `quick` (default), `processes`, or `full`. Payload clipped at 24 KB |
| `stage_plan` | No | Stages a HITL plan; does not execute |
| `approve_plan` | Yes | Issues a Rust `approval_token` and executes staged items |
| `reject_plan` | Yes | Rejects the staged plan |
| `control_action` | Yes | Whitelist: `kill_process`, `focus_boost`, `flush_dns`, `lock_screen`, `sleep_pc`, `toggle_pill`, `deep_audit` |
| `send_message` | No | Requires Cloud Monitoring; title ≤ 80, body ≤ 500 |
| `resync` | No | Returns a fresh scan snapshot |

If Allow Remote Control is off, mutating actions return `REMOTE_CONTROL_DISABLED`. Unknown actions return `INVALID_ACTION`.

## Admin console API

All `/v1/admin/*` routes require a signed-in admin whose email is listed in `ADMIN_EMAILS`.

| Method | Path | Purpose |
| :--- | :--- | :--- |
| `GET` | `/v1/admin/overview` | Service overview, including minimum client version |
| `GET` | `/v1/admin/users` | List users |
| `GET` / `DELETE` | `/v1/admin/users/{user_id}` | Read or delete a user |
| `POST` | `/v1/admin/users/{user_id}/reset-quota` | Reset daily usage |
| `POST` | `/v1/admin/users/{user_id}/quota-block` | Temporarily block quota |
| `PATCH` | `/v1/admin/users/{user_id}/quota` | Set a custom daily limit |
| `POST` | `/v1/admin/users/{user_id}/verify-email` | Mark email verified |
| `POST` | `/v1/admin/users/{user_id}/suspend` | Suspend an account |
| `DELETE` | `/v1/admin/users/{user_id}/devices/{device_id}` | Remove a user's linked device |
| `GET` | `/v1/admin/traffic` | Recent traffic events |
| `POST` | `/v1/admin/ip-rules` | Create an IP rule |
| `DELETE` | `/v1/admin/ip-rules/{ip}` | Delete an IP rule |
| `GET` | `/v1/admin/telemetry/devices` | Device telemetry |
| `GET` / `PATCH` | `/v1/admin/settings` | Read or update runtime settings, including gateway and guest kill switches |
| `GET` | `/v1/admin/audit-logs` | Admin audit trail |
| `GET` / `POST` | `/v1/admin/providers` | List or create providers |
| `PATCH` / `DELETE` | `/v1/admin/providers/{id}` | Update or delete a provider |
| `POST` | `/v1/admin/providers/{id}/test` | Ping a provider |
| `POST` | `/v1/admin/providers/{id}/reset-cooldown` | Clear provider cooldown |
| `POST` | `/v1/admin/providers/{id}/import-models` | Auto-collect models |
| `GET` | `/v1/admin/providers/{id}/models` | List models for a provider |
| `PATCH` | `/v1/admin/models/{id}` | Enable, disable, or edit a model |
| `POST` | `/v1/admin/models/{id}/probe` | Probe one model |
| `GET` / `PUT` | `/v1/admin/routing` | Read or replace `aegis-auto` route targets and strategy |
| `GET` | `/v1/admin/client-devices` | List attested client devices |
| `POST` | `/v1/admin/client-devices/cleanup` | Remove stale client device rows |
| `DELETE` | `/v1/admin/client-devices/{device_id}` | Delete a client device record |
| `POST` | `/v1/admin/client-devices/{device_id}/revoke` | Revoke a device so its signatures fail |

Provider create and update accept an API key. Responses return only a masked hint.
