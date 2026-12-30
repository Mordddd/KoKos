use super::{ok, opt, ListParams};
use crate::{
    app::AppState,
    audit,
    auth::CurrentUser,
    billing::{self, BillingInput, ChargeMode, Extra, Meter},
    db::{like, Qb, Val},
    error::{AppError, AppResult, Check},
    time::{self, Period},
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Any, Transaction};

#[derive(Serialize, sqlx::FromRow)]
pub struct InvoiceRow {
    pub id: i64,
    pub number: String,
    pub tenant_id: i64,
    pub tenant_name: String,
    pub property_id: i64,
    pub property_name: String,
    pub room_id: i64,
    pub room_number: String,
    pub period: String,
    pub issue_date: String,
    pub due_date: String,
    pub subtotal: i64,
    pub discount: i64,
    pub previous_balance: i64,
    pub total: i64,
    pub paid: i64,
    pub status: String,
    pub state: String,
    pub notes: Option<String>,
    pub cancel_reason: Option<String>,
    pub carried_to_id: Option<i64>,
    pub created_at: String,
    pub organization_id: i64,
}

/// Base view over invoices with effective obligation (including audited adjustments),
/// environment-scoped paid amount, and derived state. `$1` is today.
pub fn invoice_view(is_production: bool) -> String {
    let eff_total = billing::effective_total_sql("i", is_production);
    let paid_sum = billing::paid_sum_sql("i", is_production);
    format!(
        "SELECT * FROM (SELECT y.*, {} AS state FROM (SELECT i.id, i.number, i.tenant_id, i.tenant_name, i.property_id, i.property_name, \
         i.room_id, i.room_number, i.period, i.issue_date, i.due_date, i.subtotal, i.discount, i.previous_balance, \
         {eff_total} AS total, i.status, \
         i.notes, i.cancel_reason, i.carried_to_id, i.created_at, i.organization_id, \
         {paid_sum} AS paid \
         FROM invoices i) y) v",
        billing::status_sql("$1")
    )
}

const STATES: [&str; 7] = [
    "draft",
    "unpaid",
    "partial",
    "paid",
    "overdue",
    "cancelled",
    "carried",
];

pub async fn list(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let mut base = Qb::new("");
    base.args.push(Val::S(time::today_str()));
    base.push(" WHERE v.organization_id = ").bind_i(user.org_id);
    if let Some(period) = p.period.as_deref().and_then(Period::parse) {
        base.push(" AND v.period = ").bind_s(period.to_string());
    }
    if let Some(pid) = p.property_id {
        base.push(" AND v.property_id = ").bind_i(pid);
    }
    if let Some(term) = p.q() {
        let l = like(term);
        base.push(" AND (LOWER(v.number) LIKE ").bind_s(l.clone());
        base.push(" OR LOWER(v.tenant_name) LIKE ")
            .bind_s(l.clone());
        base.push(" OR LOWER(v.room_number) LIKE ").bind_s(l);
        base.push(")");
    }
    let view = invoice_view(st.is_production());

    // Counts per state for the filter tabs, ignoring the state filter itself.
    let counts_q = Qb {
        sql: format!("SELECT v.state, COUNT(*), COALESCE(CAST(SUM(v.total - v.paid) AS BIGINT), 0) FROM ({view}) v {} GROUP BY v.state", base.sql),
        args: base.args.clone(),
    };
    let rows: Vec<(String, i64, i64)> = counts_q.query_as().fetch_all(&st.db).await?;
    let mut counts = serde_json::Map::new();
    let mut all = 0;
    for (s, n, owed) in &rows {
        all += n;
        counts.insert(s.clone(), json!({ "count": n, "outstanding": owed }));
    }
    counts.insert("all".into(), json!({ "count": all }));

    let mut filtered = Qb {
        sql: base.sql.clone(),
        args: base.args.clone(),
    };
    if let Some(s) = p.status.as_deref().filter(|s| STATES.contains(s)) {
        filtered.push(" AND v.state = ").bind_s(s);
    } else if p.status.as_deref() == Some("open") {
        filtered.push(" AND v.state IN ('unpaid', 'partial', 'overdue')");
    }

    let total: i64 = Qb {
        sql: format!("SELECT COUNT(*) FROM ({view}) v {}", filtered.sql),
        args: filtered.args.clone(),
    }
    .query_scalar()
    .fetch_one(&st.db)
    .await?;

    let order = p.order(
        &[
            ("number", "v.number"),
            ("tenant", "v.tenant_name"),
            ("period", "v.period"),
            ("due_date", "v.due_date"),
            ("total", "v.total"),
            ("remaining", "(v.total - v.paid)"),
        ],
        "v.period",
    );
    let mut q = Qb {
        sql: format!(
            "SELECT v.* FROM ({view}) v {} ORDER BY {order}, v.id DESC LIMIT ",
            filtered.sql
        ),
        args: filtered.args,
    };
    q.bind_i(p.per_page());
    q.push(" OFFSET ").bind_i(p.offset());
    let items = q.query_as::<InvoiceRow>().fetch_all(&st.db).await?;
    Ok(Json(
        json!({ "items": items, "total": total, "page": p.page(), "per_page": p.per_page(), "counts": counts }),
    ))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ItemRow {
    pub id: i64,
    pub kind: String,
    pub description: String,
    pub quantity: i64,
    pub unit_price: i64,
    pub amount: i64,
    pub meter_previous: Option<i64>,
    pub meter_current: Option<i64>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct PaymentRow {
    pub id: i64,
    pub receipt_number: String,
    pub amount: i64,
    pub paid_at: String,
    pub method: String,
    pub reference: Option<String>,
    pub notes: Option<String>,
    pub voided_at: Option<String>,
    pub void_reason: Option<String>,
    pub recorded_by_name: Option<String>,
    pub created_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ProofRow {
    pub id: i64,
    pub payment_id: Option<i64>,
    pub original_name: String,
    pub mime: String,
    pub size_bytes: i64,
    pub claimed_amount: Option<i64>,
    pub status: String,
    pub review_note: Option<String>,
    pub uploaded_by_name: Option<String>,
    pub created_at: String,
}

pub async fn load_invoice(st: &AppState, user: &CurrentUser, id: i64) -> AppResult<InvoiceRow> {
    let mut q = Qb::new("");
    q.args.push(Val::S(time::today_str()));
    q.sql = format!(
        "SELECT v.* FROM ({}) v WHERE v.id = ",
        invoice_view(st.is_production())
    );
    q.bind_i(id);
    q.push(" AND v.organization_id = ").bind_i(user.org_id);
    let inv = q
        .query_as::<InvoiceRow>()
        .fetch_optional(&st.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if !user.is_staff() {
        // Tenants only see their own issued invoices.
        let tid = user.tenant()?;
        if inv.tenant_id != tid || inv.status == "draft" {
            return Err(AppError::NotFound);
        }
    }
    Ok(inv)
}

pub async fn detail(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let inv = load_invoice(&st, &user, id).await?;
    let items: Vec<ItemRow> = sqlx::query_as(
        "SELECT id, kind, description, quantity, unit_price, amount, meter_previous, meter_current FROM invoice_items \
         WHERE invoice_id = $1 ORDER BY sort_order, id",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let pay_p_f = billing::env_filter("p", st.is_production());
    let payments: Vec<PaymentRow> = sqlx::query_as(&format!(
        "SELECT p.id, p.receipt_number, p.amount, p.paid_at, p.method, p.reference, p.notes, p.voided_at, p.void_reason, \
         u.name AS recorded_by_name, p.created_at FROM payments p LEFT JOIN users u ON u.id = p.recorded_by \
         WHERE p.invoice_id = $1{pay_p_f} ORDER BY p.paid_at, p.id"
    ))
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let proofs: Vec<ProofRow> = sqlx::query_as(
        "SELECT pr.id, pr.payment_id, pr.original_name, pr.mime, pr.size_bytes, pr.claimed_amount, pr.status, pr.review_note, \
         u.name AS uploaded_by_name, pr.created_at FROM payment_proofs pr LEFT JOIN users u ON u.id = pr.uploaded_by \
         WHERE pr.invoice_id = $1 ORDER BY pr.created_at DESC",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;

    let tenant: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT phone, email FROM tenants WHERE id = $1")
            .bind(inv.tenant_id)
            .fetch_optional(&st.db)
            .await?;
    let org: (String, Option<String>, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT name, phone, address, payment_info FROM organizations WHERE id = $1",
    )
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;
    let carried_from: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, number, period FROM invoices WHERE carried_to_id = $1 ORDER BY period",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let carried_to: Option<(i64, String)> = match inv.carried_to_id {
        Some(cid) => {
            sqlx::query_as("SELECT id, number FROM invoices WHERE id = $1")
                .bind(cid)
                .fetch_optional(&st.db)
                .await?
        }
        None => None,
    };

    let adj_filter = billing::env_filter("", st.is_production());
    let adjustments: Vec<(i64, String, i64, String, String)> = sqlx::query_as(&format!(
        "SELECT id, kind, amount, reason, created_at FROM invoice_adjustments \
         WHERE invoice_id = $1{adj_filter} ORDER BY id DESC"
    ))
    .bind(id)
    .fetch_all(&st.db)
    .await?;

    let mut extra = json!({});
    if user.is_staff() {
        let reminders: Vec<(i64, String, String, String, Option<String>)> = sqlx::query_as(
            "SELECT r.id, r.kind, r.channel, r.created_at, u.name FROM reminders r LEFT JOIN users u ON u.id = r.created_by \
             WHERE r.invoice_id = $1 ORDER BY r.created_at DESC",
        )
        .bind(id)
        .fetch_all(&st.db)
        .await?;
        let activity: Vec<(String, String, Option<String>, String)> = sqlx::query_as(
            "SELECT action, detail, user_name, created_at FROM activity_logs WHERE entity = 'invoice' AND entity_id = $1 ORDER BY id DESC LIMIT 30",
        )
        .bind(id)
        .fetch_all(&st.db)
        .await?;
        extra = json!({
            "reminders": reminders.into_iter().map(|(id, kind, channel, at, by)| json!({"id": id, "kind": kind, "channel": channel, "created_at": at, "by": by})).collect::<Vec<_>>(),
            "activity": activity.into_iter().map(|(action, detail, by, at)| json!({"action": action, "detail": detail, "by": by, "created_at": at})).collect::<Vec<_>>(),
        });
    }

    Ok(Json(json!({
        "invoice": inv,
        "items": items,
        "payments": payments,
        "proofs": proofs,
        "tenant": tenant.map(|(phone, email)| json!({ "phone": phone, "email": email })),
        "organization": { "name": org.0, "phone": org.1, "address": org.2, "payment_info": org.3 },
        "carried_from": carried_from.into_iter().map(|(id, number, period)| json!({"id": id, "number": number, "period": period})).collect::<Vec<_>>(),
        "carried_to": carried_to.map(|(id, number)| json!({"id": id, "number": number})),
        "adjustments": adjustments.into_iter().map(|(id, kind, amount, reason, at)| json!({"id": id, "kind": kind, "amount": amount, "reason": reason, "created_at": at})).collect::<Vec<_>>(),
        "reminders": extra.get("reminders").cloned().unwrap_or(json!([])),
        "activity": extra.get("activity").cloned().unwrap_or(json!([])),
    })))
}

// ---------- Generation ----------

#[derive(Deserialize)]
pub struct GenerateBody {
    pub period: String,
    pub property_id: Option<i64>,
    pub tenant_ids: Option<Vec<i64>>,
    #[serde(default)]
    pub issue: bool,
    #[serde(default)]
    pub carry_balance: bool,
}

#[derive(sqlx::FromRow)]
struct Candidate {
    tenant_id: i64,
    tenant_name: String,
    room_id: i64,
    room_number: String,
    property_id: i64,
    property_name: String,
    rent_amount: i64,
    start_date: String,
    electricity_mode: String,
    electricity_rate: i64,
    water_mode: String,
    water_rate: i64,
    internet_fee: i64,
    due_day: i64,
}

#[derive(Serialize)]
pub struct PlanLine {
    pub tenant_id: i64,
    pub tenant_name: String,
    pub room_id: i64,
    pub room_number: String,
    pub property_id: i64,
    pub property_name: String,
    pub due_date: String,
    pub ok: bool,
    pub reason: Option<String>,
    pub existing_invoice_id: Option<i64>,
    pub result: Option<billing::BillingResult>,
    #[serde(skip)]
    carried_ids: Vec<i64>,
}

async fn plan(
    tx: &mut Transaction<'_, Any>,
    user: &CurrentUser,
    b: &GenerateBody,
    period: Period,
    is_production: bool,
) -> AppResult<Vec<PlanLine>> {
    let mut q = Qb::new(
        "SELECT t.id AS tenant_id, t.name AS tenant_name, r.id AS room_id, r.number AS room_number, p.id AS property_id, \
         p.name AS property_name, a.rent_amount, a.start_date, p.electricity_mode, p.electricity_rate, p.water_mode, p.water_rate, \
         p.internet_fee, p.due_day FROM room_assignments a JOIN tenants t ON t.id = a.tenant_id JOIN rooms r ON r.id = a.room_id \
         JOIN properties p ON p.id = r.property_id WHERE a.active = 1 AND t.archived_at IS NULL AND p.archived_at IS NULL AND p.organization_id = ",
    );
    q.bind_i(user.org_id);
    q.push(" AND a.start_date <= ")
        .bind_s(period.last_day().format("%Y-%m-%d").to_string());
    if let Some(pid) = b.property_id {
        q.push(" AND p.id = ").bind_i(pid);
    }
    if let Some(ids) = b.tenant_ids.as_ref().filter(|v| !v.is_empty()) {
        q.push(" AND t.id IN (");
        for (i, id) in ids.iter().take(500).enumerate() {
            if i > 0 {
                q.push(", ");
            }
            q.bind_i(*id);
        }
        q.push(")");
    }
    q.push(" ORDER BY p.name, LENGTH(r.number), r.number");
    let candidates = q.query_as::<Candidate>().fetch_all(&mut **tx).await?;

    let period_s = period.to_string();
    let mut out = Vec::with_capacity(candidates.len());
    for c in candidates {
        let due = period.day(c.due_day as u32);
        let mut line = PlanLine {
            tenant_id: c.tenant_id,
            tenant_name: c.tenant_name.clone(),
            room_id: c.room_id,
            room_number: c.room_number.clone(),
            property_id: c.property_id,
            property_name: c.property_name.clone(),
            due_date: due.format("%Y-%m-%d").to_string(),
            ok: false,
            reason: None,
            existing_invoice_id: None,
            result: None,
            carried_ids: vec![],
        };
        let existing: Option<(i64, String)> =
            sqlx::query_as("SELECT id, number FROM invoices WHERE tenant_id = $1 AND period = $2 AND status <> 'cancelled'")
                .bind(c.tenant_id)
                .bind(&period_s)
                .fetch_optional(&mut **tx)
                .await?;
        if let Some((eid, num)) = existing {
            line.reason = Some(format!("Sudah ada tagihan {num}"));
            line.existing_invoice_id = Some(eid);
            out.push(line);
            continue;
        }

        let em = ChargeMode::parse(&c.electricity_mode).unwrap_or(ChargeMode::Included);
        let wm = ChargeMode::parse(&c.water_mode).unwrap_or(ChargeMode::Included);
        let meter = |kind: &'static str| {
            let room = c.room_id;
            let p = period_s.clone();
            async move {
                sqlx::query_as::<_, (i64, i64)>(
                    "SELECT previous_reading, current_reading FROM meter_readings WHERE room_id = $1 AND kind = $2 AND period = $3",
                )
                .bind(room)
                .bind(kind)
                .bind(p)
            }
        };
        let electricity_meter = if em == ChargeMode::Metered {
            meter("electricity")
                .await
                .fetch_optional(&mut **tx)
                .await?
                .map(|(p, c)| Meter {
                    previous: p,
                    current: c,
                })
        } else {
            None
        };
        let water_meter = if wm == ChargeMode::Metered {
            meter("water")
                .await
                .fetch_optional(&mut **tx)
                .await?
                .map(|(p, c)| Meter {
                    previous: p,
                    current: c,
                })
        } else {
            None
        };

        let mut previous_balance = 0;
        if b.carry_balance {
            let eff_total = billing::effective_total_sql("i", is_production);
            let paid_sum = billing::paid_sum_sql("i", is_production);
            let open: Vec<(i64, i64)> = sqlx::query_as(&format!(
                "SELECT i.id, {eff_total} - {paid_sum} \
                 FROM invoices i WHERE i.tenant_id = $1 AND i.status = 'issued' AND i.period < $2"
            ))
            .bind(c.tenant_id)
            .bind(&period_s)
            .fetch_all(&mut **tx)
            .await?;
            for (id, owed) in open {
                if owed > 0 {
                    previous_balance += owed;
                    line.carried_ids.push(id);
                }
            }
        }

        let input = BillingInput {
            rent: c.rent_amount,
            electricity_mode: em,
            electricity_rate: c.electricity_rate,
            electricity_meter,
            water_mode: wm,
            water_rate: c.water_rate,
            water_meter,
            internet_fee: c.internet_fee,
            extras: vec![],
            discount: 0,
            previous_balance,
            period_label: period.label(),
        };
        let _ = &c.start_date;
        match billing::compute(&input) {
            Ok(r) => {
                line.ok = true;
                line.result = Some(r);
            }
            Err(e) => line.reason = Some(e.to_string()),
        }
        out.push(line);
    }
    Ok(out)
}

fn parse_generate(b: &GenerateBody) -> AppResult<Period> {
    Period::parse(&b.period).ok_or_else(|| AppError::field("period", "Pilih periode tagihan"))
}

pub async fn preview(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<GenerateBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let period = parse_generate(&b)?;
    let mut tx = st.db.begin().await?;
    let lines = plan(&mut tx, &user, &b, period, st.is_production()).await?;
    tx.rollback().await?;
    let ready: Vec<&PlanLine> = lines.iter().filter(|l| l.ok).collect();
    let total: i64 = ready
        .iter()
        .filter_map(|l| l.result.as_ref())
        .map(|r| r.total)
        .sum();
    Ok(Json(json!({
        "period": period.to_string(),
        "period_label": period.label(),
        "ready_count": ready.len(),
        "total": total,
        "lines": lines,
    })))
}

async fn next_number(
    tx: &mut Transaction<'_, Any>,
    org_id: i64,
    prefix: &str,
    period: Period,
) -> AppResult<i64> {
    let stem = format!("{}-{}-", prefix, period.compact());
    let numbers: Vec<String> = sqlx::query_scalar(
        "SELECT number FROM invoices WHERE organization_id = $1 AND number LIKE $2",
    )
    .bind(org_id)
    .bind(format!("{stem}%"))
    .fetch_all(&mut **tx)
    .await?;
    let max = numbers
        .iter()
        .filter_map(|n| n.strip_prefix(&stem)?.parse::<i64>().ok())
        .max()
        .unwrap_or(0);
    Ok(max + 1)
}

pub async fn generate(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<GenerateBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let period = parse_generate(&b)?;
    let mut tx = crate::db::begin_write_tx(&st.db, st.cfg.is_sqlite()).await?;
    let prefix: String =
        sqlx::query_scalar("SELECT invoice_prefix FROM organizations WHERE id = $1")
            .bind(user.org_id)
            .fetch_one(&mut *tx)
            .await?;
    let lines = plan(&mut tx, &user, &b, period, st.is_production()).await?;
    let mut seq = next_number(&mut tx, user.org_id, &prefix, period).await?;
    let now = time::now_str();
    let today = time::today_str();
    let status = if b.issue { "issued" } else { "draft" };
    let mut created = vec![];
    let mut skipped = vec![];

    for line in &lines {
        let Some(r) = line.result.as_ref().filter(|_| line.ok) else {
            skipped.push(json!({ "tenant_id": line.tenant_id, "tenant_name": line.tenant_name, "room_number": line.room_number, "reason": line.reason }));
            continue;
        };
        let number = format!("{}-{}-{:04}", prefix, period.compact(), seq);
        seq += 1;
        let res = sqlx::query_scalar::<_, i64>(
            "INSERT INTO invoices (organization_id, number, tenant_id, room_id, property_id, period, issue_date, due_date, status, \
             tenant_name, property_name, room_number, subtotal, discount, previous_balance, total, created_by, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19) RETURNING id",
        )
        .bind(user.org_id)
        .bind(&number)
        .bind(line.tenant_id)
        .bind(line.room_id)
        .bind(line.property_id)
        .bind(period.to_string())
        .bind(&today)
        .bind(&line.due_date)
        .bind(status)
        .bind(&line.tenant_name)
        .bind(&line.property_name)
        .bind(&line.room_number)
        .bind(r.subtotal)
        .bind(r.discount)
        .bind(r.previous_balance)
        .bind(r.total)
        .bind(user.id)
        .bind(&now)
        .bind(&now)
        .fetch_one(&mut *tx)
        .await;
        let id = match res {
            Ok(id) => id,
            Err(e) if crate::error::is_unique_violation(&e) => {
                return Err(AppError::conflict(
                    "Tagihan sedang dibuat dari tempat lain. Muat ulang lalu coba lagi",
                ));
            }
            Err(e) => return Err(e.into()),
        };
        insert_items(&mut tx, id, &r.items).await?;
        for cid in &line.carried_ids {
            sqlx::query("UPDATE invoices SET status = 'carried', carried_to_id = $1, updated_at = $2 WHERE id = $3")
                .bind(id)
                .bind(&now)
                .bind(cid)
                .execute(&mut *tx)
                .await?;
            audit::log(
                &mut *tx,
                &user,
                "invoice.carry",
                "invoice",
                *cid,
                format!("Sisa tagihan dipindahkan ke {number}"),
            )
            .await?;
        }
        audit::log(
            &mut *tx,
            &user,
            "invoice.create",
            "invoice",
            id,
            format!(
                "Membuat tagihan {} untuk {} sebesar {}{}",
                number,
                line.tenant_name,
                time::rupiah(r.total),
                if b.issue {
                    ", langsung diterbitkan"
                } else {
                    " sebagai draf"
                }
            ),
        )
        .await?;
        if b.issue {
            audit::notify_tenant(
                &mut *tx,
                user.org_id,
                line.tenant_id,
                "invoice.issued",
                &format!("Tagihan {} terbit", period.label()),
                &format!(
                    "{} jatuh tempo {}",
                    time::rupiah(r.total),
                    time::date_label_str(&line.due_date)
                ),
                &format!("/portal/tagihan/{id}"),
            )
            .await?;
        }
        created.push(json!({ "id": id, "number": number, "tenant_name": line.tenant_name, "total": r.total }));
    }
    tx.commit().await?;
    Ok(Json(json!({ "created": created, "skipped": skipped })))
}

async fn insert_items(
    tx: &mut Transaction<'_, Any>,
    invoice_id: i64,
    items: &[billing::LineItem],
) -> AppResult<()> {
    for (i, it) in items.iter().enumerate() {
        sqlx::query(
            "INSERT INTO invoice_items (invoice_id, kind, description, quantity, unit_price, amount, meter_previous, meter_current, sort_order) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(invoice_id)
        .bind(it.kind)
        .bind(&it.description)
        .bind(it.quantity)
        .bind(it.unit_price)
        .bind(it.amount)
        .bind(it.meter_previous)
        .bind(it.meter_current)
        .bind(i as i64)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

// ---------- Draft editing, issuing, cancelling ----------

#[derive(Deserialize)]
pub struct DraftBody {
    pub due_date: String,
    pub notes: Option<String>,
    pub discount: i64,
    #[serde(default)]
    pub extras: Vec<ExtraBody>,
}

#[derive(Deserialize)]
pub struct ExtraBody {
    pub description: String,
    pub amount: i64,
}

pub async fn update_draft(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<DraftBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let inv = load_invoice(&st, &user, id).await?;
    if inv.status != "draft" {
        return Err(AppError::conflict(
            "Hanya draf yang bisa diubah. Batalkan lalu buat ulang jika perlu",
        ));
    }
    let mut c = Check::new();
    c.when(
        time::parse_date(&b.due_date).is_none(),
        "due_date",
        "Pilih tanggal jatuh tempo",
    );
    c.when(b.discount < 0, "discount", "Diskon tidak boleh negatif");
    c.when(
        b.notes.as_deref().is_some_and(|s| s.chars().count() > 2000),
        "notes",
        "Catatan maksimal 2000 karakter",
    );
    c.when(
        b.extras.len() > 50,
        "extras",
        "Maksimal 50 baris biaya tambahan",
    );
    for (i, e) in b.extras.iter().enumerate() {
        c.when(
            e.description.trim().is_empty(),
            &format!("extras.{i}.description"),
            "Isi keterangan biaya",
        );
        c.when(
            e.description.chars().count() > 200,
            &format!("extras.{i}.description"),
            "Keterangan biaya maksimal 200 karakter",
        );
        c.when(
            e.amount <= 0,
            &format!("extras.{i}.amount"),
            "Nominal harus lebih dari Rp0",
        );
    }
    c.finish()?;

    let mut tx = crate::db::begin_write_tx(&st.db, st.cfg.is_sqlite()).await?;
    if !crate::db::lock_invoice(&mut tx, st.cfg.is_sqlite(), id).await? {
        return Err(AppError::NotFound);
    }
    let locked_status: String = sqlx::query_scalar("SELECT status FROM invoices WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if locked_status != "draft" {
        return Err(AppError::conflict(
            "Hanya draf yang bisa diubah. Batalkan lalu buat ulang jika perlu",
        ));
    }
    let items: Vec<ItemRow> = sqlx::query_as(
        "SELECT id, kind, description, quantity, unit_price, amount, meter_previous, meter_current FROM invoice_items WHERE invoice_id = $1 ORDER BY sort_order, id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    // Keep the snapshot lines (rent, utilities, carried balance) and replace extra charges.
    let kept: Vec<billing::LineItem> = items
        .iter()
        .filter(|i| i.kind != "other")
        .map(|i| billing::LineItem {
            kind: match i.kind.as_str() {
                "rent" => "rent",
                "electricity" => "electricity",
                "water" => "water",
                "internet" => "internet",
                _ => "previous_balance",
            },
            description: i.description.clone(),
            quantity: i.quantity,
            unit_price: i.unit_price,
            amount: i.amount,
            meter_previous: i.meter_previous,
            meter_current: i.meter_current,
        })
        .collect();
    let extras: Vec<Extra> = b
        .extras
        .iter()
        .map(|e| Extra {
            description: e.description.trim().into(),
            amount: e.amount,
        })
        .collect();
    let mut lines: Vec<billing::LineItem> = kept
        .iter()
        .filter(|i| i.kind != "previous_balance")
        .cloned()
        .collect();
    lines.extend(extras.iter().map(|e| billing::LineItem {
        kind: "other",
        description: e.description.clone(),
        quantity: 1,
        unit_price: e.amount,
        amount: e.amount,
        meter_previous: None,
        meter_current: None,
    }));
    let subtotal: i64 = lines.iter().map(|l| l.amount).sum();
    lines.extend(
        kept.iter()
            .filter(|i| i.kind == "previous_balance")
            .cloned(),
    );
    let gross = subtotal + inv.previous_balance;
    if b.discount > gross {
        return Err(AppError::field("discount", "Diskon melebihi total tagihan"));
    }
    let total = gross - b.discount;

    sqlx::query("DELETE FROM invoice_items WHERE invoice_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    insert_items(&mut tx, id, &lines).await?;
    let updated = sqlx::query("UPDATE invoices SET due_date = $1, notes = $2, discount = $3, subtotal = $4, total = $5, updated_at = $6 WHERE id = $7 AND status = 'draft'")
        .bind(b.due_date.trim())
        .bind(opt(&b.notes))
        .bind(b.discount)
        .bind(subtotal)
        .bind(total)
        .bind(time::now_str())
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if updated == 0 {
        return Err(AppError::conflict(
            "Hanya draf yang bisa diubah. Batalkan lalu buat ulang jika perlu",
        ));
    }
    audit::log(
        &mut *tx,
        &user,
        "invoice.update",
        "invoice",
        id,
        format!(
            "Mengubah draf: total {} menjadi {}",
            time::rupiah(inv.total),
            time::rupiah(total)
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "total": total })))
}

pub async fn issue(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<super::Ok>> {
    user.staff()?;
    let inv = load_invoice(&st, &user, id).await?;
    if inv.status != "draft" {
        return Err(AppError::conflict("Tagihan ini sudah diterbitkan"));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("UPDATE invoices SET status = 'issued', issue_date = $1, updated_at = $2 WHERE id = $3 AND status = 'draft'")
        .bind(time::today_str())
        .bind(time::now_str())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::log(
        &mut *tx,
        &user,
        "invoice.issue",
        "invoice",
        id,
        format!("Menerbitkan tagihan {}", inv.number),
    )
    .await?;
    let p = Period::parse(&inv.period)
        .map(|p| p.label())
        .unwrap_or(inv.period.clone());
    audit::notify_tenant(
        &mut *tx,
        user.org_id,
        inv.tenant_id,
        "invoice.issued",
        &format!("Tagihan {p} terbit"),
        &format!(
            "{} jatuh tempo {}",
            time::rupiah(inv.total),
            time::date_label_str(&inv.due_date)
        ),
        &format!("/portal/tagihan/{id}"),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

#[derive(Deserialize)]
pub struct CancelBody {
    pub reason: String,
}

pub async fn cancel(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<CancelBody>,
) -> AppResult<Json<super::Ok>> {
    let inv = load_invoice(&st, &user, id).await?;
    // Staff may discard drafts; cancelling an issued invoice is the owner's call.
    if inv.status == "draft" {
        user.staff()?;
    } else {
        user.owner()?;
    }
    if b.reason.trim().is_empty() {
        return Err(AppError::field("reason", "Tuliskan alasan pembatalan"));
    }
    if b.reason.chars().count() > 500 {
        return Err(AppError::field(
            "reason",
            "Alasan pembatalan maksimal 500 karakter",
        ));
    }
    if inv.status == "cancelled" || inv.status == "carried" {
        return Err(AppError::conflict("Tagihan ini tidak bisa dibatalkan"));
    }
    if inv.paid > 0 {
        return Err(AppError::conflict(
            "Tagihan sudah punya pembayaran. Batalkan pembayarannya terlebih dahulu",
        ));
    }
    let mut tx = crate::db::begin_write_tx(&st.db, st.cfg.is_sqlite()).await?;
    if !crate::db::lock_invoice(&mut tx, st.cfg.is_sqlite(), id).await? {
        return Err(AppError::NotFound);
    }
    let locked_status: String = sqlx::query_scalar("SELECT status FROM invoices WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if locked_status == "cancelled" || locked_status == "carried" {
        return Err(AppError::conflict("Tagihan ini tidak bisa dibatalkan"));
    }
    let paid_sql = billing::paid_sum_sql("i", st.is_production());
    let locked_paid: i64 = sqlx::query_scalar(&format!(
        "SELECT {paid_sql} FROM invoices i WHERE i.id = $1"
    ))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if locked_paid > 0 {
        return Err(AppError::conflict(
            "Tagihan sudah punya pembayaran. Batalkan pembayarannya terlebih dahulu",
        ));
    }
    let active_attempts: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM payment_attempts WHERE invoice_id = $1 AND status IN ('created', 'pending')",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if active_attempts > 0 {
        return Err(AppError::conflict("Masih ada transaksi pembayaran online aktif untuk tagihan ini. Batalkan transaksi tersebut terlebih dahulu"));
    }
    sqlx::query("UPDATE invoices SET status = 'cancelled', cancel_reason = $1, updated_at = $2 WHERE id = $3")
        .bind(b.reason.trim())
        .bind(time::now_str())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    // Balances that were carried into this invoice become payable again on their own invoices.
    sqlx::query("UPDATE invoices SET status = 'issued', carried_to_id = NULL, updated_at = $1 WHERE carried_to_id = $2")
        .bind(time::now_str())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::log(
        &mut *tx,
        &user,
        "invoice.cancel",
        "invoice",
        id,
        format!("Membatalkan tagihan {}: {}", inv.number, b.reason.trim()),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}
