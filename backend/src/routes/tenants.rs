use super::{ok, opt, ListParams, Page};
use crate::{
    app::AppState,
    audit,
    auth::{self, CurrentUser},
    billing,
    db::{like, Qb, Val},
    error::{AppError, AppResult, Check},
    time,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, sqlx::FromRow)]
pub struct TenantRow {
    pub id: i64,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub occupation: Option<String>,
    pub archived_at: Option<String>,
    pub room_id: Option<i64>,
    pub room_number: Option<String>,
    pub property_id: Option<i64>,
    pub property_name: Option<String>,
    pub start_date: Option<String>,
    pub rent_amount: Option<i64>,
    pub outstanding: i64,
    pub overdue: i64,
}

fn tenant_select(is_production: bool) -> String {
    let eff = billing::effective_total_sql("i", is_production);
    let paid = billing::paid_sum_sql("i", is_production);
    format!(
        "SELECT * FROM (SELECT t.id, t.name, t.phone, t.email, t.occupation, t.archived_at, \
        r.id AS room_id, r.number AS room_number, p.id AS property_id, p.name AS property_name, a.start_date, a.rent_amount, \
        COALESCE((SELECT CAST(SUM({eff} - {paid}) AS BIGINT) \
            FROM invoices i WHERE i.tenant_id = t.id AND i.status = 'issued'), 0) AS outstanding, \
        (SELECT COUNT(*) FROM invoices i WHERE i.tenant_id = t.id AND i.status = 'issued' AND i.due_date < $1 \
            AND {eff} > {paid}) AS overdue, \
        t.organization_id \
        FROM tenants t \
        LEFT JOIN room_assignments a ON a.tenant_id = t.id AND a.active = 1 \
        LEFT JOIN rooms r ON r.id = a.room_id \
        LEFT JOIN properties p ON p.id = r.property_id) x"
    )
}

pub async fn list(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<Page<TenantRow>>> {
    user.staff()?;
    let sel = tenant_select(st.is_production());
    let mut q = Qb::new("");
    q.args.push(Val::S(time::today_str()));
    q.push(" WHERE x.organization_id = ").bind_i(user.org_id);
    match p.status.as_deref() {
        Some("archived") => q.push(" AND x.archived_at IS NOT NULL"),
        Some("unassigned") => q.push(" AND x.archived_at IS NULL AND x.room_id IS NULL"),
        Some("owing") => q.push(" AND x.archived_at IS NULL AND x.outstanding > 0"),
        Some("overdue") => q.push(" AND x.archived_at IS NULL AND x.overdue > 0"),
        _ => q.push(" AND x.archived_at IS NULL"),
    };
    if let Some(pid) = p.property_id {
        q.push(" AND x.property_id = ").bind_i(pid);
    }
    if let Some(term) = p.q() {
        let l = like(term);
        q.push(" AND (LOWER(x.name) LIKE ").bind_s(l.clone());
        q.push(" OR LOWER(COALESCE(x.phone, '')) LIKE ")
            .bind_s(l.clone());
        q.push(" OR LOWER(COALESCE(x.room_number, '')) LIKE ")
            .bind_s(l);
        q.push(")");
    }
    let where_sql = q.sql.clone();

    let mut count = Qb {
        sql: format!("SELECT COUNT(*) FROM ({sel}{where_sql}) c"),
        args: q.args.clone(),
    };
    let total: i64 = count.query_scalar().fetch_one(&st.db).await?;
    let _ = &mut count;

    let order = p.order(
        &[
            ("name", "x.name"),
            ("room", "x.room_number"),
            ("property", "x.property_name"),
            ("outstanding", "x.outstanding"),
            ("start_date", "x.start_date"),
        ],
        "x.name",
    );
    let order = if p.sort.is_none() {
        "x.name ASC".to_string()
    } else {
        order
    };
    let mut list = Qb {
        sql: format!("{sel}{where_sql} ORDER BY {order}, x.id LIMIT "),
        args: q.args,
    };
    list.bind_i(p.per_page());
    list.push(" OFFSET ").bind_i(p.offset());
    let items = list.query_as::<TenantRow>().fetch_all(&st.db).await?;
    Ok(Json(Page {
        items,
        total,
        page: p.page(),
        per_page: p.per_page(),
    }))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct TenantFull {
    pub id: i64,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub id_number: Option<String>,
    pub occupation: Option<String>,
    pub emergency_contact: Option<String>,
    pub notes: Option<String>,
    pub archived_at: Option<String>,
    pub created_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AssignmentRow {
    pub id: i64,
    pub room_id: i64,
    pub room_number: String,
    pub property_id: i64,
    pub property_name: String,
    pub start_date: String,
    pub end_date: Option<String>,
    pub rent_amount: i64,
    pub period_months: i64,
    pub active: i64,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct InvoiceBrief {
    pub id: i64,
    pub number: String,
    pub period: String,
    pub due_date: String,
    pub total: i64,
    pub paid: i64,
    pub status: String,
    pub state: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct PaymentBrief {
    pub id: i64,
    pub receipt_number: String,
    pub invoice_id: i64,
    pub invoice_number: String,
    pub period: String,
    pub amount: i64,
    pub paid_at: String,
    pub method: String,
    pub voided_at: Option<String>,
}

pub fn invoice_brief_sql(where_sql: &str, is_production: bool) -> String {
    let eff = billing::effective_total_sql("i", is_production);
    let paid = billing::paid_sum_sql("i", is_production);
    format!(
        "SELECT id, number, period, due_date, total, paid, status, {} AS state FROM (\
         SELECT i.id, i.number, i.period, i.due_date, {eff} AS total, {paid} AS paid, i.status \
         FROM invoices i WHERE {where_sql}) x ORDER BY period DESC, id DESC",
        billing::status_sql("$1")
    )
}

pub async fn detail(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let tenant: TenantFull = sqlx::query_as(
        "SELECT id, name, phone, email, id_number, occupation, emergency_contact, notes, archived_at, created_at \
         FROM tenants WHERE id = $1 AND organization_id = $2",
    )
    .bind(id)
    .bind(user.org_id)
    .fetch_optional(&st.db)
    .await?
    .ok_or(AppError::NotFound)?;

    let assignments: Vec<AssignmentRow> = sqlx::query_as(
        "SELECT a.id, a.room_id, r.number AS room_number, p.id AS property_id, p.name AS property_name, a.start_date, a.end_date, \
         a.rent_amount, a.period_months, a.active FROM room_assignments a JOIN rooms r ON r.id = a.room_id JOIN properties p ON p.id = r.property_id \
         WHERE a.tenant_id = $1 ORDER BY a.active DESC, a.start_date DESC",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;

    let is_prod = st.is_production();
    let invoices: Vec<InvoiceBrief> =
        sqlx::query_as(&invoice_brief_sql("i.tenant_id = $2", is_prod))
            .bind(time::today_str())
            .bind(id)
            .fetch_all(&st.db)
            .await?;

    let pay_f = billing::env_filter("p", is_prod);
    let payments: Vec<PaymentBrief> = sqlx::query_as(&format!(
        "SELECT p.id, p.receipt_number, p.invoice_id, i.number AS invoice_number, i.period, p.amount, p.paid_at, p.method, p.voided_at \
         FROM payments p JOIN invoices i ON i.id = p.invoice_id WHERE i.tenant_id = $1{pay_f} ORDER BY p.paid_at DESC, p.id DESC"
    ))
    .bind(id)
    .fetch_all(&st.db)
    .await?;

    let account: Option<(i64, String, i64, Option<String>)> =
        sqlx::query_as("SELECT id, email, active, last_login_at FROM users WHERE tenant_id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?;

    let live: Vec<&InvoiceBrief> = invoices.iter().filter(|i| i.status == "issued").collect();
    let billed: i64 = live.iter().map(|i| i.total).sum();
    let paid: i64 = live.iter().map(|i| i.paid).sum();
    let late = invoices.iter().filter(|i| i.state == "overdue").count();

    Ok(Json(json!({
        "tenant": tenant,
        "assignments": assignments,
        "invoices": invoices,
        "payments": payments,
        "summary": { "billed": billed, "paid": paid, "outstanding": billed - paid, "overdue_count": late },
        "account": account.map(|(uid, email, active, last)| json!({ "id": uid, "email": email, "active": active == 1, "last_login_at": last })),
    })))
}

#[derive(Deserialize)]
pub struct TenantBody {
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub id_number: Option<String>,
    pub occupation: Option<String>,
    pub emergency_contact: Option<String>,
    pub notes: Option<String>,
    pub assign: Option<AssignBody>,
}

#[derive(Deserialize)]
pub struct AssignBody {
    pub room_id: i64,
    pub start_date: String,
    pub rent_amount: Option<i64>,
    pub period_months: Option<i64>,
}

fn validate_tenant(b: &TenantBody) -> AppResult<()> {
    let mut c = Check::new();
    c.require("name", &b.name, "Nama penyewa wajib diisi");
    if let Some(p) = opt(&b.phone) {
        let digits = p.chars().filter(|c| c.is_ascii_digit()).count();
        c.when(
            !(9..=15).contains(&digits),
            "phone",
            "Nomor HP tidak valid, contoh 0812 3456 7890",
        );
    }
    if let Some(e) = opt(&b.email) {
        c.when(
            !e.contains('@') || !e.contains('.'),
            "email",
            "Format email tidak valid",
        );
    }
    c.finish()
}

pub async fn create(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<TenantBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    validate_tenant(&b)?;
    if let Some(a) = &b.assign {
        validate_assign(a)?;
    }
    let mut tx = st.db.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO tenants (organization_id, name, phone, email, id_number, occupation, emergency_contact, notes, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(user.org_id)
    .bind(b.name.trim())
    .bind(opt(&b.phone))
    .bind(opt(&b.email).map(|e| e.to_lowercase()))
    .bind(opt(&b.id_number))
    .bind(opt(&b.occupation))
    .bind(opt(&b.emergency_contact))
    .bind(opt(&b.notes))
    .bind(time::now_str())
    .fetch_one(&mut *tx)
    .await?;
    audit::log(
        &mut *tx,
        &user,
        "tenant.create",
        "tenant",
        id,
        format!("Menambah penyewa {}", b.name.trim()),
    )
    .await?;
    if let Some(a) = &b.assign {
        do_assign(&mut tx, &user, id, b.name.trim(), a).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<TenantBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    validate_tenant(&b)?;
    let mut tx = st.db.begin().await?;
    let n = sqlx::query(
        "UPDATE tenants SET name = $1, phone = $2, email = $3, id_number = $4, occupation = $5, emergency_contact = $6, notes = $7 \
         WHERE id = $8 AND organization_id = $9",
    )
    .bind(b.name.trim())
    .bind(opt(&b.phone))
    .bind(opt(&b.email).map(|e| e.to_lowercase()))
    .bind(opt(&b.id_number))
    .bind(opt(&b.occupation))
    .bind(opt(&b.emergency_contact))
    .bind(opt(&b.notes))
    .bind(id)
    .bind(user.org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(AppError::NotFound);
    }
    audit::log(
        &mut *tx,
        &user,
        "tenant.update",
        "tenant",
        id,
        format!("Mengubah data penyewa {}", b.name.trim()),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

fn validate_assign(a: &AssignBody) -> AppResult<()> {
    let mut c = Check::new();
    c.when(
        time::parse_date(&a.start_date).is_none(),
        "start_date",
        "Pilih tanggal masuk",
    );
    c.when(
        a.rent_amount.is_some_and(|r| r <= 0),
        "rent_amount",
        "Harga sewa harus lebih dari Rp0",
    );
    c.when(
        a.period_months.is_some_and(|m| !(1..=24).contains(&m)),
        "period_months",
        "Lama sewa antara 1 dan 24 bulan",
    );
    c.finish()
}

async fn do_assign(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    user: &CurrentUser,
    tenant_id: i64,
    tenant_name: &str,
    a: &AssignBody,
) -> AppResult<()> {
    let room: Option<(String, i64, String, String)> = sqlx::query_as(
        "SELECT r.status, r.monthly_rent, r.number, p.name FROM rooms r JOIN properties p ON p.id = r.property_id \
         WHERE r.id = $1 AND p.organization_id = $2 AND r.archived_at IS NULL AND p.archived_at IS NULL",
    )
    .bind(a.room_id)
    .bind(user.org_id)
    .fetch_optional(&mut **tx)
    .await?;
    let (status, rent, number, pname) =
        room.ok_or_else(|| AppError::field("room_id", "Kamar tidak ditemukan"))?;
    if status != "available" {
        return Err(AppError::field(
            "room_id",
            if status == "occupied" {
                "Kamar ini sudah terisi"
            } else {
                "Kamar ini sedang dalam perbaikan"
            },
        ));
    }
    let active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM room_assignments WHERE tenant_id = $1 AND active = 1",
    )
    .bind(tenant_id)
    .fetch_one(&mut **tx)
    .await?;
    if active > 0 {
        return Err(AppError::conflict(
            "Penyewa ini masih menempati kamar lain. Selesaikan sewa lama terlebih dahulu",
        ));
    }
    let rent_amount = a.rent_amount.unwrap_or(rent);
    let res = sqlx::query(
        "INSERT INTO room_assignments (room_id, tenant_id, start_date, rent_amount, period_months, active, created_at) \
         VALUES ($1, $2, $3, $4, $5, 1, $6)",
    )
    .bind(a.room_id)
    .bind(tenant_id)
    .bind(a.start_date.trim())
    .bind(rent_amount)
    .bind(a.period_months.unwrap_or(1))
    .bind(time::now_str())
    .execute(&mut **tx)
    .await;
    if let Err(e) = res {
        if crate::error::is_unique_violation(&e) {
            return Err(AppError::conflict(
                "Kamar atau penyewa ini sudah punya sewa aktif",
            ));
        }
        return Err(e.into());
    }
    sqlx::query("UPDATE rooms SET status = 'occupied' WHERE id = $1")
        .bind(a.room_id)
        .execute(&mut **tx)
        .await?;
    audit::log(
        &mut **tx,
        user,
        "tenant.assign",
        "tenant",
        tenant_id,
        format!(
            "{} masuk ke kamar {} {} mulai {}, sewa {}",
            tenant_name,
            number,
            pname,
            time::date_label_str(&a.start_date),
            time::rupiah(rent_amount)
        ),
    )
    .await?;
    Ok(())
}

async fn tenant_name(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    user: &CurrentUser,
    id: i64,
) -> AppResult<(String, Option<String>)> {
    sqlx::query_as("SELECT name, archived_at FROM tenants WHERE id = $1 AND organization_id = $2")
        .bind(id)
        .bind(user.org_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(AppError::NotFound)
}

pub async fn assign(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(a): Json<AssignBody>,
) -> AppResult<Json<super::Ok>> {
    user.staff()?;
    validate_assign(&a)?;
    let mut tx = st.db.begin().await?;
    let (name, archived) = tenant_name(&mut tx, &user, id).await?;
    if archived.is_some() {
        return Err(AppError::conflict("Penyewa ini sudah diarsipkan"));
    }
    do_assign(&mut tx, &user, id, &name, &a).await?;
    tx.commit().await?;
    Ok(ok())
}

#[derive(Deserialize)]
pub struct CheckoutBody {
    pub end_date: String,
}

pub async fn checkout(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<CheckoutBody>,
) -> AppResult<Json<super::Ok>> {
    user.staff()?;
    let end = time::parse_date(&b.end_date)
        .ok_or_else(|| AppError::field("end_date", "Pilih tanggal keluar"))?;
    let mut tx = st.db.begin().await?;
    let (name, _) = tenant_name(&mut tx, &user, id).await?;
    let a: Option<(i64, i64, String)> = sqlx::query_as(
        "SELECT id, room_id, start_date FROM room_assignments WHERE tenant_id = $1 AND active = 1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (aid, room_id, start) =
        a.ok_or_else(|| AppError::conflict("Penyewa ini tidak sedang menempati kamar"))?;
    if time::parse_date(&start).is_some_and(|s| end < s) {
        return Err(AppError::field(
            "end_date",
            "Tanggal keluar sebelum tanggal masuk",
        ));
    }
    sqlx::query("UPDATE room_assignments SET active = 0, end_date = $1 WHERE id = $2")
        .bind(end.format("%Y-%m-%d").to_string())
        .bind(aid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE rooms SET status = 'available' WHERE id = $1")
        .bind(room_id)
        .execute(&mut *tx)
        .await?;
    audit::log(
        &mut *tx,
        &user,
        "tenant.checkout",
        "tenant",
        id,
        format!("{} keluar per {}", name, time::date_label(end)),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

pub async fn archive(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<super::Ok>> {
    user.owner()?;
    let mut tx = st.db.begin().await?;
    let (name, archived) = tenant_name(&mut tx, &user, id).await?;
    if archived.is_some() {
        return Ok(ok());
    }
    let active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM room_assignments WHERE tenant_id = $1 AND active = 1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if active > 0 {
        return Err(AppError::conflict(
            "Penyewa masih menempati kamar. Catat tanggal keluar terlebih dahulu",
        ));
    }
    let eff = billing::effective_total_sql("i", st.is_production());
    let paid = billing::paid_sum_sql("i", st.is_production());
    let owed: i64 = sqlx::query_scalar(&format!(
        "SELECT COALESCE(CAST(SUM({eff} - {paid}) AS BIGINT), 0) \
         FROM invoices i WHERE i.tenant_id = $1 AND i.status = 'issued'"
    ))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if owed > 0 {
        return Err(AppError::conflict(format!(
            "Penyewa masih punya tagihan {}. Selesaikan atau batalkan tagihannya dulu",
            time::rupiah(owed)
        )));
    }
    sqlx::query("UPDATE tenants SET archived_at = $1 WHERE id = $2")
        .bind(time::now_str())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE users SET active = 0 WHERE tenant_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM sessions WHERE user_id IN (SELECT id FROM users WHERE tenant_id = $1)",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    audit::log(
        &mut *tx,
        &user,
        "tenant.archive",
        "tenant",
        id,
        format!("Mengarsipkan penyewa {name}"),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

#[derive(Deserialize)]
pub struct AccountBody {
    pub email: String,
    pub password: String,
}

/// Creates (or resets) the portal login of a tenant.
pub async fn create_account(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<AccountBody>,
) -> AppResult<Json<super::Ok>> {
    user.staff()?;
    let email = b.email.trim().to_lowercase();
    let mut c = Check::new();
    c.when(!email.contains('@'), "email", "Format email tidak valid");
    c.when(
        b.password.chars().count() < 8,
        "password",
        "Kata sandi minimal 8 karakter",
    );
    c.when(
        b.password.len() > auth::MAX_PASSWORD_LEN,
        "password",
        "Kata sandi maksimal 128 karakter",
    );
    c.finish()?;
    let mut tx = st.db.begin().await?;
    let (name, archived) = tenant_name(&mut tx, &user, id).await?;
    if archived.is_some() {
        return Err(AppError::conflict("Penyewa ini sudah diarsipkan"));
    }
    let hash = auth::hash_password(&b.password)?;
    let existing: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE tenant_id = $1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let res = match existing {
        Some(uid) => {
            let r = sqlx::query("UPDATE users SET email = $1, password_hash = $2, active = 1 WHERE id = $3")
                .bind(&email)
                .bind(&hash)
                .bind(uid)
                .execute(&mut *tx)
                .await;
            if r.is_ok() {
                sqlx::query("DELETE FROM sessions WHERE user_id = $1").bind(uid).execute(&mut *tx).await?;
            }
            r
        }
        None => {
            sqlx::query(
                "INSERT INTO users (organization_id, tenant_id, name, email, password_hash, role, active, created_at) \
                 VALUES ($1, $2, $3, $4, $5, 'tenant', 1, $6)",
            )
            .bind(user.org_id)
            .bind(id)
            .bind(&name)
            .bind(&email)
            .bind(&hash)
            .bind(time::now_str())
            .execute(&mut *tx)
            .await
        }
    };
    if let Err(e) = res {
        if crate::error::is_unique_violation(&e) {
            return Err(AppError::field(
                "email",
                "Email ini sudah dipakai akun lain",
            ));
        }
        return Err(e.into());
    }
    audit::log(
        &mut *tx,
        &user,
        "tenant.account",
        "tenant",
        id,
        format!("Mengatur akun portal untuk {name} ({email})"),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}
