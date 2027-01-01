//! `aegis-cloud` — Ultra-lightweight Managed AI Gateway, Google OAuth2 Broker & Cloud Sync backend.
//! Designed to run comfortably in ~15-25 MB RAM on an AWS EC2 `t3.micro` (1 GB RAM, Ubuntu).

mod account;
mod admin;
mod ai_gateway;
mod attestation;
mod auth;
mod chat_sync;
mod config;
mod controls;
mod crypto;
mod db;
mod mailer;
mod providers;
mod quota_guard;
mod rate_limit;
mod relay;
mod ssrf;

use axum::http::{header, HeaderName, Method};
use axum::extract::{DefaultBodyLimit, State};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use config::AppConfig;
use db::Db;
use rate_limit::IpRateLimiter;
use reqwest::Client;
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};
use tower_http::cors::{Any, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;

const MAX_DEFAULT_BODY_BYTES: usize = 1_048_576; // 1 MB default limit
const MAX_SYNC_BODY_BYTES: usize = 524_288; // 512 KB account sync limit
const MAX_AI_BODY_BYTES: usize = 8 * 1024 * 1024; // 8 MB multimodal chat limit

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub db: Db,
    pub http: Client,
    /// Outbound client for admin-configured AI providers: no redirects, DNS filtered to public addresses.
    pub provider_http: Client,
    pub rate_limiter: IpRateLimiter,
    pub started_at: Instant,
    pub attestation: attestation::AttestationStore,
    pub quota_reservations: quota_guard::QuotaReservations,
    pub relay: relay::RelayHub,
    pub snapshots: relay::SnapshotCache,
    pub mobile_oauth: auth::MobileOAuthStore,
}

async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "service": "aegis-cloud",
        "version": env!("CARGO_PKG_VERSION"),
        "aiGatewayReady": controls::ai_gateway_ready(&state),
        "googleAuthReady": state.config.google_auth_ready(),
        "googleWebAuthReady": state.config.google_web_auth_ready(),
        "emailAuthReady": state.config.email_auth_ready(),
    }))
}

fn build_router(state: AppState) -> Router {
    let default_routes = Router::new()
        .route("/health", get(health))
        .route("/v1/auth/config", get(auth::get_auth_config))
        .route("/v1/auth/google/start", get(auth::google_oauth_start))
        .route("/v1/auth/google/callback", get(auth::google_oauth_callback))
        .route("/v1/auth/google/exchange", post(auth::exchange_google_code))
        .route("/v1/auth/google/web-signin", post(auth::google_web_signin))
        .route("/v1/devices", get(relay::list_devices))
        .route("/v1/devices/register", post(relay::register_device))
        .route(
            "/v1/devices/{device_id}",
            patch(relay::patch_device).delete(relay::delete_device),
        )
        .route("/v1/relay/pair/init", post(relay::pair_init))
        .route("/v1/relay/pair/claim", post(relay::pair_claim))
        .route("/v1/relay/pair/{pairing_id}", delete(relay::pair_revoke))
        .route("/v1/relay/snapshot", post(relay::put_snapshot))
        .route(
            "/v1/relay/snapshot/{desktop_device_id}",
            get(relay::get_snapshot),
        )
        .route(
            "/v1/relay/status/{desktop_device_id}",
            get(relay::get_status),
        )
        .route("/v1/relay/ws", get(relay::relay_ws))
        .route("/v1/auth/register", post(auth::register_email))
        .route("/v1/auth/verify-email", post(auth::verify_email_otp))
        .route("/v1/auth/resend-otp", post(auth::resend_otp))
        .route("/v1/auth/login", post(auth::login_email))
        .route("/v1/auth/forgot-password", post(auth::forgot_password))
        .route("/v1/auth/reset-password", post(auth::reset_password))
        .route("/v1/ai/quota", get(ai_gateway::get_ai_quota))
        .route("/v1/client/challenge", post(attestation::issue_challenge))
        .route("/v1/client/register", post(attestation::register_client))
        .route("/v1/account/me", get(account::get_me).delete(account::delete_me))
        .route("/v1/account/overview", get(account::get_overview))
        .route("/v1/account/devices", get(account::list_devices))
        .route(
            "/v1/account/devices/{device_id}",
            delete(account::delete_device),
        )
        .route("/v1/admin/overview", get(admin::overview))
        .route("/v1/admin/users", get(admin::list_users))
        .route(
            "/v1/admin/users/{user_id}",
            get(admin::get_user).delete(admin::delete_user),
        )
        .route(
            "/v1/admin/users/{user_id}/reset-quota",
            post(admin::reset_quota),
        )
        .route(
            "/v1/admin/users/{user_id}/quota-block",
            post(admin::quota_block),
        )
        .route("/v1/admin/users/{user_id}/quota", patch(admin::patch_quota))
        .route(
            "/v1/admin/users/{user_id}/verify-email",
            post(admin::verify_email),
        )
        .route(
            "/v1/admin/users/{user_id}/suspend",
            post(admin::suspend_user),
        )
        .route(
            "/v1/admin/users/{user_id}/devices/{device_id}",
            delete(admin::delete_user_device),
        )
        .route("/v1/admin/traffic", get(admin::traffic))
        .route("/v1/admin/ip-rules", post(admin::create_ip_rule))
        .route("/v1/admin/ip-rules/{ip}", delete(admin::delete_ip_rule))
        .route("/v1/admin/telemetry/devices", get(admin::telemetry_devices))
        .route(
            "/v1/admin/settings",
            get(admin::get_settings).patch(admin::patch_settings),
        )
        .route("/v1/admin/audit-logs", get(admin::audit_logs))
        .route(
            "/v1/admin/providers",
            get(admin::list_providers).post(admin::create_provider),
        )
        .route(
            "/v1/admin/providers/{id}",
            patch(admin::patch_provider).delete(admin::delete_provider),
        )
        .route("/v1/admin/providers/{id}/test", post(admin::test_provider))
        .route(
            "/v1/admin/providers/{id}/reset-cooldown",
            post(admin::reset_provider_cooldown),
        )
        .route(
            "/v1/admin/providers/{id}/import-models",
            post(admin::import_provider_models),
        )
        .route(
            "/v1/admin/providers/{id}/models",
            get(admin::list_provider_models),
        )
        .route("/v1/admin/models/{id}", patch(admin::patch_model))
        .route("/v1/admin/models/{id}/probe", post(admin::probe_model))
        .route(
            "/v1/admin/routing",
            get(admin::get_routing).put(admin::put_routing),
        )
        .route("/v1/admin/client-devices", get(admin::list_client_devices))
        .route(
            "/v1/admin/client-devices/cleanup",
            post(admin::cleanup_client_devices),
        )
        .route(
            "/v1/admin/client-devices/{device_id}",
            delete(admin::delete_client_device),
        )
        .route(
            "/v1/admin/client-devices/{device_id}/revoke",
            post(admin::revoke_client_device),
        )
        .layer(DefaultBodyLimit::max(MAX_DEFAULT_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_DEFAULT_BODY_BYTES));

    let sync_routes = Router::new()
        .route(
            "/v1/account/sync",
            get(account::get_sync).put(account::put_sync),
        )
        .route("/v1/sync", get(account::get_sync).put(account::put_sync))
        .layer(DefaultBodyLimit::max(MAX_SYNC_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_SYNC_BODY_BYTES));

    let chat_routes = Router::new()
        .route(
            "/v1/chat/sessions",
            get(chat_sync::list_sessions).post(chat_sync::upsert_session),
        )
        .route(
            "/v1/chat/sessions/{id}",
            patch(chat_sync::patch_session).delete(chat_sync::delete_session),
        )
        .route(
            "/v1/chat/sessions/{id}/messages",
            get(chat_sync::list_messages).post(chat_sync::append_messages),
        )
        .layer(DefaultBodyLimit::max(MAX_SYNC_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_SYNC_BODY_BYTES));

    let ai_routes = Router::new()
        .route(
            "/v1/ai/chat/completions",
            post(ai_gateway::chat_completions),
        )
        .layer(DefaultBodyLimit::max(MAX_AI_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_AI_BODY_BYTES));

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-aegis-device-id"),
            HeaderName::from_static("x-aegis-timestamp"),
            HeaderName::from_static("x-aegis-nonce"),
            HeaderName::from_static("x-aegis-signature"),
            HeaderName::from_static("x-aegis-app-version"),
        ])
        .expose_headers([
            HeaderName::from_static("x-aegis-quota-remaining"),
            HeaderName::from_static("x-aegis-routed-provider"),
        ]);

    Router::new()
        .merge(default_routes)
        .merge(sync_routes)
        .merge(chat_routes)
        .merge(ai_routes)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            client_gate,
        ))
        .layer(cors)
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &axum::extract::Request| {
                tracing::info_span!(
                    "request",
                    method = %request.method(),
                    path = %request.uri().path()
                )
            }),
        )
        .with_state(state)
}

/// Global client gate:
/// - Any route: `X-Aegis-App-Version` below the minimum gets 426. Browsers send no header and pass.
/// - `/v1/account/sync` and `/v1/sync`: strict attestation (HMAC, nonce, version, not revoked).
async fn client_gate(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if let Some(version) = request
        .headers()
        .get("x-aegis-app-version")
        .and_then(|v| v.to_str().ok())
    {
        if !attestation::client_version_is_supported(Some(version)) {
            return attestation::upgrade_required_response();
        }
    }
    let path = request.uri().path().to_string();
    let sync = path == "/v1/account/sync" || path == "/v1/sync";
    let chat = path.starts_with("/v1/chat/")
        && request.headers().contains_key(header::AUTHORIZATION);
    // Desktop sign-in may carry a device id; the signature is checked here, before the JSON handler.
    let signed_auth = path == "/v1/auth/google/exchange"
        || (matches!(path.as_str(), "/v1/auth/login" | "/v1/auth/verify-email")
            && attestation::has_attestation_headers(request.headers()));
    if sync || chat || signed_auth {
        let limit = if sync || chat {
            MAX_SYNC_BODY_BYTES
        } else {
            MAX_DEFAULT_BODY_BYTES
        };
        let (mut parts, body) = request.into_parts();
        // A client can never assert this header itself.
        parts.headers.remove(auth::ATTESTED_DEVICE_HEADER);
        let bytes = match axum::body::to_bytes(body, limit).await {
            Ok(b) => b,
            Err(_) => {
                return (
                    axum::http::StatusCode::PAYLOAD_TOO_LARGE,
                    Json(json!({ "ok": false, "error": "Request body is too large." })),
                )
                    .into_response()
            }
        };
        if let Err(resp) =
            attestation::enforce_client_attestation(&state, &parts.method, &path, &parts.headers, &bytes)
        {
            return resp;
        }
        if let Some(device) = attestation::attested_device_from_headers(&parts.headers) {
            if let Ok(value) = axum::http::HeaderValue::from_str(&device) {
                parts.headers.insert(auth::ATTESTED_DEVICE_HEADER, value);
            }
        }
        let request = axum::extract::Request::from_parts(parts, axum::body::Body::from(bytes));
        return next.run(request).await;
    }
    // Strip a forged marker on every other route as well.
    let (mut parts, body) = request.into_parts();
    if parts.headers.remove(auth::ATTESTED_DEVICE_HEADER).is_some() {
        let request = axum::extract::Request::from_parts(parts, body);
        return next.run(request).await;
    }
    let request = axum::extract::Request::from_parts(parts, body);
    next.run(request).await
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut sig) = signal(SignalKind::terminate()) {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("Shutdown signal received — stopping aegis-cloud cleanly.");
}

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "aegis_cloud=info,tower_http=info".into()),
        )
        .init();

    let config = AppConfig::from_env();
    let db = Db::open(&config.database_path).expect("failed to initialize SQLite database");
    let http = Client::builder()
        .timeout(Duration::from_secs(45))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("failed to initialize HTTP client");
    let provider_http = ssrf::build_provider_client(config.allow_private_provider_urls);

    let bind_ip: IpAddr = config
        .bind_addr
        .parse()
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let addr = SocketAddr::new(bind_ip, config.port);
    let state = AppState {
        config,
        db,
        http,
        provider_http,
        rate_limiter: IpRateLimiter::default(),
        started_at: Instant::now(),
        attestation: attestation::AttestationStore::default(),
        quota_reservations: quota_guard::QuotaReservations::default(),
        relay: relay::RelayHub::default(),
        snapshots: relay::SnapshotCache::default(),
        mobile_oauth: auth::MobileOAuthStore::default(),
    };

    // Periodic retention: traffic events older than 30 days are dropped once a day.
    {
        let db = state.db.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(24 * 60 * 60));
            loop {
                ticker.tick().await;
                if let Err(e) = db.prune_traffic_events() {
                    tracing::warn!("Traffic retention prune failed: {e}");
                }
            }
        });
    }
    tracing::info!(
        "Starting aegis-cloud v{} on http://{} (ai_ready={}, google_auth_ready={})",
        env!("CARGO_PKG_VERSION"),
        addr,
        controls::ai_gateway_ready(&state),
        state.config.google_auth_ready()
    );
    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind TCP listener");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .expect("aegis-cloud server error");
}

#[cfg(test)]
mod tests {
    use super::account::contains_forbidden_secret_key;
    use super::auth::{issue_jwt, validate_loopback_redirect_uri, verify_jwt};
    use super::db::Db;
    use serde_json::json;
    use std::time::Instant;

    #[test]
    fn sqlite_upserts_user_by_google_sub_and_increments_sync_revision() {
        let db = Db::open_in_memory().expect("in-memory db");

        let u1 = db
            .upsert_google_user("sub-123", "a@example.com", "Alice", Some("https://img/a.png"))
            .expect("insert user");
        let u2 = db
            .upsert_google_user("sub-123", "alice@example.com", "Alice Updated", None)
            .expect("update user");

        assert_eq!(u1.id, u2.id);
        assert_eq!(u2.email, "alice@example.com");
        assert_eq!(u2.name, "Alice Updated");
        assert_eq!(u2.plan_tier, "free");

        let (rev1, _) = db
            .upsert_sync_profile(&u1.id, &json!({ "lang": "en" }), &[json!({ "id": "s1" })])
            .expect("first sync");
        let (rev2, _) = db
            .upsert_sync_profile(&u1.id, &json!({ "lang": "id" }), &[json!({ "id": "s2" })])
            .expect("second sync");

        assert_eq!(rev1, 1);
        assert_eq!(rev2, 2);

        let loaded = db
            .get_sync_profile(&u1.id)
            .expect("load sync")
            .expect("profile exists");
        assert_eq!(loaded.revision, 2);
        assert_eq!(loaded.preferences["lang"], "id");

        assert!(contains_forbidden_secret_key(&json!({ "nested": { "apiKey": "sk-123" } })).is_some());
        assert!(contains_forbidden_secret_key(&json!({ "theme": "dark" })).is_none());
    }

    #[test]
    fn validates_and_rejects_non_loopback_redirect_uris() {
        assert!(validate_loopback_redirect_uri("http://127.0.0.1:54321/callback").is_ok());
        assert!(validate_loopback_redirect_uri("http://localhost:8080/cb?ok=1").is_ok());
        assert!(validate_loopback_redirect_uri("http://127.0.0.1:51234").is_ok());

        assert!(validate_loopback_redirect_uri("https://evil.com/callback").is_err());
        assert!(validate_loopback_redirect_uri("http://localhost.evil.com:8080/cb").is_err());
        assert!(validate_loopback_redirect_uri("http://127.0.0.1@evil.com:8080/cb").is_err());
        assert!(validate_loopback_redirect_uri("http://127.0.0.1:0/cb").is_err());
        assert!(validate_loopback_redirect_uri("http://192.168.1.10:8080/cb").is_err());
    }

    #[test]
    fn tracks_daily_quota_and_blocks_at_limit() {
        let db = Db::open_in_memory().expect("in-memory db");
        let subject = "anon:device-abc123";
        let limit = 2;

        let q0 = db.compute_quota(subject, limit).expect("q0");
        assert_eq!(q0.remaining_today, 2);

        db.record_ai_usage(subject, "qwen/qwen3.8-max:free", 10, 20, 200, 350)
            .expect("log 1");
        let q1 = db.compute_quota(subject, limit).expect("q1");
        assert_eq!(q1.used_today, 1);
        assert_eq!(q1.remaining_today, 1);

        // Upstream 502 error should NOT consume daily quota
        db.record_ai_usage(subject, "qwen/qwen3.8-max:free", 0, 0, 502, 200)
            .expect("log 502");
        assert_eq!(db.compute_quota(subject, limit).expect("q_err").remaining_today, 1);

        db.record_ai_usage(subject, "qwen/qwen3.8-max:free", 12, 18, 200, 410)
            .expect("log 2");
        let q2 = db.compute_quota(subject, limit).expect("q2");
        assert_eq!(q2.used_today, 2);
        assert_eq!(q2.remaining_today, 0);
    }

    #[test]
    fn creates_and_verifies_jwt_tokens() {
        let secret = "super-secret-test-key-at-least-32-bytes-long";
        let token = issue_jwt("user-uuid-1", "dev@aegispc.app", "free", secret)
            .expect("sign jwt");

        let claims = verify_jwt(&token, secret).expect("verify jwt");
        assert_eq!(claims.sub, "user-uuid-1");
        assert_eq!(claims.email, "dev@aegispc.app");
        assert_eq!(claims.plan_tier, "free");

        assert!(verify_jwt(&token, "wrong-secret-key").is_err());
        assert!(verify_jwt("not-a-jwt", secret).is_err());
    }

    #[test]
    fn rate_limiter_blocks_anon_ip_even_when_device_id_rotates() {
        use super::rate_limit::IpRateLimiter;
        use std::net::{IpAddr, Ipv4Addr};

        let limiter = IpRateLimiter::default();
        let attacker_ip = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 42));
        // Even if caller rotates X-Aegis-Device-Id on every call, IP daily limit of 2 blocks the 3rd request.
        assert!(limiter.check_and_hit_ai(attacker_ip, true, 10, 2).is_ok());
        assert!(limiter.check_and_hit_ai(attacker_ip, true, 10, 2).is_ok());
        assert!(limiter.check_and_hit_ai(attacker_ip, true, 10, 2).is_err());

        // Per-minute burst limit blocks rapid calls even for authenticated users.
        let user_ip = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
        assert!(limiter.check_and_hit_ai(user_ip, false, 2, 30).is_ok());
        assert!(limiter.check_and_hit_ai(user_ip, false, 2, 30).is_ok());
        assert!(limiter.check_and_hit_ai(user_ip, false, 2, 30).is_err());
    }

    #[test]
    fn client_ip_extractor_trusts_proxy_headers_only_from_loopback() {
        use super::rate_limit::extract_client_ip;
        use axum::http::{HeaderMap, HeaderValue};
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};

        let mut headers = HeaderMap::new();
        headers.insert("cf-connecting-ip", HeaderValue::from_static("198.51.100.99"));
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.5, 10.0.0.1"),
        );

        let loopback_peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 54321);
        // The rightmost XFF entry (10.0.0.1) is not Cloudflare, so CF-Connecting-IP is ignored.
        assert_eq!(
            extract_client_ip(loopback_peer, &headers),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))
        );

        // Through Cloudflare: Caddy appends the Cloudflare edge address, CF-Connecting-IP is trusted.
        let mut via_cf = HeaderMap::new();
        via_cf.insert("cf-connecting-ip", HeaderValue::from_static("198.51.100.99"));
        via_cf.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.5, 172.68.10.4"),
        );
        assert_eq!(
            extract_client_ip(loopback_peer, &via_cf),
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, 99))
        );

        // Direct-to-origin caller spoofing both headers: only the address Caddy appended counts.
        let mut spoofed = HeaderMap::new();
        spoofed.insert("cf-connecting-ip", HeaderValue::from_static("1.2.3.4"));
        spoofed.insert(
            "x-forwarded-for",
            HeaderValue::from_static("9.9.9.9, 203.0.113.77"),
        );
        assert_eq!(
            extract_client_ip(loopback_peer, &spoofed),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 77))
        );

        let mut xff_only = HeaderMap::new();
        xff_only.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.5, 10.0.0.1"),
        );
        assert_eq!(
            extract_client_ip(loopback_peer, &xff_only),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))
        );

        // Non-loopback peer MUST ignore spoofed proxy headers completely!
        let direct_peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)), 12345);
        assert_eq!(
            extract_client_ip(direct_peer, &headers),
            IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))
        );
    }

    #[test]
    fn ai_gateway_forwards_multimodal_array_untouched_and_forces_model() {
        use super::ai_gateway::build_forwarded_payload;

        let data_url = "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/";
        let mut incoming = json!({
            "model": "client-spoofed-model",
            "extra_disallowed": "drop-me",
            "temperature": 0.2,
            "messages": [
                { "role": "system", "content": "You are Aegis." },
                {
                    "role": "user",
                    "content": [
                        { "type": "text", "text": "What error is on this screen?" },
                        { "type": "image_url", "image_url": { "url": data_url } }
                    ]
                }
            ]
        });

        let out = build_forwarded_payload(&mut incoming, "qwen/qwen3.8-max:free")
            .expect("multimodal payload should succeed");
        assert_eq!(out["model"], "qwen/qwen3.8-max:free");
        assert!(out.get("extra_disallowed").is_none());
        assert_eq!(out["messages"][0]["content"], "You are Aegis.");
        assert_eq!(out["messages"][1]["content"][0]["type"], "text");
        assert_eq!(out["messages"][1]["content"][1]["type"], "image_url");
        assert_eq!(
            out["messages"][1]["content"][1]["image_url"]["url"],
            data_url
        );
    }

    #[test]
    fn email_register_verify_otp_and_login_flow() {
        use super::auth::{
            check_and_consume_otp, hash_otp, hash_password_argon2, issue_jwt,
            verify_jwt, verify_password_argon2, OtpVerifyResult, PURPOSE_VERIFY_EMAIL,
        };
        let db = Db::open_in_memory().expect("db");
        let secret = "unit-test-secret-key";

        let pw_hash = hash_password_argon2("StrongPass!123").expect("argon2 hash");
        let user = db
            .create_email_user("Fatar", "fatar@example.com", &pw_hash)
            .expect("create user");
        assert!(!user.email_verified);
        assert_eq!(user.auth_provider, "email");

        let code = "482910";
        let code_hash = hash_otp(secret, "fatar@example.com", PURPOSE_VERIFY_EMAIL, code);
        db.create_email_otp("fatar@example.com", PURPOSE_VERIFY_EMAIL, &code_hash, 10)
            .expect("insert otp");

        let res = check_and_consume_otp(&db, secret, "fatar@example.com", PURPOSE_VERIFY_EMAIL, code)
            .expect("verify otp");
        assert_eq!(res, OtpVerifyResult::Valid);

        let verified = db
            .mark_user_verified_and_login(&user.id)
            .expect("mark verified")
            .expect("user exists");
        assert!(verified.email_verified);

        let jwt = issue_jwt(&verified.id, &verified.email, &verified.plan_tier, secret)
            .expect("jwt");
        assert_eq!(verify_jwt(&jwt, secret).expect("valid jwt").sub, verified.id);
        assert!(verify_password_argon2("StrongPass!123", verified.password_hash.as_deref().unwrap()));
        assert!(!verify_password_argon2("WrongPass!999", verified.password_hash.as_deref().unwrap()));
    }

    #[test]
    fn otp_locks_after_five_wrong_attempts() {
        use super::auth::{check_and_consume_otp, hash_otp, OtpVerifyResult, PURPOSE_VERIFY_EMAIL};
        let db = Db::open_in_memory().expect("db");
        let secret = "unit-test-secret-key";

        let code_hash = hash_otp(secret, "lock@example.com", PURPOSE_VERIFY_EMAIL, "123456");
        db.create_email_otp("lock@example.com", PURPOSE_VERIFY_EMAIL, &code_hash, 10)
            .expect("insert otp");

        for expected_remaining in (1..=4).rev() {
            let r = check_and_consume_otp(&db, secret, "lock@example.com", PURPOSE_VERIFY_EMAIL, "000000")
                .expect("check");
            assert_eq!(r, OtpVerifyResult::Invalid { remaining_attempts: expected_remaining });
        }
        let locked = check_and_consume_otp(&db, secret, "lock@example.com", PURPOSE_VERIFY_EMAIL, "000000")
            .expect("check 5th");
        assert_eq!(locked, OtpVerifyResult::Locked);

        // Even the correct code must fail once locked/consumed
        let after = check_and_consume_otp(&db, secret, "lock@example.com", PURPOSE_VERIFY_EMAIL, "123456")
            .expect("check after lock");
        assert_eq!(after, OtpVerifyResult::NotFound);
    }

    #[test]
    fn unverified_email_blocked_from_login() {
        use super::auth::hash_password_argon2;
        let db = Db::open_in_memory().expect("db");
        let pw_hash = hash_password_argon2("Password123").expect("hash");
        let created = db
            .create_email_user("Guest", "unverified@example.com", &pw_hash)
            .expect("create");
        let loaded = db
            .get_user_by_email_lower("UNVERIFIED@EXAMPLE.COM")
            .expect("query")
            .expect("exists");
        assert_eq!(loaded.id, created.id);
        assert!(!loaded.email_verified);
    }

    #[test]
    fn forgot_and_reset_password_via_otp() {
        use super::auth::{
            check_and_consume_otp, hash_otp, hash_password_argon2, verify_password_argon2,
            OtpVerifyResult, PURPOSE_RESET_PASSWORD,
        };
        let db = Db::open_in_memory().expect("db");
        let secret = "unit-test-secret-key";

        let old_hash = hash_password_argon2("OldPass123!").expect("old hash");
        let user = db
            .create_email_user("Alice", "alice@example.com", &old_hash)
            .expect("create");

        let code = "901234";
        let code_hash = hash_otp(secret, "alice@example.com", PURPOSE_RESET_PASSWORD, code);
        db.create_email_otp("alice@example.com", PURPOSE_RESET_PASSWORD, &code_hash, 10)
            .expect("otp");
        assert_eq!(
            check_and_consume_otp(&db, secret, "alice@example.com", PURPOSE_RESET_PASSWORD, code)
                .expect("verify"),
            OtpVerifyResult::Valid
        );

        let new_hash = hash_password_argon2("NewStrongPass456!").expect("new hash");
        db.update_user_password_and_verify(&user.id, &new_hash, false)
            .expect("update pw");

        let updated = db.get_user_by_id(&user.id).expect("get").expect("exists");
        assert!(updated.email_verified);
        assert!(verify_password_argon2("NewStrongPass456!", updated.password_hash.as_deref().unwrap()));
        assert!(!verify_password_argon2("OldPass123!", updated.password_hash.as_deref().unwrap()));
    }

    #[test]
    fn google_login_links_existing_email_account_without_duplicate() {
        use super::auth::hash_password_argon2;
        let db = Db::open_in_memory().expect("db");
        let pw_hash = hash_password_argon2("EmailPass123!").expect("hash");

        let email_user = db
            .create_email_user("Bob", "bob@example.com", &pw_hash)
            .expect("email user");
        // Unverified: the stored password was never proven, so Google linking drops it.
        let linked = db
            .upsert_google_user("google-sub-bob", "BOB@example.com", "Bob Google", Some("https://img/bob.png"))
            .expect("link google");

        assert_eq!(linked.id, email_user.id);
        assert_eq!(linked.auth_provider, "google");
        assert!(linked.email_verified);
        assert_eq!(linked.google_sub.as_deref(), Some("google-sub-bob"));
        assert!(linked.password_hash.is_none());

        // Verified email accounts keep their password when Google is linked.
        let verified = db
            .create_email_user("Ann", "ann@example.com", &pw_hash)
            .expect("email user");
        db.mark_user_verified_and_login(&verified.id).expect("verify");
        let linked = db
            .upsert_google_user("google-sub-ann", "ann@example.com", "Ann Google", None)
            .expect("link google");
        assert_eq!(linked.auth_provider, "both");
        assert!(linked.password_hash.is_some());
    }

    #[test]
    fn migrates_legacy_google_only_users_table_without_data_loss() {
        let conn = rusqlite::Connection::open_in_memory().expect("mem conn");
        conn.execute_batch(
            "CREATE TABLE users (
                id TEXT PRIMARY KEY,
                google_sub TEXT UNIQUE NOT NULL,
                email TEXT NOT NULL,
                name TEXT NOT NULL,
                picture TEXT,
                plan_tier TEXT NOT NULL DEFAULT 'free',
                created_at TEXT NOT NULL,
                last_login_at TEXT NOT NULL
            );
            INSERT INTO users VALUES ('u-legacy', 'sub-legacy', 'Legacy@Example.com', 'Legacy User', NULL, 'free', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
        )
        .expect("seed legacy");

        let db = Db::open_from_connection_migrated(conn).expect("migrate");
        let legacy = db.get_user_by_id("u-legacy").expect("read").expect("kept");
        assert_eq!(legacy.email, "legacy@example.com");
        assert!(legacy.email_verified);
        assert_eq!(legacy.auth_provider, "google");

        // Can now insert email-only user with NULL google_sub
        let email_u = db
            .create_email_user("New User", "new@example.com", "$argon2id$dummy")
            .expect("insert null google_sub");
        assert!(email_u.google_sub.is_none());
    }

    #[test]
    fn enforces_guest_5_vs_verified_45_daily_quota() {
        let db = Db::open_in_memory().expect("db");
        let guest = "anon:device-guest-1";
        let verified = "user:verified-1";

        for _ in 0..5 {
            db.record_ai_usage(guest, "qwen/qwen3.8-max:free", 10, 10, 200, 100)
                .expect("guest usage");
        }
        let gq = db.compute_quota(guest, 5).expect("guest quota");
        assert_eq!(gq.tier, "guest");
        assert_eq!(gq.used_today, 5);
        assert_eq!(gq.remaining_today, 0);

        // Verified user passes well beyond guest cap of 5
        for _ in 0..10 {
            db.record_ai_usage(verified, "qwen/qwen3.8-max:free", 10, 10, 200, 100)
                .expect("verified usage");
        }
        let vq = db.compute_quota(verified, 45).expect("verified quota");
        assert_eq!(vq.tier, "verified");
        assert_eq!(vq.used_today, 10);
        assert_eq!(vq.remaining_today, 35);
    }

    #[test]
    fn enforces_per_email_hourly_otp_limit() {
        use super::auth::{hash_otp, OTP_HOURLY_LIMIT_PER_EMAIL, PURPOSE_VERIFY_EMAIL};
        let db = Db::open_in_memory().expect("db");
        let email = "spamcheck@example.com";
        for i in 0..OTP_HOURLY_LIMIT_PER_EMAIL {
            let h = hash_otp("secret", email, PURPOSE_VERIFY_EMAIL, &format!("{i:06}"));
            db.create_email_otp(email, PURPOSE_VERIFY_EMAIL, &h, 10)
                .expect("create otp");
        }
        assert_eq!(
            db.count_recent_otps_for_email(email, 60).expect("count"),
            OTP_HOURLY_LIMIT_PER_EMAIL
        );
        // Different email is unaffected
        assert_eq!(
            db.count_recent_otps_for_email("other@example.com", 60)
                .expect("other count"),
            0
        );
    }

    #[test]
    fn delete_account_cascades_profile_and_devices() {
        use serde_json::json;
        let db = Db::open_in_memory().expect("db");
        let u = db
            .upsert_google_user("sub-del-1", "del@example.com", "Delete Me", None)
            .expect("insert user");
        db.upsert_sync_profile(&u.id, &json!({ "language": "en" }), &[])
            .expect("insert sync");
        db.upsert_device(&u.id, "dev-del-1", "My PC", "Windows 11", "1.0.0")
            .expect("insert device");

        assert!(db.delete_user_by_id(&u.id).expect("delete user"));
        assert!(db.get_user_by_id(&u.id).expect("check gone").is_none());
        assert!(db.get_sync_profile(&u.id).expect("sync gone").is_none());
        assert!(db.list_devices(&u.id).expect("devices gone").is_empty());
        assert!(!db.delete_user_by_id(&u.id).expect("second delete false"));
    }

    #[tokio::test]
    async fn auth_config_exposes_optional_google_web_client_id() {
        use super::auth::get_auth_config;
        use super::config::AppConfig;
        use super::rate_limit::IpRateLimiter;
        use super::AppState;
        use axum::extract::State;
        use reqwest::Client;

        let make_state = |web_id: Option<&str>| AppState {
            config: AppConfig {
                bind_addr: "127.0.0.1".to_string(),
                port: 0,
                database_path: ":memory:".to_string(),
                jwt_secret: "test-secret".to_string(),
                google_client_id: Some("desktop-client-id.apps.googleusercontent.com".to_string()),
                google_client_secret: Some("desktop-secret".to_string()),
                google_web_client_id: web_id.map(|s| s.to_string()),
                google_web_client_secret: None,
                google_oauth_redirect_uri: "https://api.aegispc.web.id/v1/auth/google/callback".to_string(),
                resend_api_key: None,
                email_from: "AegisPC <auth@aegispc.web.id>".to_string(),
                otp_ttl_minutes: 10,
                otp_resend_cooldown_secs: 60,
                free_daily_ai_limit: 45,
                anon_daily_ai_limit: 5,
                ai_ip_per_minute_limit: 12,
                ai_anon_ip_daily_limit: 10,
                auth_ip_per_minute_limit: 10,
                admin_emails: Vec::new(),
                encryption_master_key: crate::crypto::sha256_bytes(b"test-secret"),
                client_app_secret: "test-client-secret".to_string(),
                allow_private_provider_urls: true,
            },
            db: Db::open_in_memory().expect("db"),
            http: Client::new(),
            provider_http: Client::new(),
            rate_limiter: IpRateLimiter::default(),
            started_at: Instant::now(),
            attestation: crate::attestation::AttestationStore::default(),
            quota_reservations: crate::quota_guard::QuotaReservations::default(),
            relay: crate::relay::RelayHub::default(),
            snapshots: crate::relay::SnapshotCache::default(),
            mobile_oauth: crate::auth::MobileOAuthStore::default(),
        };

        let axum::Json(unset_val) = get_auth_config(State(make_state(None))).await;
        assert!(unset_val.get("googleWebClientId").is_some());
        assert!(unset_val["googleWebClientId"].is_null());

        let axum::Json(set_val) =
            get_auth_config(State(make_state(Some("web-client.apps.googleusercontent.com")))).await;
        assert_eq!(
            set_val["googleWebClientId"],
            "web-client.apps.googleusercontent.com"
        );
    }

    #[tokio::test]
    async fn web_google_signin_rejects_when_unconfigured_or_invalid_token() {
        use super::auth::{
            google_web_signin, validate_google_tokeninfo, GoogleTokenInfo, GoogleWebSignInRequest,
        };
        use super::config::AppConfig;
        use super::rate_limit::IpRateLimiter;
        use super::AppState;
        use axum::extract::{ConnectInfo, State};
        use axum::http::{HeaderMap, StatusCode};
        use axum::Json;
        use reqwest::Client;
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};

        let make_state = |web_id: Option<&str>| AppState {
            config: AppConfig {
                bind_addr: "127.0.0.1".to_string(),
                port: 0,
                database_path: ":memory:".to_string(),
                jwt_secret: "test-secret".to_string(),
                google_client_id: None,
                google_client_secret: None,
                google_web_client_id: web_id.map(|s| s.to_string()),
                google_web_client_secret: None,
                google_oauth_redirect_uri: "https://api.aegispc.web.id/v1/auth/google/callback".to_string(),
                resend_api_key: None,
                email_from: "AegisPC <auth@aegispc.web.id>".to_string(),
                otp_ttl_minutes: 10,
                otp_resend_cooldown_secs: 60,
                free_daily_ai_limit: 45,
                anon_daily_ai_limit: 5,
                ai_ip_per_minute_limit: 12,
                ai_anon_ip_daily_limit: 10,
                auth_ip_per_minute_limit: 10,
                admin_emails: Vec::new(),
                encryption_master_key: crate::crypto::sha256_bytes(b"test-secret"),
                client_app_secret: "test-client-secret".to_string(),
                allow_private_provider_urls: true,
            },
            db: Db::open_in_memory().expect("db"),
            http: Client::new(),
            provider_http: Client::new(),
            rate_limiter: IpRateLimiter::default(),
            started_at: Instant::now(),
            attestation: crate::attestation::AttestationStore::default(),
            quota_reservations: crate::quota_guard::QuotaReservations::default(),
            relay: crate::relay::RelayHub::default(),
            snapshots: crate::relay::SnapshotCache::default(),
            mobile_oauth: crate::auth::MobileOAuthStore::default(),
        };

        let peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40000);

        // Unconfigured GOOGLE_WEB_CLIENT_ID -> 503
        let resp_unconf = google_web_signin(
            State(make_state(None)),
            ConnectInfo(peer),
            HeaderMap::new(),
            Json(GoogleWebSignInRequest {
                credential: "fake.jwt.token".to_string(),
            }),
        )
        .await;
        assert_eq!(resp_unconf.status(), StatusCode::SERVICE_UNAVAILABLE);

        // Empty credential when configured -> 400
        let resp_empty = google_web_signin(
            State(make_state(Some("web-client.apps.googleusercontent.com"))),
            ConnectInfo(peer),
            HeaderMap::new(),
            Json(GoogleWebSignInRequest {
                credential: "   ".to_string(),
            }),
        )
        .await;
        assert_eq!(resp_empty.status(), StatusCode::BAD_REQUEST);

        // Pure tokeninfo validation rejects wrong audience, unverified email, and bad issuer
        let bad_aud = GoogleTokenInfo {
            sub: Some("sub-1".to_string()),
            aud: Some("other-client.apps.googleusercontent.com".to_string()),
            iss: Some("https://accounts.google.com".to_string()),
            email: Some("user@example.com".to_string()),
            email_verified: Some(json!("true")),
            name: Some("Alice".to_string()),
            picture: None,
        };
        assert!(validate_google_tokeninfo(&bad_aud, "web-client.apps.googleusercontent.com").is_err());

        let unverified = GoogleTokenInfo {
            aud: Some("web-client.apps.googleusercontent.com".to_string()),
            email_verified: Some(json!("false")),
            ..bad_aud
        };
        assert!(validate_google_tokeninfo(&unverified, "web-client.apps.googleusercontent.com").is_err());

        let bad_iss = GoogleTokenInfo {
            iss: Some("https://evil.example.com".to_string()),
            email_verified: Some(json!("true")),
            ..unverified
        };
        assert!(validate_google_tokeninfo(&bad_iss, "web-client.apps.googleusercontent.com").is_err());

        let valid = GoogleTokenInfo {
            iss: Some("accounts.google.com".to_string()),
            ..bad_iss
        };
        let (sub, email, name, _) =
            validate_google_tokeninfo(&valid, "web-client.apps.googleusercontent.com")
                .expect("valid tokeninfo");
        assert_eq!(sub, "sub-1");
        assert_eq!(email, "user@example.com");
        assert_eq!(name, "Alice");
    }

    fn gate_state() -> super::AppState {
        use super::config::AppConfig;
        super::AppState {
            config: AppConfig {
                bind_addr: "127.0.0.1".to_string(),
                port: 0,
                database_path: ":memory:".to_string(),
                jwt_secret: "unit-test-secret-key-32bytes-min".to_string(),
                google_client_id: None,
                google_client_secret: None,
                google_web_client_id: None,
                google_web_client_secret: None,
                google_oauth_redirect_uri: "https://api.aegispc.web.id/v1/auth/google/callback".to_string(),
                resend_api_key: None,
                email_from: "AegisPC <auth@aegispc.web.id>".to_string(),
                otp_ttl_minutes: 10,
                otp_resend_cooldown_secs: 60,
                free_daily_ai_limit: 45,
                anon_daily_ai_limit: 5,
                ai_ip_per_minute_limit: 12,
                ai_anon_ip_daily_limit: 10,
                auth_ip_per_minute_limit: 10,
                admin_emails: Vec::new(),
                encryption_master_key: crate::crypto::sha256_bytes(b"unit-test-secret-key-32bytes-min"),
                client_app_secret: "test-client-secret".to_string(),
                allow_private_provider_urls: true,
            },
            db: Db::open_in_memory().expect("db"),
            http: reqwest::Client::new(),
            provider_http: reqwest::Client::new(),
            rate_limiter: super::rate_limit::IpRateLimiter::default(),
            started_at: Instant::now(),
            attestation: crate::attestation::AttestationStore::default(),
            quota_reservations: crate::quota_guard::QuotaReservations::default(),
            relay: crate::relay::RelayHub::default(),
            snapshots: crate::relay::SnapshotCache::default(),
            mobile_oauth: crate::auth::MobileOAuthStore::default(),
        }
    }

    async fn call(app: axum::Router, req: axum::http::Request<axum::body::Body>) -> (u16, serde_json::Value) {
        use tower::util::ServiceExt;
        let resp = app.oneshot(req).await.expect("response");
        let status = resp.status().as_u16();
        let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024).await.unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, json)
    }

    #[tokio::test]
    async fn sync_requires_attestation_and_old_versions_get_426() {
        let app = super::build_router(gate_state());

        let unsigned = axum::http::Request::builder()
            .uri("/v1/sync")
            .body(axum::body::Body::empty())
            .unwrap();
        let (status, body) = call(app.clone(), unsigned).await;
        assert_eq!(status, 403);
        assert_eq!(body["errorCode"], "CLIENT_ATTESTATION_REQUIRED");

        let unsigned_account = axum::http::Request::builder()
            .uri("/v1/account/sync")
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(call(app.clone(), unsigned_account).await.0, 403);

        let old = axum::http::Request::builder()
            .uri("/health")
            .header("x-aegis-app-version", "1.1.0")
            .body(axum::body::Body::empty())
            .unwrap();
        let (status, body) = call(app.clone(), old).await;
        assert_eq!(status, 426);
        assert_eq!(body["minVersion"], "1.2.0");

        let browser = axum::http::Request::builder()
            .uri("/health")
            .body(axum::body::Body::empty())
            .unwrap();
        let (status, body) = call(app, browser).await;
        assert_eq!(status, 200);
        assert_eq!(body["ok"], true);
    }

    #[tokio::test]
    async fn devices_require_jwt_and_chat_requires_attestation() {
        let app = super::build_router(gate_state());
        let devices = axum::http::Request::builder()
            .uri("/v1/devices")
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(call(app.clone(), devices).await.0, 401);

        let chat = axum::http::Request::builder()
            .uri("/v1/chat/sessions")
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(call(app, chat).await.0, 401);
    }

    #[tokio::test]
    async fn mobile_google_start_uses_web_client_id_not_desktop() {
        use super::auth::{google_oauth_start, GoogleStartQuery};
        use super::config::AppConfig;
        use super::rate_limit::IpRateLimiter;
        use super::AppState;
        use axum::extract::{Query, State};
        use axum::http::{header::LOCATION, StatusCode};
        use reqwest::Client;

        let make_state = |web_id: Option<&str>, web_secret: Option<&str>| AppState {
            config: AppConfig {
                bind_addr: "127.0.0.1".to_string(),
                port: 0,
                database_path: ":memory:".to_string(),
                jwt_secret: "test-secret".to_string(),
                google_client_id: Some("desktop-client-id.apps.googleusercontent.com".to_string()),
                google_client_secret: Some("desktop-secret".to_string()),
                google_web_client_id: web_id.map(|s| s.to_string()),
                google_web_client_secret: web_secret.map(|s| s.to_string()),
                google_oauth_redirect_uri: "https://api.aegispc.web.id/v1/auth/google/callback"
                    .to_string(),
                resend_api_key: None,
                email_from: "AegisPC <auth@aegispc.web.id>".to_string(),
                otp_ttl_minutes: 10,
                otp_resend_cooldown_secs: 60,
                free_daily_ai_limit: 45,
                anon_daily_ai_limit: 5,
                ai_ip_per_minute_limit: 12,
                ai_anon_ip_daily_limit: 10,
                auth_ip_per_minute_limit: 10,
                admin_emails: Vec::new(),
                encryption_master_key: crate::crypto::sha256_bytes(b"test-secret"),
                client_app_secret: "test-client-secret".to_string(),
                allow_private_provider_urls: true,
            },
            db: Db::open_in_memory().expect("db"),
            http: Client::new(),
            provider_http: Client::new(),
            rate_limiter: IpRateLimiter::default(),
            started_at: Instant::now(),
            attestation: crate::attestation::AttestationStore::default(),
            quota_reservations: crate::quota_guard::QuotaReservations::default(),
            relay: crate::relay::RelayHub::default(),
            snapshots: crate::relay::SnapshotCache::default(),
            mobile_oauth: crate::auth::MobileOAuthStore::default(),
        };

        let missing_secret = google_oauth_start(
            State(make_state(
                Some("web-client-id.apps.googleusercontent.com"),
                None,
            )),
            Query(GoogleStartQuery {
                platform: Some("mobile".to_string()),
                state: Some("client-state".to_string()),
            }),
        )
        .await;
        assert_eq!(missing_secret.status(), StatusCode::SERVICE_UNAVAILABLE);

        let resp = google_oauth_start(
            State(make_state(
                Some("web-client-id.apps.googleusercontent.com"),
                Some("web-secret"),
            )),
            Query(GoogleStartQuery {
                platform: Some("mobile".to_string()),
                state: Some("client-state".to_string()),
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::TEMPORARY_REDIRECT);
        let location = resp
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .expect("Location header");
        assert!(location.contains("client_id=web-client-id.apps.googleusercontent.com"));
        assert!(!location.contains("desktop-client-id.apps.googleusercontent.com"));
        assert!(location.contains(
            "redirect_uri=https%3A%2F%2Fapi.aegispc.web.id%2Fv1%2Fauth%2Fgoogle%2Fcallback"
        ));
    }
}
