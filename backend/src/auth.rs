use crate::{
    app::AppState,
    db::Db,
    error::{AppError, AppResult},
    time,
};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{extract::FromRequestParts, http::request::Parts};
use rand::RngCore;
use serde::Serialize;
use sha2::{Digest, Sha256};

pub const COOKIE: &str = "kosan_session";
/// Maximum password length accepted to prevent Argon2 CPU denial-of-service.
pub const MAX_PASSWORD_LEN: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Staff,
    Tenant,
}

impl Role {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "owner" => Some(Self::Owner),
            "staff" => Some(Self::Staff),
            "tenant" => Some(Self::Tenant),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CurrentUser {
    pub id: i64,
    pub org_id: i64,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub tenant_id: Option<i64>,
}

impl CurrentUser {
    /// Owner or staff, the people who run the kos.
    pub fn staff(&self) -> AppResult<()> {
        match self.role {
            Role::Owner | Role::Staff => Ok(()),
            Role::Tenant => Err(AppError::Forbidden),
        }
    }
    pub fn owner(&self) -> AppResult<()> {
        match self.role {
            Role::Owner => Ok(()),
            _ => Err(AppError::Forbidden),
        }
    }
    pub fn tenant(&self) -> AppResult<i64> {
        match (self.role, self.tenant_id) {
            (Role::Tenant, Some(t)) => Ok(t),
            _ => Err(AppError::Forbidden),
        }
    }
    pub fn is_staff(&self) -> bool {
        matches!(self.role, Role::Owner | Role::Staff)
    }
}

pub fn hash_password(pw: &str) -> AppResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(AppError::internal)
}

pub fn verify_password(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
        .unwrap_or(false)
}

/// A real hash of a random secret, so a login for an unknown email costs the same time.
pub fn dummy_hash() -> String {
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DUMMY
        .get_or_init(|| {
            let mut raw = [0u8; 16];
            OsRng.fill_bytes(&mut raw);
            hash_password(&hex::encode(raw)).unwrap_or_default()
        })
        .clone()
}

pub fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub async fn create_session(db: &Db, user_id: i64, days: i64) -> AppResult<String> {
    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    let token = hex::encode(raw);
    let expires = (time::now() + chrono::Duration::days(days))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    sqlx::query("INSERT INTO sessions (token_hash, user_id, expires_at, created_at) VALUES ($1, $2, $3, $4)")
        .bind(hash_token(&token))
        .bind(user_id)
        .bind(expires)
        .bind(time::now_str())
        .execute(db)
        .await?;
    Ok(token)
}

pub fn session_cookie(token: &str, days: i64, secure: bool) -> String {
    format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
        days * 86400,
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_cookie(secure: bool) -> String {
    format!(
        "{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn token_from_parts(parts: &Parts) -> Option<String> {
    let header = parts
        .headers
        .get(axum::http::header::COOKIE)?
        .to_str()
        .ok()?;
    header.split(';').find_map(|c| {
        let (k, v) = c.trim().split_once('=')?;
        (k == COOKIE && !v.is_empty()).then(|| v.to_string())
    })
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    id: i64,
    organization_id: i64,
    name: String,
    email: String,
    role: String,
    tenant_id: Option<i64>,
    expires_at: String,
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = token_from_parts(parts).ok_or(AppError::Unauthorized)?;
        let row: Option<SessionRow> = sqlx::query_as(
            "SELECT u.id, u.organization_id, u.name, u.email, u.role, u.tenant_id, s.expires_at \
             FROM sessions s JOIN users u ON u.id = s.user_id \
             WHERE s.token_hash = $1 AND u.active = 1",
        )
        .bind(hash_token(&token))
        .fetch_optional(&state.db)
        .await?;
        let row = row.ok_or(AppError::Unauthorized)?;
        let expired = chrono::DateTime::parse_from_rfc3339(&row.expires_at)
            .map(|e| e < time::now())
            .unwrap_or(true);
        if expired {
            return Err(AppError::Unauthorized);
        }
        Ok(CurrentUser {
            id: row.id,
            org_id: row.organization_id,
            name: row.name,
            email: row.email,
            role: Role::parse(&row.role).ok_or(AppError::Unauthorized)?,
            tenant_id: row.tenant_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies() {
        let h = hash_password("rahasia-kos-123").unwrap();
        assert!(verify_password("rahasia-kos-123", &h));
        assert!(!verify_password("salah", &h));
        assert!(!verify_password("apa saja", &dummy_hash()));
    }
}
