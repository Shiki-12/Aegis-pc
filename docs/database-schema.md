# Database Schema — AegisPC v1.5.1

AegisPC uses two SQLite databases. Neither schema stores provider API keys in plaintext.

## 1. Desktop database

**Runtime path:** `%APPDATA%\AegisPC\aegis.db`  
**Engine:** bundled `rusqlite`, WAL mode, `synchronous = NORMAL`, foreign keys on.  
**Source:** `src-tauri/src/db/mod.rs`

Preferences that must survive privilege changes live in `%APPDATA%\AegisPC\preferences.json`, not in this database. `telemetry_samples` is auto-pruned to the latest **2,000** rows.

### `telemetry_samples`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `INTEGER PRIMARY KEY AUTOINCREMENT` |
| `recorded_at` | `TEXT NOT NULL` |
| `cpu_percent` | `INTEGER NOT NULL` |
| `ram_percent` | `INTEGER NOT NULL` |
| `disk_free_gb` | `REAL NOT NULL` |
| `health_score` | `INTEGER NOT NULL` |

Index: `idx_telemetry_recorded_at` on `recorded_at`.

### `rollback_sessions`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `created_at` | `TEXT NOT NULL` |
| `trigger_title` | `TEXT NOT NULL` |
| `category` | `TEXT NOT NULL` |
| `summary_before_after` | `TEXT NOT NULL` |
| `saved_ram_mb` | `REAL NOT NULL DEFAULT 0` |
| `saved_disk_mb` | `REAL NOT NULL DEFAULT 0` |
| `actions_count` | `INTEGER NOT NULL DEFAULT 1` |
| `snapshot_payload_json` | `TEXT NOT NULL DEFAULT '{}'` |
| `restore_point_name` | `TEXT` |
| `can_rollback` | `INTEGER NOT NULL DEFAULT 0` |
| `rolled_back` | `INTEGER NOT NULL DEFAULT 0` |
| `rolled_back_at` | `TEXT` |

### `audit_logs`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `created_at` | `TEXT NOT NULL` |
| `actor` | `TEXT NOT NULL` |
| `tool_name` | `TEXT NOT NULL` |
| `tier` | `TEXT NOT NULL` |
| `args_sanitized` | `TEXT NOT NULL DEFAULT '{}'` |
| `result_summary` | `TEXT NOT NULL` |
| `success` | `INTEGER NOT NULL DEFAULT 1` |
| `duration_ms` | `INTEGER NOT NULL DEFAULT 0` |

### `action_plans`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `created_at` | `TEXT NOT NULL` |
| `trigger_title` | `TEXT NOT NULL` |
| `plain_summary` | `TEXT NOT NULL` |
| `root_cause` | `TEXT NOT NULL` |
| `status` | `TEXT NOT NULL` |
| `approval_token_hash` | `TEXT` |
| `approved_at` | `TEXT` |

The raw `approval_token` is not stored. Execution verifies a hash.

### `plan_items`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `plan_id` | `TEXT NOT NULL`, `FOREIGN KEY (plan_id) REFERENCES action_plans(id) ON DELETE CASCADE` |
| `title` | `TEXT NOT NULL` |
| `why_recommended` | `TEXT NOT NULL` |
| `risk_level` | `TEXT NOT NULL` |
| `tool_name` | `TEXT NOT NULL` |
| `tool_args_json` | `TEXT NOT NULL DEFAULT '{}'` |
| `reversible` | `INTEGER NOT NULL DEFAULT 0` |
| `selected` | `INTEGER NOT NULL DEFAULT 1` |
| `status` | `TEXT NOT NULL DEFAULT 'PENDING'` |

### `fleet_nodes`

| Column | Type / constraint |
| :--- | :--- |
| `node_id` | `TEXT PRIMARY KEY` |
| `display_name` | `TEXT NOT NULL` |
| `ip_address` | `TEXT NOT NULL` |
| `os_summary` | `TEXT NOT NULL` |
| `hardware_json` | `TEXT NOT NULL DEFAULT '{}'` |
| `is_admin` | `INTEGER NOT NULL DEFAULT 0` |
| `last_seen_at` | `TEXT NOT NULL` |
| `last_status` | `TEXT NOT NULL` |
| `last_health_score` | `INTEGER NOT NULL DEFAULT 0` |

### `fleet_command_logs`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `created_at` | `TEXT NOT NULL` |
| `node_id` | `TEXT NOT NULL` |
| `node_name` | `TEXT NOT NULL` |
| `action_type` | `TEXT NOT NULL` |
| `target_label` | `TEXT NOT NULL` |
| `reason` | `TEXT NOT NULL DEFAULT ''` |
| `status` | `TEXT NOT NULL` |
| `result_message` | `TEXT NOT NULL DEFAULT ''` |

### `hardware_snapshots`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `INTEGER PRIMARY KEY CHECK (id = 1)` |
| `updated_at` | `TEXT NOT NULL` |
| `profile_json` | `TEXT NOT NULL` |

### `chat_sessions`

Created columns plus additive migrations:

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `title` | `TEXT NOT NULL` |
| `created_at` | `TEXT NOT NULL` |
| `updated_at` | `TEXT NOT NULL` |
| `message_count` | `INTEGER NOT NULL DEFAULT 0` |
| `last_preview` | `TEXT NOT NULL DEFAULT ''` |
| `target_device_id` | `TEXT` |
| `status` | `TEXT NOT NULL DEFAULT 'idle'` |
| `pending_task_json` | `TEXT` |
| `origin_device_id` | `TEXT` |
| `cloud_synced_seq` | `INTEGER NOT NULL DEFAULT 0` |
| `deleted_at` | `TEXT` |

### `chat_messages`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `session_id` | `TEXT NOT NULL`, `FOREIGN KEY (session_id) REFERENCES chat_sessions(id) ON DELETE CASCADE` |
| `role` | `TEXT NOT NULL` |
| `content` | `TEXT NOT NULL` |
| `tool_calls_json` | `TEXT` |
| `action_plan_id` | `TEXT` |
| `action_plan_json` | `TEXT` |
| `attachments_json` | `TEXT` |
| `created_at` | `TEXT NOT NULL` |
| `origin_device_id` | `TEXT` |
| `cloud_seq` | `INTEGER NOT NULL DEFAULT 0` |

Index: `idx_chat_messages_session` on `(session_id, created_at)`. Assistant replies are committed here before the desktop emits the completion event.

### `relay_messages`

Latest HP ↔ PC device messages, pruned to **50** rows.

| Column | Type / constraint |
| :--- | :--- |
| `message_id` | `TEXT PRIMARY KEY` |
| `direction` | `TEXT NOT NULL` (`incoming` or `outgoing`) |
| `mobile_device_id` | `TEXT NOT NULL` |
| `sender_name` | `TEXT NOT NULL` |
| `title` | `TEXT NOT NULL` |
| `body` | `TEXT NOT NULL` |
| `urgent` | `INTEGER NOT NULL DEFAULT 0` |
| `timestamp_ms` | `INTEGER NOT NULL` |

Index: `idx_relay_messages_ts` on `timestamp_ms DESC`.

## 2. Cloud database

**Default path:** `./data/aegis-cloud.db` (`DATABASE_PATH`)  
**Engine:** SQLite WAL, `synchronous = NORMAL`, foreign keys on, `busy_timeout = 5000`.  
**Source:** `aegis-cloud/src/db.rs`  
**File mode on Unix:** database files `0600`, data directory `0700`.

Sensitive cloud secrets are encrypted with **AES-256-GCM** using `ENCRYPTION_MASTER_KEY`. That covers provider API keys (`ai_providers.api_key_encrypted`), client device secrets (`client_attestations.secret_encrypted`), and chat titles / pending tasks / message bodies. The admin UI only receives a masked key hint.

### `users`

Created columns:

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `google_sub` | `TEXT UNIQUE` |
| `email` | `TEXT NOT NULL` |
| `name` | `TEXT NOT NULL` |
| `picture` | `TEXT` |
| `plan_tier` | `TEXT NOT NULL DEFAULT 'free'` |
| `password_hash` | `TEXT` (Argon2id) |
| `email_verified` | `INTEGER NOT NULL DEFAULT 0` |
| `auth_provider` | `TEXT NOT NULL DEFAULT 'google'` |
| `created_at` | `TEXT NOT NULL` |
| `last_login_at` | `TEXT NOT NULL` |

Additive admin columns: `is_suspended INTEGER NOT NULL DEFAULT 0`, `suspended_reason TEXT`, `quota_blocked_until TEXT`, `quota_block_reason TEXT`, `custom_daily_limit INTEGER`, `quota_reset_at TEXT`, `quota_reset_date TEXT`, `sessions_valid_after INTEGER NOT NULL DEFAULT 0`.

Unique index: `idx_users_email_lower` on `LOWER(email)`.

### `email_otp_codes`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `email` | `TEXT NOT NULL` |
| `purpose` | `TEXT NOT NULL` |
| `code_hash` | `TEXT NOT NULL` |
| `attempts` | `INTEGER NOT NULL DEFAULT 0` |
| `expires_at` | `TEXT NOT NULL` |
| `consumed_at` | `TEXT` |
| `created_at` | `TEXT NOT NULL` |

Index: `idx_email_otp_lookup` on `(email, purpose, created_at)`.

### `user_sync_profiles`

| Column | Type / constraint |
| :--- | :--- |
| `user_id` | `TEXT PRIMARY KEY`, `FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE` |
| `preferences_json` | `TEXT NOT NULL DEFAULT '{}'` |
| `history_json` | `TEXT NOT NULL DEFAULT '[]'` |
| `revision` | `INTEGER NOT NULL DEFAULT 1` |
| `updated_at` | `TEXT NOT NULL` |

### `user_devices`

Created columns: `id TEXT PRIMARY KEY`, `user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE`, `device_name TEXT NOT NULL`, `os_version TEXT NOT NULL DEFAULT ''`, `app_version TEXT NOT NULL DEFAULT ''`, `last_seen_at TEXT NOT NULL`.

Additive relay columns: `device_type TEXT NOT NULL DEFAULT 'desktop_windows'`, `os_info TEXT`, `public_key_x25519 TEXT`, `cloud_remote_enabled INTEGER NOT NULL DEFAULT 0`, `allow_remote_control INTEGER NOT NULL DEFAULT 0`, `created_at TEXT NOT NULL DEFAULT ''`.

Index: `idx_user_devices_user_id`. Registration is capped at **3** devices per account.

### `ai_providers`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `name` | `TEXT NOT NULL` |
| `adapter_type` | `TEXT NOT NULL` |
| `base_url` | `TEXT NOT NULL` |
| `api_key_encrypted` | `TEXT NOT NULL` |
| `api_key_hint` | `TEXT NOT NULL` |
| `custom_headers_json` | `TEXT` |
| `enabled` | `INTEGER NOT NULL DEFAULT 1` |
| `priority` | `INTEGER NOT NULL DEFAULT 100` |
| `weight` | `INTEGER NOT NULL DEFAULT 100` |
| `health_status` | `TEXT NOT NULL DEFAULT 'unknown'` |
| `last_latency_ms` | `INTEGER` |
| `last_error` | `TEXT` |
| `consecutive_failures` | `INTEGER NOT NULL DEFAULT 0` |
| `cooldown_until` | `TEXT` |
| `last_checked_at` | `TEXT` |
| `created_at` | `TEXT NOT NULL` |
| `updated_at` | `TEXT NOT NULL` |

### `ai_models`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `provider_id` | `TEXT NOT NULL REFERENCES ai_providers(id) ON DELETE CASCADE` |
| `remote_model_id` | `TEXT NOT NULL` |
| `display_name` | `TEXT NOT NULL` |
| `owned_by` | `TEXT` |
| `context_window` | `INTEGER` |
| `supports_vision` | `INTEGER NOT NULL DEFAULT 0` |
| `supports_tools` | `INTEGER NOT NULL DEFAULT 1` |
| `enabled` | `INTEGER NOT NULL DEFAULT 1` |
| `probe_status` | `TEXT NOT NULL DEFAULT 'untested'` |
| `last_probe_latency_ms` | `INTEGER` |
| `last_probe_error` | `TEXT` |
| `last_checked_at` | `TEXT` |
| `created_at` | `TEXT NOT NULL` |
| | `UNIQUE(provider_id, remote_model_id)` |

### `ai_route_targets`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `route_name` | `TEXT NOT NULL DEFAULT 'aegis-auto'` |
| `provider_id` | `TEXT NOT NULL REFERENCES ai_providers(id) ON DELETE CASCADE` |
| `model_id` | `TEXT NOT NULL REFERENCES ai_models(id) ON DELETE CASCADE` |
| `priority` | `INTEGER NOT NULL DEFAULT 100` |
| `weight` | `INTEGER NOT NULL DEFAULT 100` |
| `enabled` | `INTEGER NOT NULL DEFAULT 1` |
| `created_at` | `TEXT NOT NULL` |
| | `UNIQUE(route_name, model_id)` |

### `ai_usage_logs`

Created columns: `id TEXT PRIMARY KEY`, `subject_key TEXT NOT NULL`, `model TEXT NOT NULL`, `prompt_tokens INTEGER NOT NULL DEFAULT 0`, `completion_tokens INTEGER NOT NULL DEFAULT 0`, `status_code INTEGER NOT NULL`, `latency_ms INTEGER NOT NULL`, `created_at TEXT NOT NULL`. Additive column: `quota_exempt INTEGER NOT NULL DEFAULT 0`.

Index: `idx_ai_usage_subject_created` on `(subject_key, created_at)`.

### `client_attestations`

| Column | Type / constraint |
| :--- | :--- |
| `device_id` | `TEXT PRIMARY KEY` |
| `secret_encrypted` | `TEXT NOT NULL` |
| `app_version` | `TEXT` |
| `os_info` | `TEXT` |
| `revoked` | `INTEGER NOT NULL DEFAULT 0` |
| `revoked_reason` | `TEXT` |
| `first_seen_at` | `TEXT NOT NULL` |
| `last_seen_at` | `TEXT NOT NULL` |
| `request_count` | `INTEGER NOT NULL DEFAULT 0` |
| `platform` | `TEXT NOT NULL DEFAULT 'windows'` (`windows` or `android`) |

### `system_settings`

| Column | Type / constraint |
| :--- | :--- |
| `key` | `TEXT PRIMARY KEY` |
| `value` | `TEXT NOT NULL` |
| `updated_at` | `TEXT NOT NULL` |
| `updated_by` | `TEXT` |

Default settings inserted on first migration:

- `auto_routing_strategy = failover`
- `ai_gateway_enabled = true`
- `circuit_breaker_threshold = 3`
- `circuit_breaker_cooldown_secs = 120`
- `cloud_relay_enabled = true`

The obsolete `strict_client_signing` setting is deleted on migration.

### `ip_rules`

| Column | Type / constraint |
| :--- | :--- |
| `ip` | `TEXT PRIMARY KEY` |
| `rule_type` | `TEXT NOT NULL` |
| `reason` | `TEXT` |
| `expires_at` | `TEXT` |
| `created_at` | `TEXT NOT NULL` |
| `created_by` | `TEXT` |

### `traffic_events`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `INTEGER PRIMARY KEY AUTOINCREMENT` |
| `event_type` | `TEXT NOT NULL` |
| `user_id` | `TEXT` |
| `device_id` | `TEXT` |
| `ip` | `TEXT` |
| `http_status` | `INTEGER` |
| `model` | `TEXT` |
| `latency_ms` | `INTEGER` |
| `created_at` | `TEXT NOT NULL` |

Rows older than **30 days** are pruned on startup and once a day.

### `admin_audit_logs`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `admin_email` | `TEXT NOT NULL` |
| `action` | `TEXT NOT NULL` |
| `target_type` | `TEXT NOT NULL` |
| `target_id` | `TEXT` |
| `reason` | `TEXT` |
| `details_json` | `TEXT` |
| `created_at` | `TEXT NOT NULL` |

### `relay_pairings`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `user_id` | `TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE` |
| `desktop_device_id` | `TEXT NOT NULL REFERENCES user_devices(id) ON DELETE CASCADE` |
| `mobile_device_id` | `TEXT NOT NULL REFERENCES user_devices(id) ON DELETE CASCADE` |
| `desktop_public_key` | `TEXT NOT NULL` |
| `mobile_public_key` | `TEXT NOT NULL` |
| `created_at` | `TEXT NOT NULL` |
| `revoked_at` | `TEXT` |
| | `UNIQUE(desktop_device_id, mobile_device_id)` |

### `relay_pair_codes`

| Column | Type / constraint |
| :--- | :--- |
| `code` | `TEXT PRIMARY KEY` |
| `user_id` | `TEXT NOT NULL` |
| `desktop_device_id` | `TEXT NOT NULL` |
| `desktop_public_key` | `TEXT NOT NULL` |
| `expires_at` | `TEXT NOT NULL` |
| `used_at` | `TEXT` |

### Cloud `chat_sessions`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `user_id` | `TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE` |
| `title_encrypted` | `TEXT NOT NULL` |
| `target_device_id` | `TEXT` |
| `status` | `TEXT NOT NULL DEFAULT 'idle'` |
| `pending_task_encrypted` | `TEXT` |
| `origin_device_id` | `TEXT` |
| `created_at` | `TEXT NOT NULL` |
| `updated_at` | `TEXT NOT NULL` |
| `deleted_at` | `TEXT` |

Allowed status values: `idle`, `running`, `paused_disconnected`, `awaiting_approval`.

### Cloud `chat_messages`

| Column | Type / constraint |
| :--- | :--- |
| `id` | `TEXT PRIMARY KEY` |
| `session_id` | `TEXT NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE` |
| `user_id` | `TEXT NOT NULL` |
| `role` | `TEXT NOT NULL` |
| `content_encrypted` | `TEXT NOT NULL` |
| `metadata_encrypted` | `TEXT` |
| `origin_device_id` | `TEXT` |
| `seq` | `INTEGER NOT NULL` |
| `created_at` | `TEXT NOT NULL` |

Allowed roles: `user`, `assistant`, `tool`, `system`.

## 3. Desktop files outside SQLite

| Path | Protection |
| :--- | :--- |
| `%APPDATA%\AegisPC\account_session.json` | Access token, refresh token, and Aegis JWT wrapped with Win32 DPAPI `v2:dpapi:` |
| `%APPDATA%\AegisPC\relay_keys.json` | X25519 secret wrapped with the same DPAPI helper |
| `%APPDATA%\AegisPC\relay_seq.json` | Last outbound E2EE sequence (`last_seq`) |
| `%APPDATA%\AegisPC\preferences.json` | Language, device id, Cloud Remote flags, performance preset |
| `%APPDATA%\AegisPC\ai_config.json` | Optional BYOK endpoint, key, and model |
| `%APPDATA%\AegisPC\account_config.json` | Optional Google desktop OAuth client settings |
