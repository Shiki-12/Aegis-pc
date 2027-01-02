# Database Schema — AegisPC v1.5.0

AegisPC uses two SQLite databases. Neither schema stores provider API keys in plaintext.

## 1. Desktop database

**Runtime path:** `%APPDATA%\AegisPC\aegis.db`  
**Engine:** bundled `rusqlite`, WAL mode, foreign keys on.  
**Source:** `src-tauri/src/db/mod.rs`

Preferences that must survive privilege changes live in `%APPDATA%\AegisPC\preferences.json`, not in this database.

### `telemetry_samples`

Periodic health samples.

| Column | Role |
| :--- | :--- |
| `id` | Auto-increment key |
| `recorded_at` | Sample timestamp |
| `cpu_percent`, `ram_percent` | Usage snapshot |
| `disk_free_gb` | Free space on the system drive |
| `health_score` | Score shown on Overview |

### `rollback_sessions`

One row per completed remediation session.

| Column | Role |
| :--- | :--- |
| `id` | Session id |
| `created_at`, `trigger_title`, `category` | When and why the session ran |
| `summary_before_after` | Before vs after summary |
| `saved_ram_mb`, `saved_disk_mb` | Measured savings |
| `actions_count` | Number of executed actions |
| `snapshot_payload_json` | Pre-mutation snapshot used by rollback |
| `restore_point_name` | Optional Windows Restore Point label |
| `can_rollback`, `rolled_back`, `rolled_back_at` | Rollback state |

### `audit_logs`

Append-only tool audit trail: actor, tool name, tier, sanitized arguments, result summary, success flag, and duration.

### `action_plans` and `plan_items`

`action_plans` stores the plan id, plain-language summary, root cause, status, `approval_token_hash`, and approval time. The raw token is not the long-term stored secret; execution verifies a hash.

`plan_items` belongs to a plan and stores title, reason, risk level, tool name, tool arguments, reversibility, selection, and item status.

### `fleet_nodes` and `fleet_command_logs`

`fleet_nodes` caches the last known LAN peer: node id, display name, IP, OS summary, hardware JSON, admin flag, last seen time, status, and health score.

`fleet_command_logs` records dispatched Fleet actions and their results.

### `hardware_snapshots`

Single-row cache (`id = 1`) of the About Computer profile JSON.

### `chat_sessions` and `chat_messages`

`chat_sessions` stores title, timestamps, message count, last preview, optional `target_device_id`, `status`, `pending_task_json`, `origin_device_id`, `cloud_synced_seq`, and `deleted_at`.

`chat_messages` stores role, content, tool-call JSON, optional action-plan id and JSON, attachment metadata JSON, creation time, `origin_device_id`, and `cloud_seq`. Deleting a session cascades to its messages. Assistant replies are committed here before the desktop emits the completion event.

### `relay_messages`

Latest HP ↔ PC device messages, pruned to 50 rows.

| Column | Role |
| :--- | :--- |
| `message_id` | UUID primary key |
| `direction` | `incoming` or `outgoing` |
| `mobile_device_id`, `sender_name` | Peer identity |
| `title`, `body`, `urgent` | Sanitized message payload |
| `timestamp_ms` | Unix milliseconds |

## 2. Cloud database

**Default path:** `./data/aegis-cloud.db` (`DATABASE_PATH`)  
**Engine:** SQLite WAL, foreign keys on, busy timeout 5000 ms.  
**Source:** `aegis-cloud/src/db.rs`  
**File mode on Unix:** database files `0600`, data directory `0700`.

Sensitive cloud secrets are encrypted with **AES-256-GCM** using `ENCRYPTION_MASTER_KEY`. That covers provider API keys (`ai_providers.api_key_encrypted`) and client device secrets (`client_attestations.secret_encrypted`). The admin UI only receives a masked key hint.

### Account and sync

| Table | Main columns | Role |
| :--- | :--- | :--- |
| `users` | `id`, `google_sub`, `email`, `name`, `picture`, `plan_tier`, `password_hash`, `email_verified`, `auth_provider`, suspension and quota override columns, `sessions_valid_after` | Accounts. Passwords are Argon2id hashes. Email is unique case-insensitively. |
| `email_otp_codes` | `email`, `purpose`, `code_hash`, `attempts`, `expires_at`, `consumed_at` | Email verification, login, and password reset. Codes are stored hashed. |
| `user_sync_profiles` | `user_id`, `preferences_json`, `history_json`, `revision` | Sanitized preference and rollback-summary sync. |
| `user_devices` | `id`, `user_id`, `device_name`, `os_version`, `app_version`, `last_seen_at`, plus `device_type`, `os_info`, `public_key_x25519`, `cloud_remote_enabled`, `allow_remote_control` | Devices linked to a signed-in account. Registration is capped at 3 devices. |

### AI gateway

| Table | Main columns | Role |
| :--- | :--- | :--- |
| `ai_providers` | name, `adapter_type`, `base_url`, encrypted key, hint, priority, weight, health, cooldown | Server-managed provider pool. |
| `ai_models` | `provider_id`, `remote_model_id`, vision/tools flags, probe status | Models collected or imported for a provider. |
| `ai_route_targets` | `route_name` default `aegis-auto`, provider, model, priority, weight, enabled | Active routing targets. |
| `ai_usage_logs` | `subject_key`, model, token counts, status, latency, `quota_exempt` | Daily quota accounting. Transient upstream failures can be marked exempt. |
| `client_attestations` | `device_id`, encrypted device secret, app version, OS info, revoked flag, request count | Desktop device registration for HMAC signing. |

### Operations

| Table | Main columns | Role |
| :--- | :--- | :--- |
| `system_settings` | `key`, `value`, `updated_at`, `updated_by` | Runtime controls such as routing strategy, gateway enabled flag, and circuit-breaker settings. |
| `ip_rules` | `ip`, `rule_type`, reason, expiry | Admin allow/block rules. |
| `traffic_events` | event type, user, device, IP, HTTP status, model, latency, time | Request telemetry. Rows older than **30 days** are pruned on startup and once a day. |
| `admin_audit_logs` | admin email, action, target, reason, details JSON | Admin action history. |
| `relay_pairings` | desktop/mobile device ids, public keys, `revoked_at` | Active E2EE pairings. |
| `relay_pair_codes` | `code`, desktop id, public key, expiry, `used_at` | One-time `XXXX-XXXX` pairing codes. |
| `chat_sessions` | encrypted title, target/origin device, status, pending task | Cross-device chat session metadata. |
| `chat_messages` | encrypted content and metadata, `seq` | Cross-device chat history, AES-256-GCM at rest. |

Default settings inserted on first migration:

- `auto_routing_strategy = failover`
- `ai_gateway_enabled = true`
- `circuit_breaker_threshold = 3`
- `circuit_breaker_cooldown_secs = 120`
