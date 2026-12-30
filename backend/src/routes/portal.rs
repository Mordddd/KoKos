use super::tenants::{invoice_brief_sql, InvoiceBrief, PaymentBrief};
use crate::{app::AppState, auth::CurrentUser, error::AppResult, time};
use axum::{extract::State, Json};
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Serialize, sqlx::FromRow)]
struct PortalTenant {
    id: i64,
    name: String,
    phone: Option<String>,
    email: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
struct ActiveRoom {
    room_number: String,
    floor: i64,
    property_name: String,
    property_address: Option<String>,
    property_city: Option<String>,
    rent_amount: i64,
    start_date: String,
    due_day: i64,
}

#[derive(Serialize, sqlx::FromRow)]
struct PortalProof {
    id: i64,
    invoice_id: i64,
    invoice_number: String,
    original_name: String,
    claimed_amount: Option<i64>,
    status: String,
    review_note: Option<String>,
    created_at: String,
}

pub async fn home(State(st): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    let tid = user.tenant()?;

    let tenant: PortalTenant = sqlx::query_as(
        "SELECT id, name, phone, email FROM tenants WHERE id = $1 AND organization_id = $2",
    )
    .bind(tid)
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    let room: Option<ActiveRoom> = sqlx::query_as(
        "SELECT r.number AS room_number, r.floor, p.name AS property_name, p.address AS property_address, \
         p.city AS property_city, a.rent_amount, a.start_date, p.due_day \
         FROM room_assignments a \
         JOIN rooms r ON r.id = a.room_id \
         JOIN properties p ON p.id = r.property_id \
         WHERE a.tenant_id = $1 AND a.active = 1",
    )
    .bind(tid)
    .fetch_optional(&st.db)
    .await?;

    let org: (String, Option<String>, Option<String>) =
        sqlx::query_as("SELECT name, phone, payment_info FROM organizations WHERE id = $1")
            .bind(user.org_id)
            .fetch_one(&st.db)
            .await?;

    let is_prod = st.is_production();
    let invoices: Vec<InvoiceBrief> = sqlx::query_as(&invoice_brief_sql(
        "i.tenant_id = $2 AND i.status IN ('issued', 'carried')",
        is_prod,
    ))
    .bind(time::today_str())
    .bind(tid)
    .fetch_all(&st.db)
    .await?;

    let pay_f = crate::billing::env_filter("p", is_prod);
    let payments: Vec<PaymentBrief> = sqlx::query_as(&format!(
        "SELECT p.id, p.receipt_number, p.invoice_id, i.number AS invoice_number, i.period, \
         p.amount, p.paid_at, p.method, p.voided_at \
         FROM payments p JOIN invoices i ON i.id = p.invoice_id \
         WHERE i.tenant_id = $1 AND p.voided_at IS NULL{pay_f} \
         ORDER BY p.paid_at DESC, p.id DESC"
    ))
    .bind(tid)
    .fetch_all(&st.db)
    .await?;

    let proofs: Vec<PortalProof> = sqlx::query_as(
        "SELECT pr.id, pr.invoice_id, i.number AS invoice_number, pr.original_name, \
         pr.claimed_amount, pr.status, pr.review_note, pr.created_at \
         FROM payment_proofs pr JOIN invoices i ON i.id = pr.invoice_id \
         WHERE i.tenant_id = $1 ORDER BY pr.created_at DESC LIMIT 20",
    )
    .bind(tid)
    .fetch_all(&st.db)
    .await?;

    let mut current_invoices = vec![];
    let mut past_invoices = vec![];
    let mut outstanding = 0i64;
    let mut overdue_count = 0i64;
    for inv in invoices {
        let is_open = matches!(inv.state.as_str(), "unpaid" | "partial" | "overdue");
        if is_open {
            outstanding += (inv.total - inv.paid).max(0);
            if inv.state == "overdue" {
                overdue_count += 1;
            }
            current_invoices.push(inv);
        } else {
            past_invoices.push(inv);
        }
    }
    let total_paid: i64 = payments.iter().map(|p| p.amount).sum();

    Ok(Json(json!({
        "tenant": tenant,
        "room": room,
        "organization": {
            "name": org.0,
            "phone": org.1,
            "payment_info": org.2,
        },
        "summary": {
            "outstanding": outstanding,
            "overdue_count": overdue_count,
            "total_paid": total_paid,
        },
        "current_invoices": current_invoices,
        "past_invoices": past_invoices,
        "payments": payments,
        "proofs": proofs,
    })))
}
