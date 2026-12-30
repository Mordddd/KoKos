use crate::{config::Config, db::Db, error::AppError, payment::PaymentService, routes};
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Request},
    http::{Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
    Router,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Instant,
};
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
    /// Failed login attempts per email, for simple brute-force protection.
    pub login_attempts: Arc<Mutex<HashMap<String, (u32, Instant)>>>,
}

impl AppState {
    pub fn new(db: Db, cfg: Config) -> Self {
        let payment = PaymentService::from_config(db.clone(), cfg.payment.clone())
            .expect("invalid payment configuration");
        Self {
            db,
            cfg: Arc::new(cfg),
            payment: Arc::new(payment),
            login_attempts: Arc::default(),
        }
    }
}

/// Requests that change data must carry `X-Requested-With`. Browsers do not let
/// other sites set this header without a CORS preflight, which we never allow,
/// so together with SameSite cookies this blocks cross-site request forgery.
async fn csrf_guard(req: Request, next: Next) -> Response {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe && !req.headers().contains_key("x-requested-with") {
        return AppError::Forbidden.into_response();
    }
    next.run(req).await
}

async fn api_not_found() -> Response {
    AppError::NotFound.into_response()
}

pub fn router(state: AppState) -> Router {
    let max_upload = state.cfg.max_upload_bytes;
    let protected_api = routes::api()
        .fallback(api_not_found)
        .layer(middleware::from_fn(csrf_guard))
        .layer(DefaultBodyLimit::max(max_upload + 64 * 1024));

    // Payment provider webhooks authenticate via cryptographic signature, not session/CSRF header.
    let webhooks = Router::new()
        .route(
            "/webhooks/payments/{provider}",
            post(routes::online_payments::webhook),
        )
        .layer(DefaultBodyLimit::max(256 * 1024));

    let mut app = Router::new()
        .nest("/api", webhooks.merge(protected_api));

    if let Some(dir) = state.cfg.static_dir.clone() {
        // Serve the built SvelteKit app. Unknown paths fall back to the SPA shell.
        let index = dir.join("index.html");
        let spa = ServeDir::new(&dir).precompressed_gzip().fallback(ServeFile::new(index));
        app = app.fallback_service(spa);
    } else {
        app = app.fallback(|| async {
            (StatusCode::NOT_FOUND, Body::from("Kosan API. Frontend runs separately in development."))
        });
    }

    app.layer(CompressionLayer::new()).layer(TraceLayer::new_for_http()).with_state(state)
}
