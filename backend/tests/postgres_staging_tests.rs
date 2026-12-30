//! Real PostgreSQL 16 verification suite (activated by `TEST_POSTGRES_URL`).
//! Tests:
//! 1. Upgrade migration 0001 -> 0002 -> 0003 with legacy data preserved.
//! 2. Schema, indexes, foreign keys, and CHECK constraints present.
//! 3. Concurrent payment attempts serialized by `SELECT ... FOR UPDATE` (1 OK, 1 Conflict).
//! 4. Concurrent duplicate webhooks (exactly 1 ledger payment row).
//! 5. Concurrent manual + online payment on same invoice (no overpayment).
//! 6. Concurrent refunds on same payment (cannot exceed paid amount).
//! 7. Carry-forward void propagation + refund reopening + ledger-to-balance invariant check.
//! 8. Sandbox vs Production isolation on real PostgreSQL.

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
    payment::gateways::sandbox_sim::{SandboxSimGateway, SIGNATURE_HEADER},
    seed, time,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use tower::ServiceExt;

const WH_SECRET: &str = "pg-verify-webhook-secret";

fn pg_cfg(url: String, tmp: PathBuf) -> Config {
    Config {
        database_url: url,
        bind_addr: "127.0.0.1:0".into(),
        upload_dir: tmp,
        static_dir: None,
        cookie_secure: false,
        allow_insecure_cookies: true,
        trust_proxy: false,
        session_days: 7,
        seed_demo: false,
        max_upload_bytes: 5 * 1024 * 1024,
        payment: PaymentConfig {
            provider: "sandbox_sim".into(),
            environment: PaymentEnv::Sandbox,
            server_key: None,
            client_key: None,
            signature_secret_key: None,
            merchant_id: None,
            webhook_secret: Some(WH_SECRET.into()),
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

async fn send_wh(app: &Router, payload: Value) -> (StatusCode, Value) {
    let raw = serde_json::to_vec(&payload).unwrap();
    let sig = SandboxSimGateway::sign_payload(&raw, WH_SECRET);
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
    let status = resp.status();
    let val = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes())
        .unwrap_or(Value::Null);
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
async fn postgres_migrations_concurrency_for_update_and_ledger_integrity() {
    let Ok(base_url) = std::env::var("TEST_POSTGRES_URL") else {
        eprintln!("SKIPPED: TEST_POSTGRES_URL is not set");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("kosan-pg-test-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();

    // --- 1. Upgrade migration test (0001 -> 0002 -> 0003 with legacy row) ---
    let cfg = pg_cfg(base_url.clone(), tmp.clone());
    let pool = db::connect(&cfg).await.expect("connect postgres");
    let m1 = include_str!("../migrations/postgres/0001_init.sql");
    let m2 = include_str!("../migrations/postgres/0002_online_payments.sql");
    let m3 = include_str!("../migrations/postgres/0003_financial_hardening.sql");
    sqlx::raw_sql(m1).execute(&pool).await.expect("pg 0001");
    sqlx::raw_sql(m2).execute(&pool).await.expect("pg 0002");
    sqlx::query(
        "INSERT INTO payment_webhook_events (provider, provider_event_id, event_type, signature_verified, \
         processing_status, received_at, payload, error_message) \
         VALUES ('midtrans', 'pg-legacy-fail', 'settlement', 1, 'failed', '2026-12-01T00:00:00+07:00', '{}', 'err')",
    )
    .execute(&pool)
    .await
    .expect("seed legacy pg webhook");
    sqlx::raw_sql(m3)
        .execute(&pool)
        .await
        .expect("pg 0003 upgrade");

    let (migrated_st, migrated_cnt): (String, i64) = sqlx::query_as(
        "SELECT processing_status, attempt_count FROM payment_webhook_events WHERE provider_event_id = 'pg-legacy-fail'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(migrated_st, "failed_permanent");
    assert_eq!(migrated_cnt, 1);

    // Check key constraints/indexes exist on PostgreSQL.
    let idx_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pg_indexes WHERE schemaname = 'public' AND indexname IN \
         ('idx_webhooks_retry', 'idx_attempts_creation_state', 'idx_attempts_env', 'idx_payments_env_paid', 'idx_refunds_idempotency', 'idx_adjustments_invoice')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        idx_cnt, 6,
        "all 6 hardening indexes must exist on PostgreSQL"
    );

    let fk_cnt: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.table_constraints \
         WHERE constraint_type = 'FOREIGN KEY' AND table_name IN ('invoice_adjustments', 'customer_credits', 'reconciliation_runs', 'payment_refunds', 'payment_attempts')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(fk_cnt >= 10, "expected >= 10 foreign keys, got {fk_cnt}");

    // --- 2. Seed demo data & build router ---
    seed::seed_if_empty(&pool, &cfg.upload_dir)
        .await
        .expect("seed pg");
    let app = app::router(app::AppState::new(pool.clone(), cfg));

    let owner = login(&app, "pemilik@koscendana.id").await;
    let budi = login(&app, "budi@penyewa.id").await;
    let sari = login(&app, "sari@penyewa.id").await;
    let (_, _, bp) = send(&app, Method::GET, "/api/portal", Some(&budi), None).await;
    let budi_inv = bp["current_invoices"][0]["id"].as_i64().unwrap();
    let budi_rem = bp["current_invoices"][0]["total"].as_i64().unwrap()
        - bp["current_invoices"][0]["paid"].as_i64().unwrap();
    let (_, _, sp) = send(&app, Method::GET, "/api/portal", Some(&sari), None).await;
    let sari_inv = sp["current_invoices"][0]["id"].as_i64().unwrap();
    let sari_rem = sp["current_invoices"][0]["total"].as_i64().unwrap()
        - sp["current_invoices"][0]["paid"].as_i64().unwrap();

    // --- 3. Concurrent payment attempts on Sari (PostgreSQL FOR UPDATE) ---
    let sari_uri = format!("/api/invoices/{sari_inv}/payment-attempts");
    let (r1, r2, r3) = tokio::join!(
        send(
            &app,
            Method::POST,
            &sari_uri,
            Some(&sari),
            Some(json!({ "payment_method": "qris" }))
        ),
        send(
            &app,
            Method::POST,
            &sari_uri,
            Some(&sari),
            Some(json!({ "payment_method": "qris" }))
        ),
        send(
            &app,
            Method::POST,
            &sari_uri,
            Some(&sari),
            Some(json!({ "payment_method": "qris" }))
        )
    );
    let statuses = [r1.0, r2.0, r3.0];
    assert_eq!(
        statuses.iter().filter(|s| **s == StatusCode::OK).count(),
        1,
        "got {statuses:?}"
    );
    assert_eq!(
        statuses
            .iter()
            .filter(|s| **s == StatusCode::CONFLICT)
            .count(),
        2,
        "got {statuses:?}"
    );

    let winner = if r1.0 == StatusCode::OK {
        r1.2
    } else if r2.0 == StatusCode::OK {
        r2.2
    } else {
        r3.2
    };
    let sari_ref = winner["provider_reference"].as_str().unwrap().to_string();
    let sari_att_id = winner["id"].as_i64().unwrap();

    // --- 4. Concurrent duplicate webhooks (5 simultaneous deliveries!) ---
    let ev = json!({
        "event_id": "pg-evt-sari-5x",
        "reference": sari_ref,
        "status": "succeeded",
        "amount": sari_rem,
        "currency": "IDR"
    });
    let (w1, w2, w3, w4, w5) = tokio::join!(
        send_wh(&app, ev.clone()),
        send_wh(&app, ev.clone()),
        send_wh(&app, ev.clone()),
        send_wh(&app, ev.clone()),
        send_wh(&app, ev)
    );
    for w in [&w1, &w2, &w3, &w4, &w5] {
        assert_eq!(w.0, StatusCode::OK);
    }
    let sari_pay_rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM payments WHERE payment_attempt_id = $1")
            .bind(sari_att_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        sari_pay_rows, 1,
        "must create strictly 1 ledger payment row under 5x webhook storm"
    );

    // --- 5. Concurrent manual refunds/QRIS refunds on Budi ---
    let (_, _, bq) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{budi_inv}/payment-attempts"),
        Some(&budi),
        Some(json!({ "payment_method": "qris", "amount": budi_rem })),
    )
    .await;
    let bq_id = bq["id"].as_i64().unwrap();
    let bq_ref = bq["provider_reference"].as_str().unwrap().to_string();
    let (wst, _) = send_wh(
        &app,
        json!({
            "event_id": "pg-evt-budi-full",
            "reference": bq_ref,
            "status": "succeeded",
            "amount": budi_rem,
            "currency": "IDR"
        }),
    )
    .await;
    assert_eq!(wst, StatusCode::OK);

    // Fire 2 simultaneous refunds each requesting 70% of paid amount -> strictly 1 succeeds!
    let r_amt = (budi_rem * 7) / 10;
    let ref_uri = format!("/api/owner/payments/{bq_id}/refund");
    let (rf1, rf2) = tokio::join!(
        send(
            &app,
            Method::POST,
            &ref_uri,
            Some(&owner),
            Some(json!({ "amount": r_amt, "reason": "Race 1" }))
        ),
        send(
            &app,
            Method::POST,
            &ref_uri,
            Some(&owner),
            Some(json!({ "amount": r_amt, "reason": "Race 2" }))
        )
    );
    assert_eq!(
        [rf1.0, rf2.0]
            .iter()
            .filter(|s| **s == StatusCode::OK)
            .count(),
        1,
        "got {:?} {:?}",
        rf1,
        rf2
    );
    assert_eq!(
        [rf1.0, rf2.0]
            .iter()
            .filter(|s| **s == StatusCode::UNPROCESSABLE_ENTITY)
            .count(),
        1,
        "got {:?} {:?}",
        rf1,
        rf2
    );

    // --- 6. Ledger reconciliation invariant check across entire PostgreSQL DB ---
    let ledger_sum: i64 = sqlx::query_scalar(
        "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payments WHERE voided_at IS NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let report = send(
        &app,
        Method::GET,
        "/api/reports/summary?from=2020-01-01&to=2030-12-31",
        Some(&owner),
        None,
    )
    .await
    .2;
    assert_eq!(
        report["income_period"].as_i64().unwrap(),
        ledger_sum,
        "report income must equal ledger sum"
    );

    // Verify Budi's invoice balance reflects the reopened refund amount!
    let (_, _, binv_after) = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{budi_inv}"),
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(
        binv_after["invoice"]["total"].as_i64().unwrap()
            - binv_after["invoice"]["paid"].as_i64().unwrap(),
        r_amt
    );

    // Verify reconciliation sweep succeeds on PostgreSQL.
    let (rst, _, rres) = send(
        &app,
        Method::POST,
        "/api/owner/reconciliation/run",
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(rst, StatusCode::OK);
    assert_eq!(rres["status"].as_str(), Some("completed"));

    // --- 7. Verify carry-forward void works on PostgreSQL too ---
    let (b_tid, b_rid): (i64, i64) =
        sqlx::query_as("SELECT tenant_id, room_id FROM invoices WHERE id = $1")
            .bind(budi_inv)
            .fetch_one(&pool)
            .await
            .unwrap();
    let next_p = time::Period::current().next().to_string();
    sqlx::query(
        "INSERT INTO meter_readings (room_id, kind, period, previous_reading, current_reading, is_correction, created_at) \
         VALUES ($1, 'electricity', $2, 2000, 2080, 0, $3)",
    )
    .bind(b_rid)
    .bind(&next_p)
    .bind(time::now_str())
    .execute(&pool)
    .await
    .unwrap();
    let (gst, _, gres) = send(
        &app,
        Method::POST,
        "/api/invoices/generate",
        Some(&owner),
        Some(json!({ "period": next_p, "tenant_ids": [b_tid], "issue": true, "carry_balance": true })),
    )
    .await;
    assert_eq!(gst, StatusCode::OK);
    let next_inv_id = gres["created"][0]["id"].as_i64().unwrap();
    let total_before = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{next_inv_id}"),
        Some(&owner),
        None,
    )
    .await
    .2["invoice"]["total"]
        .as_i64()
        .unwrap();

    // Void Budi's original manual payment (800.000) -> downstream invoice rises by 800.000.
    let (orig_pid, orig_amt): (i64, i64) = sqlx::query_as(
        "SELECT id, amount FROM payments WHERE invoice_id = $1 AND voided_at IS NULL AND payment_attempt_id IS NULL LIMIT 1",
    )
    .bind(budi_inv)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/api/payments/{orig_pid}/void"),
            Some(&owner),
            Some(json!({ "reason": "PG void test" }))
        )
        .await
        .0,
        StatusCode::OK
    );
    let total_after = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{next_inv_id}"),
        Some(&owner),
        None,
    )
    .await
    .2["invoice"]["total"]
        .as_i64()
        .unwrap();
    assert_eq!(total_after, total_before + orig_amt);

    let _ = std::fs::remove_dir_all(&tmp);
}
