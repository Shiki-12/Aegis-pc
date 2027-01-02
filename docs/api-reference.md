# Aegis Cloud API Reference

**Base URL:** `https://api.aegispc.web.id`  
**Implementation:** `aegis-cloud/src/main.rs` and the modules it routes to.  
**Service version reported by `/health`:** the `aegis-cloud` package version, currently **1.2.0**.

Unless noted, JSON errors use `{ "ok": false, "error": "...", "errorCode": "..." }` when a stable code exists.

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

These routes require a signed-in Bearer JWT. Device registration is capped at 3 devices per account.

| Method | Path | Purpose |
| :--- | :--- | :--- |
| `GET` | `/v1/devices` | List account devices, pairing state, and `maxDevices` |
| `POST` | `/v1/devices/register` | Register or refresh this desktop or phone |
| `PATCH` / `DELETE` | `/v1/devices/{device_id}` | Update Cloud Remote flags or remove a device |
| `POST` | `/v1/relay/pair/init` | Create a one-time `XXXX-XXXX` pairing code |
| `POST` | `/v1/relay/pair/claim` | Phone claims a pairing code |
| `DELETE` | `/v1/relay/pair/{pairing_id}` | Revoke a pairing |
| `POST` | `/v1/relay/snapshot` | Store an E2EE widget snapshot |
| `GET` | `/v1/relay/snapshot/{desktop_device_id}` | Read the latest snapshot ciphertext |
| `GET` | `/v1/relay/status/{desktop_device_id}` | Desktop relay presence |
| `GET` | `/v1/relay/ws` | E2EE WebSocket relay for telemetry, RPC, and events |
| `GET` / `POST` | `/v1/chat/sessions` | List or upsert encrypted chat sessions |
| `PATCH` / `DELETE` | `/v1/chat/sessions/{id}` | Update or delete a chat session |
| `GET` / `POST` | `/v1/chat/sessions/{id}/messages` | List or append encrypted chat messages |

A fourth device registration returns `409` `DEVICE_LIMIT_REACHED`.

## Client attestation

| Method | Path | Auth | Purpose |
| :--- | :--- | :--- | :--- |
| `POST` | `/v1/client/challenge` | Public, rate-limited | Issue a short-lived PoW challenge |
| `POST` | `/v1/client/register` | Client proof | Register the device and return the device secret material used for later HMAC signing |

## Managed AI gateway

| Method | Path | Auth | Purpose |
| :--- | :--- | :--- | :--- |
| `GET` | `/v1/ai/quota` | Signed desktop client; JWT when signed in | Remaining daily quota |
| `POST` | `/v1/ai/chat/completions` | Signed desktop client; JWT when signed in | Managed chat completion routed by Aegis Auto |

Successful AI responses may include `x-aegis-quota-remaining` and `x-aegis-routed-provider`.

| HTTP | Code | Meaning |
| :--- | :--- | :--- |
| `403` | `CLIENT_ATTESTATION_REQUIRED`, `INVALID_CLIENT_SIGNATURE`, `CLIENT_REVOKED` | Missing, invalid, or revoked desktop signature |
| `426` | `UPGRADE_REQUIRED` | Desktop version is below `1.2.0` |
| `429` | `RATE_LIMITED` or quota exhaustion | Per-IP limit or daily quota reached |
| `503` | `AI_GATEWAY_DISABLED` | Master AI kill switch is on |
| `503` | `AI_NO_ACTIVE_PROVIDER` | No enabled route target |
| `503` | `GUEST_AI_DISABLED` | Guest managed AI is paused |

Default quotas are 5 guest requests per day and 45 signed-in requests per day. Admins can override those limits at runtime.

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
| `GET` | `/v1/admin/client-devices` | List attested desktop devices |
| `POST` | `/v1/admin/client-devices/cleanup` | Remove stale client device rows |
| `DELETE` | `/v1/admin/client-devices/{device_id}` | Delete a client device record |
| `POST` | `/v1/admin/client-devices/{device_id}/revoke` | Revoke a device so its signatures fail |

Provider create and update accept an API key. Responses return only a masked hint.
