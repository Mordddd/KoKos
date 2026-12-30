use super::{
    errors::PaymentError,
    gateways::{midtrans::MidtransGateway, sandbox_sim::SandboxSimGateway},
    provider::PaymentProvider,
    types::{
        effective_attempt_status, AttemptStatus, BankOption, CreatePaymentRequest,
        PaymentMethodKind, RefundRequest, RefundWorkflowStatus, VerifiedWebhook,
    },
};
use crate::{
    audit,
    auth::CurrentUser,
    billing,
    config::PaymentConfig,
    db::{self, Db},
    error::{is_unique_violation, AppError, AppResult},
    time::{self, Period},
};
use axum::http::HeaderMap;
use rand::RngCore;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{Any, Transaction};
use std::sync::Arc;

const MAX_WEBHOOK_ATTEMPTS: i64 = 8;
const STALE_PROCESSING_SECS: i64 = 120;

struct ReconciliationRecord<'a> {
    org_id: i64,
    invoice_id: Option<i64>,
    attempt_id: Option<i64>,
    payment_id: Option<i64>,
    provider: &'a str,
    provider_ref: &'a str,
    discrepancy_type: &'a str,
    expected: i64,
    actual: i64,
    notes: &'a str,
}

#[derive(Clone)]
pub struct PaymentService {
    db: Db,
    pub cfg: PaymentConfig,
    pub provider: Arc<dyn PaymentProvider>,
    pub is_sqlite: bool,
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
    pub creation_state: String,
    pub environment: String,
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

impl AttemptRow {
    pub fn effective_status(&self) -> String {
        effective_attempt_status(&self.status, &self.creation_state)
    }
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
    pub fn from_config(db: Db, cfg: PaymentConfig, is_sqlite: bool) -> Result<Self, String> {
        cfg.validate()?;
        let provider: Arc<dyn PaymentProvider> = match cfg.provider.as_str() {
            "midtrans" => Arc::new(MidtransGateway::new(
                cfg.environment,
                cfg.server_key.clone().unwrap_or_default(),
                cfg.signature_secret_key.clone().unwrap_or_default(),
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
            is_sqlite,
        })
    }

    /// Constructs a service with an injected provider (for deterministic timeout/recovery tests).
    pub fn with_provider(
        db: Db,
        cfg: PaymentConfig,
        provider: Arc<dyn PaymentProvider>,
        is_sqlite: bool,
    ) -> Self {
        Self {
            db,
            cfg,
            provider,
            is_sqlite,
        }
    }

    pub fn is_production(&self) -> bool {
        self.cfg.environment.is_production()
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

    fn retry_backoff_ts(attempt_count: i64) -> String {
        let base_secs = 15i64.saturating_mul(1i64 << (attempt_count.clamp(1, 6) - 1));
        let capped = base_secs.min(1800);
        let jitter = (rand::random::<u32>() % 11) as i64;
        (time::now() + chrono::Duration::seconds(capped + jitter))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    }

    fn stale_before_ts() -> String {
        (time::now() - chrono::Duration::seconds(STALE_PROCESSING_SECS))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    }

    /// Marks any past-due pending attempts for an invoice as `expired`, releasing
    /// their reserved balances. Intentionally skips `creation_unknown` so uncertain
    /// provider calls are recovered or reconciled instead of prematurely released.
    async fn expire_stale_for_invoice(
        &self,
        tx: &mut Transaction<'_, Any>,
        invoice_id: i64,
    ) -> AppResult<()> {
        let pending: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, expires_at FROM payment_attempts \
             WHERE invoice_id = $1 AND status IN ('created', 'pending') \
               AND creation_state NOT IN ('pending_provider', 'creation_unknown')",
        )
        .bind(invoice_id)
        .fetch_all(&mut **tx)
        .await?;
        let now = time::now_str();
        for (aid, exp) in pending {
            if Self::parse_rfc3339_expired(&exp) {
                sqlx::query(
                    "UPDATE payment_attempts SET status = 'expired', updated_at = $1 \
                     WHERE id = $2 AND status IN ('created', 'pending') \
                       AND creation_state NOT IN ('pending_provider', 'creation_unknown')",
                )
                .bind(&now)
                .bind(aid)
                .execute(&mut **tx)
                .await?;
            }
        }
        Ok(())
    }

    async fn check_single_merchant(&self, org_id: i64) -> AppResult<()> {
        if self.is_production() && self.cfg.single_merchant_mode {
            let first_org: Option<i64> =
                sqlx::query_scalar("SELECT id FROM organizations ORDER BY id ASC LIMIT 1")
                    .fetch_optional(&self.db)
                    .await?;
            if let Some(primary) = first_org {
                if org_id != primary {
                    return Err(AppError::conflict(
                        "Deployment ini berjalan dalam mode single-merchant. Organisasi tambahan memerlukan kredensial merchant terpisah.",
                    ));
                }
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

    /// Queries the provider to recover an attempt stuck in `creation_unknown` or `pending_provider`.
    async fn recover_uncertain_attempt(&self, attempt: &AttemptRow) -> AppResult<AttemptRow> {
        match self
            .provider
            .get_payment_status(&attempt.provider_reference)
            .await
        {
            Ok(st) => {
                let now = time::now_str();
                if st.status == AttemptStatus::Succeeded {
                    // Only auto-settle on recovery when provider explicitly returns an amount
                    // matching the attempt's total_amount (never fabricate missing amounts).
                    let Some(provider_amount) = st.amount else {
                        return Ok(attempt.clone());
                    };
                    let ev = VerifiedWebhook {
                        provider_event_id: format!(
                            "recover:{}:{}:{}",
                            attempt.provider_reference,
                            st.status.as_str(),
                            attempt.id
                        ),
                        provider_reference: attempt.provider_reference.clone(),
                        provider_transaction_id: st.provider_transaction_id,
                        event_type: "recovery_sync".into(),
                        status: st.status,
                        amount: provider_amount,
                        currency: "IDR".into(),
                        paid_at: st.paid_at,
                    };
                    let _ = self.apply_verified_event(self.provider.name(), &ev).await?;
                } else {
                    // Guard against downgrading an attempt that a concurrent webhook already settled!
                    sqlx::query(
                        "UPDATE payment_attempts SET status = $1, creation_state = 'confirmed', \
                         provider_transaction_id = COALESCE($2, provider_transaction_id), \
                         failure_reason = NULL, updated_at = $3 \
                         WHERE id = $4 AND status = 'created' \
                           AND creation_state IN ('creation_unknown', 'pending_provider')",
                    )
                    .bind(st.status.as_str())
                    .bind(st.provider_transaction_id.as_deref())
                    .bind(&now)
                    .bind(attempt.id)
                    .execute(&self.db)
                    .await?;
                }
                self.load_attempt(attempt.id).await
            }
            Err(PaymentError::NotFound) => {
                // Provider definitely did not create this transaction; mark failed so reservation clears.
                let now = time::now_str();
                sqlx::query(
                    "UPDATE payment_attempts SET status = 'failed', creation_state = 'provider_failed', \
                     failure_reason = 'Transaksi tidak ditemukan di provider saat pemulihan', updated_at = $1 \
                     WHERE id = $2 AND status = 'created' AND creation_state IN ('creation_unknown', 'pending_provider')",
                )
                .bind(&now)
                .bind(attempt.id)
                .execute(&self.db)
                .await?;
                self.load_attempt(attempt.id).await
            }
            Err(_) => Ok(attempt.clone()),
        }
    }

    /// Creates a new online payment attempt safely with stable idempotency, DB-level
    /// concurrency locking, reservation checks, and uncertain-request recovery.
    pub async fn create_attempt(
        &self,
        user: &CurrentUser,
        invoice_id: i64,
        method: PaymentMethodKind,
        bank_code: Option<String>,
        requested_amount: Option<i64>,
        client_idem_key: Option<String>,
    ) -> AppResult<AttemptRow> {
        self.check_single_merchant(user.org_id).await?;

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
            if existing.status == "created"
                && matches!(
                    existing.creation_state.as_str(),
                    "creation_unknown" | "pending_provider"
                )
            {
                return self.recover_uncertain_attempt(&existing).await;
            }
            return Ok(existing);
        }

        // Database-level write-coordinated transaction (Postgres FOR UPDATE / SQLite BEGIN IMMEDIATE).
        let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
        if !db::lock_invoice(&mut tx, self.is_sqlite, invoice_id).await? {
            return Err(AppError::NotFound);
        }
        self.expire_stale_for_invoice(&mut tx, invoice_id).await?;

        let eff_total_sql = billing::effective_total_sql("i", self.is_production());
        let paid_sql = billing::paid_sum_sql("i", self.is_production());
        type InvoiceLockRow = (i64, i64, String, i64, String, String, String, i64, i64);
        let inv: Option<InvoiceLockRow> = sqlx::query_as(&format!(
            "SELECT i.id, i.organization_id, i.number, i.tenant_id, i.tenant_name, \
                 i.period, i.status, {eff_total_sql}, {paid_sql} \
                 FROM invoices i WHERE i.id = $1 AND i.organization_id = $2"
        ))
        .bind(invoice_id)
        .bind(user.org_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (
            _,
            org_id,
            inv_number,
            tenant_id,
            tenant_name,
            period_s,
            inv_status,
            eff_total,
            already_paid,
        ) = inv.ok_or(AppError::NotFound)?;

        if !user.is_staff() && tenant_id != user.tenant()? {
            return Err(AppError::NotFound);
        }
        if inv_status != "issued" {
            return Err(AppError::conflict(
                "Tagihan ini tidak dalam status aktif untuk dibayar",
            ));
        }

        let remaining = eff_total - already_paid;
        if remaining <= 0 {
            return Err(AppError::conflict("Tagihan ini sudah lunas"));
        }

        let env_filter = if self.is_production() {
            " AND is_test = 0"
        } else {
            ""
        };
        let reserved: i64 = sqlx::query_scalar(&format!(
            "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payment_attempts \
             WHERE invoice_id = $1 AND status IN ('created', 'pending'){env_filter}"
        ))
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
                &format!(
                    "Nominal melebihi sisa tagihan ({})",
                    time::rupiah(remaining)
                ),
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

        let org_name: String = sqlx::query_scalar("SELECT name FROM organizations WHERE id = $1")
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
        let env_str = self.cfg.environment.as_str();

        // Persist intent as `pending_provider` BEFORE calling the external gateway API.
        let attempt_id: i64 = sqlx::query_scalar(
            "INSERT INTO payment_attempts (organization_id, invoice_id, tenant_id, provider, payment_method, \
             bank_code, amount, provider_fee, total_amount, currency, status, creation_state, environment, \
             provider_reference, idempotency_key, merchant_name, is_test, expires_at, created_by, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'IDR', 'created', 'pending_provider', $10, $11, $12, $13, $14, $15, $16, $17, $17) \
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
        .bind(env_str)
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

        // Commit reservation before network I/O so we never hold a DB write lock across HTTP.
        tx.commit().await?;

        let period_lbl = Period::parse(&period_s)
            .map(|p| p.label())
            .unwrap_or(period_s);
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
                    "UPDATE payment_attempts SET status = $1, creation_state = 'confirmed', \
                     provider_transaction_id = $2, qr_payload = $3, qr_image_url = $4, \
                     virtual_account_number = $5, biller_code = $6, payment_instructions = $7, \
                     expires_at = $8, updated_at = $9 WHERE id = $10",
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
            Err(PaymentError::TimeoutOrNetwork(msg)) => {
                // DO NOT classify network timeouts as failed — keep reservation and mark `creation_unknown`!
                tracing::warn!(provider_ref = %provider_ref, error = %msg, "payment creation uncertain (timeout/network)");
                sqlx::query(
                    "UPDATE payment_attempts SET status = 'created', creation_state = 'creation_unknown', \
                     failure_reason = $1, updated_at = $2 WHERE id = $3",
                )
                .bind(&msg)
                .bind(&now2)
                .bind(attempt_id)
                .execute(&self.db)
                .await?;
                // Return the attempt in `creation_unknown` state so client can poll/recover instead of creating a duplicate!
                return self.load_attempt(attempt_id).await;
            }
            Err(e) => {
                let raw_err = e.to_string();
                tracing::warn!(attempt_id, error = %raw_err, "payment provider failed to create transaction");
                sqlx::query(
                    "UPDATE payment_attempts SET status = 'failed', creation_state = 'provider_failed', \
                     failure_reason = $1, updated_at = $2 WHERE id = $3",
                )
                .bind(&raw_err)
                .bind(&now2)
                .bind(attempt_id)
                .execute(&self.db)
                .await?;
                let client_msg = match e {
                    PaymentError::InvalidRequest(_)
                    | PaymentError::InvalidAmount(_)
                    | PaymentError::UnsupportedMethod(_) => raw_err,
                    _ => "Gagal membuat transaksi di penyedia pembayaran. Silakan coba lagi beberapa saat lagi.".into(),
                };
                return Err(AppError::bad(client_msg));
            }
        }

        self.load_attempt(attempt_id).await
    }

    pub async fn cancel_attempt(&self, user: &CurrentUser, id: i64) -> AppResult<AttemptRow> {
        let initial = self.load_attempt_authorized(user, id).await?;
        let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
        db::lock_invoice(&mut tx, self.is_sqlite, initial.invoice_id).await?;
        let current: AttemptRow = sqlx::query_as("SELECT * FROM payment_attempts WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        if current.status == "succeeded" || current.status == "refunded" {
            return Err(AppError::conflict(
                "Transaksi yang sudah berhasil tidak bisa dibatalkan",
            ));
        }
        if current.status == "cancelled" || current.status == "expired" {
            return Ok(current);
        }
        let is_uncertain = current.status == "created"
            && matches!(
                current.creation_state.as_str(),
                "creation_unknown" | "pending_provider"
            );
        tx.commit().await?;

        // Before cancelling an uncertain attempt, check provider status so we never
        // release a reservation for a transaction the provider actually accepted!
        if is_uncertain {
            let recovered = self.recover_uncertain_attempt(&current).await?;
            if recovered.status == "succeeded" {
                return Err(AppError::conflict(
                    "Transaksi ini ternyata sudah berhasil dibayar di provider",
                ));
            }
            if recovered.effective_status() == "creation_unknown" && !user.is_staff() {
                return Err(AppError::conflict(
                    "Status transaksi belum dapat dipastikan oleh provider. Tunggu beberapa saat lalu cek ulang.",
                ));
            }
        }

        // Ask provider to expire (best effort outside write lock).
        let _ = self
            .provider
            .expire_payment(&current.provider_reference)
            .await;

        let mut tx2 = db::begin_write_tx(&self.db, self.is_sqlite).await?;
        db::lock_invoice(&mut tx2, self.is_sqlite, initial.invoice_id).await?;
        let now = time::now_str();
        let affected = sqlx::query(
            "UPDATE payment_attempts SET status = 'cancelled', creation_state = 'confirmed', \
             cancelled_at = $1, updated_at = $1 WHERE id = $2 AND status IN ('created', 'pending')",
        )
        .bind(&now)
        .bind(id)
        .execute(&mut *tx2)
        .await?
        .rows_affected();
        if affected > 0 {
            audit::log(
                &mut *tx2,
                user,
                "payment_attempt.cancel",
                "invoice",
                current.invoice_id,
                format!(
                    "Membatalkan transaksi online {}",
                    current.provider_reference
                ),
            )
            .await?;
        }
        tx2.commit().await?;

        self.load_attempt(id).await
    }

    pub async fn sync_attempt(&self, id: i64, query_provider: bool) -> AppResult<AttemptRow> {
        let initial = self.load_attempt(id).await?;
        if initial.status == "succeeded" || initial.status == "refunded" {
            return Ok(initial);
        }

        // Recover uncertain creation attempts when provider query is requested.
        if query_provider
            && initial.status == "created"
            && matches!(
                initial.creation_state.as_str(),
                "creation_unknown" | "pending_provider"
            )
        {
            return self.recover_uncertain_attempt(&initial).await;
        }

        if matches!(initial.status.as_str(), "created" | "pending")
            && initial.creation_state == "confirmed"
            && Self::parse_rfc3339_expired(&initial.expires_at)
        {
            let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
            db::lock_invoice(&mut tx, self.is_sqlite, initial.invoice_id).await?;
            sqlx::query(
                "UPDATE payment_attempts SET status = 'expired', updated_at = $1 \
                 WHERE id = $2 AND status IN ('created', 'pending') AND creation_state = 'confirmed'",
            )
            .bind(time::now_str())
            .bind(id)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
        }

        let current = self.load_attempt(id).await?;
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
                    let _ = self
                        .apply_verified_event(self.provider.name(), &event)
                        .await;
                } else if matches!(
                    st.status,
                    AttemptStatus::Expired | AttemptStatus::Cancelled | AttemptStatus::Failed
                ) && matches!(current.status.as_str(), "created" | "pending")
                {
                    let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
                    db::lock_invoice(&mut tx, self.is_sqlite, current.invoice_id).await?;
                    sqlx::query(
                        "UPDATE payment_attempts SET status = $1, creation_state = 'confirmed', updated_at = $2 \
                         WHERE id = $3 AND status IN ('created', 'pending')",
                    )
                    .bind(st.status.as_str())
                    .bind(time::now_str())
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                    tx.commit().await?;
                }
            }
        }

        self.load_attempt(id).await
    }

    /// Durable, retryable webhook ingestion with cryptographic signature verification,
    /// atomic event claiming, exponential backoff retry, and dead-letter handling.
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
                // Record unverified webhook for security monitoring (truncated, never logs secrets).
                let ev_id = format!("invalid-{}", Self::random_hex(8));
                let truncated: String = payload_str.chars().take(4096).collect();
                let now = time::now_str();
                let _ = sqlx::query(
                    "INSERT INTO payment_webhook_events (provider, provider_event_id, event_type, \
                     signature_verified, processing_status, attempt_count, last_error, dead_lettered_at, \
                     received_at, payload, error_message) \
                     VALUES ($1, $2, 'unverified', 0, 'failed_permanent', 1, $3, $4, $4, $5, $3)",
                )
                .bind(provider_name)
                .bind(&ev_id)
                .bind(e.to_string())
                .bind(&now)
                .bind(&truncated)
                .execute(&self.db)
                .await;
                tracing::warn!(provider = %provider_name, error = %e, "webhook signature verification failed");
                return match e {
                    PaymentError::InvalidSignature => Err(AppError::Unauthorized),
                    _ => Err(AppError::bad(e.to_string())),
                };
            }
        };

        let event_row_id = self
            .persist_or_find_webhook_event(&verified, &payload_str)
            .await?;

        self.process_webhook_event_row(event_row_id, Some(&verified))
            .await
    }

    async fn persist_or_find_webhook_event(
        &self,
        verified: &VerifiedWebhook,
        payload_str: &str,
    ) -> AppResult<i64> {
        let now = time::now_str();
        let insert_res = sqlx::query_scalar::<_, i64>(
            "INSERT INTO payment_webhook_events (provider, provider_event_id, provider_reference, \
             event_type, signature_verified, processing_status, attempt_count, received_at, payload) \
             VALUES ($1, $2, $3, $4, 1, 'received', 0, $5, $6) RETURNING id",
        )
        .bind(self.provider.name())
        .bind(&verified.provider_event_id)
        .bind(&verified.provider_reference)
        .bind(&verified.event_type)
        .bind(&now)
        .bind(payload_str)
        .fetch_one(&self.db)
        .await;

        match insert_res {
            Ok(id) => Ok(id),
            Err(e) if is_unique_violation(&e) => {
                let id: i64 = sqlx::query_scalar(
                    "SELECT id FROM payment_webhook_events WHERE provider = $1 AND provider_event_id = $2",
                )
                .bind(self.provider.name())
                .bind(&verified.provider_event_id)
                .fetch_one(&self.db)
                .await?;
                Ok(id)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Atomically claims a persisted webhook event and executes it once.
    /// Transient failures transition to `retryable` with exponential backoff + jitter.
    pub async fn process_webhook_event_row(
        &self,
        event_row_id: i64,
        parsed_hint: Option<&VerifiedWebhook>,
    ) -> AppResult<WebhookOutcome> {
        let row: Option<(String, String, i64, String, i64)> = sqlx::query_as(
            "SELECT provider, processing_status, attempt_count, payload, signature_verified \
             FROM payment_webhook_events WHERE id = $1",
        )
        .bind(event_row_id)
        .fetch_optional(&self.db)
        .await?;
        let Some((provider, status, _attempts, payload_str, sig_ok)) = row else {
            return Err(AppError::NotFound);
        };
        if sig_ok != 1 {
            return Err(AppError::bad("Webhook belum terverifikasi signature"));
        }
        if matches!(status.as_str(), "processed" | "ignored") {
            return Ok(WebhookOutcome {
                ok: true,
                duplicate: true,
                status: "duplicate".into(),
                payment_id: None,
                receipt_number: None,
                reconciliation: None,
            });
        }
        if status == "failed_permanent" {
            return Err(AppError::conflict(
                "Event webhook berstatus gagal permanen (dead-letter)",
            ));
        }

        // Atomic claim so multiple workers cannot process the same event concurrently.
        let now = time::now_str();
        let stale_before = Self::stale_before_ts();
        let claimed = sqlx::query(
            "UPDATE payment_webhook_events \
             SET processing_status = 'processing', processing_started_at = $1, \
                 attempt_count = attempt_count + 1 \
             WHERE id = $2 AND ( \
                 processing_status IN ('received', 'retryable') \
                 OR (processing_status = 'processing' AND (processing_started_at IS NULL OR processing_started_at < $3)) \
             )",
        )
        .bind(&now)
        .bind(event_row_id)
        .bind(&stale_before)
        .execute(&self.db)
        .await?
        .rows_affected();

        if claimed == 0 {
            return Ok(WebhookOutcome {
                ok: true,
                duplicate: true,
                status: "processing".into(),
                payment_id: None,
                receipt_number: None,
                reconciliation: None,
            });
        }

        let current_attempts: i64 =
            sqlx::query_scalar("SELECT attempt_count FROM payment_webhook_events WHERE id = $1")
                .bind(event_row_id)
                .fetch_one(&self.db)
                .await?;

        let owned_event;
        let verified = match parsed_hint {
            Some(v) => v,
            None => {
                // Re-parse persisted payload on background retry.
                match self.reparse_stored_webhook(&provider, &payload_str) {
                    Ok(v) => {
                        owned_event = v;
                        &owned_event
                    }
                    Err(e) => {
                        self.mark_webhook_permanent_failure(event_row_id, &e.to_string())
                            .await;
                        return Err(AppError::bad(e.to_string()));
                    }
                }
            }
        };

        let outcome = self.apply_verified_event(&provider, verified).await;
        let done_at = time::now_str();
        match outcome {
            Ok(out) => {
                sqlx::query(
                    "UPDATE payment_webhook_events \
                     SET processing_status = 'processed', processed_at = $1, \
                         next_retry_at = NULL, last_error = NULL, error_message = NULL \
                     WHERE id = $2",
                )
                .bind(&done_at)
                .bind(event_row_id)
                .execute(&self.db)
                .await?;
                Ok(out)
            }
            Err(err) => {
                let err_msg = err.to_string();
                let is_permanent = matches!(err, AppError::BadRequest(_) | AppError::Validation(_))
                    || current_attempts >= MAX_WEBHOOK_ATTEMPTS;
                if is_permanent {
                    self.mark_webhook_permanent_failure(event_row_id, &err_msg)
                        .await;
                } else {
                    let next_at = Self::retry_backoff_ts(current_attempts);
                    let _ = sqlx::query(
                        "UPDATE payment_webhook_events \
                         SET processing_status = 'retryable', last_error = $1, error_message = $1, \
                             next_retry_at = $2, processing_started_at = NULL \
                         WHERE id = $3",
                    )
                    .bind(&err_msg)
                    .bind(&next_at)
                    .bind(event_row_id)
                    .execute(&self.db)
                    .await;
                    tracing::warn!(
                        event_id = event_row_id,
                        attempt = current_attempts,
                        next_retry_at = %next_at,
                        error = %err_msg,
                        "webhook marked retryable"
                    );
                }
                Err(err)
            }
        }
    }

    async fn mark_webhook_permanent_failure(&self, event_row_id: i64, err_msg: &str) {
        let now = time::now_str();
        let _ = sqlx::query(
            "UPDATE payment_webhook_events \
             SET processing_status = 'failed_permanent', last_error = $1, error_message = $1, \
                 dead_lettered_at = $2, next_retry_at = NULL, processing_started_at = NULL \
             WHERE id = $3",
        )
        .bind(err_msg)
        .bind(&now)
        .bind(event_row_id)
        .execute(&self.db)
        .await;
        tracing::error!(event_id = event_row_id, error = %err_msg, "webhook dead-lettered (failed_permanent)");
    }

    fn reparse_stored_webhook(
        &self,
        _provider: &str,
        payload_str: &str,
    ) -> Result<VerifiedWebhook, PaymentError> {
        let data: Value = serde_json::from_str(payload_str)
            .map_err(|e| PaymentError::InvalidWebhook(e.to_string()))?;
        if self.provider.name() == "midtrans" {
            let order_id = data["order_id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| PaymentError::InvalidWebhook("order_id kosong".into()))?;
            let status_code = data["status_code"]
                .as_str()
                .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
                .ok_or_else(|| PaymentError::InvalidWebhook("status_code tidak valid".into()))?;
            let gross_amount = data["gross_amount"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| PaymentError::InvalidWebhook("gross_amount kosong".into()))?;
            let tx_status = data["transaction_status"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| PaymentError::InvalidWebhook("transaction_status kosong".into()))?;
            let currency = data["currency"]
                .as_str()
                .unwrap_or("IDR")
                .trim()
                .to_uppercase();
            if currency != "IDR" {
                return Err(PaymentError::InvalidWebhook(format!(
                    "Mata uang '{currency}' tidak didukung"
                )));
            }
            let tx_id = data["transaction_id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(order_id);
            let mapped = MidtransGateway::map_status_strict(
                tx_status,
                data["fraud_status"].as_str(),
                data["payment_type"].as_str(),
            )?;
            if mapped == AttemptStatus::Succeeded && !status_code.starts_with('2') {
                return Err(PaymentError::InvalidWebhook(
                    "status_code tidak konsisten dengan settlement".into(),
                ));
            }
            Ok(VerifiedWebhook {
                provider_event_id: format!("{tx_id}:{tx_status}:{status_code}"),
                provider_reference: order_id.to_string(),
                provider_transaction_id: Some(tx_id.to_string()),
                event_type: tx_status.to_string(),
                status: mapped,
                amount: super::types::parse_rupiah_decimal(gross_amount)?,
                currency,
                paid_at: data["settlement_time"].as_str().map(String::from),
            })
        } else {
            let event_id = data["event_id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| PaymentError::InvalidWebhook("event_id kosong".into()))?;
            let reference = data["reference"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| PaymentError::InvalidWebhook("reference kosong".into()))?;
            let status_str = data["status"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| PaymentError::InvalidWebhook("status kosong".into()))?;
            let status = AttemptStatus::parse(status_str).ok_or_else(|| {
                PaymentError::InvalidWebhook(format!("status invalid: {status_str}"))
            })?;
            let amount = match &data["amount"] {
                Value::Number(n) => n
                    .as_i64()
                    .filter(|v| *v > 0)
                    .ok_or_else(|| PaymentError::InvalidAmount("nominal harus positif".into()))?,
                Value::String(s) => super::types::parse_rupiah_decimal(s)?,
                _ => return Err(PaymentError::InvalidWebhook("amount wajib diisi".into())),
            };
            Ok(VerifiedWebhook {
                provider_event_id: event_id.to_string(),
                provider_reference: reference.to_string(),
                provider_transaction_id: data["transaction_id"].as_str().map(String::from),
                event_type: status_str.to_string(),
                status,
                amount,
                currency: data["currency"].as_str().unwrap_or("IDR").to_uppercase(),
                paid_at: data["paid_at"].as_str().map(String::from),
            })
        }
    }

    /// Background sweep retrying due `retryable` webhooks and stale `processing` events.
    pub async fn retry_pending_webhooks(&self) -> usize {
        let now = time::now_str();
        let stale_before = Self::stale_before_ts();
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM payment_webhook_events \
             WHERE signature_verified = 1 AND ( \
                 (processing_status = 'retryable' AND (next_retry_at IS NULL OR next_retry_at <= $1)) \
                 OR (processing_status = 'processing' AND (processing_started_at IS NULL OR processing_started_at < $2)) \
             ) ORDER BY id ASC LIMIT 25",
        )
        .bind(&now)
        .bind(&stale_before)
        .fetch_all(&self.db)
        .await
        .unwrap_or_default();
        let count = ids.len();
        for id in ids {
            let _ = self.process_webhook_event_row(id, None).await;
        }
        count
    }

    /// Owner manual retry for a `retryable` or `failed_permanent` verified webhook event
    /// belonging strictly to the owner's organization.
    pub async fn manual_retry_webhook(
        &self,
        owner: &CurrentUser,
        event_id: i64,
    ) -> AppResult<WebhookOutcome> {
        owner.owner()?;
        let pref: Option<Option<String>> = sqlx::query_scalar(
            "SELECT provider_reference FROM payment_webhook_events WHERE id = $1",
        )
        .bind(event_id)
        .fetch_optional(&self.db)
        .await?;
        let Some(pref_opt) = pref else {
            return Err(AppError::NotFound);
        };
        let Some(ref pref) = pref_opt else {
            return Err(AppError::NotFound);
        };
        let owned: Option<i64> = sqlx::query_scalar(
            "SELECT organization_id FROM payment_attempts WHERE provider_reference = $1",
        )
        .bind(pref)
        .fetch_optional(&self.db)
        .await?;
        if owned != Some(owner.org_id) {
            return Err(AppError::NotFound);
        }
        let n = sqlx::query(
            "UPDATE payment_webhook_events \
             SET processing_status = 'retryable', next_retry_at = NULL, dead_lettered_at = NULL \
             WHERE id = $1 AND signature_verified = 1 AND processing_status IN ('retryable', 'failed_permanent', 'failed')",
        )
        .bind(event_id)
        .execute(&self.db)
        .await?
        .rows_affected();
        if n == 0 {
            return Err(AppError::conflict(
                "Event tidak bisa diulang (belum terverifikasi signature atau sudah diproses)",
            ));
        }
        audit::log(
            &self.db,
            owner,
            "webhook.manual_retry",
            "webhook",
            event_id,
            format!("Memicu ulang pemrosesan webhook #{event_id}"),
        )
        .await?;
        self.process_webhook_event_row(event_id, None).await
    }

    async fn record_reconciliation(
        tx: &mut Transaction<'_, Any>,
        rec: ReconciliationRecord<'_>,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO payment_reconciliations (organization_id, invoice_id, payment_attempt_id, payment_id, \
             provider, provider_reference, discrepancy_type, expected_amount, actual_amount, status, notes, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'open', $10, $11)",
        )
        .bind(rec.org_id)
        .bind(rec.invoice_id)
        .bind(rec.attempt_id)
        .bind(rec.payment_id)
        .bind(rec.provider)
        .bind(rec.provider_ref)
        .bind(rec.discrepancy_type)
        .bind(rec.expected)
        .bind(rec.actual)
        .bind(rec.notes)
        .bind(time::now_str())
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    async fn record_customer_credit(
        tx: &mut Transaction<'_, Any>,
        attempt: &AttemptRow,
        amount: i64,
        reason: &str,
    ) -> AppResult<()> {
        let now = time::now_str();
        sqlx::query(
            "INSERT INTO customer_credits (organization_id, tenant_id, invoice_id, payment_attempt_id, \
             amount, remaining_amount, reason, status, is_test, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $5, $6, 'open', $7, $8, $8)",
        )
        .bind(attempt.organization_id)
        .bind(attempt.tenant_id)
        .bind(attempt.invoice_id)
        .bind(attempt.id)
        .bind(amount)
        .bind(reason)
        .bind(attempt.is_test)
        .bind(&now)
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
            if let Some(org_id) =
                sqlx::query_scalar::<_, i64>("SELECT id FROM organizations ORDER BY id LIMIT 1")
                    .fetch_optional(&self.db)
                    .await?
            {
                let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
                Self::record_reconciliation(
                    &mut tx,
                    ReconciliationRecord {
                        org_id,
                        invoice_id: None,
                        attempt_id: None,
                        payment_id: None,
                        provider: provider_name,
                        provider_ref: &ev.provider_reference,
                        discrepancy_type: "orphan_webhook",
                        expected: 0,
                        actual: ev.amount,
                        notes: "Webhook diterima untuk referensi transaksi yang tidak ditemukan",
                    },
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

        // Strict environment isolation: sandbox webhooks must NEVER touch production invoices!
        if self.is_production() && attempt_initial.is_test == 1 {
            return Err(AppError::bad(
                "Webhook sandbox ditolak pada lingkungan production",
            ));
        }

        let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
        db::lock_invoice(&mut tx, self.is_sqlite, attempt_initial.invoice_id).await?;
        let attempt: AttemptRow = sqlx::query_as("SELECT * FROM payment_attempts WHERE id = $1")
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
                ReconciliationRecord {
                    org_id: attempt.organization_id,
                    invoice_id: Some(attempt.invoice_id),
                    attempt_id: Some(attempt.id),
                    payment_id: None,
                    provider: provider_name,
                    provider_ref: &attempt.provider_reference,
                    discrepancy_type: "amount_mismatch",
                    expected: attempt.total_amount,
                    actual: ev.amount,
                    notes: &note,
                },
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
                // Idempotent check inside DB write lock.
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

                let eff_total_sql = billing::effective_total_sql("i", self.is_production());
                let paid_sql = billing::paid_sum_sql("i", self.is_production());
                let (inv_number, tenant_name, eff_total, already_paid, period_s): (
                    String,
                    String,
                    i64,
                    i64,
                    String,
                ) = sqlx::query_as(&format!(
                    "SELECT i.number, i.tenant_name, {eff_total_sql}, {paid_sql}, i.period \
                     FROM invoices i WHERE i.id = $1"
                ))
                .bind(attempt.invoice_id)
                .fetch_one(&mut *tx)
                .await?;

                let remaining = eff_total - already_paid;
                let paid_at_ts = ev.paid_at.clone().unwrap_or_else(|| now.clone());
                let paid_date = paid_at_ts.get(0..10).unwrap_or("2026-12-30").to_string();
                let was_expired_or_cancelled =
                    matches!(attempt.status.as_str(), "expired" | "cancelled");

                // Overpayment conflict: never silently discard money or corrupt invoice balance!
                if attempt.amount > remaining {
                    sqlx::query(
                        "UPDATE payment_attempts SET status = 'succeeded', creation_state = 'confirmed', \
                         paid_at = $1, provider_transaction_id = COALESCE($2, provider_transaction_id), \
                         updated_at = $3 WHERE id = $4",
                    )
                    .bind(&paid_at_ts)
                    .bind(ev.provider_transaction_id.as_deref())
                    .bind(&now)
                    .bind(attempt.id)
                    .execute(&mut *tx)
                    .await?;
                    Self::record_customer_credit(
                        &mut tx,
                        &attempt,
                        attempt.amount,
                        &format!(
                            "Lebih bayar dari transaksi {} ({inv_number}) — sisa tagihan hanya {}",
                            attempt.provider_reference,
                            time::rupiah(remaining.max(0))
                        ),
                    )
                    .await?;
                    Self::record_reconciliation(
                        &mut tx,
                        ReconciliationRecord {
                            org_id: attempt.organization_id,
                            invoice_id: Some(attempt.invoice_id),
                            attempt_id: Some(attempt.id),
                            payment_id: None,
                            provider: provider_name,
                            provider_ref: &attempt.provider_reference,
                            discrepancy_type: "overpayment_conflict",
                            expected: remaining.max(0),
                            actual: attempt.amount,
                            notes: "Pembayaran berhasil di provider tetapi melebihi sisa tagihan. Dana dicatat sebagai kredit penyewa dan menunggu tinjauan pemilik.",
                        },
                    )
                    .await?;
                    audit::notify_staff(
                        &mut *tx,
                        attempt.organization_id,
                        "payment.reconciliation",
                        "Konflik lebih bayar terdeteksi",
                        &format!(
                            "Transaksi {} ({}) masuk melebihi sisa tagihan — dicatat sebagai kredit penyewa",
                            attempt.provider_reference,
                            time::rupiah(attempt.amount)
                        ),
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

                // Atomic ledger settlement.
                let p = time::parse_date(&paid_date)
                    .map(Period::of)
                    .unwrap_or_else(Period::current);
                let seq = billing::next_receipt_number(&mut tx, attempt.organization_id, p).await?;
                let receipt_number = format!("KWT-{}-{seq:04}", p.compact());
                let ledger_method = if attempt.payment_method == "qris" {
                    "qris"
                } else {
                    "transfer"
                };
                let note = if attempt.is_test == 1 {
                    "TEST / SANDBOX — Verifikasi otomatis webhook (bukan dana nyata)"
                } else if was_expired_or_cancelled {
                    "Pembayaran otomatis diterima setelah masa tunggu habis"
                } else {
                    "Terverifikasi otomatis oleh payment gateway"
                };
                let payment_env = if attempt.is_test == 1 {
                    "sandbox"
                } else {
                    "production"
                };

                let pay_id: i64 = sqlx::query_scalar(
                    "INSERT INTO payments (organization_id, invoice_id, receipt_number, amount, paid_at, method, \
                     reference, notes, payment_attempt_id, provider, provider_reference, gross_amount, \
                     provider_fee, net_amount, is_test, payment_env, created_at) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17) RETURNING id",
                )
                .bind(attempt.organization_id)
                .bind(attempt.invoice_id)
                .bind(&receipt_number)
                .bind(attempt.amount)
                .bind(&paid_date)
                .bind(ledger_method)
                .bind(&attempt.provider_reference)
                .bind(note)
                .bind(attempt.id)
                .bind(provider_name)
                .bind(&attempt.provider_reference)
                .bind(attempt.total_amount)
                .bind(attempt.provider_fee)
                .bind(attempt.amount)
                .bind(attempt.is_test)
                .bind(payment_env)
                .bind(&now)
                .fetch_one(&mut *tx)
                .await?;

                sqlx::query(
                    "UPDATE payment_attempts SET status = 'succeeded', creation_state = 'confirmed', \
                     paid_at = $1, provider_transaction_id = COALESCE($2, provider_transaction_id), \
                     updated_at = $3 WHERE id = $4",
                )
                .bind(&paid_at_ts)
                .bind(ev.provider_transaction_id.as_deref())
                .bind(&now)
                .bind(attempt.id)
                .execute(&mut *tx)
                .await?;

                let mut recon_flag = None;
                if was_expired_or_cancelled {
                    recon_flag = Some("late_payment_after_expiry".to_string());
                    Self::record_reconciliation(
                        &mut tx,
                        ReconciliationRecord {
                            org_id: attempt.organization_id,
                            invoice_id: Some(attempt.invoice_id),
                            attempt_id: Some(attempt.id),
                            payment_id: Some(pay_id),
                            provider: provider_name,
                            provider_ref: &attempt.provider_reference,
                            discrepancy_type: "late_payment_after_expiry",
                            expected: remaining,
                            actual: attempt.amount,
                            notes: "Pembayaran masuk setelah transaksi kedaluwarsa, tetapi sisa tagihan masih mencukupi dan otomatis dicatat.",
                        },
                    )
                    .await?;
                    audit::notify_staff(
                        &mut *tx,
                        attempt.organization_id,
                        "payment.reconciliation",
                        "Pembayaran masuk setelah kedaluwarsa",
                        &format!(
                            "{tenant_name} ({inv_number}) membayar {} setelah expiry — tercatat ke {receipt_number}",
                            time::rupiah(attempt.amount)
                        ),
                        "/pembayaran?tab=reconciliation",
                    )
                    .await?;
                }

                let period_lbl = Period::parse(&period_s)
                    .map(|x| x.label())
                    .unwrap_or(period_s);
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
                    &format!(
                        "{} diterima via {label_method} ({receipt_number})",
                        time::rupiah(attempt.amount)
                    ),
                    &format!("/portal/tagihan/{}", attempt.invoice_id),
                )
                .await?;
                audit::notify_staff(
                    &mut *tx,
                    attempt.organization_id,
                    "payment.succeeded",
                    "Pembayaran online diterima",
                    &format!(
                        "{tenant_name} membayar {} via {label_method} ({receipt_number})",
                        time::rupiah(attempt.amount)
                    ),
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
                    reconciliation: recon_flag,
                })
            }
            other => {
                if matches!(attempt.status.as_str(), "succeeded" | "refunded") {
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
                    "UPDATE payment_attempts SET status = $1, creation_state = 'confirmed', \
                     provider_transaction_id = COALESCE($2, provider_transaction_id), \
                     updated_at = $3 WHERE id = $4 AND status NOT IN ('succeeded', 'refunded')",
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

    /// Explicit owner-only refund workflow.
    /// - QRIS supports automated gateway Refund API with stable idempotency & timeout recovery.
    /// - Virtual Account / bank transfer does NOT support automated Midtrans refund -> creates
    ///   an explicit `manual_processing` refund record requiring bank destination & owner finalization.
    /// - On `succeeded` refund, inserts an audited `invoice_adjustments` (`refund_reopen`) entry
    ///   so the invoice balance transparently reflects the refunded cash while keeping the original payment row.
    pub async fn refund_attempt(
        &self,
        owner: &CurrentUser,
        attempt_id: i64,
        amount: Option<i64>,
        reason: &str,
        idempotency_key: Option<String>,
        destination_account: Option<String>,
    ) -> AppResult<Value> {
        owner.owner()?;
        if reason.trim().is_empty() {
            return Err(AppError::field("reason", "Tuliskan alasan refund"));
        }

        let initial = self.load_attempt_authorized(owner, attempt_id).await?;
        let idem_key = idempotency_key
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.len() <= 120)
            .unwrap_or_else(|| format!("ref-{}-{}", attempt_id, Self::random_hex(6)));

        // Fast idempotent lookup.
        if let Some((rid, rref, st, wf, amt)) = sqlx::query_as::<
            _,
            (i64, Option<String>, String, String, i64),
        >(
            "SELECT id, provider_refund_ref, status, workflow_status, amount FROM payment_refunds \
             WHERE idempotency_key = $1 AND organization_id = $2",
        )
        .bind(&idem_key)
        .bind(owner.org_id)
        .fetch_optional(&self.db)
        .await?
        {
            return Ok(json!({
                "id": rid,
                "refund_ref": rref,
                "status": st,
                "workflow_status": wf,
                "amount": amt,
                "duplicate": true,
            }));
        }

        let automated_supported = self
            .provider
            .supports_automated_refund(&initial.payment_method);
        let dest_clean = destination_account
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        if !automated_supported && dest_clean.is_none() {
            return Err(AppError::field(
                "destination_account",
                "Refund Virtual Account diproses manual oleh pengelola. Masukkan rekening tujuan pengembalian dana.",
            ));
        }

        // Reserve refund inside DB write transaction.
        let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
        db::lock_invoice(&mut tx, self.is_sqlite, initial.invoice_id).await?;

        let attempt: AttemptRow = sqlx::query_as("SELECT * FROM payment_attempts WHERE id = $1")
            .bind(attempt_id)
            .fetch_one(&mut *tx)
            .await?;
        if attempt.status != "succeeded" {
            return Err(AppError::conflict(
                "Hanya transaksi yang sudah berhasil yang bisa di-refund",
            ));
        }
        let pay: Option<(i64, i64)> = sqlx::query_as(
            "SELECT id, amount FROM payments WHERE payment_attempt_id = $1 AND voided_at IS NULL",
        )
        .bind(attempt.id)
        .fetch_optional(&mut *tx)
        .await?;
        let (payment_id, paid_amount) =
            pay.ok_or_else(|| AppError::conflict("Pembayaran buku besar tidak ditemukan"))?;

        let already_refunded: i64 = sqlx::query_scalar(
            "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payment_refunds \
             WHERE payment_id = $1 AND workflow_status IN ('requested', 'pending_provider', 'creation_unknown', 'manual_processing', 'succeeded')",
        )
        .bind(payment_id)
        .fetch_one(&mut *tx)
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

        let refund_method = if automated_supported {
            "gateway"
        } else {
            "manual"
        };
        let initial_wf = if automated_supported {
            RefundWorkflowStatus::PendingProvider
        } else {
            RefundWorkflowStatus::ManualProcessing
        };
        let now = time::now_str();
        let rid: i64 = match sqlx::query_scalar(
            "INSERT INTO payment_refunds (organization_id, payment_id, payment_attempt_id, provider, \
             amount, reason, status, idempotency_key, refund_method, workflow_status, \
             destination_account, requested_by, approved_by, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, 'pending', $7, $8, $9, $10, $11, $11, $12, $12) RETURNING id",
        )
        .bind(owner.org_id)
        .bind(payment_id)
        .bind(attempt.id)
        .bind(&attempt.provider)
        .bind(ref_amount)
        .bind(reason.trim())
        .bind(&idem_key)
        .bind(refund_method)
        .bind(initial_wf.as_str())
        .bind(dest_clean.as_deref())
        .bind(owner.id)
        .bind(&now)
        .fetch_one(&mut *tx)
        .await
        {
            Ok(id) => id,
            Err(e) if is_unique_violation(&e) => {
                let (id, rref, st, wf, amt): (i64, Option<String>, String, String, i64) = sqlx::query_as(
                    "SELECT id, provider_refund_ref, status, workflow_status, amount FROM payment_refunds \
                     WHERE idempotency_key = $1 AND organization_id = $2",
                )
                .bind(&idem_key)
                .bind(owner.org_id)
                .fetch_one(&mut *tx)
                .await?;
                tx.commit().await?;
                return Ok(json!({
                    "id": id,
                    "refund_ref": rref,
                    "status": st,
                    "workflow_status": wf,
                    "amount": amt,
                    "duplicate": true,
                }));
            }
            Err(e) => return Err(e.into()),
        };

        if !automated_supported {
            audit::log(
                &mut *tx,
                owner,
                "payment.refund_manual_requested",
                "payment",
                payment_id,
                format!(
                    "Membuat permintaan refund manual VA {} ke {}: {}",
                    time::rupiah(ref_amount),
                    dest_clean.as_deref().unwrap_or("-"),
                    reason.trim()
                ),
            )
            .await?;
            tx.commit().await?;
            return Ok(json!({
                "id": rid,
                "refund_method": "manual",
                "status": "pending",
                "workflow_status": RefundWorkflowStatus::ManualProcessing.as_str(),
                "amount": ref_amount,
            }));
        }
        tx.commit().await?;

        // Call automated gateway Refund API outside DB lock.
        let resp = self
            .provider
            .refund_payment(RefundRequest {
                provider_reference: attempt.provider_reference.clone(),
                refund_key: idem_key.clone(),
                amount: ref_amount,
                reason: reason.trim().to_string(),
            })
            .await;

        let now2 = time::now_str();
        match resp {
            Ok(r) => {
                let mut tx2 = db::begin_write_tx(&self.db, self.is_sqlite).await?;
                db::lock_invoice(&mut tx2, self.is_sqlite, attempt.invoice_id).await?;
                let wf = match r.status.as_str() {
                    "succeeded" => RefundWorkflowStatus::Succeeded,
                    "failed" => RefundWorkflowStatus::Failed,
                    _ => RefundWorkflowStatus::PendingProvider,
                };
                sqlx::query(
                    "UPDATE payment_refunds SET provider_refund_ref = $1, status = $2, \
                     workflow_status = $3, completed_at = $4, updated_at = $5 WHERE id = $6",
                )
                .bind(r.provider_refund_ref.as_deref())
                .bind(&r.status)
                .bind(wf.as_str())
                .bind((r.status == "succeeded").then_some(now2.as_str()))
                .bind(&now2)
                .bind(rid)
                .execute(&mut *tx2)
                .await?;

                if r.status == "succeeded" {
                    // Re-compute cumulative succeeded refunds INSIDE tx2 (never rely on stale pre-HTTP sum).
                    let total_succeeded: i64 = sqlx::query_scalar(
                        "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payment_refunds \
                         WHERE payment_id = $1 AND workflow_status = 'succeeded'",
                    )
                    .bind(payment_id)
                    .fetch_one(&mut *tx2)
                    .await?;
                    Self::apply_refund_adjustment(
                        &mut tx2,
                        owner,
                        &attempt,
                        payment_id,
                        rid,
                        ref_amount,
                        total_succeeded >= paid_amount,
                        reason.trim(),
                    )
                    .await?;
                }
                tx2.commit().await?;
                Ok(json!({
                    "id": rid,
                    "refund_method": "gateway",
                    "refund_ref": r.provider_refund_ref,
                    "status": r.status,
                    "workflow_status": wf.as_str(),
                    "amount": ref_amount,
                }))
            }
            Err(PaymentError::TimeoutOrNetwork(msg)) => {
                sqlx::query(
                    "UPDATE payment_refunds SET workflow_status = 'creation_unknown', updated_at = $1 WHERE id = $2",
                )
                .bind(&now2)
                .bind(rid)
                .execute(&self.db)
                .await?;
                tracing::warn!(refund_id = rid, error = %msg, "refund request timed out; marked creation_unknown");
                Ok(json!({
                    "id": rid,
                    "refund_method": "gateway",
                    "status": "pending",
                    "workflow_status": RefundWorkflowStatus::CreationUnknown.as_str(),
                    "amount": ref_amount,
                    "message": "Respons provider tidak pasti. Jangan kirim ulang refund sebelum rekonsiliasi selesai.",
                }))
            }
            Err(e) => {
                let raw_err = e.to_string();
                tracing::warn!(refund_id = rid, error = %raw_err, "refund provider call failed");
                sqlx::query(
                    "UPDATE payment_refunds SET status = 'failed', workflow_status = 'failed', updated_at = $1 WHERE id = $2",
                )
                .bind(&now2)
                .bind(rid)
                .execute(&self.db)
                .await?;
                let client_msg = match e {
                    PaymentError::InvalidRequest(_)
                    | PaymentError::InvalidAmount(_)
                    | PaymentError::UnsupportedRefund(_) => raw_err,
                    _ => "Gagal memproses refund di penyedia pembayaran. Silakan periksa log atau coba lagi nanti.".into(),
                };
                Err(AppError::bad(client_msg))
            }
        }
    }

    /// Finalizes a manual VA/bank-transfer refund after the owner transfers the money back.
    pub async fn complete_manual_refund(
        &self,
        owner: &CurrentUser,
        refund_id: i64,
        transfer_ref: &str,
    ) -> AppResult<Value> {
        owner.owner()?;
        if transfer_ref.trim().is_empty() {
            return Err(AppError::field(
                "reference",
                "Masukkan nomor referensi transfer pengembalian dana",
            ));
        }

        let meta: Option<(i64, i64, i64, String, String)> = sqlx::query_as(
            "SELECT r.payment_id, r.payment_attempt_id, r.amount, r.reason, r.workflow_status \
             FROM payment_refunds r WHERE r.id = $1 AND r.organization_id = $2",
        )
        .bind(refund_id)
        .bind(owner.org_id)
        .fetch_optional(&self.db)
        .await?;
        let (payment_id, attempt_id, ref_amount, reason, wf) = meta.ok_or(AppError::NotFound)?;
        if wf != "manual_processing" {
            return Err(AppError::conflict(
                "Refund ini tidak menunggu konfirmasi manual",
            ));
        }

        let attempt_initial = self.load_attempt(attempt_id).await?;
        let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
        db::lock_invoice(&mut tx, self.is_sqlite, attempt_initial.invoice_id).await?;

        let now = time::now_str();
        let updated = sqlx::query(
            "UPDATE payment_refunds SET provider_refund_ref = $1, status = 'succeeded', \
             workflow_status = 'succeeded', completed_at = $2, updated_at = $2 \
             WHERE id = $3 AND workflow_status = 'manual_processing'",
        )
        .bind(transfer_ref.trim())
        .bind(&now)
        .bind(refund_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if updated == 0 {
            return Err(AppError::conflict(
                "Refund manual ini sudah diproses oleh sesi lain",
            ));
        }

        let paid_amount: i64 = sqlx::query_scalar("SELECT amount FROM payments WHERE id = $1")
            .bind(payment_id)
            .fetch_one(&mut *tx)
            .await?;
        let total_succeeded: i64 = sqlx::query_scalar(
            "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payment_refunds \
             WHERE payment_id = $1 AND workflow_status = 'succeeded'",
        )
        .bind(payment_id)
        .fetch_one(&mut *tx)
        .await?;

        Self::apply_refund_adjustment(
            &mut tx,
            owner,
            &attempt_initial,
            payment_id,
            refund_id,
            ref_amount,
            total_succeeded >= paid_amount,
            &reason,
        )
        .await?;
        tx.commit().await?;

        Ok(json!({
            "id": refund_id,
            "status": "succeeded",
            "workflow_status": "succeeded",
            "refund_ref": transfer_ref.trim(),
            "amount": ref_amount,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    async fn apply_refund_adjustment(
        tx: &mut Transaction<'_, Any>,
        owner: &CurrentUser,
        attempt: &AttemptRow,
        payment_id: i64,
        refund_id: i64,
        ref_amount: i64,
        full_refund: bool,
        reason: &str,
    ) -> AppResult<()> {
        let now = time::now_str();
        let adj_key = format!("refund-reopen-{refund_id}");
        sqlx::query(
            "INSERT INTO invoice_adjustments (organization_id, invoice_id, source_payment_id, \
             source_refund_id, kind, amount, reason, idempotency_key, is_test, created_by, created_at) \
             VALUES ($1, $2, $3, $4, 'refund_reopen', $5, $6, $7, $8, $9, $10)",
        )
        .bind(owner.org_id)
        .bind(attempt.invoice_id)
        .bind(payment_id)
        .bind(refund_id)
        .bind(ref_amount) // positive: explicitly reopens obligation by refunded amount
        .bind(format!("Penyesuaian refund #{refund_id}: {reason}"))
        .bind(&adj_key)
        .bind(attempt.is_test)
        .bind(owner.id)
        .bind(&now)
        .execute(&mut **tx)
        .await?;

        if full_refund {
            sqlx::query(
                "UPDATE payment_attempts SET status = 'refunded', updated_at = $1 WHERE id = $2",
            )
            .bind(&now)
            .bind(attempt.id)
            .execute(&mut **tx)
            .await?;
        }
        audit::log(
            &mut **tx,
            owner,
            "payment.refund",
            "payment",
            payment_id,
            format!(
                "Refund berhasil {} untuk {} (saldo tagihan dibuka kembali): {reason}",
                time::rupiah(ref_amount),
                attempt.provider_reference
            ),
        )
        .await?;
        Ok(())
    }

    /// Operational reconciliation sweep checking internal ledger invariants and
    /// stale/uncertain attempts without auto-mutating ambiguous financial records.
    pub async fn run_reconciliation_sweep(&self, org_id: i64) -> AppResult<Value> {
        let started = time::now_str();
        let run_id: i64 = sqlx::query_scalar(
            "INSERT INTO reconciliation_runs (organization_id, started_at, status) \
             VALUES ($1, $2, 'running') RETURNING id",
        )
        .bind(org_id)
        .bind(&started)
        .fetch_one(&self.db)
        .await?;

        let sweep_res: AppResult<(i64, i64)> = async {
            let mut checked = 0i64;
            let mut mismatches = 0i64;

            // 1. Detect succeeded attempts missing a ledger entry in `payments`.
            let missing_ledger: Vec<(i64, i64, String, i64)> = sqlx::query_as(
                "SELECT a.id, a.invoice_id, a.provider_reference, a.amount \
                 FROM payment_attempts a \
                 WHERE a.organization_id = $1 AND a.status = 'succeeded' \
                   AND NOT EXISTS (SELECT 1 FROM payments p WHERE p.payment_attempt_id = a.id) \
                   AND NOT EXISTS (SELECT 1 FROM payment_reconciliations r WHERE r.payment_attempt_id = a.id AND r.status = 'open')",
            )
            .bind(org_id)
            .fetch_all(&self.db)
            .await?;
            for (aid, inv_id, pref, amt) in missing_ledger {
                checked += 1;
                mismatches += 1;
                let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
                Self::record_reconciliation(
                    &mut tx,
                    ReconciliationRecord {
                        org_id,
                        invoice_id: Some(inv_id),
                        attempt_id: Some(aid),
                        payment_id: None,
                        provider: self.provider.name(),
                        provider_ref: &pref,
                        discrepancy_type: "status_mismatch",
                        expected: amt,
                        actual: 0,
                        notes: "Transaksi berstatus berhasil tetapi belum memiliki entri buku besar payments.",
                    },
                )
                .await?;
                tx.commit().await?;
            }

            // 2. Check uncertain `creation_unknown` attempts against provider.
            let uncertain: Vec<AttemptRow> = sqlx::query_as(
                "SELECT * FROM payment_attempts \
                 WHERE organization_id = $1 AND status = 'created' AND creation_state = 'creation_unknown'",
            )
            .bind(org_id)
            .fetch_all(&self.db)
            .await?;
            for att in uncertain {
                checked += 1;
                let after = self.recover_uncertain_attempt(&att).await?;
                if after.effective_status() == "creation_unknown" {
                    mismatches += 1;
                }
            }

            // 3. Flag any sandbox test payment rows accidentally present when running in production.
            if self.is_production() {
                let rogue_test: Vec<(i64, i64, String, i64)> = sqlx::query_as(
                    "SELECT p.id, p.invoice_id, COALESCE(p.provider_reference, p.receipt_number), p.amount \
                     FROM payments p WHERE p.organization_id = $1 AND p.is_test = 1 \
                       AND NOT EXISTS (SELECT 1 FROM payment_reconciliations r WHERE r.payment_id = p.id AND r.status = 'open')",
                )
                .bind(org_id)
                .fetch_all(&self.db)
                .await?;
                for (pid, inv_id, pref, amt) in rogue_test {
                    checked += 1;
                    mismatches += 1;
                    let mut tx = db::begin_write_tx(&self.db, self.is_sqlite).await?;
                    Self::record_reconciliation(
                        &mut tx,
                        ReconciliationRecord {
                            org_id,
                            invoice_id: Some(inv_id),
                            attempt_id: None,
                            payment_id: Some(pid),
                            provider: "system",
                            provider_ref: &pref,
                            discrepancy_type: "status_mismatch",
                            expected: 0,
                            actual: amt,
                            notes: "PERINGATAN: data pembayaran sandbox (is_test=1) terdeteksi di lingkungan production.",
                        },
                    )
                    .await?;
                    tx.commit().await?;
                }
            }
            Ok((checked, mismatches))
        }
        .await;

        let finished = time::now_str();
        match sweep_res {
            Ok((checked, mismatches)) => {
                sqlx::query(
                    "UPDATE reconciliation_runs SET finished_at = $1, status = 'completed', \
                     checked_count = $2, mismatch_count = $3 WHERE id = $4",
                )
                .bind(&finished)
                .bind(checked)
                .bind(mismatches)
                .bind(run_id)
                .execute(&self.db)
                .await?;
                Ok(json!({
                    "id": run_id,
                    "status": "completed",
                    "checked_count": checked,
                    "mismatch_count": mismatches,
                    "finished_at": finished,
                }))
            }
            Err(e) => {
                let _ = sqlx::query(
                    "UPDATE reconciliation_runs SET finished_at = $1, status = 'failed', \
                     error_message = $2 WHERE id = $3",
                )
                .bind(&finished)
                .bind(e.to_string())
                .bind(run_id)
                .execute(&self.db)
                .await;
                Err(e)
            }
        }
    }
}
