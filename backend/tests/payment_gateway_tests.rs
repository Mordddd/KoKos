use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use kosan_server::{
    app,
    config::{Config, PaymentConfig, PaymentEnv},
    db,
    payment::{
        gateways::sandbox_sim::{SandboxSimGateway, SIGNATURE_HEADER},
        qris,
    },
    seed,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use tower::ServiceExt;

const WEBHOOK_SECRET: &str = "test-webhook-secret-xyz";

async fn setup_app() -> (Router, db::Db, PathBuf) {
    let tmp = std::env::temp_dir().join(format!(
        "kosan-pay-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp).unwrap();
    let cfg = Config {
        database_url: "sqlite::memory:".into(),
        bind_addr: "127.0.0.1:0".into(),
        upload_dir: tmp.clone(),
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
            webhook_secret: Some(WEBHOOK_SECRET.into()),
            callback_url: None,
            default_expiry_minutes: 30,
            enable_qris: true,
            enable_bank_transfer: true,
            enable_manual_transfer: true,
            qris_acquirer: "gopay".into(),
            single_merchant_mode: true,
        },
    };
    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();
    let router = app::router(app::AppState::new(pool.clone(), cfg));
    (router, pool, tmp)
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

async fn send_webhook(
    app: &Router,
    payload: Value,
    sig_override: Option<&str>,
) -> (StatusCode, Value) {
    let raw = serde_json::to_vec(&payload).unwrap();
    let sig = match sig_override {
        Some(s) => s.to_string(),
        None => SandboxSimGateway::sign_payload(&raw, WEBHOOK_SECRET),
    };
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/webhooks/payments/sandbox_sim")
        .header(header::CONTENT_TYPE, "application/json")
        .header(SIGNATURE_HEADER, sig)
        .body(Body::from(raw))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    let val = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, val)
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

#[tokio::test]
async fn payment_config_blocks_sandbox_sim_in_production() {
    let cfg = PaymentConfig {
        provider: "sandbox_sim".into(),
        environment: PaymentEnv::Production,
        ..Default::default()
    };
    assert!(cfg.validate().is_err());

    let midtrans_missing = PaymentConfig {
        provider: "midtrans".into(),
        environment: PaymentEnv::Production,
        server_key: None,
        ..Default::default()
    };
    assert!(midtrans_missing.validate().is_err());
}

#[tokio::test]
async fn full_qris_va_webhook_idempotency_refund_and_isolation() {
    let (app, pool, tmp) = setup_app().await;

    let owner = login(&app, "pemilik@koscendana.id").await;
    let budi = login(&app, "budi@penyewa.id").await;
    let sari = login(&app, "sari@penyewa.id").await;

    // 1. Fetch payment methods
    let (st, _, methods) = send(
        &app,
        Method::GET,
        "/api/payments/methods",
        Some(&budi),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(methods["enable_qris"].as_bool(), Some(true));
    assert_eq!(methods["is_sandbox"].as_bool(), Some(true));
    assert!(!methods["supported_banks"].as_array().unwrap().is_empty());

    // 2. Get Budi's & Sari's open invoices
    let (_, _, bp) = send(&app, Method::GET, "/api/portal", Some(&budi), None).await;
    let budi_inv = bp["current_invoices"][0]["id"].as_i64().unwrap();
    let budi_rem = bp["current_invoices"][0]["total"].as_i64().unwrap()
        - bp["current_invoices"][0]["paid"].as_i64().unwrap();

    let (_, _, sp) = send(&app, Method::GET, "/api/portal", Some(&sari), None).await;
    let sari_inv = sp["current_invoices"][0]["id"].as_i64().unwrap();

    // 3. Create QRIS dynamic attempt for Budi (partial payment of 300.000)
    let (st, _, qris_att) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{budi_inv}/payment-attempts"),
        Some(&budi),
        Some(json!({
            "payment_method": "qris",
            "amount": 300_000,
            "idempotency_key": "idem-budi-qris-1"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let qris_id = qris_att["id"].as_i64().unwrap();
    let qris_ref = qris_att["provider_reference"].as_str().unwrap().to_string();
    let qr_payload = qris_att["qr_payload"].as_str().unwrap();

    // Validate generated QRIS payload is valid EMVCo dynamic with exact amount!
    let parsed_qr = qris::validate_qris(qr_payload).expect("valid EMVCo dynamic QRIS");
    assert_eq!(parsed_qr.method, qris::QrisMethod::Dynamic);
    assert_eq!(parsed_qr.amount.as_deref(), Some("300000"));
    assert_eq!(qris_att["is_test"].as_bool(), Some(true));

    // Same idempotency key returns same attempt without error
    let (st, _, qris_dup) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{budi_inv}/payment-attempts"),
        Some(&budi),
        Some(json!({
            "payment_method": "qris",
            "amount": 300_000,
            "idempotency_key": "idem-budi-qris-1"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(qris_dup["id"].as_i64(), Some(qris_id));

    // 4. Tenant isolation: Sari cannot read or cancel Budi's attempt
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/api/payment-attempts/{qris_id}"),
            Some(&sari),
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/api/payment-attempts/{qris_id}/cancel"),
            Some(&sari),
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // 5. Webhook with invalid signature is rejected (401)
    let bad_ev = json!({
        "event_id": "evt-bad-1",
        "reference": qris_ref,
        "status": "succeeded",
        "amount": 300_000,
        "currency": "IDR"
    });
    let (st, _) = send_webhook(&app, bad_ev, Some("deadbeef")).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 6. Valid webhook settles attempt and inserts exactly 1 payment receipt
    let ok_ev = json!({
        "event_id": "evt-ok-1",
        "reference": qris_ref,
        "status": "succeeded",
        "amount": 300_000,
        "currency": "IDR"
    });
    let (st, out1) = send_webhook(&app, ok_ev.clone(), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(out1["duplicate"].as_bool(), Some(false));
    assert_eq!(out1["status"].as_str(), Some("succeeded"));
    assert!(out1["receipt_number"].as_str().unwrap().starts_with("KWT-"));

    // 7. Duplicate webhook delivery is strictly idempotent
    let (st, out2) = send_webhook(&app, ok_ev, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(out2["duplicate"].as_bool(), Some(true));

    // 8. Pay remaining balance for Budi using Bank Transfer VA (bca)
    let new_rem = budi_rem - 300_000;
    let (st, _, va_att) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{budi_inv}/payment-attempts"),
        Some(&budi),
        Some(json!({ "payment_method": "bank_transfer", "bank_code": "bca" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let va_id = va_att["id"].as_i64().unwrap();
    let va_ref = va_att["provider_reference"].as_str().unwrap().to_string();
    assert!(va_att["virtual_account_number"]
        .as_str()
        .unwrap()
        .starts_with("39010"));
    assert_eq!(va_att["amount"].as_i64(), Some(new_rem));

    // Amount mismatch webhook must NOT settle, and must create reconciliation item
    let (st, mismatch) = send_webhook(
        &app,
        json!({
            "event_id": "evt-mismatch-1",
            "reference": va_ref,
            "status": "succeeded",
            "amount": new_rem - 5000,
            "currency": "IDR"
        }),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(mismatch["reconciliation"].as_str(), Some("amount_mismatch"));

    // Cancel VA attempt releases reservation, then test late payment after expiry/cancel
    let (st, _, cancelled) = send(
        &app,
        Method::POST,
        &format!("/api/payment-attempts/{va_id}/cancel"),
        Some(&budi),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(cancelled["status"].as_str(), Some("cancelled"));

    // Late webhook arrives after cancellation -> settles cleanly since balance remains AND flags reconciliation
    let (st, late_out) = send_webhook(
        &app,
        json!({
            "event_id": "evt-late-1",
            "reference": va_ref,
            "status": "succeeded",
            "amount": new_rem,
            "currency": "IDR"
        }),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        late_out["reconciliation"].as_str(),
        Some("late_payment_after_expiry")
    );

    // Budi's invoice is now PAID
    let (_, _, inv_after) = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{budi_inv}"),
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(inv_after["invoice"]["state"].as_str(), Some("paid"));

    // 9. Owner refund on first QRIS attempt preserves original payment row AND reopens invoice balance
    let (st, _, ref_out) = send(
        &app,
        Method::POST,
        &format!("/api/owner/payments/{qris_id}/refund"),
        Some(&owner),
        Some(json!({ "amount": 50_000, "reason": "Koreksi biaya listrik", "idempotency_key": "ref-budi-50k" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ref_out["status"].as_str(), Some("succeeded"));
    assert_eq!(ref_out["workflow_status"].as_str(), Some("succeeded"));

    let pay_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM payments WHERE payment_attempt_id = $1")
            .bind(qris_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pay_count, 1);

    // Invoice balance is explicitly reopened by 50.000 via invoice_adjustments (refund_reopen)!
    let (_, _, inv_after_ref) = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{budi_inv}"),
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(
        inv_after_ref["invoice"]["total"].as_i64().unwrap()
            - inv_after_ref["invoice"]["paid"].as_i64().unwrap(),
        50_000
    );

    // 10. Owner monitoring & reconciliation views return populated data
    let (st, _, mon) = send(&app, Method::GET, "/api/owner/payments", Some(&owner), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(mon["total"].as_i64().unwrap() >= 2);
    assert_eq!(mon["stats"]["refund_total"].as_i64(), Some(50_000));
    assert!(mon["stats"]["open_reconciliations"].as_i64().unwrap() >= 2);

    // 11. Concurrency test on Sari's invoice: 2 simultaneous full-amount attempts -> exactly 1 succeeds!
    let sari_uri = format!("/api/invoices/{sari_inv}/payment-attempts");
    let (r1, r2) = tokio::join!(
        send(
            &app,
            Method::POST,
            &sari_uri,
            Some(&sari),
            Some(json!({ "payment_method": "qris" })),
        ),
        send(
            &app,
            Method::POST,
            &sari_uri,
            Some(&sari),
            Some(json!({ "payment_method": "qris" })),
        )
    );
    let oks = [r1.0, r2.0]
        .iter()
        .filter(|s| **s == StatusCode::OK)
        .count();
    let conflicts = [r1.0, r2.0]
        .iter()
        .filter(|s| **s == StatusCode::CONFLICT)
        .count();
    assert_eq!(
        oks, 1,
        "expected exactly 1 OK, got {:?} and {:?}",
        r1.0, r2.0
    );
    assert_eq!(
        conflicts, 1,
        "expected exactly 1 Conflict, got {:?} and {:?}",
        r1.0, r2.0
    );

    // Concurrency test: 2 simultaneous identical webhooks for Sari's attempt -> only 1 payment row!
    let winner = if r1.0 == StatusCode::OK { r1.2 } else { r2.2 };
    let sari_ref = winner["provider_reference"].as_str().unwrap().to_string();
    let sari_amt = winner["total_amount"].as_i64().unwrap();
    let sari_att_id = winner["id"].as_i64().unwrap();
    let ev = json!({
        "event_id": "evt-sari-concurrent-1",
        "reference": sari_ref,
        "status": "succeeded",
        "amount": sari_amt,
        "currency": "IDR"
    });
    let (w1, w2) = tokio::join!(
        send_webhook(&app, ev.clone(), None),
        send_webhook(&app, ev, None)
    );
    assert_eq!(w1.0, StatusCode::OK);
    assert_eq!(w2.0, StatusCode::OK);

    let sari_rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM payments WHERE payment_attempt_id = $1")
            .bind(sari_att_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(sari_rows, 1);

    let _ = std::fs::remove_dir_all(&tmp);
}
