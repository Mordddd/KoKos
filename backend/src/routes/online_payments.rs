use super::{ok, ListParams, Page};
use crate::{
    app::AppState,
    audit,
    auth::CurrentUser,
    db::{like, Qb},
    error::{AppError, AppResult},
    payment::{
        gateways::sandbox_sim::{SandboxSimGateway, SIGNATURE_HEADER},
        service::AttemptRow,
        types::PaymentMethodKind,
    },
    time,
};
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{Extensions, HeaderMap, HeaderValue},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

fn format_attempt(a: &AttemptRow, receipt: Option<(i64, String)>) -> Value {
    let instructions: Vec<String> = a
        .payment_instructions
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let remaining_seconds = chrono::DateTime::parse_from_rfc3339(&a.expires_at)
        .map(|exp| (exp - time::now()).num_seconds().max(0))
        .unwrap_or(0);
    json!({
        "id": a.id,
        "invoice_id": a.invoice_id,
        "tenant_id": a.tenant_id,
        "provider": a.provider,
        "payment_method": a.payment_method,
        "bank_code": a.bank_code,
        "amount": a.amount,
        "provider_fee": a.provider_fee,
        "total_amount": a.total_amount,
        "currency": a.currency,
        "status": a.effective_status(),
        "raw_status": a.status,
        "creation_state": a.creation_state,
        "environment": a.environment,
        "provider_reference": a.provider_reference,
        "provider_transaction_id": a.provider_transaction_id,
        "merchant_name": a.merchant_name,
        "qr_payload": a.qr_payload,
        "qr_image_url": a.qr_image_url,
        "virtual_account_number": a.virtual_account_number,
        "biller_code": a.biller_code,
        "instructions": instructions,
        "is_test": a.is_test == 1,
        "expires_at": a.expires_at,
        "remaining_seconds": remaining_seconds,
        "paid_at": a.paid_at,
        "cancelled_at": a.cancelled_at,
        "failure_reason": a.failure_reason,
        "created_at": a.created_at,
        "payment_id": receipt.as_ref().map(|r| r.0),
        "receipt_number": receipt.map(|r| r.1),
    })
}

async fn load_receipt_for_attempt(
    st: &AppState,
    attempt_id: i64,
) -> AppResult<Option<(i64, String)>> {
    Ok(sqlx::query_as(
        "SELECT id, receipt_number FROM payments WHERE payment_attempt_id = $1 AND voided_at IS NULL",
    )
    .bind(attempt_id)
    .fetch_optional(&st.db)
    .await?)
}

type ManualBankRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Public-to-authenticated endpoint listing enabled payment methods, supported banks,
/// environment status, and organization manual bank transfer fallback details.
pub async fn methods(State(st): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    let manual: ManualBankRow =
        sqlx::query_as(
            "SELECT manual_bank_name, manual_account_holder, manual_account_number, manual_instructions, payment_info \
             FROM organizations WHERE id = $1",
        )
        .bind(user.org_id)
        .fetch_one(&st.db)
        .await?;

    let cfg = &st.payment.cfg;
    Ok(Json(json!({
        "provider": st.payment.provider.name(),
        "environment": cfg.environment.as_str(),
        "is_sandbox": !cfg.environment.is_production(),
        "is_sandbox_sim": cfg.is_sandbox_sim(),
        "enable_qris": cfg.enable_qris,
        "enable_bank_transfer": cfg.enable_bank_transfer,
        "enable_manual_transfer": cfg.enable_manual_transfer,
        "qris_fee": st.payment.provider.qris_fee(0),
        "default_expiry_minutes": cfg.default_expiry_minutes,
        "supported_banks": st.payment.supported_banks(),
        "manual_transfer": {
            "bank_name": manual.0,
            "account_holder": manual.1,
            "account_number": manual.2,
            "instructions": manual.3,
            "fallback_info": manual.4,
        }
    })))
}

#[derive(Deserialize)]
pub struct CreateAttemptBody {
    pub payment_method: String,
    pub bank_code: Option<String>,
    pub amount: Option<i64>,
    pub idempotency_key: Option<String>,
}

pub async fn create_attempt(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(invoice_id): Path<i64>,
    Json(b): Json<CreateAttemptBody>,
) -> AppResult<Json<Value>> {
    if !st
        .payment_attempt_limiter
        .check_and_hit(&format!("pay-u{}-i{}", user.id, invoice_id))
    {
        return Err(AppError::TooManyRequests);
    }
    let method = PaymentMethodKind::parse(&b.payment_method)
        .ok_or_else(|| AppError::field("payment_method", "Pilih metode QRIS atau Transfer Bank"))?;

    let attempt = st
        .payment
        .create_attempt(
            &user,
            invoice_id,
            method,
            b.bank_code,
            b.amount,
            b.idempotency_key,
        )
        .await?;
    let receipt = load_receipt_for_attempt(&st, attempt.id).await?;
    Ok(Json(format_attempt(&attempt, receipt)))
}

pub async fn get_attempt(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let existing_check = st.payment.load_attempt_authorized(&user, id).await?;
    let should_query = existing_check.status == "created"
        && matches!(
            existing_check.creation_state.as_str(),
            "creation_unknown" | "pending_provider"
        );
    let attempt = st.payment.sync_attempt(id, should_query).await?;
    let receipt = load_receipt_for_attempt(&st, attempt.id).await?;
    let inv: (String, String, String, String, i64, String) = sqlx::query_as(
        "SELECT number, period, property_name, room_number, total, due_date FROM invoices WHERE id = $1",
    )
    .bind(attempt.invoice_id)
    .fetch_one(&st.db)
    .await?;

    let mut payload = format_attempt(&attempt, receipt);
    payload["invoice"] = json!({
        "number": inv.0,
        "period": inv.1,
        "property_name": inv.2,
        "room_number": inv.3,
        "total": inv.4,
        "due_date": inv.5,
    });
    Ok(Json(payload))
}

pub async fn attempt_status(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let existing_check = st.payment.load_attempt_authorized(&user, id).await?;
    let should_query = existing_check.status == "created"
        && matches!(
            existing_check.creation_state.as_str(),
            "creation_unknown" | "pending_provider"
        );
    let attempt = st.payment.sync_attempt(id, should_query).await?;
    let receipt = load_receipt_for_attempt(&st, attempt.id).await?;
    let remaining_seconds = chrono::DateTime::parse_from_rfc3339(&attempt.expires_at)
        .map(|exp| (exp - time::now()).num_seconds().max(0))
        .unwrap_or(0);
    Ok(Json(json!({
        "id": attempt.id,
        "status": attempt.effective_status(),
        "creation_state": attempt.creation_state,
        "paid_at": attempt.paid_at,
        "expires_at": attempt.expires_at,
        "remaining_seconds": remaining_seconds,
        "payment_id": receipt.as_ref().map(|r| r.0),
        "receipt_number": receipt.map(|r| r.1),
    })))
}

pub async fn cancel_attempt(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let attempt = st.payment.cancel_attempt(&user, id).await?;
    Ok(Json(format_attempt(&attempt, None)))
}

/// Active attempts for an invoice (used by tenant/owner UI to resume an open QRIS/VA).
pub async fn invoice_attempts(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(invoice_id): Path<i64>,
) -> AppResult<Json<Vec<Value>>> {
    let _ = super::invoices::load_invoice(&st, &user, invoice_id).await?;
    let rows: Vec<AttemptRow> = sqlx::query_as(
        "SELECT * FROM payment_attempts WHERE invoice_id = $1 ORDER BY id DESC LIMIT 10",
    )
    .bind(invoice_id)
    .fetch_all(&st.db)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for a in rows {
        let receipt = load_receipt_for_attempt(&st, a.id).await?;
        out.push(format_attempt(&a, receipt));
    }
    Ok(Json(out))
}

/// Webhook endpoint authenticated strictly via provider cryptographic signature.
pub async fn webhook(
    State(st): State<AppState>,
    Path(provider): Path<String>,
    exts: Extensions,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<Json<Value>> {
    let ip = super::auth::client_ip(&headers, &exts, st.cfg.trust_proxy);
    if !st.webhook_ip_limiter.check_and_hit(&ip) {
        tracing::warn!(ip = %ip, provider = %provider, "webhook rate limit triggered");
        return Err(AppError::TooManyRequests);
    }
    let out = st
        .payment
        .handle_webhook(&provider, &body, &headers)
        .await?;
    Ok(Json(
        serde_json::to_value(out).unwrap_or(json!({ "ok": true })),
    ))
}

#[derive(Deserialize)]
pub struct SimulateBody {
    pub attempt_id: i64,
    pub event: String, // "succeeded" | "failed" | "expired"
}

/// Sandbox-only simulation trigger. Strictly disabled (returns 404) outside
/// `PAYMENT_ENVIRONMENT=sandbox` + `PAYMENT_PROVIDER=sandbox_sim`.
/// Routes through the real HMAC-signed webhook handler.
pub async fn simulate_sandbox_webhook(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<SimulateBody>,
) -> AppResult<Json<Value>> {
    if !st.payment.cfg.is_sandbox_sim() {
        return Err(AppError::NotFound);
    }
    if !["succeeded", "failed", "expired"].contains(&b.event.as_str()) {
        return Err(AppError::bad(
            "Event simulasi harus succeeded, failed, atau expired",
        ));
    }
    let attempt = st
        .payment
        .load_attempt_authorized(&user, b.attempt_id)
        .await?;
    if attempt.is_test != 1 {
        return Err(AppError::Forbidden);
    }
    let event_id = format!(
        "sim-{}-{}-{}",
        attempt.id,
        b.event,
        time::now().timestamp_millis()
    );
    let payload = serde_json::to_vec(&json!({
        "event_id": event_id,
        "reference": attempt.provider_reference,
        "transaction_id": attempt.provider_transaction_id,
        "status": b.event,
        "amount": attempt.total_amount,
        "currency": attempt.currency,
        "paid_at": (b.event == "succeeded").then_some(time::now_str()),
    }))
    .map_err(AppError::internal)?;

    let secret = st.payment.cfg.webhook_secret.as_deref().unwrap_or_default();
    let sig = SandboxSimGateway::sign_payload(&payload, secret);
    let mut headers = HeaderMap::new();
    headers.insert(
        SIGNATURE_HEADER,
        HeaderValue::from_str(&sig).map_err(AppError::internal)?,
    );

    let out = st
        .payment
        .handle_webhook("sandbox_sim", &payload, &headers)
        .await?;
    Ok(Json(
        serde_json::to_value(out).unwrap_or(json!({ "ok": true })),
    ))
}

// ---------- Owner / Staff Payment Monitoring ----------

#[derive(Serialize, sqlx::FromRow)]
struct OwnerAttemptRow {
    id: i64,
    invoice_id: i64,
    invoice_number: String,
    tenant_name: String,
    room_number: String,
    property_name: String,
    provider: String,
    payment_method: String,
    bank_code: Option<String>,
    amount: i64,
    provider_fee: i64,
    total_amount: i64,
    status: String,
    provider_reference: String,
    is_test: i64,
    expires_at: String,
    paid_at: Option<String>,
    created_at: String,
    receipt_number: Option<String>,
}

pub async fn owner_list(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let today = time::today_str();
    let month_start = time::Period::current()
        .first_day()
        .format("%Y-%m-%d")
        .to_string();

    let is_prod = st.is_production();
    let pay_env_f = crate::billing::env_filter("", is_prod);
    let pay_p_env_f = crate::billing::env_filter("p", is_prod);
    let today_total: i64 = sqlx::query_scalar(&format!(
        "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payments \
         WHERE organization_id = $1 AND voided_at IS NULL AND paid_at = $2{pay_env_f}"
    ))
    .bind(user.org_id)
    .bind(&today)
    .fetch_one(&st.db)
    .await?;

    let month_total: i64 = sqlx::query_scalar(&format!(
        "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payments \
         WHERE organization_id = $1 AND voided_at IS NULL AND paid_at >= $2{pay_env_f}"
    ))
    .bind(user.org_id)
    .bind(&month_start)
    .fetch_one(&st.db)
    .await?;

    let (pending_count, failed_count, expired_count): (i64, i64, i64) = sqlx::query_as(&format!(
        "SELECT \
         COALESCE(CAST(SUM(CASE WHEN status IN ('created', 'pending') THEN 1 ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN status = 'failed' THEN 1 ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN status = 'expired' THEN 1 ELSE 0 END) AS BIGINT), 0) \
         FROM payment_attempts WHERE organization_id = $1{pay_env_f}"
    ))
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    let refund_total: i64 = sqlx::query_scalar(&format!(
        "SELECT COALESCE(CAST(SUM(r.amount) AS BIGINT), 0) FROM payment_refunds r \
         JOIN payments p ON p.id = r.payment_id \
         WHERE r.organization_id = $1 AND r.workflow_status = 'succeeded'{pay_p_env_f}"
    ))
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    let failed_webhooks: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM payment_webhook_events w \
         WHERE w.processing_status IN ('retryable', 'failed_permanent', 'failed') \
           AND EXISTS ( \
               SELECT 1 FROM payment_attempts a WHERE a.provider_reference = w.provider_reference AND a.organization_id = $1 \
           )",
    )
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    let open_reconciliations: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM payment_reconciliations WHERE organization_id = $1 AND status = 'open'",
    )
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    let mut w = Qb::new(" WHERE a.organization_id = ");
    w.bind_i(user.org_id);
    if is_prod {
        w.push(" AND a.is_test = 0");
    }
    if let Some(s) = p.status.as_deref().filter(|s| {
        [
            "created",
            "pending_provider",
            "creation_unknown",
            "pending",
            "succeeded",
            "failed",
            "expired",
            "cancelled",
            "refunded",
        ]
        .contains(s)
    }) {
        match s {
            "pending_provider" => {
                w.push(" AND a.status = 'created' AND a.creation_state = 'pending_provider'");
            }
            "creation_unknown" => {
                w.push(" AND a.status = 'created' AND a.creation_state = 'creation_unknown'");
            }
            _ => {
                w.push(" AND a.status = ").bind_s(s);
            }
        }
    }
    if let Some(m) = p
        .method
        .as_deref()
        .filter(|m| ["qris", "bank_transfer"].contains(m))
    {
        w.push(" AND a.payment_method = ").bind_s(m);
    }
    if let Some(from) = p.from.as_deref().filter(|s| time::parse_date(s).is_some()) {
        w.push(" AND SUBSTR(a.created_at, 1, 10) >= ").bind_s(from);
    }
    if let Some(to) = p.to.as_deref().filter(|s| time::parse_date(s).is_some()) {
        w.push(" AND SUBSTR(a.created_at, 1, 10) <= ").bind_s(to);
    }
    if let Some(term) = p.q() {
        let l = like(term);
        w.push(" AND (LOWER(a.provider_reference) LIKE ")
            .bind_s(l.clone());
        w.push(" OR LOWER(i.number) LIKE ").bind_s(l.clone());
        w.push(" OR LOWER(i.tenant_name) LIKE ").bind_s(l);
        w.push(")");
    }

    let total: i64 = Qb {
        sql: format!(
            "SELECT COUNT(*) FROM payment_attempts a JOIN invoices i ON i.id = a.invoice_id{}",
            w.sql
        ),
        args: w.args.clone(),
    }
    .query_scalar()
    .fetch_one(&st.db)
    .await?;

    let mut q = Qb {
        sql: format!(
            "SELECT a.id, a.invoice_id, i.number AS invoice_number, i.tenant_name, i.room_number, \
             i.property_name, a.provider, a.payment_method, a.bank_code, a.amount, a.provider_fee, \
             a.total_amount, a.status, a.provider_reference, a.is_test, a.expires_at, a.paid_at, \
             a.created_at, \
             (SELECT p.receipt_number FROM payments p WHERE p.payment_attempt_id = a.id AND p.voided_at IS NULL LIMIT 1) AS receipt_number \
             FROM payment_attempts a \
             JOIN invoices i ON i.id = a.invoice_id{} \
             ORDER BY a.id DESC LIMIT ",
            w.sql
        ),
        args: w.args,
    };
    q.bind_i(p.per_page());
    q.push(" OFFSET ").bind_i(p.offset());
    let items = q.query_as::<OwnerAttemptRow>().fetch_all(&st.db).await?;

    Ok(Json(json!({
        "stats": {
            "today_total": today_total,
            "month_total": month_total,
            "pending_count": pending_count,
            "failed_count": failed_count,
            "expired_count": expired_count,
            "refund_total": refund_total,
            "open_reconciliations": open_reconciliations,
            "failed_webhooks": failed_webhooks,
        },
        "items": items,
        "total": total,
        "page": p.page(),
        "per_page": p.per_page(),
    })))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct WebhookEventRow {
    id: i64,
    provider: String,
    provider_event_id: String,
    provider_reference: Option<String>,
    event_type: String,
    signature_verified: i64,
    processing_status: String,
    attempt_count: i64,
    last_error: Option<String>,
    next_retry_at: Option<String>,
    received_at: String,
    processed_at: Option<String>,
    dead_lettered_at: Option<String>,
    error_message: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
struct RefundRow {
    id: i64,
    provider_refund_ref: Option<String>,
    amount: i64,
    reason: String,
    status: String,
    refund_method: String,
    workflow_status: String,
    destination_account: Option<String>,
    created_at: String,
}

pub async fn owner_detail(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let attempt = st.payment.load_attempt_authorized(&user, id).await?;
    let receipt = load_receipt_for_attempt(&st, attempt.id).await?;
    let webhooks: Vec<WebhookEventRow> = sqlx::query_as(
        "SELECT id, provider, provider_event_id, provider_reference, event_type, signature_verified, \
         processing_status, attempt_count, last_error, next_retry_at, received_at, processed_at, \
         dead_lettered_at, error_message FROM payment_webhook_events \
         WHERE provider_reference = $1 ORDER BY id DESC LIMIT 20",
    )
    .bind(&attempt.provider_reference)
    .fetch_all(&st.db)
    .await?;
    let refunds: Vec<RefundRow> = sqlx::query_as(
        "SELECT id, provider_refund_ref, amount, reason, status, refund_method, workflow_status, \
         destination_account, created_at FROM payment_refunds \
         WHERE payment_attempt_id = $1 ORDER BY id DESC",
    )
    .bind(attempt.id)
    .fetch_all(&st.db)
    .await?;

    let mut payload = format_attempt(&attempt, receipt);
    payload["automated_refund_supported"] = json!(st
        .payment
        .provider
        .supports_automated_refund(&attempt.payment_method));
    payload["webhooks"] = serde_json::to_value(webhooks).unwrap_or(json!([]));
    payload["refunds"] = serde_json::to_value(refunds).unwrap_or(json!([]));
    Ok(Json(payload))
}

pub async fn owner_sync(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let _ = st.payment.load_attempt_authorized(&user, id).await?;
    let attempt = st.payment.sync_attempt(id, true).await?;
    let receipt = load_receipt_for_attempt(&st, attempt.id).await?;
    Ok(Json(format_attempt(&attempt, receipt)))
}

#[derive(Deserialize)]
pub struct RefundBody {
    pub amount: Option<i64>,
    pub reason: String,
    pub idempotency_key: Option<String>,
    pub destination_account: Option<String>,
}

pub async fn owner_refund(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<RefundBody>,
) -> AppResult<Json<Value>> {
    if b.reason.chars().count() > 500 {
        return Err(AppError::field(
            "reason",
            "Alasan refund maksimal 500 karakter",
        ));
    }
    if b.destination_account
        .as_deref()
        .is_some_and(|s| s.chars().count() > 200)
    {
        return Err(AppError::field(
            "destination_account",
            "Rekening tujuan maksimal 200 karakter",
        ));
    }
    if b.idempotency_key.as_deref().is_some_and(|s| s.len() > 128) {
        return Err(AppError::bad("Idempotency key terlalu panjang"));
    }
    let res = st
        .payment
        .refund_attempt(
            &user,
            id,
            b.amount,
            &b.reason,
            b.idempotency_key,
            b.destination_account,
        )
        .await?;
    Ok(Json(res))
}

#[derive(Deserialize)]
pub struct CompleteRefundBody {
    pub reference: String,
}

pub async fn complete_manual_refund(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<CompleteRefundBody>,
) -> AppResult<Json<Value>> {
    if b.reference.chars().count() > 120 {
        return Err(AppError::field(
            "reference",
            "Nomor referensi maksimal 120 karakter",
        ));
    }
    let res = st
        .payment
        .complete_manual_refund(&user, id, &b.reference)
        .await?;
    Ok(Json(res))
}

/// Owner-only monitoring endpoint for webhook deliveries, retryable events, and dead-letters
/// strictly scoped to transactions owned by the owner's organization.
pub async fn owner_webhooks(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<Page<WebhookEventRow>>> {
    user.owner()?;
    let mut w = Qb::new(
        " WHERE EXISTS ( \
         SELECT 1 FROM payment_attempts a WHERE a.provider_reference = payment_webhook_events.provider_reference \
           AND a.organization_id = ",
    );
    w.bind_i(user.org_id);
    w.push(")");
    if let Some(s) = p.status.as_deref().filter(|s| {
        [
            "received",
            "processing",
            "processed",
            "retryable",
            "failed_permanent",
            "failed",
        ]
        .contains(s)
    }) {
        w.push(" AND processing_status = ").bind_s(s);
    }
    let total: i64 = Qb {
        sql: format!("SELECT COUNT(*) FROM payment_webhook_events{}", w.sql),
        args: w.args.clone(),
    }
    .query_scalar()
    .fetch_one(&st.db)
    .await?;

    let mut q = Qb {
        sql: format!(
            "SELECT id, provider, provider_event_id, provider_reference, event_type, signature_verified, \
             processing_status, attempt_count, last_error, next_retry_at, received_at, processed_at, \
             dead_lettered_at, error_message FROM payment_webhook_events{} \
             ORDER BY CASE WHEN processing_status IN ('retryable', 'failed_permanent', 'failed') THEN 0 ELSE 1 END, id DESC LIMIT ",
            w.sql
        ),
        args: w.args,
    };
    q.bind_i(p.per_page());
    q.push(" OFFSET ").bind_i(p.offset());
    let items = q.query_as::<WebhookEventRow>().fetch_all(&st.db).await?;
    Ok(Json(Page {
        items,
        total,
        page: p.page(),
        per_page: p.per_page(),
    }))
}

pub async fn owner_retry_webhook(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let out = st.payment.manual_retry_webhook(&user, id).await?;
    Ok(Json(
        serde_json::to_value(out).unwrap_or(json!({ "ok": true })),
    ))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ReconRunRow {
    id: i64,
    started_at: String,
    finished_at: Option<String>,
    status: String,
    checked_count: i64,
    mismatch_count: i64,
    error_message: Option<String>,
}

pub async fn reconciliation_runs(
    State(st): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<Vec<ReconRunRow>>> {
    user.staff()?;
    let rows: Vec<ReconRunRow> = sqlx::query_as(
        "SELECT id, started_at, finished_at, status, checked_count, mismatch_count, error_message \
         FROM reconciliation_runs WHERE organization_id = $1 ORDER BY id DESC LIMIT 15",
    )
    .bind(user.org_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

pub async fn trigger_reconciliation(
    State(st): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<Value>> {
    user.owner()?;
    let res = st.payment.run_reconciliation_sweep(user.org_id).await?;
    Ok(Json(res))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ReconRow {
    id: i64,
    invoice_id: Option<i64>,
    payment_attempt_id: Option<i64>,
    payment_id: Option<i64>,
    provider: String,
    provider_reference: String,
    discrepancy_type: String,
    expected_amount: i64,
    actual_amount: i64,
    status: String,
    notes: Option<String>,
    resolved_at: Option<String>,
    created_at: String,
}

pub async fn reconciliations(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<Page<ReconRow>>> {
    user.staff()?;
    let mut w = Qb::new(" WHERE organization_id = ");
    w.bind_i(user.org_id);
    if let Some(s) = p
        .status
        .as_deref()
        .filter(|s| ["open", "resolved", "ignored"].contains(s))
    {
        w.push(" AND status = ").bind_s(s);
    }
    let total: i64 = Qb {
        sql: format!("SELECT COUNT(*) FROM payment_reconciliations{}", w.sql),
        args: w.args.clone(),
    }
    .query_scalar()
    .fetch_one(&st.db)
    .await?;

    let mut q = Qb {
        sql: format!(
            "SELECT id, invoice_id, payment_attempt_id, payment_id, provider, provider_reference, \
             discrepancy_type, expected_amount, actual_amount, status, notes, resolved_at, created_at \
             FROM payment_reconciliations{} ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, id DESC LIMIT ",
            w.sql
        ),
        args: w.args,
    };
    q.bind_i(p.per_page());
    q.push(" OFFSET ").bind_i(p.offset());
    let items = q.query_as::<ReconRow>().fetch_all(&st.db).await?;
    Ok(Json(Page {
        items,
        total,
        page: p.page(),
        per_page: p.per_page(),
    }))
}

#[derive(Deserialize)]
pub struct ResolveBody {
    pub status: String, // "resolved" | "ignored"
    pub notes: String,
}

pub async fn resolve_reconciliation(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<ResolveBody>,
) -> AppResult<Json<super::Ok>> {
    user.owner()?;
    if !["resolved", "ignored"].contains(&b.status.as_str()) {
        return Err(AppError::field(
            "status",
            "Pilih status selesai atau diabaikan",
        ));
    }
    if b.notes.trim().is_empty() {
        return Err(AppError::field("notes", "Tuliskan catatan penyelesaian"));
    }
    let mut tx = st.db.begin().await?;
    let n = sqlx::query(
        "UPDATE payment_reconciliations SET status = $1, notes = $2, resolved_by = $3, resolved_at = $4 \
         WHERE id = $5 AND organization_id = $6",
    )
    .bind(&b.status)
    .bind(b.notes.trim())
    .bind(user.id)
    .bind(time::now_str())
    .bind(id)
    .bind(user.org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(AppError::NotFound);
    }
    audit::log(
        &mut *tx,
        &user,
        "reconciliation.resolve",
        "reconciliation",
        id,
        format!(
            "Menyelesaikan rekonsiliasi ({}): {}",
            b.status,
            b.notes.trim()
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}
