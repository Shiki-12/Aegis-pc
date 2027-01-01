# AegisPC Cloud (`aegis-cloud/`)

Ultra-lightweight Rust backend (`axum` + `tokio` + `rusqlite` bundled WAL) designed to run in **~15–25 MB RAM** on an **AWS EC2 `t3.micro` (1 GB RAM, Ubuntu)**.

Provides:
1. **Managed AI Gateway** (`POST /v1/ai/chat/completions`) — routes requests only to the providers, models and route targets enabled in SQLite (managed via `/v1/admin/*`), and enforces daily quotas (`FREE_DAILY_AI_LIMIT` / `ANON_DAILY_AI_LIMIT`). Providers and API keys are configured only in the admin console. Every `/v1/ai/*` request must be signed by AegisPC v1.2.0 or newer. Desktop v1.2.1 satisfies that gate. The cloud package version remains 1.2.0.
2. **Google OAuth2 Broker & Account DB** (`GET /v1/auth/config`, `POST /v1/auth/google/exchange`) — exchanges PKCE codes using server-side `GOOGLE_CLIENT_ID` & `GOOGLE_CLIENT_SECRET`, validates loopback redirect URIs, and issues 30-day `HS256` JWTs.
3. **Cloud Profile & History Sync** (`GET /v1/account/me`, `GET/PUT /v1/account/sync`, `DELETE /v1/account/devices/{device_id}`) — syncs sanitized preferences & up to 50 rollback summaries per user while rejecting sensitive keys (`apiKey`, `secret`, `password`, tokens).

---

## 5-Minute Deploy Guide (Ubuntu AWS `t3.micro`)

### 1. Create a 1 GB Swap File (Recommended for `cargo build` on 1 GB RAM)
```bash
sudo fallocate -l 1G /swapfile
sudo chmod 600 /swapfile
sudo mkswap /swapfile
sudo swapon /swapfile
echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
```

### 2. Install Build Dependencies & Rust
```bash
sudo apt update && sudo apt install -y build-essential pkg-config git
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
```

### 3. Build Release Binary
```bash
sudo mkdir -p /opt/aegis-cloud/data
sudo chown -R ubuntu:ubuntu /opt/aegis-cloud
cd /opt/aegis-cloud
# Copy the aegis-cloud/ source folder here, then:
cargo build --release
cp target/release/aegis-cloud /opt/aegis-cloud/aegis-cloud
```

### 4. Configure Environment Secrets
```bash
cp .env.example /opt/aegis-cloud/.env
nano /opt/aegis-cloud/.env
```
Generate a strong `JWT_SECRET`:
```bash
openssl rand -hex 32
```
Fill in `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `JWT_SECRET`, `ENCRYPTION_MASTER_KEY`, and `CLIENT_APP_SECRET`. AI provider keys are added later in the admin console. Never commit `.env` or `data/`.

### 5. Install & Start systemd Service
```bash
sudo cp deploy/aegis-cloud.service /etc/systemd/system/aegis-cloud.service
sudo systemctl daemon-reload
sudo systemctl enable --now aegis-cloud
sudo systemctl status aegis-cloud
curl http://127.0.0.1:8787/health
```

### 6. (Optional) Enable Auto-HTTPS with Caddy
```bash
sudo apt install -y debian-keyring debian-archive-keyring apt-transport-https curl
curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/gpg.key' | sudo gpg --dearmor -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg
curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt' | sudo tee /etc/apt/sources.list.d/caddy-stable.list
sudo apt update && sudo apt install -y caddy
sudo cp deploy/Caddyfile.example /etc/caddy/Caddyfile
# Edit domain name inside /etc/caddy/Caddyfile, then:
sudo systemctl reload caddy
```

---

## REST API Endpoints

| Method & Path | Auth | Purpose |
| :--- | :--- | :--- |
| `GET /health` | Public | Health and readiness flags |
| `GET /v1/auth/config` | Public | Safe public OAuth client id and auth readiness |
| `POST /v1/auth/google/exchange` | Desktop attestation | Exchange a loopback PKCE code for a JWT |
| `GET /v1/account/me` | Bearer JWT | Profile, tier, quota, devices, sync revision |
| `GET` / `PUT /v1/account/sync` and `/v1/sync` | Bearer JWT plus desktop attestation | Sanitized preference sync |
| `DELETE /v1/account/devices/{device_id}` | Bearer JWT | Remove a linked device |
| `POST /v1/client/challenge` | Public, rate-limited | Issue a proof-of-work challenge |
| `POST /v1/client/register` | Client proof | Register an attested desktop device |
| `POST /v1/ai/chat/completions` | Signed AegisPC client, plus Bearer JWT when signed in | Managed AI proxy with daily quota enforcement |
| `/v1/admin/*` | Admin JWT whose email is listed in `ADMIN_EMAILS` | Users, traffic, providers, routing, client devices, settings, and audit logs |

The full route list is in [`docs/api-reference.md`](../docs/api-reference.md).
