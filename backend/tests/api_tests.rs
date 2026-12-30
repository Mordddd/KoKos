use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use kosan_server::{app, config::Config, db, seed, time::Period};
use serde_json::{json, Value};
use std::path::PathBuf;
use tower::ServiceExt;

async fn setup_app() -> (Router, PathBuf) {
    let tmp = std::env::temp_dir().join(format!(
        "kosan-test-{}-{}",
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
        payment: Default::default(),
    };
    let pool = db::connect(&cfg).await.unwrap();
    db::migrate(&pool, &cfg).await.unwrap();
    let seeded = seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap();
    assert!(seeded);
    // Seeding twice must be a no-op.
    assert!(!seed::seed_if_empty(&pool, &cfg.upload_dir).await.unwrap());
    let router = app::router(app::AppState::new(pool, cfg));
    (router, tmp)
}

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    cookie: Option<&str>,
    body: Option<Value>,
    csrf: bool,
) -> (StatusCode, Option<String>, Value, Vec<u8>) {
    let mut builder = Request::builder().method(method.clone()).uri(uri);
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    if csrf && method != Method::GET {
        builder = builder.header("x-requested-with", "Kosan");
    }
    let req = if let Some(b) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let set_cookie = resp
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
    let json_val = serde_json::from_slice(&raw).unwrap_or(Value::Null);
    (status, set_cookie, json_val, raw)
}

async fn login(app: &Router, email: &str, password: &str) -> String {
    let (status, cookie, _, _) = send(
        app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "email": email, "password": password })),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login failed for {email}");
    cookie.expect("session cookie")
}

#[tokio::test]
async fn end_to_end_flows_rbac_and_isolation() {
    let (app, tmp) = setup_app().await;

    // 1. CSRF guard blocks state-changing requests without X-Requested-With
    let (st, _, _, _) = send(
        &app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({ "email": "pemilik@koscendana.id", "password": "kosan1234" })),
        false,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 2. Unauthenticated access is rejected
    let (st, _, _, _) = send(&app, Method::GET, "/api/dashboard", None, None, false).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 3. Log in as owner, staff, and two tenants
    let owner = login(&app, "pemilik@koscendana.id", "kosan1234").await;
    let staff = login(&app, "staf@koscendana.id", "kosan1234").await;
    let budi = login(&app, "budi@penyewa.id", "kosan1234").await;
    let sari = login(&app, "sari@penyewa.id", "kosan1234").await;

    // 4. Dashboard returns seeded data
    let (st, _, dash, _) = send(
        &app,
        Method::GET,
        "/api/dashboard",
        Some(&owner),
        None,
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(dash["metrics"]["rooms_total"].as_i64(), Some(14));
    assert_eq!(dash["metrics"]["rooms_occupied"].as_i64(), Some(10));
    assert!(dash["monthly_series"].as_array().unwrap().len() == 6);

    // 5. RBAC: staff cannot modify settings or users; tenant cannot access owner routes
    let (st, _, _, _) = send(&app, Method::GET, "/api/users", Some(&staff), None, false).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _, _, _) = send(
        &app,
        Method::GET,
        "/api/dashboard",
        Some(&budi),
        None,
        false,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // 6. Strict tenant data isolation
    let (st, _, budi_portal, _) =
        send(&app, Method::GET, "/api/portal", Some(&budi), None, false).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _, sari_portal, _) =
        send(&app, Method::GET, "/api/portal", Some(&sari), None, false).await;
    assert_eq!(st, StatusCode::OK);

    let budi_inv_id = budi_portal["current_invoices"][0]["id"].as_i64().unwrap();
    let sari_inv_id = sari_portal["current_invoices"][0]["id"].as_i64().unwrap();
    let budi_proof_id = budi_portal["proofs"][0]["id"].as_i64().unwrap();
    let budi_pay_id = budi_portal["payments"][0]["id"].as_i64().unwrap();

    // Sari cannot read Budi's invoice, payment receipt, or proof file
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/api/invoices/{budi_inv_id}"),
            Some(&sari),
            None,
            false
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/api/payments/{budi_pay_id}"),
            Some(&sari),
            None,
            false
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/api/proofs/{budi_proof_id}/file"),
            Some(&sari),
            None,
            false
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    // Budi can read his own invoice, receipt, and proof file
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/api/invoices/{budi_inv_id}"),
            Some(&budi),
            None,
            false
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/api/proofs/{budi_proof_id}/file"),
            Some(&budi),
            None,
            false
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/api/invoices/{sari_inv_id}"),
            Some(&sari),
            None,
            false
        )
        .await
        .0,
        StatusCode::OK
    );

    // 7. Property & room management + duplicate room number rejection
    let (st, _, created_prop, _) = send(
        &app,
        Method::POST,
        "/api/properties",
        Some(&owner),
        Some(json!({
            "name": "Kos Melati Uji",
            "address": "Jl. Uji No. 1",
            "city": "Yogyakarta",
            "electricity_mode": "metered",
            "electricity_rate": 1600,
            "water_mode": "fixed",
            "water_rate": 40000,
            "internet_fee": 80000,
            "due_day": 10
        })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let prop_id = created_prop["id"].as_i64().unwrap();

    let (st, _, created_room, _) = send(
        &app,
        Method::POST,
        &format!("/api/properties/{prop_id}/rooms"),
        Some(&owner),
        Some(json!({ "number": "M1", "floor": 1, "monthly_rent": 1000000, "facilities": "AC, WiFi" })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let room_id = created_room["id"].as_i64().unwrap();

    // Duplicate room number in same property must fail
    let (st, _, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/properties/{prop_id}/rooms"),
        Some(&owner),
        Some(json!({ "number": "M1", "floor": 1, "monthly_rent": 1000000 })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);

    // 8. Tenant create + assign
    let next_period = Period::current().next();
    let start_date = Period::current().first_day().format("%Y-%m-%d").to_string();
    let (st, _, created_tenant, _) = send(
        &app,
        Method::POST,
        "/api/tenants",
        Some(&owner),
        Some(json!({
            "name": "Tamu Uji",
            "phone": "081234567890",
            "assign": { "room_id": room_id, "start_date": start_date }
        })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let tenant_id = created_tenant["id"].as_i64().unwrap();

    // 9. Meter validation: backwards rejected unless correction with note
    let (st, _, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/properties/{prop_id}/meters"),
        Some(&staff),
        Some(json!({
            "period": next_period.to_string(),
            "readings": [{
                "room_id": room_id,
                "kind": "electricity",
                "previous_reading": 200,
                "current_reading": 150,
                "is_correction": false
            }]
        })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);

    // Valid reading: 100 kWh × 1.600 = 160.000
    let (st, _, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/properties/{prop_id}/meters"),
        Some(&staff),
        Some(json!({
            "period": next_period.to_string(),
            "readings": [{
                "room_id": room_id,
                "kind": "electricity",
                "previous_reading": 100,
                "current_reading": 200
            }]
        })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 10. Invoice generation + idempotency + snapshot immutability
    let (st, _, gen1, _) = send(
        &app,
        Method::POST,
        "/api/invoices/generate",
        Some(&owner),
        Some(json!({
            "period": next_period.to_string(),
            "property_id": prop_id,
            "tenant_ids": [tenant_id],
            "issue": true
        })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let inv_id = gen1["created"][0]["id"].as_i64().unwrap();
    // Total = 1.000.000 + 160.000 + 40.000 + 80.000 = 1.280.000
    assert_eq!(gen1["created"][0]["total"].as_i64(), Some(1_280_000));

    // Re-generating for same tenant & period skips duplicate
    let (st, _, gen2, _) = send(
        &app,
        Method::POST,
        "/api/invoices/generate",
        Some(&owner),
        Some(json!({
            "period": next_period.to_string(),
            "property_id": prop_id,
            "tenant_ids": [tenant_id],
            "issue": true
        })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(gen2["created"].as_array().unwrap().len(), 0);
    assert_eq!(gen2["skipped"].as_array().unwrap().len(), 1);

    // Changing property rates later does NOT alter the historical invoice snapshot
    let (st, _, _, _) = send(
        &app,
        Method::PUT,
        &format!("/api/properties/{prop_id}"),
        Some(&owner),
        Some(json!({
            "name": "Kos Melati Uji",
            "electricity_mode": "metered",
            "electricity_rate": 3000,
            "water_mode": "fixed",
            "water_rate": 90000,
            "internet_fee": 150000,
            "due_day": 10
        })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (_, _, inv_after, _) = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{inv_id}"),
        Some(&owner),
        None,
        false,
    )
    .await;
    assert_eq!(inv_after["invoice"]["total"].as_i64(), Some(1_280_000));

    // 11. Partial, overpayment rejection, full payment, and voiding
    let today = Period::current().first_day().format("%Y-%m-%d").to_string();
    let (st, _, p1, _) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{inv_id}/payments"),
        Some(&staff),
        Some(json!({ "amount": 500000, "paid_at": today, "method": "transfer" })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p1["remaining"].as_i64(), Some(780_000));

    // Overpayment rejected
    let (st, _, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{inv_id}/payments"),
        Some(&staff),
        Some(json!({ "amount": 780001, "paid_at": today, "method": "cash" })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);

    // Full remaining payment marks invoice paid
    let (st, _, p2, _) = send(
        &app,
        Method::POST,
        &format!("/api/invoices/{inv_id}/payments"),
        Some(&staff),
        Some(json!({ "amount": 780000, "paid_at": today, "method": "qris" })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p2["remaining"].as_i64(), Some(0));

    let (_, _, inv_paid, _) = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{inv_id}"),
        Some(&owner),
        None,
        false,
    )
    .await;
    assert_eq!(inv_paid["invoice"]["state"].as_str(), Some("paid"));

    // Owner voids p2 -> remaining returns to 780.000
    let p2_id = p2["id"].as_i64().unwrap();
    let (st, _, _, _) = send(
        &app,
        Method::POST,
        &format!("/api/payments/{p2_id}/void"),
        Some(&owner),
        Some(json!({ "reason": "Transfer salah nominal" })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (_, _, inv_reopen, _) = send(
        &app,
        Method::GET,
        &format!("/api/invoices/{inv_id}"),
        Some(&owner),
        None,
        false,
    )
    .await;
    assert_eq!(inv_reopen["invoice"]["paid"].as_i64(), Some(500_000));

    // 12. Expenses, reminders, reports, and CSV export
    let (st, _, _, _) = send(
        &app,
        Method::POST,
        "/api/expenses",
        Some(&owner),
        Some(json!({
            "property_id": prop_id,
            "category": "maintenance",
            "description": "Cat dinding M1",
            "amount": 250000,
            "spent_at": today
        })),
        true,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, rem, _) = send(
        &app,
        Method::GET,
        "/api/reminders",
        Some(&staff),
        None,
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(!rem["items"].as_array().unwrap().is_empty());

    let (st, _, rep, _) = send(
        &app,
        Method::GET,
        "/api/reports/summary",
        Some(&owner),
        None,
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(rep["income_period"].as_i64().unwrap() > 0);

    let (st, _, _, csv_bytes) = send(
        &app,
        Method::GET,
        "/api/reports/export/invoices",
        Some(&owner),
        None,
        false,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let csv = String::from_utf8(csv_bytes).unwrap();
    assert!(csv.contains("Nomor,Periode,Penyewa"));

    let _ = std::fs::remove_dir_all(&tmp);
}
