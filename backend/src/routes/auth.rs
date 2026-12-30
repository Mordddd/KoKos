use super::ok;
use crate::{
    app::AppState,
    audit,
    auth::{self, CurrentUser},
    db,
    error::{AppError, AppResult, Check},
    time,
};
use axum::{
    extract::{ConnectInfo, State},
    http::{header::SET_COOKIE, Extensions, HeaderMap},
    response::{AppendHeaders, IntoResponse},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;

#[derive(Deserialize)]
pub struct LoginBody {
    pub email: String,
    pub password: String,
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: i64,
    password_hash: String,
    active: i64,
}

/// Extracts client IP safely. When `trust_proxy` is true, takes the **rightmost**
/// valid IP address from `X-Forwarded-For` (the hop appended by the trusted
/// reverse proxy), preventing clients from spoofing the leftmost entry.
pub fn client_ip(headers: &HeaderMap, exts: &Extensions, trust_proxy: bool) -> String {
    if trust_proxy {
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(ip) = xff
                .split(',')
                .rev()
                .map(str::trim)
                .find(|s| s.parse::<std::net::IpAddr>().is_ok())
            {
                return ip.to_string();
            }
        }
    }
    exts.get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip().to_string())
        .unwrap_or_else(|| "unknown".into())
}

pub async fn login(
    State(st): State<AppState>,
    exts: Extensions,
    headers: HeaderMap,
    Json(b): Json<LoginBody>,
) -> AppResult<impl IntoResponse> {
    let email = b.email.trim().to_lowercase();
    let mut c = Check::new();
    c.require("email", &email, "Email wajib diisi");
    c.when(email.len() > 254, "email", "Email terlalu panjang");
    c.require("password", &b.password, "Kata sandi wajib diisi");
    c.when(
        b.password.len() > auth::MAX_PASSWORD_LEN,
        "password",
        "Kata sandi terlalu panjang",
    );
    c.finish()?;

    let ip = client_ip(&headers, &exts, st.cfg.trust_proxy);
    if st.login_ip_limiter.is_limited(&ip) || st.login_email_limiter.is_limited(&email) {
        tracing::warn!(ip = %ip, "login rate limit triggered");
        return Err(AppError::TooManyRequests);
    }

    let row: Option<UserRow> =
        sqlx::query_as("SELECT id, password_hash, active FROM users WHERE email = $1")
            .bind(&email)
            .fetch_optional(&st.db)
            .await?;

    let hash = row
        .as_ref()
        .map(|r| r.password_hash.clone())
        .unwrap_or_else(auth::dummy_hash);
    let pw = b.password.clone();
    let valid = tokio::task::spawn_blocking(move || auth::verify_password(&pw, &hash))
        .await
        .map_err(AppError::internal)?;

    let user = match row {
        Some(r) if valid && r.active == 1 => r,
        _ => {
            st.login_email_limiter.record_failure(&email);
            st.login_ip_limiter.record_failure(&ip);
            return Err(AppError::bad("Email atau kata sandi salah"));
        }
    };
    st.login_email_limiter.reset(&email);

    let token = auth::create_session(&st.db, user.id, st.cfg.session_days).await?;
    sqlx::query("UPDATE users SET last_login_at = $1 WHERE id = $2")
        .bind(time::now_str())
        .bind(user.id)
        .execute(&st.db)
        .await?;
    // Opportunistic cleanup of expired sessions.
    sqlx::query("DELETE FROM sessions WHERE expires_at < $1")
        .bind(time::now_str())
        .execute(&st.db)
        .await?;

    let me = load_me(&st, user.id).await?;
    let cookie = auth::session_cookie(&token, st.cfg.session_days, st.cfg.cookie_secure);
    Ok((AppendHeaders([(SET_COOKIE, cookie)]), Json(me)))
}

pub async fn logout(
    State(st): State<AppState>,
    headers: HeaderMap,
) -> AppResult<impl IntoResponse> {
    let token = headers
        .get(axum::http::header::COOKIE)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| {
            h.split(';').find_map(|c| {
                let (k, v) = c.trim().split_once('=')?;
                (k == auth::COOKIE).then(|| v.to_string())
            })
        });
    if let Some(t) = token {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(auth::hash_token(&t))
            .execute(&st.db)
            .await?;
    }
    Ok((
        AppendHeaders([(SET_COOKIE, auth::clear_cookie(st.cfg.cookie_secure))]),
        ok(),
    ))
}

#[derive(sqlx::FromRow, serde::Serialize)]
struct MeRow {
    id: i64,
    name: String,
    email: String,
    role: String,
    tenant_id: Option<i64>,
    organization_id: i64,
    organization_name: String,
}

async fn load_me(st: &AppState, user_id: i64) -> AppResult<Value> {
    let me: MeRow = sqlx::query_as(
        "SELECT u.id, u.name, u.email, u.role, u.tenant_id, u.organization_id, o.name AS organization_name \
         FROM users u JOIN organizations o ON o.id = u.organization_id WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_one(&st.db)
    .await?;
    Ok(json!({ "user": me }))
}

pub async fn me(State(st): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    Ok(Json(load_me(&st, user.id).await?))
}

#[derive(Deserialize)]
pub struct PasswordBody {
    pub current: String,
    pub new: String,
}

/// Changes password and revokes all OTHER active sessions for this user inside one
/// transaction, recording a security audit event.
pub async fn change_password(
    State(st): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    Json(b): Json<PasswordBody>,
) -> AppResult<impl IntoResponse> {
    if !st
        .password_change_limiter
        .check_and_hit(&format!("pw-user-{}", user.id))
    {
        return Err(AppError::TooManyRequests);
    }
    let mut c = Check::new();
    c.when(
        b.current.len() > auth::MAX_PASSWORD_LEN,
        "current",
        "Kata sandi saat ini tidak valid",
    );
    c.when(
        b.new.chars().count() < 8,
        "new",
        "Kata sandi baru minimal 8 karakter",
    );
    c.when(
        b.new.len() > auth::MAX_PASSWORD_LEN,
        "new",
        "Kata sandi baru maksimal 128 karakter",
    );
    c.finish()?;
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&st.db)
        .await?;
    let cur = b.current.clone();
    let ok_pw = tokio::task::spawn_blocking(move || auth::verify_password(&cur, &hash))
        .await
        .map_err(AppError::internal)?;
    if !ok_pw {
        return Err(AppError::field("current", "Kata sandi saat ini salah"));
    }

    let current_token_hash = headers
        .get(axum::http::header::COOKIE)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| {
            h.split(';').find_map(|c| {
                let (k, v) = c.trim().split_once('=')?;
                (k == auth::COOKIE && !v.is_empty()).then(|| auth::hash_token(v))
            })
        })
        .unwrap_or_default();

    let new_hash = auth::hash_password(&b.new)?;
    let mut tx = db::begin_write_tx(&st.db, st.cfg.is_sqlite()).await?;
    sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
        .bind(new_hash)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    let revoked = sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2")
        .bind(user.id)
        .bind(&current_token_hash)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    audit::log(
        &mut *tx,
        &user,
        "auth.password_change",
        "user",
        user.id,
        format!("Mengubah kata sandi dan mencabut {revoked} sesi aktif lain"),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}
