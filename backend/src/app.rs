use crate::{
    config::Config, db::Db, error::AppError, payment::PaymentService, rate_limit::RateLimiter,
    routes,
};
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
    Router,
};
use std::{sync::Arc, time::Duration};
use tower_http::{
    compression::CompressionLayer,
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub cfg: Arc<Config>,
    pub payment: Arc<PaymentService>,
    /// Bounded brute-force protection keyed by email (8 failures / 10 min).
    pub login_email_limiter: RateLimiter,
    /// Bounded brute-force protection keyed by client IP (30 failures / 10 min).
    pub login_ip_limiter: RateLimiter,
    /// Bounded upload rate limiter keyed by user ID (20 uploads / 10 min).
    pub upload_limiter: RateLimiter,
    /// Bounded webhook flood protection keyed by client IP (120 req / 1 min).
    pub webhook_ip_limiter: RateLimiter,
    /// Bounded payment-attempt creation limiter keyed by user+invoice (10 req / 10 min).
    pub payment_attempt_limiter: RateLimiter,
    /// Bounded password-change limiter keyed by user ID (10 req / 10 min).
    pub password_change_limiter: RateLimiter,
    /// Bounded CSV export limiter keyed by user ID (20 req / 10 min).
    pub export_limiter: RateLimiter,
}

impl AppState {
    pub fn new(db: Db, cfg: Config) -> Self {
        let is_sqlite = cfg.is_sqlite();
        let payment = PaymentService::from_config(db.clone(), cfg.payment.clone(), is_sqlite)
            .expect("invalid payment configuration");
        Self {
            db,
            cfg: Arc::new(cfg),
            payment: Arc::new(payment),
            login_email_limiter: RateLimiter::new(8, Duration::from_secs(10 * 60), 5000),
            login_ip_limiter: RateLimiter::new(30, Duration::from_secs(10 * 60), 5000),
            upload_limiter: RateLimiter::new(20, Duration::from_secs(10 * 60), 2000),
            webhook_ip_limiter: RateLimiter::new(120, Duration::from_secs(60), 5000),
            payment_attempt_limiter: RateLimiter::new(10, Duration::from_secs(10 * 60), 5000),
            password_change_limiter: RateLimiter::new(10, Duration::from_secs(10 * 60), 2000),
            export_limiter: RateLimiter::new(20, Duration::from_secs(10 * 60), 2000),
        }
    }

    pub fn with_payment(mut self, payment: PaymentService) -> Self {
        self.payment = Arc::new(payment);
        self
    }

    pub fn is_production(&self) -> bool {
        self.cfg.is_production()
    }
}

fn origin_host_matches(origin: &str, host: &str) -> bool {
    let without_scheme = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"));
    let Some(rest) = without_scheme else {
        return false;
    };
    let origin_authority = rest.split('/').next().unwrap_or("");
    !origin_authority.is_empty() && origin_authority.eq_ignore_ascii_case(host.trim())
}

/// Requests that change data must carry `X-Requested-With`, and if an `Origin`
/// header is present it must match the request host. Together with SameSite
/// cookies and no wildcard CORS, this blocks cross-site request forgery.
async fn csrf_guard(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe {
        if !req.headers().contains_key("x-requested-with") {
            return AppError::Forbidden.into_response();
        }
        if let Some(origin) = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
        {
            let expected_host = if state.cfg.trust_proxy {
                req.headers()
                    .get("x-forwarded-host")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.split(',').next())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        req.headers()
                            .get(header::HOST)
                            .and_then(|v| v.to_str().ok())
                    })
            } else {
                req.headers()
                    .get(header::HOST)
                    .and_then(|v| v.to_str().ok())
            };
            if let Some(host) = expected_host {
                if !origin_host_matches(origin, host) {
                    return AppError::Forbidden.into_response();
                }
            }
        }
    }
    next.run(req).await
}

const DEFAULT_CSP: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' https://fonts.gstatic.com data:; img-src 'self' data: blob: https://api.midtrans.com https://api.sandbox.midtrans.com; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'";

/// Applies baseline HTTP security headers without overwriting stricter
/// route-specific headers (such as the sandbox CSP on payment proof files).
async fn security_headers(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers
        .entry(header::X_CONTENT_TYPE_OPTIONS)
        .or_insert_with(|| HeaderValue::from_static("nosniff"));
    headers
        .entry(header::X_FRAME_OPTIONS)
        .or_insert_with(|| HeaderValue::from_static("DENY"));
    headers
        .entry(header::REFERRER_POLICY)
        .or_insert_with(|| HeaderValue::from_static("strict-origin-when-cross-origin"));
    headers
        .entry(header::HeaderName::from_static("permissions-policy"))
        .or_insert_with(|| HeaderValue::from_static("camera=(), microphone=(), geolocation=()"));
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert_with(|| HeaderValue::from_static(DEFAULT_CSP));
    if state.is_production() || state.cfg.cookie_secure {
        headers
            .entry(header::STRICT_TRANSPORT_SECURITY)
            .or_insert_with(|| HeaderValue::from_static("max-age=31536000; includeSubDomains"));
    }
    res
}

async fn api_not_found() -> Response {
    AppError::NotFound.into_response()
}

pub fn router(state: AppState) -> Router {
    let max_upload = state.cfg.max_upload_bytes;
    let protected_api = routes::api()
        .fallback(api_not_found)
        .layer(middleware::from_fn_with_state(state.clone(), csrf_guard))
        .layer(DefaultBodyLimit::max(max_upload + 64 * 1024));

    // Payment provider webhooks authenticate via cryptographic signature, not session/CSRF header.
    let webhooks = Router::new()
        .route(
            "/webhooks/payments/{provider}",
            post(routes::online_payments::webhook),
        )
        .layer(DefaultBodyLimit::max(256 * 1024));

    let mut app = Router::new().nest("/api", webhooks.merge(protected_api));

    if let Some(dir) = state.cfg.static_dir.clone() {
        let index = dir.join("index.html");
        let spa = ServeDir::new(&dir)
            .precompressed_gzip()
            .fallback(ServeFile::new(index));
        app = app.fallback_service(spa);
    } else {
        app = app.fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                Body::from("Kosan API. Frontend runs separately in development."),
            )
        });
    }

    app.layer(middleware::from_fn_with_state(
        state.clone(),
        security_headers,
    ))
    .layer(CompressionLayer::new())
    .layer(TraceLayer::new_for_http())
    .with_state(state)
}
