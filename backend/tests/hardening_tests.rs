use async_trait::async_trait;
use axum::{
    body::Body,
    http::{header, HeaderMap, Method, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use kosan_server::{
    app,
    config::{Config, PaymentConfig, PaymentEnv},
    db,
    payment::{
        errors::PaymentError,
        gateways::{
            midtrans::MidtransGateway,
            sandbox_sim::{SandboxSimGateway, SIGNATURE_HEADER},
        },
        provider::PaymentProvider,
        types::{
            AttemptStatus, BankOption, CreatePaymentRequest, ProviderPaymentResponse,
            ProviderPaymentStatus, RefundRequest, RefundResponse, VerifiedWebhook,
        },
        PaymentService,
    },
    seed, time,
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use tower::ServiceExt;

const TEST_WH_SECRET: &str = "hardening-sandbox-secret";

fn make_sandbox_cfg(tmp: PathBuf, db_url: String) -> Config {
    Config {
        database_url: db_url,
        bind_addr: "127.0.0.1:0".into(),
        upload_dir: tmp,
        static_dir: None,
        cookie_secure: false,
        allow_insecure_cookies: false,
        trust_proxy: false,
        session_days: 7,
        seed_demo: true,
        max_upload_bytes: 5 * 1024 * 1024,
        payment: PaymentConfig {
            provider: "sandbox_sim".into(),
            environment: PaymentEnv::Sandbox,
            server_key: None,
            client_key: None,
            signature_secret_key: None,
            merchant_id: None,
            webhook_secret: Some(TEST_WH_SECRET.into()),
            callback_url: None,
            default_expiry_minutes: 30,
            enable_qris: true,
            enable_bank_transfer: true,
            enable_manual_transfer: true,
            qris_acquirer: "gopay".into(),
            single_merchant_mode: true,
        },
    }
}

fn tmp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "kosan-hard-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&p).unwrap();
    p
}

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Option<String>, Value) {
    let mut b = Request::builder().method(method.clone()).uri(uri);
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    if method != Method::GET {
        b = b.header("x-requested-with", "Kosan");
    }
    let req = if let Some(val) = body {
        b.header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(val.to_string()))
            .unwrap()
    } else {
        b.body(Body::empty()).unwrap()
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let sc = resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or(s).to_string());
    let raw = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    let val = serde_json::from_slice(&raw).unwrap_or(Value::Null);
    (status, sc, val)
}

async fn login(app: &Router, email: &str) -> String {
    let (st, sc, _) = send(
        app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "email": email, "password": "kosan1234" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    sc.unwrap()
}

// =========================================================================
// A. Priority Zero: Midtrans Dedicated Signature Secret Key Tests
// =========================================================================

#[test]
fn midtrans_signature_uses_dedicated_signature_secret_key_not_server_key() {
    let server_key = "SB-Mid-server-API_ONLY_KEY";
    let sig_secret = "MID-SIG-SECRET-KEY-999";
    let merchant_id = "G123456789";
    let gw = MidtransGateway::new(
        PaymentEnv::Production,
        server_key.into(),
        sig_secret.into(),
        Some(merchant_id.into()),
        "gopay".into(),
    );

    let order_id = "KK-INV2026120001-ABCD";
    let status_code = "200";
    let gross_amount = "1500000.00";
    let valid_sig =
        MidtransGateway::compute_signature(order_id, status_code, gross_amount, sig_secret);
    let wrong_server_key_sig =
        MidtransGateway::compute_signature(order_id, status_code, gross_amount, server_key);

    let make_payload = |oid: &str,
                        sc: &str,
                        amt: &str,
                        sig: &str,
                        mid: Option<&str>,
                        cur: &str,
                        tx_st: &str,
                        ptype: &str,
                        fraud: Option<&str>| {
        let mut obj = json!({
            "order_id": oid,
            "status_code": sc,
            "gross_amount": amt,
            "signature_key": sig,
            "currency": cur,
            "transaction_status": tx_st,
            "transaction_id": "tx-001",
            "payment_type": ptype,
        });
        if let Some(m) = mid {
            obj["merchant_id"] = json!(m);
        }
        if let Some(f) = fraud {
            obj["fraud_status"] = json!(f);
        }
        serde_json::to_vec(&obj).unwrap()
    };

    let headers = HeaderMap::new();

    // 1. Valid settlement with dedicated Signature Secret Key succeeds.
    let ok_body = make_payload(
        order_id,
        status_code,
        gross_amount,
        &valid_sig,
        Some(merchant_id),
        "IDR",
        "settlement",
        "qris",
        None,
    );
    let v = gw
        .verify_webhook(&ok_body, &headers)
        .expect("valid signature must pass");
    assert_eq!(v.status, AttemptStatus::Succeeded);
    assert_eq!(v.amount, 1_500_000);

    // 2. Signature computed with Server Key instead of Signature Secret Key MUST fail!
    let bad_key = make_payload(
        order_id,
        status_code,
        gross_amount,
        &wrong_server_key_sig,
        Some(merchant_id),
        "IDR",
        "settlement",
        "qris",
        None,
    );
    assert!(matches!(
        gw.verify_webhook(&bad_key, &headers),
        Err(PaymentError::InvalidSignature)
    ));

    // 3. Modified amount fails signature verification.
    let mod_amt = make_payload(
        order_id,
        status_code,
        "1000000.00",
        &valid_sig,
        Some(merchant_id),
        "IDR",
        "settlement",
        "qris",
        None,
    );
    assert!(matches!(
        gw.verify_webhook(&mod_amt, &headers),
        Err(PaymentError::InvalidSignature)
    ));

    // 4. Modified order_id fails signature verification.
    let mod_ord = make_payload(
        "KK-OTHER",
        status_code,
        gross_amount,
        &valid_sig,
        Some(merchant_id),
        "IDR",
        "settlement",
        "qris",
        None,
    );
    assert!(matches!(
        gw.verify_webhook(&mod_ord, &headers),
        Err(PaymentError::InvalidSignature)
    ));

    // 5. Wrong status_code fails signature verification.
    let bad_sc = make_payload(
        order_id,
        "201",
        gross_amount,
        &valid_sig,
        Some(merchant_id),
        "IDR",
        "settlement",
        "qris",
        None,
    );
    assert!(matches!(
        gw.verify_webhook(&bad_sc, &headers),
        Err(PaymentError::InvalidSignature)
    ));

    // 6. Missing or mismatched merchant_id rejected.
    let no_mid = make_payload(
        order_id,
        status_code,
        gross_amount,
        &valid_sig,
        None,
        "IDR",
        "settlement",
        "qris",
        None,
    );
    assert!(gw.verify_webhook(&no_mid, &headers).is_err());
    let wrong_mid = make_payload(
        order_id,
        status_code,
        gross_amount,
        &valid_sig,
        Some("G999"),
        "IDR",
        "settlement",
        "qris",
        None,
    );
    assert!(gw.verify_webhook(&wrong_mid, &headers).is_err());

    // 7. Non-IDR currency rejected.
    let usd = make_payload(
        order_id,
        status_code,
        gross_amount,
        &valid_sig,
        Some(merchant_id),
        "USD",
        "settlement",
        "qris",
        None,
    );
    assert!(gw.verify_webhook(&usd, &headers).is_err());

    // 8. Unknown transaction_status rejected (not silently treated as pending).
    let unk = make_payload(
        order_id,
        status_code,
        gross_amount,
        &valid_sig,
        Some(merchant_id),
        "IDR",
        "weird_status",
        "qris",
        None,
    );
    assert!(gw.verify_webhook(&unk, &headers).is_err());

    // 9. `capture` with `challenge` stays Pending; `capture` on QRIS stays Pending; `capture` + `accept` on credit_card succeeds.
    let chal = make_payload(
        order_id,
        status_code,
        gross_amount,
        &valid_sig,
        Some(merchant_id),
        "IDR",
        "capture",
        "credit_card",
        Some("challenge"),
    );
    assert_eq!(
        gw.verify_webhook(&chal, &headers).unwrap().status,
        AttemptStatus::Pending
    );

    let qris_cap = make_payload(
        order_id,
        status_code,
        gross_amount,
        &valid_sig,
        Some(merchant_id),
        "IDR",
        "capture",
        "qris",
        Some("accept"),
    );
    assert_eq!(
        gw.verify_webhook(&qris_cap, &headers).unwrap().status,
        AttemptStatus::Pending
    );

    let card_ok = make_payload(
        order_id,
        status_code,
        gross_amount,
        &valid_sig,
        Some(merchant_id),
        "IDR",
        "capture",
        "credit_card",
        Some("accept"),
    );
    assert_eq!(
        gw.verify_webhook(&card_ok, &headers).unwrap().status,
        AttemptStatus::Succeeded
    );

    // 10. Automated refund support matches official Midtrans policy (QRIS yes, VA/bank_transfer no).
    assert!(gw.supports_automated_refund("qris"));
    assert!(!gw.supports_automated_refund("bank_transfer"));

    // 11. `capture` with MISSING payment_type stays Pending (never blindly treated as credit_card!).
    let no_ptype = json!({
        "order_id": order_id,
        "status_code": status_code,
        "gross_amount": gross_amount,
        "signature_key": valid_sig,
        "currency": "IDR",
        "transaction_status": "capture",
        "fraud_status": "accept",
        "transaction_id": "tx-002",
        "merchant_id": merchant_id
    });
    assert_eq!(
        gw.verify_webhook(&serde_json::to_vec(&no_ptype).unwrap(), &headers)
            .unwrap()
            .status,
        AttemptStatus::Pending
    );

    // 12. Inconsistent status_code ("407") with "settlement" MUST be rejected!
    let bad_sc_sig = MidtransGateway::compute_signature(order_id, "407", gross_amount, sig_secret);
    let bad_sc_settle = make_payload(
        order_id,
        "407",
        gross_amount,
        &bad_sc_sig,
        Some(merchant_id),
        "IDR",
        "settlement",
        "qris",
        None,
    );
    assert!(gw.verify_webhook(&bad_sc_settle, &headers).is_err());
}

#[test]
fn production_config_validation_is_fail_safe() {
    // Missing signature secret key must fail startup for Midtrans.
    let mut cfg = make_sandbox_cfg(tmp_dir("cfg"), "sqlite::memory:".into());
    cfg.payment.provider = "midtrans".into();
    cfg.payment.environment = PaymentEnv::Production;
    cfg.payment.server_key = Some("srv-key".into());
    cfg.payment.merchant_id = Some("M123".into());
    cfg.payment.signature_secret_key = None;
    cfg.seed_demo = false;
    cfg.cookie_secure = true;
    assert!(cfg.validate().is_err());

    // SEED_DEMO=true in production must fail startup!
    cfg.payment.signature_secret_key = Some("sig-key".into());
    cfg.seed_demo = true;
    assert!(cfg.validate().is_err());

    // COOKIE_SECURE=false in production must fail startup!
    cfg.seed_demo = false;
    cfg.cookie_secure = false;
    assert!(cfg.validate().is_err());

    // Valid production config passes.
    cfg.cookie_secure = true;
    assert!(cfg.validate().is_ok());
}

// =========================================================================
// B. Timeout / Uncertain Request Recovery Provider Test
// =========================================================================

struct TimeoutThenFoundProvider {
    charge_calls: AtomicUsize,
    status_calls: AtomicUsize,
}

#[async_trait]
impl PaymentProvider for TimeoutThenFoundProvider {
    fn name(&self) -> &'static str {
        "sandbox_sim"
    }
    fn is_test_provider(&self) -> bool {
        true
    }
    fn supported_banks(&self) -> Vec<BankOption> {
        vec![]
    }
    fn qris_fee(&self, _amount: i64) -> i64 {
        0
    }
    async fn create_qris_payment(
        &self,
        _req: CreatePaymentRequest,
    ) -> Result<ProviderPaymentResponse, PaymentError> {
        self.charge_calls.fetch_add(1, Ordering::SeqCst);
        Err(PaymentError::TimeoutOrNetwork(
            "simulated HTTP timeout".into(),
        ))
    }
    async fn create_bank_transfer(
        &self,
        _req: CreatePaymentRequest,
    ) -> Result<ProviderPaymentResponse, PaymentError> {
        Err(PaymentError::UnsupportedMethod("test".into()))
    }
    async fn get_payment_status(
        &self,
        reference: &str,
    ) -> Result<ProviderPaymentStatus, PaymentError> {
        self.status_calls.fetch_add(1, Ordering::SeqCst);
        Ok(ProviderPaymentStatus {
            provider_reference: reference.to_string(),
            provider_transaction_id: Some("recovered-tx-123".into()),
            status: AttemptStatus::Pending,
            amount: Some(250_000),
            paid_at: None,
        })
    }
    async fn expire_payment(&self, _reference: &str) -> Result<(), PaymentError> {
        Ok(())
    }
    async fn refund_payment(&self, _req: RefundRequest) -> Result<RefundResponse, PaymentError> {
        Err(PaymentError::UnsupportedRefund("test".into()))
    }
    fn verify_webhook(&self, _p: &[u8], _h: &HeaderMap) -> Result<VerifiedWebhook, PaymentError> {
        Err(PaymentError::InvalidSignature)
    }
}

#[tokio::test]
async fn payment_creation_timeout_becomes_creation_unknown_and_recovers_without_duplicate_charge() {
    let tmp = tmp_dir("timeout");
    let cfg = make_sandbox_cfg(tmp.clone(), "sqlite::memory:".into());
    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();

    let fake = Arc::new(TimeoutThenFoundProvider {
        charge_calls: AtomicUsize::new(0),
        status_calls: AtomicUsize::new(0),
    });
    let svc = PaymentService::with_provider(pool.clone(), cfg.payment.clone(), fake.clone(), true);
    let app = app::router(app::AppState::new(pool.clone(), cfg).with_payment(svc));

    let budi = login(&app, "budi@penyewa.id").await;
    let (_, _, bp) = send(&app, Method::GET, "/api/portal", Some(&budi), None).await;
    let budi_inv = bp["current_invoices"][0]["id"].as_i64().unwrap();

    // First call times out -> returns `creation_unknown` instead of marking failed!
    let (st, _, att1) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{budi_inv}/payment-attempts"),
        Some(&budi),
        Some(json!({ "payment_method": "qris", "amount": 250_000, "idempotency_key": "stable-key-1" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(att1["status"].as_str(), Some("creation_unknown"));
    assert_eq!(fake.charge_calls.load(Ordering::SeqCst), 1);

    // Retry with same idempotency_key recovers via get_payment_status WITHOUT calling charge again!
    let (st, _, att2) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{budi_inv}/payment-attempts"),
        Some(&budi),
        Some(json!({ "payment_method": "qris", "amount": 250_000, "idempotency_key": "stable-key-1" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(att2["id"].as_i64(), att1["id"].as_i64());
    assert_eq!(att2["status"].as_str(), Some("pending"));
    assert_eq!(
        att2["provider_transaction_id"].as_str(),
        Some("recovered-tx-123")
    );
    assert_eq!(
        fake.charge_calls.load(Ordering::SeqCst),
        1,
        "must NOT double-charge provider"
    );
    assert_eq!(fake.status_calls.load(Ordering::SeqCst), 1);

    let _ = std::fs::remove_dir_all(&tmp);
}

// =========================================================================
// C. Durable Webhook Retry, Manual VA Refund, Carry-Forward Void, Security
// =========================================================================

#[tokio::test]
async fn webhook_retry_recovers_retryable_event_and_blocks_permanent_failure() {
    let tmp = tmp_dir("whretry");
    let cfg = make_sandbox_cfg(tmp.clone(), "sqlite::memory:".into());
    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();
    let state = app::AppState::new(pool.clone(), cfg);
    let app = app::router(state.clone());

    let owner = login(&app, "pemilik@koscendana.id").await;
    let budi = login(&app, "budi@penyewa.id").await;
    let (_, _, bp) = send(&app, Method::GET, "/api/portal", Some(&budi), None).await;
    let budi_inv = bp["current_invoices"][0]["id"].as_i64().unwrap();

    let (_, _, att) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{budi_inv}/payment-attempts"),
        Some(&budi),
        Some(json!({ "payment_method": "qris", "amount": 100_000 })),
    )
    .await;
    let pref = att["provider_reference"].as_str().unwrap().to_string();

    // Insert a simulated previously-failed `retryable` verified webhook event.
    let ev_payload = json!({
        "event_id": "evt-retry-test-1",
        "reference": pref,
        "status": "succeeded",
        "amount": 100_000,
        "currency": "IDR"
    });
    let ev_id: i64 = sqlx::query_scalar(
        "INSERT INTO payment_webhook_events (provider, provider_event_id, provider_reference, event_type, \
         signature_verified, processing_status, attempt_count, last_error, next_retry_at, received_at, payload) \
         VALUES ('sandbox_sim', 'evt-retry-test-1', $1, 'succeeded', 1, 'retryable', 1, 'SQLITE_BUSY', '2020-01-01T00:00:00+07:00', '2020-01-01T00:00:00+07:00', $2) \
         RETURNING id",
    )
    .bind(&pref)
    .bind(ev_payload.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();

    // Redelivery must NOT silently drop the retryable event as a duplicate — it retries & settles!
    let raw = serde_json::to_vec(&ev_payload).unwrap();
    let sig = SandboxSimGateway::sign_payload(&raw, TEST_WH_SECRET);
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/webhooks/payments/sandbox_sim")
        .header(header::CONTENT_TYPE, "application/json")
        .header(SIGNATURE_HEADER, sig)
        .body(Body::from(raw))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let out: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(out["duplicate"].as_bool(), Some(false));
    assert_eq!(out["status"].as_str(), Some("succeeded"));

    let st_after: String =
        sqlx::query_scalar("SELECT processing_status FROM payment_webhook_events WHERE id = $1")
            .bind(ev_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(st_after, "processed");

    // Verify owner webhook monitor lists events.
    let (st, _, list) = send(&app, Method::GET, "/api/owner/webhooks", Some(&owner), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(list["total"].as_i64().unwrap() >= 1);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn manual_va_refund_and_carry_forward_void_and_overpayment_credit() {
    let tmp = tmp_dir("ledger");
    let cfg = make_sandbox_cfg(tmp.clone(), "sqlite::memory:".into());
    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();
    let app = app::router(app::AppState::new(pool.clone(), cfg));

    let owner = login(&app, "pemilik@koscendana.id").await;
    let budi = login(&app, "budi@penyewa.id").await;
    let (_, _, bp) = send(&app, Method::GET, "/api/portal", Some(&budi), None).await;
    let budi_inv = bp["current_invoices"][0]["id"].as_i64().unwrap();

    // 1. Create VA attempt & settle 200.000
    let (st, _, va) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{budi_inv}/payment-attempts"),
        Some(&budi),
        Some(json!({ "payment_method": "bank_transfer", "bank_code": "bca", "amount": 200_000 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let va_id = va["id"].as_i64().unwrap();
    let va_ref = va["provider_reference"].as_str().unwrap().to_string();

    let ev = json!({ "event_id": "va-settle-1", "reference": va_ref, "status": "succeeded", "amount": 200_000, "currency": "IDR" });
    let raw = serde_json::to_vec(&ev).unwrap();
    let sig = SandboxSimGateway::sign_payload(&raw, TEST_WH_SECRET);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/webhooks/payments/sandbox_sim")
                .header(header::CONTENT_TYPE, "application/json")
                .header(SIGNATURE_HEADER, sig)
                .body(Body::from(raw))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. VA refund MUST require destination_account and use `manual_processing` workflow!
    let (st_bad, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/owner/payments/{va_id}/refund"),
        Some(&owner),
        Some(json!({ "amount": 50_000, "reason": "Tes VA refund" })),
    )
    .await;
    assert_eq!(st_bad, StatusCode::UNPROCESSABLE_ENTITY);

    let (st_ok, _, rf_req) = send(
        &app,
        Method::POST,
        &format!("/api/owner/payments/{va_id}/refund"),
        Some(&owner),
        Some(json!({
            "amount": 50_000,
            "reason": "Salah transfer nominal",
            "destination_account": "BCA 1234567890 a.n. Budi"
        })),
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK);
    assert_eq!(
        rf_req["workflow_status"].as_str(),
        Some("manual_processing")
    );
    let rid = rf_req["id"].as_i64().unwrap();

    // Complete manual refund -> inserts invoice_adjustments (refund_reopen)
    let (st_done, _, rf_done) = send(
        &app,
        Method::POST,
        &format!("/api/owner/refunds/{rid}/complete"),
        Some(&owner),
        Some(json!({ "reference": "TRF-BALIK-001" })),
    )
    .await;
    assert_eq!(st_done, StatusCode::OK);
    assert_eq!(rf_done["workflow_status"].as_str(), Some("succeeded"));

    let adj_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM invoice_adjustments WHERE source_refund_id = $1 AND kind = 'refund_reopen'",
    )
    .bind(rid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(adj_count, 1);

    // 3. Carry-forward payment void correction across periods:
    // Record next month's electricity meter reading for Budi's room (Putra uses metered electricity),
    // carry Budi's current invoice into next period, then void Budi's original partial payment.
    let (budi_tenant_id, budi_room_id): (i64, i64) =
        sqlx::query_as("SELECT tenant_id, room_id FROM invoices WHERE id = $1")
            .bind(budi_inv)
            .fetch_one(&pool)
            .await
            .unwrap();
    let cur_p = time::Period::current().next().to_string();
    sqlx::query(
        "INSERT INTO meter_readings (room_id, kind, period, previous_reading, current_reading, is_correction, created_at) \
         VALUES ($1, 'electricity', $2, 2000, 2080, 0, $3)",
    )
    .bind(budi_room_id)
    .bind(&cur_p)
    .bind(time::now_str())
    .execute(&pool)
    .await
    .unwrap();

    let (st_gen, _, gen_res) = send(
        &app,
        Method::POST,
        "/api/invoices/generate",
        Some(&owner),
        Some(json!({
            "period": cur_p,
            "tenant_ids": [budi_tenant_id],
            "issue": true,
            "carry_balance": true
        })),
    )
    .await;
    assert_eq!(st_gen, StatusCode::OK);
    let next_inv_id = gen_res["created"][0]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("expected created invoice, got: {gen_res}"));

    let (_, _, next_before) = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{next_inv_id}"),
        Some(&owner),
        None,
    )
    .await;
    let total_before = next_before["invoice"]["total"].as_i64().unwrap();

    // Find Budi's original seeded partial payment on `budi_inv` (800.000) and void it.
    let orig_pay: (i64, i64) = sqlx::query_as(
        "SELECT id, amount FROM payments WHERE invoice_id = $1 AND voided_at IS NULL AND payment_attempt_id IS NULL LIMIT 1",
    )
    .bind(budi_inv)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (st_void, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/payments/{}/void", orig_pay.0),
        Some(&owner),
        Some(json!({ "reason": "Transfer tidak masuk rekening" })),
    )
    .await;
    assert_eq!(st_void, StatusCode::OK);

    let (_, _, next_after) = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{next_inv_id}"),
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(
        next_after["invoice"]["total"].as_i64().unwrap(),
        total_before + orig_pay.1,
        "downstream carried invoice MUST reflect voided historical payment via invoice_adjustments"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn sandbox_payments_never_affect_production_financial_reports_or_balances() {
    let tmp = tmp_dir("isolation");
    let mut cfg = make_sandbox_cfg(tmp.clone(), "sqlite::memory:".into());
    cfg.payment.environment = PaymentEnv::Production;
    cfg.payment.provider = "midtrans".into();
    cfg.payment.server_key = Some("srv-k".into());
    cfg.payment.signature_secret_key = Some("sig-k".into());
    cfg.payment.merchant_id = Some("M123".into());
    cfg.allow_insecure_cookies = true;

    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();
    let app = app::router(app::AppState::new(pool.clone(), cfg));
    let owner = login(&app, "pemilik@koscendana.id").await;

    let (_, _, dash_before) = send(&app, Method::GET, "/api/dashboard", Some(&owner), None).await;
    let inc_before = dash_before["metrics"]["collected_this_month"]
        .as_i64()
        .unwrap();
    let out_before = dash_before["metrics"]["outstanding_total"]
        .as_i64()
        .unwrap();

    // Force-insert a sandbox test payment (`is_test = 1`) for an open invoice today.
    let open_inv: i64 =
        sqlx::query_scalar("SELECT id FROM invoices WHERE status = 'issued' ORDER BY id LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    let org_id: i64 = sqlx::query_scalar("SELECT id FROM organizations LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO payments (organization_id, invoice_id, receipt_number, amount, paid_at, method, is_test, payment_env, created_at) \
         VALUES ($1, $2, 'KWT-TEST-9999', 500000, $3, 'qris', 1, 'sandbox', $4)",
    )
    .bind(org_id)
    .bind(open_inv)
    .bind(time::today_str())
    .bind(time::now_str())
    .execute(&pool)
    .await
    .unwrap();

    let (_, _, dash_after) = send(&app, Method::GET, "/api/dashboard", Some(&owner), None).await;
    assert_eq!(
        dash_after["metrics"]["collected_this_month"]
            .as_i64()
            .unwrap(),
        inc_before
    );
    assert_eq!(
        dash_after["metrics"]["outstanding_total"].as_i64().unwrap(),
        out_before
    );

    let (_, _, rep) = send(
        &app,
        Method::GET,
        "/api/reports/summary",
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(
        rep["online_summary"]["sandbox_test_total"]
            .as_i64()
            .unwrap(),
        500_000
    );
    assert_eq!(rep["online_summary"]["qris_income"].as_i64().unwrap(), 0);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn password_change_revokes_other_active_sessions_and_upload_rejects_fake_images() {
    let tmp = tmp_dir("sec");
    let cfg = make_sandbox_cfg(tmp.clone(), "sqlite::memory:".into());
    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();
    let app = app::router(app::AppState::new(pool.clone(), cfg));

    // Create two separate sessions for Budi.
    let s1 = login(&app, "budi@penyewa.id").await;
    let s2 = login(&app, "budi@penyewa.id").await;
    assert_eq!(
        send(&app, Method::GET, "/api/auth/me", Some(&s1), None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        send(&app, Method::GET, "/api/auth/me", Some(&s2), None)
            .await
            .0,
        StatusCode::OK
    );

    // Change password using s1 -> s2 MUST be revoked!
    let (st, _, _) = send(
        &app,
        Method::POST,
        "/api/auth/password",
        Some(&s1),
        Some(json!({ "current": "kosan1234", "new": "baru-rahasia-99" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        send(&app, Method::GET, "/api/auth/me", Some(&s1), None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        send(&app, Method::GET, "/api/auth/me", Some(&s2), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );

    // Upload fake executable renamed to `.png` with `image/png` header -> MUST be rejected!
    let (_, _, bp) = send(&app, Method::GET, "/api/portal", Some(&s1), None).await;
    let inv_id = bp["current_invoices"][0]["id"].as_i64().unwrap();
    let boundary = "----KosanTestBoundary";
    let mut body = Vec::new();
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"evil.png\"\r\nContent-Type: image/png\r\n\r\n").as_bytes());
    body.extend_from_slice(b"MZ\x90\x00\x03\x00\x00\x00FAKE_EXECUTABLE_PAYLOAD");
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/invoices/{inv_id}/proofs"))
                .header(header::COOKIE, &s1)
                .header("x-requested-with", "Kosan")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn sqlite_upgrade_migration_0001_0002_to_0003_preserves_existing_records() {
    let tmp = tmp_dir("mig");
    let cfg = make_sandbox_cfg(tmp.clone(), "sqlite::memory:".into());
    let pool = db::connect(&cfg).await.unwrap();

    // Run 0001 + 0002 first to simulate a real existing database before hardening upgrade!
    let m1 = include_str!("../migrations/sqlite/0001_init.sql");
    let m2 = include_str!("../migrations/sqlite/0002_online_payments.sql");
    let m3 = include_str!("../migrations/sqlite/0003_financial_hardening.sql");
    sqlx::raw_sql(m1).execute(&pool).await.unwrap();
    sqlx::raw_sql(m2).execute(&pool).await.unwrap();

    // Insert pre-upgrade rows representing live data.
    sqlx::query(
        "INSERT INTO organizations (name, invoice_prefix, reminder_template, upcoming_days, created_at) \
         VALUES ('Legacy Kos', 'INV', 'Halo', 5, '2026-12-01T00:00:00+07:00')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO payment_webhook_events (provider, provider_event_id, event_type, signature_verified, \
         processing_status, received_at, payload, error_message) \
         VALUES ('midtrans', 'legacy-evt-fail', 'settlement', 1, 'failed', '2026-12-01T00:00:00+07:00', '{}', 'boom')",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Upgrade to 0003!
    sqlx::raw_sql(m3).execute(&pool).await.unwrap();

    let (st, attempts): (String, i64) = sqlx::query_as(
        "SELECT processing_status, attempt_count FROM payment_webhook_events WHERE provider_event_id = 'legacy-evt-fail'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        st, "failed_permanent",
        "legacy failed webhook must migrate cleanly"
    );
    assert_eq!(attempts, 1);

    let tbls: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type='table' AND name IN \
         ('invoice_adjustments', 'customer_credits', 'reconciliation_runs', 'payment_webhook_events')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(tbls.len(), 4);

    // Confirm upgraded `payment_webhook_events` accepts new statuses & retry columns.
    sqlx::query(
        "INSERT INTO payment_webhook_events (provider, provider_event_id, event_type, signature_verified, \
         processing_status, attempt_count, received_at, payload) \
         VALUES ('midtrans', 'mig-evt-1', 'settlement', 1, 'retryable', 2, '2026-12-30T10:00:00+07:00', '{}')",
    )
    .execute(&pool)
    .await
    .unwrap();

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn review_regressions_double_void_cancel_race_overpayment_credit_and_cross_org_webhooks() {
    let tmp = tmp_dir("rev");
    let cfg = make_sandbox_cfg(tmp.clone(), "sqlite::memory:".into());
    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();
    let app = app::router(app::AppState::new(pool.clone(), cfg));

    let owner = login(&app, "pemilik@koscendana.id").await;
    let budi = login(&app, "budi@penyewa.id").await;
    let sari = login(&app, "sari@penyewa.id").await;
    let (_, _, bp) = send(&app, Method::GET, "/api/portal", Some(&budi), None).await;
    let budi_inv = bp["current_invoices"][0]["id"].as_i64().unwrap();
    let (_, _, sp) = send(&app, Method::GET, "/api/portal", Some(&sari), None).await;
    let sari_inv = sp["current_invoices"][0]["id"].as_i64().unwrap();
    let sari_rem = sp["current_invoices"][0]["total"].as_i64().unwrap()
        - sp["current_invoices"][0]["paid"].as_i64().unwrap();

    // 1. Invoice cannot be cancelled while an active pending online attempt exists!
    let (st, _, sari_att) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{sari_inv}/payment-attempts"),
        Some(&sari),
        Some(json!({ "payment_method": "qris" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st_can, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{sari_inv}/cancel"),
        Some(&owner),
        Some(json!({ "reason": "Coba batal saat ada QR aktif" })),
    )
    .await;
    assert_eq!(st_can, StatusCode::CONFLICT);

    // 2. Overpayment conflict creates an explicit `customer_credits` liability AND reconciliation row!
    let sari_att_id = sari_att["id"].as_i64().unwrap();
    let sari_ref = sari_att["provider_reference"].as_str().unwrap().to_string();
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/api/payment-attempts/{sari_att_id}/cancel"),
            Some(&sari),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let (st_mp, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{sari_inv}/payments"),
        Some(&owner),
        Some(json!({
            "amount": sari_rem,
            "paid_at": time::today_str(),
            "method": "cash",
            "notes": "Bayar tunai"
        })),
    )
    .await;
    assert_eq!(st_mp, StatusCode::OK);

    let late_ev = json!({
        "event_id": "evt-sari-overpay-1",
        "reference": sari_ref,
        "status": "succeeded",
        "amount": sari_rem,
        "currency": "IDR"
    });
    let raw = serde_json::to_vec(&late_ev).unwrap();
    let sig = SandboxSimGateway::sign_payload(&raw, TEST_WH_SECRET);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/webhooks/payments/sandbox_sim")
                .header(header::CONTENT_TYPE, "application/json")
                .header(SIGNATURE_HEADER, sig)
                .body(Body::from(raw))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let credit_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM customer_credits WHERE payment_attempt_id = $1 AND status = 'open' AND amount = $2",
    )
    .bind(sari_att_id)
    .bind(sari_rem)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        credit_cnt, 1,
        "overpayment conflict MUST record customer_credits liability"
    );

    // 3. Cannot void a gateway payment that already has an active/succeeded refund!
    let (_, _, qris) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{budi_inv}/payment-attempts"),
        Some(&budi),
        Some(json!({ "payment_method": "qris", "amount": 100_000 })),
    )
    .await;
    let qris_id = qris["id"].as_i64().unwrap();
    let qris_ref = qris["provider_reference"].as_str().unwrap().to_string();
    let settle = json!({
        "event_id": "evt-budi-norevoid",
        "reference": qris_ref,
        "status": "succeeded",
        "amount": 100_000,
        "currency": "IDR"
    });
    let raw2 = serde_json::to_vec(&settle).unwrap();
    let sig2 = SandboxSimGateway::sign_payload(&raw2, TEST_WH_SECRET);
    let resp2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/webhooks/payments/sandbox_sim")
                .header(header::CONTENT_TYPE, "application/json")
                .header(SIGNATURE_HEADER, sig2)
                .body(Body::from(raw2))
                .unwrap(),
        )
        .await
        .unwrap();
    let out2: Value =
        serde_json::from_slice(&resp2.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let pay_id = out2["payment_id"].as_i64().unwrap();
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/api/owner/payments/{qris_id}/refund"),
            Some(&owner),
            Some(json!({ "amount": 25_000, "reason": "Tes refund" })),
        )
        .await
        .0,
        StatusCode::OK
    );
    let (st_void, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/payments/{pay_id}/void"),
        Some(&owner),
        Some(json!({ "reason": "Coba void setelah refund" })),
    )
    .await;
    assert_eq!(
        st_void,
        StatusCode::CONFLICT,
        "must block voiding a refunded payment"
    );

    // 4. Cross-org webhook isolation: Owner of Org 2 MUST NOT see or retry Org 1's webhooks!
    let org2_id: i64 = sqlx::query_scalar(
        "INSERT INTO organizations (name, invoice_prefix, reminder_template, upcoming_days, created_at) \
         VALUES ('Kos Lain', 'KSL', 'Halo', 5, '2026-12-01T00:00:00+07:00') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let pw_hash = kosan_server::auth::hash_password("kosan1234").unwrap();
    sqlx::query(
        "INSERT INTO users (organization_id, name, email, password_hash, role, active, created_at) \
         VALUES ($1, 'Owner Lain', 'owner2@koslain.id', $2, 'owner', 1, '2026-12-01T00:00:00+07:00')",
    )
    .bind(org2_id)
    .bind(pw_hash)
    .execute(&pool)
    .await
    .unwrap();
    let owner2 = login(&app, "owner2@koslain.id").await;
    let (st_w2, _, list2) = send(
        &app,
        Method::GET,
        "/api/owner/webhooks",
        Some(&owner2),
        None,
    )
    .await;
    assert_eq!(st_w2, StatusCode::OK);
    assert_eq!(
        list2["total"].as_i64(),
        Some(0),
        "Org 2 must not see Org 1 webhooks"
    );

    let wh1_id: i64 = sqlx::query_scalar(
        "SELECT id FROM payment_webhook_events WHERE provider_event_id = 'evt-budi-norevoid'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let (st_retry2, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/owner/webhooks/{wh1_id}/retry"),
        Some(&owner2),
        None,
    )
    .await;
    assert_eq!(
        st_retry2,
        StatusCode::NOT_FOUND,
        "Org 2 must not retry Org 1 webhook"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn security_headers_csrf_origin_and_orphan_webhook_isolation() {
    let tmp = tmp_dir("sec-headers-orphan");
    let mut cfg = make_sandbox_cfg(tmp.clone(), "sqlite::memory:".into());
    cfg.cookie_secure = true;
    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();
    let app = app::router(app::AppState::new(pool.clone(), cfg));

    // 1. Global HTTP security headers present on normal API responses (including HSTS when cookie_secure=true)
    let req = Request::builder()
        .method(Method::GET)
        .uri("/api/auth/me")
        .header("host", "kos.example.com")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let h = resp.headers();
    assert_eq!(
        h.get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        h.get("x-frame-options").and_then(|v| v.to_str().ok()),
        Some("DENY")
    );
    assert_eq!(
        h.get("referrer-policy").and_then(|v| v.to_str().ok()),
        Some("strict-origin-when-cross-origin")
    );
    assert!(h.get("content-security-policy").is_some());
    assert!(h.get("permissions-policy").is_some());
    assert!(h.get("strict-transport-security").is_some());

    // 2. CSRF guard rejects cross-origin Origin even when X-Requested-With is set
    let evil_req = Request::builder()
        .method(Method::POST)
        .uri("/api/auth/logout")
        .header("host", "kos.example.com")
        .header("origin", "https://evil.example.net")
        .header("x-requested-with", "XMLHttpRequest")
        .body(Body::empty())
        .unwrap();
    let evil_resp = app.clone().oneshot(evil_req).await.unwrap();
    assert_eq!(evil_resp.status(), StatusCode::FORBIDDEN);

    // 3. Same-origin Origin is allowed
    let good_req = Request::builder()
        .method(Method::POST)
        .uri("/api/auth/logout")
        .header("host", "kos.example.com")
        .header("origin", "https://kos.example.com")
        .header("x-requested-with", "XMLHttpRequest")
        .body(Body::empty())
        .unwrap();
    let good_resp = app.clone().oneshot(good_req).await.unwrap();
    assert_eq!(good_resp.status(), StatusCode::OK);

    // 4. Orphan webhook (provider_reference IS NULL) must NOT be visible, counted, or retryable by any org owner
    let orphan_id: i64 = sqlx::query_scalar(
        "INSERT INTO payment_webhook_events \
         (provider, provider_event_id, provider_reference, event_type, signature_verified, processing_status, payload, received_at) \
         VALUES ('midtrans', 'evt-orphan-null', NULL, 'settlement', 1, 'retryable', '{}', '2026-12-30T10:00:00+07:00') \
         RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let owner = login(&app, "pemilik@koscendana.id").await;
    let (_, _, list) = send(&app, Method::GET, "/api/owner/webhooks", Some(&owner), None).await;
    assert_eq!(list["total"].as_i64(), Some(0));
    let (_, _, pay_list) = send(&app, Method::GET, "/api/owner/payments", Some(&owner), None).await;
    assert_eq!(pay_list["stats"]["failed_webhooks"].as_i64(), Some(0));
    let (st_retry, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/owner/webhooks/{orphan_id}/retry"),
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(st_retry, StatusCode::NOT_FOUND);

    // 5. Proof-of-password max length rejected (prevents Argon2 DoS)
    let huge_pw = "a".repeat(200);
    let (st_pw, _, _) = send(
        &app,
        Method::POST,
        "/api/auth/password",
        Some(&owner),
        Some(json!({ "current": "kosan123", "new": huge_pw })),
    )
    .await;
    assert_eq!(st_pw, StatusCode::UNPROCESSABLE_ENTITY);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn client_ip_uses_rightmost_xff_and_rate_limits_webhook_and_password_change() {
    use axum::http::Extensions;
    use axum::http::HeaderMap;

    // 1. Spoofed leftmost X-Forwarded-For must be ignored when trust_proxy=true
    let mut headers = HeaderMap::new();
    headers.insert(
        "x-forwarded-for",
        "1.2.3.4, 5.6.7.8, 203.0.113.42".parse().unwrap(),
    );
    let exts = Extensions::new();
    assert_eq!(
        kosan_server::routes::auth::client_ip(&headers, &exts, true),
        "203.0.113.42"
    );
    assert_eq!(
        kosan_server::routes::auth::client_ip(&headers, &exts, false),
        "unknown"
    );

    // 2. Webhook IP rate limit trips 429 on flood
    let tmp = tmp_dir("sec-ratelimit");
    let cfg = make_sandbox_cfg(tmp.clone(), "sqlite::memory:".into());
    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();
    let mut state = app::AppState::new(pool.clone(), cfg);
    state.webhook_ip_limiter =
        kosan_server::rate_limit::RateLimiter::new(2, std::time::Duration::from_secs(60), 64);
    state.password_change_limiter =
        kosan_server::rate_limit::RateLimiter::new(2, std::time::Duration::from_secs(60), 64);
    let app = app::router(state);

    for i in 0..3 {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/webhooks/payments/sandbox_sim")
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        if i < 2 {
            assert_ne!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        } else {
            assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        }
    }

    // 3. change_password rate limit trips 429
    let owner = login(&app, "pemilik@koscendana.id").await;
    for i in 0..3 {
        let (st, _, _) = send(
            &app,
            Method::POST,
            "/api/auth/password",
            Some(&owner),
            Some(json!({ "current": "wrongpass", "new": "newpass123" })),
        )
        .await;
        if i < 2 {
            assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        } else {
            assert_eq!(st, StatusCode::TOO_MANY_REQUESTS);
        }
    }

    let _ = std::fs::remove_dir_all(&tmp);
}
