use crate::{
    app::AppState,
    auth::CurrentUser,
    billing,
    db::like,
    error::AppResult,
    time::{self, Period},
};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, sqlx::FromRow)]
struct RecentPayment {
    id: i64,
    receipt_number: String,
    invoice_id: i64,
    tenant_name: String,
    room_number: String,
    property_name: String,
    amount: i64,
    paid_at: String,
    method: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct DeadlineRow {
    id: i64,
    number: String,
    tenant_name: String,
    room_number: String,
    property_name: String,
    period: String,
    due_date: String,
    total: i64,
    paid: i64,
    state: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct ActivityRow {
    id: i64,
    action: String,
    entity: String,
    entity_id: Option<i64>,
    detail: String,
    user_name: Option<String>,
    created_at: String,
}

pub async fn overview(State(st): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.staff()?;
    let cur = Period::current();
    let prev = cur.prev();
    let today = time::today_str();

    let cur_from = cur.first_day().format("%Y-%m-%d").to_string();
    let cur_to = cur.last_day().format("%Y-%m-%d").to_string();
    let prev_from = prev.first_day().format("%Y-%m-%d").to_string();
    let prev_to = prev.last_day().format("%Y-%m-%d").to_string();

    let is_prod = st.is_production();
    let pay_f = billing::env_filter("", is_prod);
    let pay_p_f = billing::env_filter("p", is_prod);
    let eff_total = billing::effective_total_sql("i", is_prod);
    let paid_sum = billing::paid_sum_sql("i", is_prod);

    let collected_this_month: i64 = sqlx::query_scalar(&format!(
        "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payments \
         WHERE organization_id = $1 AND voided_at IS NULL AND paid_at >= $2 AND paid_at <= $3{pay_f}"
    ))
    .bind(user.org_id)
    .bind(&cur_from)
    .bind(&cur_to)
    .fetch_one(&st.db)
    .await?;

    let collected_prev_month: i64 = sqlx::query_scalar(&format!(
        "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payments \
         WHERE organization_id = $1 AND voided_at IS NULL AND paid_at >= $2 AND paid_at <= $3{pay_f}"
    ))
    .bind(user.org_id)
    .bind(&prev_from)
    .bind(&prev_to)
    .fetch_one(&st.db)
    .await?;

    let expenses_this_month: i64 = sqlx::query_scalar(
        "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM expenses \
         WHERE organization_id = $1 AND spent_at >= $2 AND spent_at <= $3",
    )
    .bind(user.org_id)
    .bind(&cur_from)
    .bind(&cur_to)
    .fetch_one(&st.db)
    .await?;

    let (outstanding_total, overdue_count, overdue_amount): (i64, i64, i64) = sqlx::query_as(&format!(
        "SELECT \
         COALESCE(CAST(SUM(CASE WHEN total > paid THEN total - paid ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN due_date < $2 AND total > paid THEN 1 ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN due_date < $2 AND total > paid THEN total - paid ELSE 0 END) AS BIGINT), 0) \
         FROM ( \
           SELECT {eff_total} AS total, i.due_date, {paid_sum} AS paid \
           FROM invoices i WHERE i.organization_id = $1 AND i.status = 'issued' \
         ) x"
    ))
    .bind(user.org_id)
    .bind(&today)
    .fetch_one(&st.db)
    .await?;

    let (rooms_occupied, rooms_available, rooms_maintenance): (i64, i64, i64) = sqlx::query_as(
        "SELECT \
         COALESCE(CAST(SUM(CASE WHEN r.status = 'occupied' THEN 1 ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN r.status = 'available' THEN 1 ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN r.status = 'maintenance' THEN 1 ELSE 0 END) AS BIGINT), 0) \
         FROM rooms r JOIN properties p ON p.id = r.property_id \
         WHERE p.organization_id = $1 AND p.archived_at IS NULL AND r.archived_at IS NULL",
    )
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    let active_tenants: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM room_assignments a \
         JOIN rooms r ON r.id = a.room_id \
         JOIN properties p ON p.id = r.property_id \
         WHERE p.organization_id = $1 AND a.active = 1",
    )
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    let pending_proofs: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM payment_proofs pr \
         JOIN invoices i ON i.id = pr.invoice_id \
         WHERE i.organization_id = $1 AND pr.status = 'pending'",
    )
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    // Last 6 months series (oldest to newest)
    let mut periods = Vec::with_capacity(6);
    let mut p = cur;
    for _ in 0..6 {
        periods.push(p);
        p = p.prev();
    }
    periods.reverse();

    let mut monthly_series = Vec::with_capacity(6);
    for per in periods {
        let f = per.first_day().format("%Y-%m-%d").to_string();
        let t = per.last_day().format("%Y-%m-%d").to_string();
        let collected: i64 = sqlx::query_scalar(&format!(
            "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM payments \
             WHERE organization_id = $1 AND voided_at IS NULL AND paid_at >= $2 AND paid_at <= $3{pay_f}"
        ))
        .bind(user.org_id)
        .bind(&f)
        .bind(&t)
        .fetch_one(&st.db)
        .await?;
        let billed: i64 = sqlx::query_scalar(
            "SELECT COALESCE(CAST(SUM(total) AS BIGINT), 0) FROM invoices \
             WHERE organization_id = $1 AND period = $2 AND status IN ('issued', 'carried')",
        )
        .bind(user.org_id)
        .bind(per.to_string())
        .fetch_one(&st.db)
        .await?;
        let expenses: i64 = sqlx::query_scalar(
            "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM expenses \
             WHERE organization_id = $1 AND spent_at >= $2 AND spent_at <= $3",
        )
        .bind(user.org_id)
        .bind(&f)
        .bind(&t)
        .fetch_one(&st.db)
        .await?;
        monthly_series.push(json!({
            "period": per.to_string(),
            "label": time::month_name(per.month).chars().take(3).collect::<String>(),
            "full_label": per.label(),
            "collected": collected,
            "billed": billed,
            "expenses": expenses,
        }));
    }

    // Current period invoice status breakdown
    let status_sql = billing::status_sql("$1");
    let breakdown_rows: Vec<(String, i64, i64)> = sqlx::query_as(&format!(
        "SELECT state, COUNT(*), COALESCE(CAST(SUM(total) AS BIGINT), 0) FROM ( \
           SELECT status, total, due_date, paid, {status_sql} AS state FROM ( \
             SELECT i.status, {eff_total} AS total, i.due_date, {paid_sum} AS paid \
             FROM invoices i WHERE i.organization_id = $2 AND i.period = $3 AND i.status NOT IN ('cancelled', 'carried') \
           ) a \
         ) b GROUP BY state"
    ))
    .bind(&today)
    .bind(user.org_id)
    .bind(cur.to_string())
    .fetch_all(&st.db)
    .await?;

    let mut status_map = serde_json::Map::new();
    for key in ["paid", "partial", "unpaid", "overdue", "draft"] {
        status_map.insert(key.into(), json!({ "count": 0, "amount": 0 }));
    }
    for (s, cnt, amt) in breakdown_rows {
        status_map.insert(s, json!({ "count": cnt, "amount": amt }));
    }

    let recent_payments: Vec<RecentPayment> = sqlx::query_as(&format!(
        "SELECT p.id, p.receipt_number, p.invoice_id, i.tenant_name, i.room_number, i.property_name, \
         p.amount, p.paid_at, p.method \
         FROM payments p JOIN invoices i ON i.id = p.invoice_id \
         WHERE p.organization_id = $1 AND p.voided_at IS NULL{pay_p_f} \
         ORDER BY p.paid_at DESC, p.id DESC LIMIT 6"
    ))
    .bind(user.org_id)
    .fetch_all(&st.db)
    .await?;

    let upcoming_deadlines: Vec<DeadlineRow> = sqlx::query_as(&format!(
        "SELECT id, number, tenant_name, room_number, property_name, period, due_date, total, paid, {status_sql} AS state \
         FROM ( \
           SELECT i.id, i.number, i.tenant_name, i.room_number, i.property_name, i.period, i.due_date, \
             {eff_total} AS total, i.status, {paid_sum} AS paid \
           FROM invoices i WHERE i.organization_id = $2 AND i.status = 'issued' \
         ) x WHERE paid < total ORDER BY due_date ASC, id ASC LIMIT 6"
    ))
    .bind(&today)
    .bind(user.org_id)
    .fetch_all(&st.db)
    .await?;

    let recent_activity: Vec<ActivityRow> = sqlx::query_as(
        "SELECT id, action, entity, entity_id, detail, user_name, created_at \
         FROM activity_logs WHERE organization_id = $1 \
         ORDER BY id DESC LIMIT 8",
    )
    .bind(user.org_id)
    .fetch_all(&st.db)
    .await?;

    Ok(Json(json!({
        "period": cur.to_string(),
        "period_label": cur.label(),
        "metrics": {
            "collected_this_month": collected_this_month,
            "collected_prev_month": collected_prev_month,
            "expenses_this_month": expenses_this_month,
            "outstanding_total": outstanding_total,
            "overdue_count": overdue_count,
            "overdue_amount": overdue_amount,
            "rooms_occupied": rooms_occupied,
            "rooms_available": rooms_available,
            "rooms_maintenance": rooms_maintenance,
            "rooms_total": rooms_occupied + rooms_available + rooms_maintenance,
            "active_tenants": active_tenants,
            "pending_proofs": pending_proofs,
        },
        "monthly_series": monthly_series,
        "status_breakdown": status_map,
        "recent_payments": recent_payments,
        "upcoming_deadlines": upcoming_deadlines,
        "recent_activity": recent_activity,
    })))
}

#[derive(Deserialize)]
pub struct SearchParams {
    pub q: Option<String>,
}

pub async fn search(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<SearchParams>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let term = p.q.as_deref().map(str::trim).unwrap_or("");
    if term.chars().count() < 2 {
        return Ok(Json(
            json!({ "properties": [], "rooms": [], "tenants": [], "invoices": [] }),
        ));
    }
    let l = like(term);

    let properties: Vec<(i64, String, Option<String>)> = sqlx::query_as(
        "SELECT id, name, city FROM properties \
         WHERE organization_id = $1 AND archived_at IS NULL AND LOWER(name) LIKE $2 \
         ORDER BY name LIMIT 5",
    )
    .bind(user.org_id)
    .bind(&l)
    .fetch_all(&st.db)
    .await?;

    let rooms: Vec<(i64, i64, String, String, String)> = sqlx::query_as(
        "SELECT r.id, r.property_id, r.number, p.name, r.status \
         FROM rooms r JOIN properties p ON p.id = r.property_id \
         WHERE p.organization_id = $1 AND r.archived_at IS NULL AND LOWER(r.number) LIKE $2 \
         ORDER BY p.name, r.number LIMIT 5",
    )
    .bind(user.org_id)
    .bind(&l)
    .fetch_all(&st.db)
    .await?;

    let tenants: Vec<(i64, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT t.id, t.name, r.number, p.name \
         FROM tenants t \
         LEFT JOIN room_assignments a ON a.tenant_id = t.id AND a.active = 1 \
         LEFT JOIN rooms r ON r.id = a.room_id \
         LEFT JOIN properties p ON p.id = r.property_id \
         WHERE t.organization_id = $1 AND t.archived_at IS NULL \
           AND (LOWER(t.name) LIKE $2 OR LOWER(COALESCE(t.phone, '')) LIKE $2) \
         ORDER BY t.name LIMIT 5",
    )
    .bind(user.org_id)
    .bind(&l)
    .fetch_all(&st.db)
    .await?;

    let invoices: Vec<(i64, String, String, String, i64)> = sqlx::query_as(
        "SELECT id, number, tenant_name, period, total FROM invoices \
         WHERE organization_id = $1 \
           AND (LOWER(number) LIKE $2 OR LOWER(tenant_name) LIKE $2 OR LOWER(room_number) LIKE $2) \
         ORDER BY period DESC, id DESC LIMIT 5",
    )
    .bind(user.org_id)
    .bind(&l)
    .fetch_all(&st.db)
    .await?;

    Ok(Json(json!({
        "properties": properties.into_iter().map(|(id, name, city)| json!({"id": id, "name": name, "city": city})).collect::<Vec<_>>(),
        "rooms": rooms.into_iter().map(|(id, pid, num, pname, status)| json!({"id": id, "property_id": pid, "number": num, "property_name": pname, "status": status})).collect::<Vec<_>>(),
        "tenants": tenants.into_iter().map(|(id, name, room, pname)| json!({"id": id, "name": name, "room_number": room, "property_name": pname})).collect::<Vec<_>>(),
        "invoices": invoices.into_iter().map(|(id, num, tname, period, total)| json!({"id": id, "number": num, "tenant_name": tname, "period": period, "total": total})).collect::<Vec<_>>(),
    })))
}
