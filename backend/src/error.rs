use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::collections::BTreeMap;

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),
    #[error("Data belum lengkap")]
    Validation(BTreeMap<String, String>),
    #[error("Silakan masuk terlebih dahulu")]
    Unauthorized,
    #[error("Anda tidak memiliki akses untuk tindakan ini")]
    Forbidden,
    #[error("Data tidak ditemukan")]
    NotFound,
    #[error("{0}")]
    Conflict(String),
    #[error("Terlalu banyak percobaan. Coba lagi dalam beberapa menit")]
    TooManyRequests,
    #[error("Terjadi kesalahan pada server")]
    Internal(String),
}

impl AppError {
    pub fn bad(msg: impl Into<String>) -> Self {
        AppError::BadRequest(msg.into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        AppError::Conflict(msg.into())
    }
    pub fn field(name: &str, msg: &str) -> Self {
        let mut m = BTreeMap::new();
        m.insert(name.to_string(), msg.to_string());
        AppError::Validation(m)
    }
    pub fn internal(e: impl std::fmt::Display) -> Self {
        AppError::Internal(e.to_string())
    }
}

/// Collects field errors and turns them into one validation error.
#[derive(Default)]
pub struct Check(BTreeMap<String, String>);

impl Check {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add(&mut self, field: &str, msg: &str) {
        self.0
            .entry(field.to_string())
            .or_insert_with(|| msg.to_string());
    }
    pub fn require(&mut self, field: &str, value: &str, msg: &str) {
        if value.trim().is_empty() {
            self.add(field, msg);
        }
    }
    pub fn when(&mut self, cond: bool, field: &str, msg: &str) {
        if cond {
            self.add(field, msg);
        }
    }
    pub fn finish(self) -> AppResult<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(AppError::Validation(self.0))
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code) = match &self {
            AppError::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad_request"),
            AppError::Validation(_) => (StatusCode::UNPROCESSABLE_ENTITY, "validation"),
            AppError::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            AppError::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            AppError::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            AppError::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
            AppError::TooManyRequests => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            AppError::Internal(e) => {
                tracing::error!(error = %e, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal")
            }
        };
        let fields = match &self {
            AppError::Validation(f) => json!(f),
            _ => json!({}),
        };
        let body =
            json!({ "error": { "code": code, "message": self.to_string(), "fields": fields } });
        (status, Json(body)).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        match &e {
            sqlx::Error::RowNotFound => AppError::NotFound,
            sqlx::Error::Database(db) if db.is_unique_violation() => {
                AppError::Conflict("Data yang sama sudah ada".into())
            }
            sqlx::Error::Database(db) if db.is_foreign_key_violation() => {
                AppError::Conflict("Data masih dipakai oleh data lain".into())
            }
            _ => AppError::Internal(e.to_string()),
        }
    }
}

pub fn is_unique_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(db) if db.is_unique_violation())
}
