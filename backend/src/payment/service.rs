use super::{
    errors::PaymentError,
    gateways::{midtrans::MidtransGateway, sandbox_sim::SandboxSimGateway},
    provider::PaymentProvider,
    types::{
        AttemptStatus, BankOption, CreatePaymentRequest, PaymentMethodKind, RefundRequest,
        VerifiedWebhook,
    },
};
use crate::{
    audit,
    auth::CurrentUser,
    config::PaymentConfig,
    db::Db,
    error::{is_unique_violation, AppError, AppResult},
    time::{self, Period},
};
use axum::http::HeaderMap;
use rand::RngCore;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{Any, Transaction};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct PaymentService {
    db: Db,
    pub cfg: PaymentConfig,
    pub provider: Arc<dyn PaymentProvider>,
    invoice_locks: Arc<Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct AttemptRow {
    pub id: i64,
    pub organization_id: i64,
    pub invoice_id: i64,
    pub tenant_id: i64,
    pub provider: String,
    pub payment_method: String,
    pub bank_code: Option<String>,
    pub amount: i64,
    pub provider_fee: i64,
    pub total_amount: i64,
    pub currency: String,
    pub status: String,
    pub provider_reference: String,
    pub provider_transaction_id: Option<String>,
    pub idempotency_key: String,
    pub merchant_name: Option<String>,
    pub qr_payload: Option<String>,
    pub qr_image_url: Option<String>,
    pub virtual_account_number: Option<String>,
    pub biller_code: Option<String>,
    pub payment_instructions: Option<String>,
    pub is_test: i64,
    pub expires_at: String,
    pub paid_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub failure_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct WebhookOutcome {
    pub ok: bool,
    pub duplicate: bool,
    pub status: String,
    pub payment_id: Option<i64>,
    pub receipt_number: Option<String>,
    pub reconciliation: Option<String>,
}

impl PaymentService {
    pub fn from_config(db: Db, cfg: PaymentConfig) -> Result<Self, String> {
        cfg.validate()?;
        let provider: Arc<dyn PaymentProvider> = match cfg.provider.as_str() {
            "midtrans" => Arc::new(MidtransGateway::new(
                cfg.environment,
                cfg.server_key.clone().unwrap_or_default(),
                cfg.merchant_id.clone(),
                cfg.qris_acquirer.clone(),
            )),
            "sandbox_sim" => Arc::new(SandboxSimGateway::new(
                cfg.webhook_secret.clone().unwrap_or_default(),
            )),
            other => return Err(format!("Provider tidak dikenal: {other}")),
        };
        Ok(Self {
            db,
            cfg,
            provider,
            invoice_locks: Arc::default(),
        })
    }

    /// Acquires a per-invoice async mutex so concurrent requests and webhooks on
    /// the same invoice serialize cleanly on both SQLite and PostgreSQL.
    fn invoice_lock(&self, invoice_id: i64) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.invoice_locks.lock().expect("invoice lock map");
        map.entry(invoice_id)
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    pub fn supported_banks(&self) -> Vec<BankOption> {
        self.provider.supported_banks()
    }

    fn random_hex(bytes: usize) -> String {
        let mut buf = vec![0u8; bytes];
        rand::thread_rng().fill_bytes(&mut buf);
        hex::encode(buf)
    }

    fn parse_rfc3339_expired(ts: &str) -> bool {
        chrono::DateTime::parse_from_rfc3339(ts)
            .map(|dt| dt <= time::now())
            .unwrap_or(false)
    }

    /// Marks any past-due pending attempts for an invoice as `expired`, releasing
    /// their reserved balances.
    async fn expire_stale_for_invoice(
        &self,
        tx: &mut Transaction<'_, Any>,
        invoice_id: i64,
    ) -> AppResult<()> {
        let pending: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, expires_at FROM payment_attempts WHERE invoice_id = $1 AND status IN ('created', 'pending')",
        )
        .bind(invoice_id)
        .fetch_all(&mut **tx)
        .await?;
        let now = time::now_str();
        for (aid, exp) in pending {
            if Self::parse_rfc3339_expired(&exp) {
                sqlx::query(
                    "UPDATE payment_attempts SET status = 'expired', updated_at = $1 WHERE id = $2 AND status IN ('created', 'pending')",
                )
                .bind(&now)
                .bind(aid)
                .execute(&mut **tx)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn load_attempt(&self, id: i64) -> AppResult<AttemptRow> {
        sqlx::query_as::<_, AttemptRow>("SELECT * FROM payment_attempts WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.db)
            .await?
            .ok_or(AppError::NotFound)
    }

    pub async fn load_attempt_authorized(
        &self,
        user: &CurrentUser,
        id: i64,
    ) -> AppResult<AttemptRow> {
        let a = self.load_attempt(id).await?;
        if a.organization_id != user.org_id {
            return Err(AppError::NotFound);
        }
        if !user.is_staff() && a.tenant_id != user.tenant()? {
            return Err(AppError::NotFound);
        }
        Ok(a)
    }

    /// Creates a new online payment attempt safely with idempotency, ownership
    /// validation, reservation checks, and provider charge call.
    pub async fn create_attempt(
        &self,
        user: &CurrentUser,
        invoice_id: i64,
        method: PaymentMethodKind,
        bank_code: Option<String>,
        requested_amount: Option<i64>,
        client_idem_key: Option<String>,
    ) -> AppResult<AttemptRow> {
        match method {
            PaymentMethodKind::Qris if !self.cfg.enable_qris => {
                return Err(AppError::bad("Pembayaran QRIS sedang dinonaktifkan"));
            }
            PaymentMethodKind::BankTransfer if !self.cfg.enable_bank_transfer => {
                return Err(AppError::bad(
                    "Pembayaran Virtual Account sedang dinonaktifkan",
                ));
            }
            _ => {}
        }

        let bank_code = match method {
            PaymentMethodKind::BankTransfer => {
                let code = bank_code
                    .as_deref()
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| AppError::field("bank_code", "Pilih bank tujuan"))?;
                if !self.supported_banks().iter().any(|b| b.code == code) {
                    return Err(AppError::field(
                        "bank_code",
                        "Bank yang dipilih tidak tersedia pada gateway ini",
                    ));
                }
                Some(code)
            }
            PaymentMethodKind::Qris => None,
        };

        // Fast idempotency check before locking.
        let idem_key = client_idem_key
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.len() <= 120)
            .unwrap_or_else(|| format!("idem-{invoice_id}-{}", Self::random_hex(12)));

        if let Some(existing) = sqlx::query_as::<_, AttemptRow>(
            "SELECT * FROM payment_attempts WHERE idempotency_key = $1",
        )
        .bind(&idem_key)
        .fetch_optional(&self.db)
        .await?
        {
            if existing.organization_id != user.org_id
                || (!user.is_staff() && existing.tenant_id != user.tenant()?)
            {
                return Err(AppError::Forbidden);
            }
            return Ok(existing);
        }

        let lock = self.invoice_lock(invoice_id);
        let _guard = lock.lock().await;

        let mut tx = self.db.begin().await?;
        self.expire_stale_for_invoice(&mut tx, invoice_id).await?;

        // Check invoice ownership & status.
        let inv: Option<(i64, i64, String, i64, String, String, String, i64)> = sqlx::query_as(
            "SELECT id, organization_id, number, tenant_id, tenant_name, period, status, total \
             FROM invoices WHERE id = $1 AND organization_id = $2",
        )
        .bind(invoice_id)
        .bind(user.org_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (_, org_id, inv_number, tenant_id, tenant_name, period_s, inv_status, inv_total) =
            inv.ok_or(AppError::NotFound)?;

        if !user.is_staff() && tenant_id != user.tenant()? {
            return Err(AppError::NotFound);
        }
        if inv_status != "issued" {
            return Err(AppError::conflict(
                "Tagihan ini tidak dalam status aktif untuk dibayar",
            ));
        }

        let already_paid: i64 = sqlx::query_scalar(
            "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payments WHERE invoice_id = $1 AND voided_at IS NULL",
        )
        .bind(invoice_id)
        .fetch_one(&mut *tx)
        .await?;

        let remaining = inv_total - already_paid;
        if remaining <= 0 {
            return Err(AppError::conflict("Tagihan ini sudah lunas"));
        }

        let reserved: i64 = sqlx::query_scalar(
            "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payment_attempts \
             WHERE invoice_id = $1 AND status IN ('created', 'pending')",
        )
        .bind(invoice_id)
        .fetch_one(&mut *tx)
        .await?;

        let available_to_pay = remaining - reserved;
        let amount = requested_amount.unwrap_or(remaining);
        if amount <= 0 {
            return Err(AppError::field(
                "amount",
                "Nominal pembayaran harus lebih dari Rp0",
            ));
        }
        if amount > remaining {
            return Err(AppError::field(
                "amount",
                &format!("Nominal melebihi sisa tagihan ({})", time::rupiah(remaining)),
            ));
        }
        if amount > available_to_pay {
            return Err(AppError::conflict(format!(
                "Masih ada transaksi pembayaran aktif sebesar {}. Selesaikan atau batalkan transaksi sebelumnya terlebih dahulu",
                time::rupiah(reserved)
            )));
        }

        let fee = match method {
            PaymentMethodKind::Qris => self.provider.qris_fee(amount),
            PaymentMethodKind::BankTransfer => {
                let code = bank_code.as_deref().unwrap_or("");
                self.supported_banks()
                    .into_iter()
                    .find(|b| b.code == code)
                    .map(|b| b.fee)
                    .unwrap_or(0)
            }
        };
        let total_amount = amount
            .checked_add(fee)
            .ok_or_else(|| AppError::bad("Nominal terlalu besar"))?;

        let org_name: String =
            sqlx::query_scalar("SELECT name FROM organizations WHERE id = $1")
                .bind(org_id)
                .fetch_one(&mut *tx)
                .await?;
        let tenant_contact: (Option<String>, Option<String>) =
            sqlx::query_as("SELECT email, phone FROM tenants WHERE id = $1")
                .bind(tenant_id)
                .fetch_one(&mut *tx)
                .await?;

        let now = time::now_str();
        let temp_exp = (time::now() + chrono::Duration::minutes(self.cfg.default_expiry_minutes))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        let provider_ref = format!(
            "KK-{}-{}",
            inv_number.replace('-', ""),
            Self::random_hex(4).to_uppercase()
        );
        let is_test = if self.provider.is_test_provider() {
            1i64
        } else {
            0i64
        };

        let attempt_id: i64 = sqlx::query_scalar(
            "INSERT INTO payment_attempts (organization_id, invoice_id, tenant_id, provider, payment_method, \
             bank_code, amount, provider_fee, total_amount, currency, status, provider_reference, idempotency_key, \
             merchant_name, is_test, expires_at, created_by, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'IDR', 'created', $10, $11, $12, $13, $14, $15, $16, $16) \
             RETURNING id",
        )
        .bind(org_id)
        .bind(invoice_id)
        .bind(tenant_id)
        .bind(self.provider.name())
        .bind(method.as_str())
        .bind(bank_code.as_deref())
        .bind(amount)
        .bind(fee)
        .bind(total_amount)
        .bind(&provider_ref)
        .bind(&idem_key)
        .bind(&org_name)
        .bind(is_test)
        .bind(&temp_exp)
        .bind(user.id)
        .bind(&now)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            if is_unique_violation(&e) {
                AppError::conflict("Transaksi duplikat terdeteksi. Muat ulang lalu coba lagi")
            } else {
                e.into()
            }
        })?;

        // Commit the reservation BEFORE calling external gateway API so we never hold
        // a DB write lock across network I/O.
        tx.commit().await?;

        let period_lbl = Period::parse(&period_s).map(|p| p.label()).unwrap_or(period_s);
        let req = CreatePaymentRequest {
            provider_reference: provider_ref.clone(),
            invoice_number: inv_number.clone(),
            merchant_name: org_name,
            amount,
            fee,
            total_amount,
            bank_code: bank_code.clone(),
            customer_name: tenant_name,
            customer_email: tenant_contact.0,
            customer_phone: tenant_contact.1,
            description: format!("Tagihan kos {period_lbl} ({inv_number})"),
            expiry_minutes: self.cfg.default_expiry_minutes,
        };

        let provider_res = match method {
            PaymentMethodKind::Qris => self.provider.create_qris_payment(req).await,
            PaymentMethodKind::BankTransfer => self.provider.create_bank_transfer(req).await,
        };

        let now2 = time::now_str();
        match provider_res {
            Ok(resp) => {
                let instr_json = resp
                    .payment_instructions
                    .map(|v| serde_json::to_string(&v).unwrap_or_default());
                sqlx::query(
                    "UPDATE payment_attempts SET status = $1, provider_transaction_id = $2, \
                     qr_payload = $3, qr_image_url = $4, virtual_account_number = $5, biller_code = $6, \
                     payment_instructions = $7, expires_at = $8, updated_at = $9 WHERE id = $10",
                )
                .bind(resp.status.as_str())
                .bind(resp.provider_transaction_id.as_deref())
                .bind(resp.qr_payload.as_deref())
                .bind(resp.qr_image_url.as_deref())
                .bind(resp.virtual_account_number.as_deref())
                .bind(resp.biller_code.as_deref())
                .bind(instr_json.as_deref())
                .bind(&resp.expires_at)
                .bind(&now2)
                .bind(attempt_id)
                .execute(&self.db)
                .await?;

                let method_lbl = match method {
                    PaymentMethodKind::Qris => "QRIS Dinamis".to_string(),
                    PaymentMethodKind::BankTransfer => {
                        format!("VA {}", bank_code.unwrap_or_default().to_uppercase())
                    }
                };
                audit::log(
                    &self.db,
                    user,
                    "payment_attempt.create",
                    "invoice",
                    invoice_id,
                    format!(
                        "Membuat transaksi {method_lbl} ({provider_ref}) sebesar {}",
                        time::rupiah(total_amount)
                    ),
                )
                .await?;
            }
            Err(e) => {
                sqlx::query(
                    "UPDATE payment_attempts SET status = 'failed', failure_reason = $1, updated_at = $2 WHERE id = $3",
                )
                .bind(e.to_string())
                .bind(&now2)
                .bind(attempt_id)
                .execute(&self.db)
                .await?;
                return Err(AppError::bad(e.to_string()));
            }
        }

        self.load_attempt(attempt_id).await
    }

    /// Cancels a pending attempt (notifying the provider to expire it) and releases
    /// the reserved amount immediately.
    pub async fn cancel_attempt(&self, user: &CurrentUser, id: i64) -> AppResult<AttemptRow> {
        let initial = self.load_attempt_authorized(user, id).await?;
        let lock = self.invoice_lock(initial.invoice_id);
        let _guard = lock.lock().await;

        let current = self.load_attempt(id).await?;
        if current.status == "succeeded" {
            return Err(AppError::conflict(
                "Transaksi yang sudah berhasil tidak bisa dibatalkan",
            ));
        }
        if current.status == "cancelled" || current.status == "expired" {
            return Ok(current);
        }

        let _ = self.provider.expire_payment(&current.provider_reference).await;
        let now = time::now_str();
        sqlx::query(
            "UPDATE payment_attempts SET status = 'cancelled', cancelled_at = $1, updated_at = $1 \
             WHERE id = $2 AND status IN ('created', 'pending')",
        )
        .bind(&now)
        .bind(id)
        .execute(&self.db)
        .await?;

        audit::log(
            &self.db,
            user,
            "payment_attempt.cancel",
            "invoice",
            current.invoice_id,
            format!("Membatalkan transaksi online {}", current.provider_reference),
        )
        .await?;

        self.load_attempt(id).await
    }

    /// Refreshes status for a single attempt (auto-expires if past `expires_at`,
    /// and queries the real provider if configured and requested).
    pub async fn sync_attempt(&self, id: i64, query_provider: bool) -> AppResult<AttemptRow> {
        let initial = self.load_attempt(id).await?;
        if initial.status == "succeeded" || initial.status == "refunded" {
            return Ok(initial);
        }
        let lock = self.invoice_lock(initial.invoice_id);
        let _guard = lock.lock().await;

        let current = self.load_attempt(id).await?;
        if matches!(current.status.as_str(), "created" | "pending")
            && Self::parse_rfc3339_expired(&current.expires_at)
        {
            let now = time::now_str();
            sqlx::query(
                "UPDATE payment_attempts SET status = 'expired', updated_at = $1 WHERE id = $2 AND status IN ('created', 'pending')",
            )
            .bind(&now)
            .bind(id)
            .execute(&self.db)
            .await?;
        }

        if query_provider && !self.provider.is_test_provider() {
            if let Ok(st) = self
                .provider
                .get_payment_status(&current.provider_reference)
                .await
            {
                if st.status == AttemptStatus::Succeeded && current.status != "succeeded" {
                    let event = VerifiedWebhook {
                        provider_event_id: format!(
                            "sync:{}:{}:{}",
                            current.provider_reference,
                            st.status.as_str(),
                            time::now().timestamp()
                        ),
                        provider_reference: current.provider_reference.clone(),
                        provider_transaction_id: st.provider_transaction_id,
                        event_type: "status_sync".into(),
                        status: st.status,
                        amount: st.amount.unwrap_or(current.total_amount),
                        currency: "IDR".into(),
                        paid_at: st.paid_at,
                    };
                    let _ = self.apply_verified_event(self.provider.name(), &event).await;
                } else if matches!(
                    st.status,
                    AttemptStatus::Expired | AttemptStatus::Cancelled | AttemptStatus::Failed
                ) && matches!(current.status.as_str(), "created" | "pending")
                {
                    sqlx::query(
                        "UPDATE payment_attempts SET status = $1, updated_at = $2 WHERE id = $3 AND status IN ('created', 'pending')",
                    )
                    .bind(st.status.as_str())
                    .bind(time::now_str())
                    .bind(id)
                    .execute(&self.db)
                    .await?;
                }
            }
        }

        self.load_attempt(id).await
    }

    /// Processes an incoming payment provider webhook with strict signature
    /// verification, event deduplication, atomic settlement, and discrepancy logging.
    pub async fn handle_webhook(
        &self,
        provider_name: &str,
        raw_payload: &[u8],
        headers: &HeaderMap,
    ) -> AppResult<WebhookOutcome> {
        if provider_name.to_lowercase() != self.provider.name() {
            return Err(AppError::NotFound);
        }

        let payload_str = String::from_utf8_lossy(raw_payload).to_string();
        let verified = match self.provider.verify_webhook(raw_payload, headers) {
            Ok(v) => v,
            Err(e) => {
                // Record unverified webhook attempt for security auditing (best effort).
                let ev_id = format!("invalid-{}", Self::random_hex(8));
                let _ = sqlx::query(
                    "INSERT INTO payment_webhook_events (provider, provider_event_id, event_type, \
                     signature_verified, processing_status, received_at, payload, error_message) \
                     VALUES ($1, $2, 'unverified', 0, 'failed', $3, $4, $5)",
                )
                .bind(provider_name)
                .bind(&ev_id)
                .bind(time::now_str())
                .bind(&payload_str)
                .bind(e.to_string())
                .execute(&self.db)
                .await;
                tracing::warn!(provider = %provider_name, error = %e, "webhook signature verification failed");
                return match e {
                    PaymentError::InvalidSignature => Err(AppError::Unauthorized),
                    _ => Err(AppError::bad(e.to_string())),
                };
            }
        };

        // Atomically insert webhook event for strict idempotency.
        let now = time::now_str();
        let insert_res = sqlx::query_scalar::<_, i64>(
            "INSERT INTO payment_webhook_events (provider, provider_event_id, provider_reference, \
             event_type, signature_verified, processing_status, received_at, payload) \
             VALUES ($1, $2, $3, $4, 1, 'received', $5, $6) RETURNING id",
        )
        .bind(self.provider.name())
        .bind(&verified.provider_event_id)
        .bind(&verified.provider_reference)
        .bind(&verified.event_type)
        .bind(&now)
        .bind(&payload_str)
        .fetch_one(&self.db)
        .await;

        let event_row_id = match insert_res {
            Ok(id) => id,
            Err(e) if is_unique_violation(&e) => {
                return Ok(WebhookOutcome {
                    ok: true,
                    duplicate: true,
                    status: "duplicate".into(),
                    payment_id: None,
                    receipt_number: None,
                    reconciliation: None,
                });
            }
            Err(e) => return Err(e.into()),
        };

        let outcome = self
            .apply_verified_event(self.provider.name(), &verified)
            .await;

        let done_at = time::now_str();
        match &outcome {
            Ok(out) => {
                sqlx::query(
                    "UPDATE payment_webhook_events SET processing_status = 'processed', processed_at = $1 WHERE id = $2",
                )
                .bind(&done_at)
                .bind(event_row_id)
                .execute(&self.db)
                .await?;
                Ok(WebhookOutcome {
                    ok: true,
                    duplicate: out.duplicate,
                    status: out.status.clone(),
                    payment_id: out.payment_id,
                    receipt_number: out.receipt_number.clone(),
                    reconciliation: out.reconciliation.clone(),
                })
            }
            Err(err) => {
                let _ = sqlx::query(
                    "UPDATE payment_webhook_events SET processing_status = 'failed', processed_at = $1, error_message = $2 WHERE id = $3",
                )
                .bind(&done_at)
                .bind(err.to_string())
                .bind(event_row_id)
                .execute(&self.db)
                .await;
                Err(AppError::internal(err.to_string()))
            }
        }
    }

    async fn next_receipt_number(
        tx: &mut Transaction<'_, Any>,
        org_id: i64,
        period: Period,
    ) -> AppResult<i64> {
        let stem = format!("KWT-{}-", period.compact());
        let existing: Vec<String> = sqlx::query_scalar(
            "SELECT receipt_number FROM payments WHERE organization_id = $1 AND receipt_number LIKE $2",
        )
        .bind(org_id)
        .bind(format!("{stem}%"))
        .fetch_all(&mut **tx)
        .await?;
        let max = existing
            .iter()
            .filter_map(|r| r.strip_prefix(&stem)?.parse::<i64>().ok())
            .max()
            .unwrap_or(0);
        Ok(max + 1)
    }

    async fn record_reconciliation(
        tx: &mut Transaction<'_, Any>,
        org_id: i64,
        invoice_id: Option<i64>,
        attempt_id: Option<i64>,
        payment_id: Option<i64>,
        provider: &str,
        provider_ref: &str,
        discrepancy_type: &str,
        expected: i64,
        actual: i64,
        notes: &str,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO payment_reconciliations (organization_id, invoice_id, payment_attempt_id, payment_id, \
             provider, provider_reference, discrepancy_type, expected_amount, actual_amount, status, notes, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'open', $10, $11)",
        )
        .bind(org_id)
        .bind(invoice_id)
        .bind(attempt_id)
        .bind(payment_id)
        .bind(provider)
        .bind(provider_ref)
        .bind(discrepancy_type)
        .bind(expected)
        .bind(actual)
        .bind(notes)
        .bind(time::now_str())
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    async fn apply_verified_event(
        &self,
        provider_name: &str,
        ev: &VerifiedWebhook,
    ) -> AppResult<WebhookOutcome> {
        let attempt_opt = sqlx::query_as::<_, AttemptRow>(
            "SELECT * FROM payment_attempts WHERE provider_reference = $1",
        )
        .bind(&ev.provider_reference)
        .fetch_optional(&self.db)
        .await?;

        let Some(attempt_initial) = attempt_opt else {
            // Best-effort orphan webhook record on first organization if exists.
            if let Some(org_id) =
                sqlx::query_scalar::<_, i64>("SELECT id FROM organizations ORDER BY id LIMIT 1")
                    .fetch_optional(&self.db)
                    .await?
            {
                let mut tx = self.db.begin().await?;
                Self::record_reconciliation(
                    &mut tx,
                    org_id,
                    None,
                    None,
                    None,
                    provider_name,
                    &ev.provider_reference,
                    "orphan_webhook",
                    0,
                    ev.amount,
                    "Webhook diterima untuk referensi transaksi yang tidak ditemukan",
                )
                .await?;
                tx.commit().await?;
            }
            return Ok(WebhookOutcome {
                ok: true,
                duplicate: false,
                status: "orphan".into(),
                payment_id: None,
                receipt_number: None,
                reconciliation: Some("orphan_webhook".into()),
            });
        };

        let lock = self.invoice_lock(attempt_initial.invoice_id);
        let _guard = lock.lock().await;

        let mut tx = self.db.begin().await?;
        let attempt: AttemptRow =
            sqlx::query_as("SELECT * FROM payment_attempts WHERE id = $1")
                .bind(attempt_initial.id)
                .fetch_one(&mut *tx)
                .await?;

        // Check currency and exact amount before accepting settlement.
        if ev.currency != "IDR" || ev.amount != attempt.total_amount {
            let note = format!(
                "Nominal/mata uang webhook ({} {}) tidak cocok dengan transaksi ({} {})",
                ev.currency,
                time::rupiah(ev.amount),
                attempt.currency,
                time::rupiah(attempt.total_amount)
            );
            Self::record_reconciliation(
                &mut tx,
                attempt.organization_id,
                Some(attempt.invoice_id),
                Some(attempt.id),
                None,
                provider_name,
                &attempt.provider_reference,
                "amount_mismatch",
                attempt.total_amount,
                ev.amount,
                &note,
            )
            .await?;
            audit::notify_staff(
                &mut *tx,
                attempt.organization_id,
                "payment.reconciliation",
                "Selisih nominal pembayaran online",
                &note,
                "/pembayaran?tab=reconciliation",
            )
            .await?;
            tx.commit().await?;
            return Ok(WebhookOutcome {
                ok: true,
                duplicate: false,
                status: "amount_mismatch".into(),
                payment_id: None,
                receipt_number: None,
                reconciliation: Some("amount_mismatch".into()),
            });
        }

        let now = time::now_str();
        match ev.status {
            AttemptStatus::Succeeded => {
                // Already settled? Idempotent no-op.
                if let Some((pid, rnum)) = sqlx::query_as::<_, (i64, String)>(
                    "SELECT id, receipt_number FROM payments WHERE payment_attempt_id = $1",
                )
                .bind(attempt.id)
                .fetch_optional(&mut *tx)
                .await?
                {
                    tx.commit().await?;
                    return Ok(WebhookOutcome {
                        ok: true,
                        duplicate: true,
                        status: "succeeded".into(),
                        payment_id: Some(pid),
                        receipt_number: Some(rnum),
                        reconciliation: None,
                    });
                }

                let inv: (String, String, i64, String) = sqlx::query_as(
                    "SELECT number, tenant_name, total, period FROM invoices WHERE id = $1",
                )
                .bind(attempt.invoice_id)
                .fetch_one(&mut *tx)
                .await?;
                let (inv_number, tenant_name, inv_total, period_s) = inv;

                let already_paid: i64 = sqlx::query_scalar(
                    "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payments \
                     WHERE invoice_id = $1 AND voided_at IS NULL",
                )
                .bind(attempt.invoice_id)
                .fetch_one(&mut *tx)
                .await?;
                let remaining = inv_total - already_paid;
                let paid_at_ts = ev.paid_at.clone().unwrap_or_else(|| now.clone());
                let paid_date = paid_at_ts.get(0..10).unwrap_or("2026-12-30").to_string();

                // Late payment after expiry or overpayment conflict: record reconciliation, never silently lose or overpay.
                if attempt.status == "expired" || attempt.status == "cancelled" {
                    let dtype = "late_payment_after_expiry";
                    sqlx::query(
                        "UPDATE payment_attempts SET status = 'succeeded', paid_at = $1, \
                         provider_transaction_id = COALESCE($2, provider_transaction_id), updated_at = $3 WHERE id = $4",
                    )
                    .bind(&paid_at_ts)
                    .bind(ev.provider_transaction_id.as_deref())
                    .bind(&now)
                    .bind(attempt.id)
                    .execute(&mut *tx)
                    .await?;
                    // If invoice still has enough room, settle cleanly AND flag reconciliation for awareness.
                    if attempt.amount <= remaining {
                        let p = time::parse_date(&paid_date)
                            .map(Period::of)
                            .unwrap_or_else(Period::current);
                        let seq = Self::next_receipt_number(&mut tx, attempt.organization_id, p).await?;
                        let receipt_number = format!("KWT-{}-{seq:04}", p.compact());
                        let ledger_method = if attempt.payment_method == "qris" {
                            "qris"
                        } else {
                            "transfer"
                        };
                        let pay_id: i64 = sqlx::query_scalar(
                            "INSERT INTO payments (organization_id, invoice_id, receipt_number, amount, paid_at, method, \
                             reference, notes, payment_attempt_id, provider, provider_reference, gross_amount, \
                             provider_fee, net_amount, is_test, created_at) \
                             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16) RETURNING id",
                        )
                        .bind(attempt.organization_id)
                        .bind(attempt.invoice_id)
                        .bind(&receipt_number)
                        .bind(attempt.amount)
                        .bind(&paid_date)
                        .bind(ledger_method)
                        .bind(&attempt.provider_reference)
                        .bind(if attempt.is_test == 1 {
                            "Pembayaran terlambat (mode sandbox)"
                        } else {
                            "Pembayaran otomatis diterima setelah masa tunggu habis"
                        })
                        .bind(attempt.id)
                        .bind(provider_name)
                        .bind(&attempt.provider_reference)
                        .bind(attempt.total_amount)
                        .bind(attempt.provider_fee)
                        .bind(attempt.amount)
                        .bind(attempt.is_test)
                        .bind(&now)
                        .fetch_one(&mut *tx)
                        .await?;
                        Self::record_reconciliation(
                            &mut tx,
                            attempt.organization_id,
                            Some(attempt.invoice_id),
                            Some(attempt.id),
                            Some(pay_id),
                            provider_name,
                            &attempt.provider_reference,
                            dtype,
                            remaining,
                            attempt.amount,
                            "Pembayaran masuk setelah transaksi kedaluwarsa, tetapi sisa tagihan masih mencukupi dan otomatis dicatat.",
                        )
                        .await?;
                        audit::notify_staff(
                            &mut *tx,
                            attempt.organization_id,
                            "payment.reconciliation",
                            "Pembayaran masuk setelah kedaluwarsa",
                            &format!("{tenant_name} ({inv_number}) membayar {} setelah expiry — tercatat ke {receipt_number}", time::rupiah(attempt.amount)),
                            "/pembayaran?tab=reconciliation",
                        )
                        .await?;
                        tx.commit().await?;
                        return Ok(WebhookOutcome {
                            ok: true,
                            duplicate: false,
                            status: "succeeded".into(),
                            payment_id: Some(pay_id),
                            receipt_number: Some(receipt_number),
                            reconciliation: Some(dtype.into()),
                        });
                    } else {
                        Self::record_reconciliation(
                            &mut tx,
                            attempt.organization_id,
                            Some(attempt.invoice_id),
                            Some(attempt.id),
                            None,
                            provider_name,
                            &attempt.provider_reference,
                            "overpayment_conflict",
                            remaining.max(0),
                            attempt.amount,
                            "Pembayaran masuk setelah kedaluwarsa dan melebihi sisa tagihan. Perlu refund atau penyesuaian manual.",
                        )
                        .await?;
                        audit::notify_staff(
                            &mut *tx,
                            attempt.organization_id,
                            "payment.reconciliation",
                            "Konflik lebih bayar terdeteksi",
                            &format!("Transaksi {} ({}) masuk setelah tagihan berubah/lunas", attempt.provider_reference, time::rupiah(attempt.amount)),
                            "/pembayaran?tab=reconciliation",
                        )
                        .await?;
                        tx.commit().await?;
                        return Ok(WebhookOutcome {
                            ok: true,
                            duplicate: false,
                            status: "reconciliation_required".into(),
                            payment_id: None,
                            receipt_number: None,
                            reconciliation: Some("overpayment_conflict".into()),
                        });
                    }
                }

                if attempt.amount > remaining {
                    sqlx::query(
                        "UPDATE payment_attempts SET status = 'succeeded', paid_at = $1, \
                         provider_transaction_id = COALESCE($2, provider_transaction_id), updated_at = $3 WHERE id = $4",
                    )
                    .bind(&paid_at_ts)
                    .bind(ev.provider_transaction_id.as_deref())
                    .bind(&now)
                    .bind(attempt.id)
                    .execute(&mut *tx)
                    .await?;
                    Self::record_reconciliation(
                        &mut tx,
                        attempt.organization_id,
                        Some(attempt.invoice_id),
                        Some(attempt.id),
                        None,
                        provider_name,
                        &attempt.provider_reference,
                        "overpayment_conflict",
                        remaining.max(0),
                        attempt.amount,
                        "Pembayaran berhasil di provider tetapi melebihi sisa tagihan saat ini.",
                    )
                    .await?;
                    tx.commit().await?;
                    return Ok(WebhookOutcome {
                        ok: true,
                        duplicate: false,
                        status: "reconciliation_required".into(),
                        payment_id: None,
                        receipt_number: None,
                        reconciliation: Some("overpayment_conflict".into()),
                    });
                }

                // Normal atomic settlement -> insert into payments ledger!
                let p = time::parse_date(&paid_date)
                    .map(Period::of)
                    .unwrap_or_else(Period::current);
                let seq = Self::next_receipt_number(&mut tx, attempt.organization_id, p).await?;
                let receipt_number = format!("KWT-{}-{seq:04}", p.compact());
                let ledger_method = if attempt.payment_method == "qris" {
                    "qris"
                } else {
                    "transfer"
                };

                let pay_id: i64 = sqlx::query_scalar(
                    "INSERT INTO payments (organization_id, invoice_id, receipt_number, amount, paid_at, method, \
                     reference, notes, payment_attempt_id, provider, provider_reference, gross_amount, \
                     provider_fee, net_amount, is_test, created_at) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16) RETURNING id",
                )
                .bind(attempt.organization_id)
                .bind(attempt.invoice_id)
                .bind(&receipt_number)
                .bind(attempt.amount)
                .bind(&paid_date)
                .bind(ledger_method)
                .bind(&attempt.provider_reference)
                .bind(if attempt.is_test == 1 {
                    "Verifikasi otomatis webhook (mode sandbox)"
                } else {
                    "Terverifikasi otomatis oleh payment gateway"
                })
                .bind(attempt.id)
                .bind(provider_name)
                .bind(&attempt.provider_reference)
                .bind(attempt.total_amount)
                .bind(attempt.provider_fee)
                .bind(attempt.amount)
                .bind(attempt.is_test)
                .bind(&now)
                .fetch_one(&mut *tx)
                .await?;

                sqlx::query(
                    "UPDATE payment_attempts SET status = 'succeeded', paid_at = $1, \
                     provider_transaction_id = COALESCE($2, provider_transaction_id), updated_at = $3 WHERE id = $4",
                )
                .bind(&paid_at_ts)
                .bind(ev.provider_transaction_id.as_deref())
                .bind(&now)
                .bind(attempt.id)
                .execute(&mut *tx)
                .await?;

                let period_lbl = Period::parse(&period_s).map(|x| x.label()).unwrap_or(period_s);
                let label_method = if attempt.payment_method == "qris" {
                    "QRIS Dinamis"
                } else {
                    "Virtual Account"
                };
                sqlx::query(
                    "INSERT INTO activity_logs (organization_id, user_name, action, entity, entity_id, detail, created_at) \
                     VALUES ($1, $2, 'payment.webhook_settled', 'invoice', $3, $4, $5)",
                )
                .bind(attempt.organization_id)
                .bind(provider_name)
                .bind(attempt.invoice_id)
                .bind(format!(
                    "Pembayaran otomatis {label_method} {} ({receipt_number}) terverifikasi untuk {tenant_name} ({inv_number})",
                    time::rupiah(attempt.amount)
                ))
                .bind(&now)
                .execute(&mut *tx)
                .await?;

                audit::notify_tenant(
                    &mut *tx,
                    attempt.organization_id,
                    attempt.tenant_id,
                    "payment.succeeded",
                    &format!("Pembayaran {period_lbl} berhasil"),
                    &format!("{} diterima via {label_method} ({receipt_number})", time::rupiah(attempt.amount)),
                    &format!("/portal/tagihan/{}", attempt.invoice_id),
                )
                .await?;
                audit::notify_staff(
                    &mut *tx,
                    attempt.organization_id,
                    "payment.succeeded",
                    "Pembayaran online diterima",
                    &format!("{tenant_name} membayar {} via {label_method} ({receipt_number})", time::rupiah(attempt.amount)),
                    &format!("/pembayaran/{pay_id}"),
                )
                .await?;

                tx.commit().await?;
                Ok(WebhookOutcome {
                    ok: true,
                    duplicate: false,
                    status: "succeeded".into(),
                    payment_id: Some(pay_id),
                    receipt_number: Some(receipt_number),
                    reconciliation: None,
                })
            }
            other => {
                // Never downgrade a succeeded attempt.
                if attempt.status == "succeeded" {
                    tx.commit().await?;
                    return Ok(WebhookOutcome {
                        ok: true,
                        duplicate: false,
                        status: "ignored_already_succeeded".into(),
                        payment_id: None,
                        receipt_number: None,
                        reconciliation: None,
                    });
                }
                sqlx::query(
                    "UPDATE payment_attempts SET status = $1, \
                     provider_transaction_id = COALESCE($2, provider_transaction_id), \
                     updated_at = $3 WHERE id = $4",
                )
                .bind(other.as_str())
                .bind(ev.provider_transaction_id.as_deref())
                .bind(&now)
                .bind(attempt.id)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
                Ok(WebhookOutcome {
                    ok: true,
                    duplicate: false,
                    status: other.as_str().into(),
                    payment_id: None,
                    receipt_number: None,
                    reconciliation: None,
                })
            }
        }
    }

    /// Explicit owner-only refund workflow. Preserves original payment record and
    /// creates a separate entry in `payment_refunds`.
    pub async fn refund_attempt(
        &self,
        owner: &CurrentUser,
        attempt_id: i64,
        amount: Option<i64>,
        reason: &str,
    ) -> AppResult<Value> {
        owner.owner()?;
        if reason.trim().is_empty() {
            return Err(AppError::field("reason", "Tuliskan alasan refund"));
        }
        let attempt = self.load_attempt_authorized(owner, attempt_id).await?;
        if attempt.status != "succeeded" {
            return Err(AppError::conflict(
                "Hanya transaksi yang sudah berhasil yang bisa di-refund",
            ));
        }
        let pay: Option<(i64, i64)> = sqlx::query_as(
            "SELECT id, amount FROM payments WHERE payment_attempt_id = $1 AND voided_at IS NULL",
        )
        .bind(attempt.id)
        .fetch_optional(&self.db)
        .await?;
        let (payment_id, paid_amount) = pay
            .ok_or_else(|| AppError::conflict("Pembayaran buku besar tidak ditemukan"))?;

        let already_refunded: i64 = sqlx::query_scalar(
            "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payment_refunds \
             WHERE payment_id = $1 AND status IN ('pending', 'succeeded')",
        )
        .bind(payment_id)
        .fetch_one(&self.db)
        .await?;

        let ref_amount = amount.unwrap_or(paid_amount - already_refunded);
        if ref_amount <= 0 || ref_amount > paid_amount - already_refunded {
            return Err(AppError::field(
                "amount",
                &format!(
                    "Nominal refund maksimal {}",
                    time::rupiah(paid_amount - already_refunded)
                ),
            ));
        }

        let refund_key = format!("REF-{}-{}", attempt.id, Self::random_hex(4).to_uppercase());
        let resp = self
            .provider
            .refund_payment(RefundRequest {
                provider_reference: attempt.provider_reference.clone(),
                refund_key: refund_key.clone(),
                amount: ref_amount,
                reason: reason.trim().to_string(),
            })
            .await
            .map_err(|e| AppError::bad(e.to_string()))?;

        let now = time::now_str();
        let mut tx = self.db.begin().await?;
        let rid: i64 = sqlx::query_scalar(
            "INSERT INTO payment_refunds (organization_id, payment_id, payment_attempt_id, provider, \
             provider_refund_ref, amount, reason, status, requested_by, created_at, completed_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) RETURNING id",
        )
        .bind(owner.org_id)
        .bind(payment_id)
        .bind(attempt.id)
        .bind(&attempt.provider)
        .bind(resp.provider_refund_ref.as_deref())
        .bind(ref_amount)
        .bind(reason.trim())
        .bind(&resp.status)
        .bind(owner.id)
        .bind(&now)
        .bind((resp.status == "succeeded").then_some(now.as_str()))
        .fetch_one(&mut *tx)
        .await?;

        if already_refunded + ref_amount >= paid_amount && resp.status == "succeeded" {
            sqlx::query(
                "UPDATE payment_attempts SET status = 'refunded', updated_at = $1 WHERE id = $2",
            )
            .bind(&now)
            .bind(attempt.id)
            .execute(&mut *tx)
            .await?;
        }
        audit::log(
            &mut *tx,
            owner,
            "payment.refund",
            "payment",
            payment_id,
            format!(
                "Memproses refund {} untuk {} ({}): {}",
                time::rupiah(ref_amount),
                attempt.provider_reference,
                resp.status,
                reason.trim()
            ),
        )
        .await?;
        tx.commit().await?;

        Ok(json!({
            "id": rid,
            "refund_ref": resp.provider_refund_ref,
            "status": resp.status,
            "amount": ref_amount,
        }))
    }
}
