use crate::app::AppState;
use axum::{
    routing::{get, post, put},
    Router,
};
use serde::{Deserialize, Serialize};

pub mod auth;
pub mod dashboard;
pub mod expenses;
pub mod invoices;
pub mod meters;
pub mod notifications;
pub mod online_payments;
pub mod payments;
pub mod portal;
pub mod properties;
pub mod reminders;
pub mod reports;
pub mod settings;
pub mod tenants;

pub fn api() -> Router<AppState> {
    Router::new()
        .route("/health", get(|| async { "ok" }))
        // auth
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/auth/password", post(auth::change_password))
        // dashboard
        .route("/dashboard", get(dashboard::overview))
        .route("/search", get(dashboard::search))
        // properties & rooms
        .route(
            "/properties",
            get(properties::list).post(properties::create),
        )
        .route(
            "/properties/{id}",
            get(properties::detail)
                .put(properties::update)
                .delete(properties::remove),
        )
        .route("/properties/{id}/archive", post(properties::archive))
        .route("/properties/{id}/rooms", post(properties::create_room))
        .route(
            "/properties/{id}/meters",
            get(meters::sheet).post(meters::save),
        )
        .route("/rooms", get(properties::rooms))
        .route("/rooms/{id}", put(properties::update_room))
        .route("/rooms/{id}/archive", post(properties::archive_room))
        // tenants
        .route("/tenants", get(tenants::list).post(tenants::create))
        .route("/tenants/{id}", get(tenants::detail).put(tenants::update))
        .route("/tenants/{id}/assign", post(tenants::assign))
        .route("/tenants/{id}/checkout", post(tenants::checkout))
        .route("/tenants/{id}/archive", post(tenants::archive))
        .route("/tenants/{id}/account", post(tenants::create_account))
        // invoices
        .route("/invoices", get(invoices::list))
        .route("/invoices/preview", post(invoices::preview))
        .route("/invoices/generate", post(invoices::generate))
        .route(
            "/invoices/{id}",
            get(invoices::detail).put(invoices::update_draft),
        )
        .route("/invoices/{id}/issue", post(invoices::issue))
        .route("/invoices/{id}/cancel", post(invoices::cancel))
        .route("/invoices/{id}/payments", post(payments::record))
        .route("/invoices/{id}/proofs", post(payments::upload_proof))
        .route(
            "/invoices/{id}/payment-attempts",
            get(online_payments::invoice_attempts).post(online_payments::create_attempt),
        )
        // online payments & gateway monitoring
        .route("/payments/methods", get(online_payments::methods))
        .route("/payment-attempts/{id}", get(online_payments::get_attempt))
        .route(
            "/payment-attempts/{id}/status",
            get(online_payments::attempt_status),
        )
        .route(
            "/payment-attempts/{id}/cancel",
            post(online_payments::cancel_attempt),
        )
        .route(
            "/sandbox/simulate-webhook",
            post(online_payments::simulate_sandbox_webhook),
        )
        .route("/owner/payments", get(online_payments::owner_list))
        .route(
            "/owner/payments/reconciliation",
            get(online_payments::reconciliations),
        )
        .route(
            "/owner/payments/reconciliation/{id}/resolve",
            post(online_payments::resolve_reconciliation),
        )
        .route("/owner/payments/{id}", get(online_payments::owner_detail))
        .route(
            "/owner/payments/{id}/sync",
            post(online_payments::owner_sync),
        )
        .route(
            "/owner/payments/{id}/refund",
            post(online_payments::owner_refund),
        )
        .route(
            "/owner/refunds/{id}/complete",
            post(online_payments::complete_manual_refund),
        )
        .route("/owner/webhooks", get(online_payments::owner_webhooks))
        .route(
            "/owner/webhooks/{id}/retry",
            post(online_payments::owner_retry_webhook),
        )
        .route(
            "/owner/reconciliation/runs",
            get(online_payments::reconciliation_runs),
        )
        .route(
            "/owner/reconciliation/run",
            post(online_payments::trigger_reconciliation),
        )
        // payments
        .route("/payments", get(payments::list))
        .route("/payments/{id}", get(payments::detail))
        .route("/payments/{id}/void", post(payments::void))
        .route("/proofs", get(payments::proofs))
        .route("/proofs/{id}/file", get(payments::proof_file))
        .route("/proofs/{id}/reject", post(payments::reject_proof))
        // reminders
        .route("/reminders", get(reminders::list).post(reminders::log))
        .route("/reminders/history", get(reminders::history))
        // expenses
        .route("/expenses", get(expenses::list).post(expenses::create))
        .route(
            "/expenses/{id}",
            put(expenses::update).delete(expenses::remove),
        )
        // reports
        .route("/reports/summary", get(reports::summary))
        .route("/reports/export/{kind}", get(reports::export))
        // notifications & activity
        .route("/notifications", get(notifications::list))
        .route("/notifications/read", post(notifications::mark_read))
        .route("/activity", get(notifications::activity))
        // settings & users
        .route("/settings", get(settings::get).put(settings::update))
        .route("/users", get(settings::users).post(settings::create_user))
        .route("/users/{id}", put(settings::update_user))
        // tenant portal
        .route("/portal", get(portal::home))
}

/// Paged list response.
#[derive(Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

#[derive(Deserialize, Default, Clone)]
pub struct ListParams {
    pub q: Option<String>,
    pub status: Option<String>,
    pub property_id: Option<i64>,
    pub period: Option<String>,
    pub method: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub sort: Option<String>,
    pub dir: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

impl ListParams {
    pub fn page(&self) -> i64 {
        self.page.unwrap_or(1).max(1)
    }
    pub fn per_page(&self) -> i64 {
        self.per_page.unwrap_or(20).clamp(5, 100)
    }
    pub fn offset(&self) -> i64 {
        (self.page() - 1) * self.per_page()
    }
    pub fn q(&self) -> Option<&str> {
        self.q.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }
    pub fn desc(&self) -> bool {
        self.dir.as_deref() != Some("asc")
    }
    /// Picks a whitelisted ORDER BY column, never user text.
    pub fn order(&self, allowed: &[(&str, &str)], default: &str) -> String {
        let col = self
            .sort
            .as_deref()
            .and_then(|s| allowed.iter().find(|(k, _)| *k == s).map(|(_, c)| *c))
            .unwrap_or(default);
        format!("{} {}", col, if self.desc() { "DESC" } else { "ASC" })
    }
}

pub fn opt(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(String::from)
}

#[derive(Serialize)]
pub struct Ok {
    pub ok: bool,
}

pub fn ok() -> axum::Json<Ok> {
    axum::Json(Ok { ok: true })
}
