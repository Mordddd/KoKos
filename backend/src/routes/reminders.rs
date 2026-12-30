use super::{ok, ListParams, Page};
use crate::{
    app::AppState,
    audit,
    auth::CurrentUser,
    error::{AppError, AppResult, Check},
    time::{self, Period},
};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(sqlx::FromRow)]
struct CandidateInvoice {
    id: i64,
    number: String,
    tenant_name: String,
    tenant_phone: Option<String>,
    property_name: String,
    room_number: String,
    period: String,
    due_date: String,
    total: i64,
    paid: i64,
    reminder_count: i64,
    last_reminder_at: Option<String>,
}

fn normalize_wa_phone(phone: &str) -> Option<String> {
    let digits: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 9 {
        return None;
    }
    if let Some(rest) = digits.strip_prefix('0') {
        Some(format!("62{rest}"))
    } else if digits.starts_with("62") {
        Some(digits)
    } else if digits.starts_with('8') {
        Some(format!("62{digits}"))
    } else {
        Some(digits)
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub struct ReminderVars<'a> {
    pub name: &'a str,
    pub period_label: &'a str,
    pub amount_label: &'a str,
    pub due_label: &'a str,
    pub room: &'a str,
    pub property: &'a str,
    pub number: &'a str,
}

pub fn render_template(template: &str, vars: &ReminderVars<'_>) -> String {
    template
        .replace("[Nama]", vars.name)
        .replace("[Periode]", vars.period_label)
        .replace("[Nominal]", vars.amount_label)
        .replace("[Tanggal]", vars.due_label)
        .replace("[Kamar]", vars.room)
        .replace("[Properti]", vars.property)
        .replace("[Nomor]", vars.number)
}

pub async fn list(State(st): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.staff()?;
    let (template, upcoming_days): (String, i64) =
        sqlx::query_as("SELECT reminder_template, upcoming_days FROM organizations WHERE id = $1")
            .bind(user.org_id)
            .fetch_one(&st.db)
            .await?;

    let today = time::today();
    let today_s = today.format("%Y-%m-%d").to_string();
    let horizon_s = (today + chrono::Duration::days(upcoming_days.clamp(1, 30)))
        .format("%Y-%m-%d")
        .to_string();

    let eff = crate::billing::effective_total_sql("i", st.is_production());
    let paid = crate::billing::paid_sum_sql("i", st.is_production());
    let rows: Vec<CandidateInvoice> = sqlx::query_as(&format!(
        "SELECT i.id, i.number, i.tenant_name, t.phone AS tenant_phone, i.property_name, i.room_number, \
         i.period, i.due_date, {eff} AS total, \
         {paid} AS paid, \
         (SELECT COUNT(*) FROM reminders r WHERE r.invoice_id = i.id) AS reminder_count, \
         (SELECT MAX(r.created_at) FROM reminders r WHERE r.invoice_id = i.id) AS last_reminder_at \
         FROM invoices i \
         JOIN tenants t ON t.id = i.tenant_id \
         WHERE i.organization_id = $1 AND i.status = 'issued' AND i.due_date <= $2 \
         ORDER BY i.due_date ASC, i.id ASC"
    ))
    .bind(user.org_id)
    .bind(&horizon_s)
    .fetch_all(&st.db)
    .await?;

    let mut items = vec![];
    for r in rows {
        let remaining = r.total - r.paid;
        if remaining <= 0 {
            continue;
        }
        let is_overdue = r.due_date < today_s;
        let kind = if is_overdue { "overdue" } else { "upcoming" };
        let p_label = Period::parse(&r.period)
            .map(|p| p.label())
            .unwrap_or(r.period.clone());
        let amt_label = time::rupiah(remaining);
        let due_label = time::date_label_str(&r.due_date);
        let msg = render_template(
            &template,
            &ReminderVars {
                name: &r.tenant_name,
                period_label: &p_label,
                amount_label: &amt_label,
                due_label: &due_label,
                room: &r.room_number,
                property: &r.property_name,
                number: &r.number,
            },
        );
        let wa_url = r
            .tenant_phone
            .as_deref()
            .and_then(normalize_wa_phone)
            .map(|ph| format!("https://wa.me/{ph}?text={}", urlencode(&msg)));
        let days_diff = time::parse_date(&r.due_date)
            .map(|d| (d - today).num_days())
            .unwrap_or(0);

        items.push(json!({
            "invoice_id": r.id,
            "invoice_number": r.number,
            "tenant_name": r.tenant_name,
            "tenant_phone": r.tenant_phone,
            "property_name": r.property_name,
            "room_number": r.room_number,
            "period": r.period,
            "period_label": p_label,
            "due_date": r.due_date,
            "days_diff": days_diff,
            "remaining": remaining,
            "total": r.total,
            "paid": r.paid,
            "kind": kind,
            "message": msg,
            "whatsapp_url": wa_url,
            "reminder_count": r.reminder_count,
            "last_reminder_at": r.last_reminder_at,
        }));
    }

    Ok(Json(json!({
        "template": template,
        "upcoming_days": upcoming_days,
        "items": items,
    })))
}

#[derive(Deserialize)]
pub struct LogBody {
    pub invoice_id: i64,
    pub kind: String,
    pub channel: String,
    pub message: String,
}

pub async fn log(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<LogBody>,
) -> AppResult<Json<super::Ok>> {
    user.staff()?;
    let mut c = Check::new();
    c.when(
        !["upcoming", "overdue"].contains(&b.kind.as_str()),
        "kind",
        "Jenis pengingat tidak valid",
    );
    c.when(
        !["whatsapp", "copy"].contains(&b.channel.as_str()),
        "channel",
        "Saluran pengingat tidak valid",
    );
    c.require("message", &b.message, "Isi pesan tidak boleh kosong");
    c.finish()?;

    let inv: Option<(String, String)> = sqlx::query_as(
        "SELECT number, tenant_name FROM invoices WHERE id = $1 AND organization_id = $2",
    )
    .bind(b.invoice_id)
    .bind(user.org_id)
    .fetch_optional(&st.db)
    .await?;
    let (number, tenant_name) = inv.ok_or(AppError::NotFound)?;

    let mut tx = st.db.begin().await?;
    sqlx::query(
        "INSERT INTO reminders (invoice_id, kind, channel, message, created_by, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(b.invoice_id)
    .bind(&b.kind)
    .bind(&b.channel)
    .bind(b.message.trim())
    .bind(user.id)
    .bind(time::now_str())
    .execute(&mut *tx)
    .await?;

    let ch = if b.channel == "whatsapp" {
        "membuka tautan WhatsApp"
    } else {
        "menyalin pesan"
    };
    audit::log(
        &mut *tx,
        &user,
        "reminder.prepare",
        "invoice",
        b.invoice_id,
        format!("Menyiapkan pengingat {number} untuk {tenant_name} ({ch})"),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

#[derive(Serialize, sqlx::FromRow)]
pub struct HistoryRow {
    pub id: i64,
    pub invoice_id: i64,
    pub invoice_number: String,
    pub tenant_name: String,
    pub room_number: String,
    pub kind: String,
    pub channel: String,
    pub message: String,
    pub created_by_name: Option<String>,
    pub created_at: String,
}

pub async fn history(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<Page<HistoryRow>>> {
    user.staff()?;
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM reminders r JOIN invoices i ON i.id = r.invoice_id WHERE i.organization_id = $1",
    )
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    let items: Vec<HistoryRow> = sqlx::query_as(
        "SELECT r.id, r.invoice_id, i.number AS invoice_number, i.tenant_name, i.room_number, \
         r.kind, r.channel, r.message, u.name AS created_by_name, r.created_at \
         FROM reminders r \
         JOIN invoices i ON i.id = r.invoice_id \
         LEFT JOIN users u ON u.id = r.created_by \
         WHERE i.organization_id = $1 \
         ORDER BY r.created_at DESC, r.id DESC LIMIT $2 OFFSET $3",
    )
    .bind(user.org_id)
    .bind(p.per_page())
    .bind(p.offset())
    .fetch_all(&st.db)
    .await?;

    Ok(Json(Page {
        items,
        total,
        page: p.page(),
        per_page: p.per_page(),
    }))
}
