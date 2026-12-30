use super::{ok, opt};
use crate::{
    app::AppState,
    audit,
    auth::CurrentUser,
    billing::ChargeMode,
    db::{like, Qb},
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
pub struct PropertyRow {
    pub id: i64,
    pub name: String,
    pub address: Option<String>,
    pub city: Option<String>,
    pub notes: Option<String>,
    pub electricity_mode: String,
    pub electricity_rate: i64,
    pub water_mode: String,
    pub water_rate: i64,
    pub internet_fee: i64,
    pub due_day: i64,
    pub archived_at: Option<String>,
    pub room_count: i64,
    pub occupied: i64,
    pub available: i64,
    pub maintenance: i64,
    pub monthly_rent_roll: i64,
}

const PROPERTY_SELECT: &str = "SELECT p.id, p.name, p.address, p.city, p.notes, p.electricity_mode, p.electricity_rate, \
    p.water_mode, p.water_rate, p.internet_fee, p.due_day, p.archived_at, \
    (SELECT COUNT(*) FROM rooms r WHERE r.property_id = p.id AND r.archived_at IS NULL) AS room_count, \
    (SELECT COUNT(*) FROM rooms r WHERE r.property_id = p.id AND r.archived_at IS NULL AND r.status = 'occupied') AS occupied, \
    (SELECT COUNT(*) FROM rooms r WHERE r.property_id = p.id AND r.archived_at IS NULL AND r.status = 'available') AS available, \
    (SELECT COUNT(*) FROM rooms r WHERE r.property_id = p.id AND r.archived_at IS NULL AND r.status = 'maintenance') AS maintenance, \
    COALESCE((SELECT CAST(SUM(a.rent_amount) AS BIGINT) FROM room_assignments a JOIN rooms r ON r.id = a.room_id \
        WHERE r.property_id = p.id AND a.active = 1), 0) AS monthly_rent_roll \
    FROM properties p";

#[derive(Deserialize)]
pub struct PropertyListParams {
    pub archived: Option<bool>,
}

pub async fn list(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<PropertyListParams>,
) -> AppResult<Json<Vec<PropertyRow>>> {
    user.staff()?;
    let mut q = Qb::new(PROPERTY_SELECT);
    q.push(" WHERE p.organization_id = ").bind_i(user.org_id);
    q.push(if p.archived.unwrap_or(false) {
        " AND p.archived_at IS NOT NULL"
    } else {
        " AND p.archived_at IS NULL"
    });
    q.push(" ORDER BY p.name ASC");
    Ok(Json(q.query_as::<PropertyRow>().fetch_all(&st.db).await?))
}

#[derive(Deserialize)]
pub struct PropertyBody {
    pub name: String,
    pub address: Option<String>,
    pub city: Option<String>,
    pub notes: Option<String>,
    pub electricity_mode: String,
    pub electricity_rate: i64,
    pub water_mode: String,
    pub water_rate: i64,
    pub internet_fee: i64,
    pub due_day: i64,
}

fn validate_property(b: &PropertyBody) -> AppResult<()> {
    let mut c = Check::new();
    c.require("name", &b.name, "Nama properti wajib diisi");
    c.when(b.name.chars().count() > 120, "name", "Nama terlalu panjang");
    c.when(
        ChargeMode::parse(&b.electricity_mode).is_none(),
        "electricity_mode",
        "Pilih cara tagih listrik",
    );
    c.when(
        ChargeMode::parse(&b.water_mode).is_none(),
        "water_mode",
        "Pilih cara tagih air",
    );
    c.when(
        b.electricity_rate < 0,
        "electricity_rate",
        "Tarif tidak boleh negatif",
    );
    c.when(b.water_rate < 0, "water_rate", "Tarif tidak boleh negatif");
    c.when(
        b.internet_fee < 0,
        "internet_fee",
        "Biaya tidak boleh negatif",
    );
    c.when(
        b.electricity_mode != "included" && b.electricity_rate == 0,
        "electricity_rate",
        "Isi tarif listrik",
    );
    c.when(
        b.water_mode != "included" && b.water_rate == 0,
        "water_rate",
        "Isi tarif air",
    );
    c.when(
        !(1..=28).contains(&b.due_day),
        "due_day",
        "Tanggal jatuh tempo antara 1 dan 28",
    );
    c.finish()
}

pub async fn create(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<PropertyBody>,
) -> AppResult<Json<Value>> {
    user.owner()?;
    validate_property(&b)?;
    let mut tx = st.db.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO properties (organization_id, name, address, city, notes, electricity_mode, electricity_rate, \
         water_mode, water_rate, internet_fee, due_day, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) RETURNING id",
    )
    .bind(user.org_id)
    .bind(b.name.trim())
    .bind(opt(&b.address))
    .bind(opt(&b.city))
    .bind(opt(&b.notes))
    .bind(&b.electricity_mode)
    .bind(b.electricity_rate)
    .bind(&b.water_mode)
    .bind(b.water_rate)
    .bind(b.internet_fee)
    .bind(b.due_day)
    .bind(time::now_str())
    .fetch_one(&mut *tx)
    .await?;
    audit::log(
        &mut *tx,
        &user,
        "property.create",
        "property",
        id,
        format!("Menambah properti {}", b.name.trim()),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<PropertyBody>,
) -> AppResult<Json<Value>> {
    user.owner()?;
    validate_property(&b)?;
    let mut tx = st.db.begin().await?;
    let n = sqlx::query(
        "UPDATE properties SET name = $1, address = $2, city = $3, notes = $4, electricity_mode = $5, \
         electricity_rate = $6, water_mode = $7, water_rate = $8, internet_fee = $9, due_day = $10 \
         WHERE id = $11 AND organization_id = $12",
    )
    .bind(b.name.trim())
    .bind(opt(&b.address))
    .bind(opt(&b.city))
    .bind(opt(&b.notes))
    .bind(&b.electricity_mode)
    .bind(b.electricity_rate)
    .bind(&b.water_mode)
    .bind(b.water_rate)
    .bind(b.internet_fee)
    .bind(b.due_day)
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
        "property.update",
        "property",
        id,
        format!(
            "Mengubah properti {}: listrik {} {}, air {} {}, internet {}",
            b.name.trim(),
            b.electricity_mode,
            time::rupiah(b.electricity_rate),
            b.water_mode,
            time::rupiah(b.water_rate),
            time::rupiah(b.internet_fee)
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn archive(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<super::Ok>> {
    user.owner()?;
    let occupied: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM rooms r JOIN properties p ON p.id = r.property_id \
         WHERE p.id = $1 AND p.organization_id = $2 AND r.status = 'occupied'",
    )
    .bind(id)
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;
    if occupied > 0 {
        return Err(AppError::conflict(
            "Masih ada kamar yang terisi. Selesaikan sewa penyewa terlebih dahulu",
        ));
    }
    let mut tx = st.db.begin().await?;
    let n = sqlx::query("UPDATE properties SET archived_at = $1 WHERE id = $2 AND organization_id = $3 AND archived_at IS NULL")
        .bind(time::now_str())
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
        "property.archive",
        "property",
        id,
        "Mengarsipkan properti",
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

/// Permanent delete is only allowed for a property that never produced an invoice.
pub async fn remove(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<super::Ok>> {
    user.owner()?;
    let owned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM properties WHERE id = $1 AND organization_id = $2",
    )
    .bind(id)
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;
    if owned == 0 {
        return Err(AppError::NotFound);
    }
    let used: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM invoices WHERE property_id = $1) + \
         (SELECT COUNT(*) FROM room_assignments a JOIN rooms r ON r.id = a.room_id WHERE r.property_id = $2)",
    )
    .bind(id)
    .bind(id)
    .fetch_one(&st.db)
    .await?;
    if used > 0 {
        return Err(AppError::conflict("Properti ini punya riwayat sewa atau tagihan. Arsipkan saja agar riwayat tetap tersimpan"));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "DELETE FROM meter_readings WHERE room_id IN (SELECT id FROM rooms WHERE property_id = $1)",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM rooms WHERE property_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM properties WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::log(
        &mut *tx,
        &user,
        "property.delete",
        "property",
        id,
        "Menghapus properti",
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

#[derive(Serialize, sqlx::FromRow)]
pub struct RoomRow {
    pub id: i64,
    pub property_id: i64,
    pub property_name: String,
    pub number: String,
    pub floor: i64,
    pub monthly_rent: i64,
    pub status: String,
    pub facilities: String,
    pub notes: Option<String>,
    pub tenant_id: Option<i64>,
    pub tenant_name: Option<String>,
    pub tenant_phone: Option<String>,
    pub assignment_rent: Option<i64>,
    pub start_date: Option<String>,
    pub open_balance: i64,
}

pub fn room_select(today_ph: &str, is_production: bool) -> String {
    let eff = crate::billing::effective_total_sql("i", is_production);
    let paid = crate::billing::paid_sum_sql("i", is_production);
    format!(
        "SELECT r.id, r.property_id, p.name AS property_name, r.number, r.floor, r.monthly_rent, r.status, \
         r.facilities, r.notes, t.id AS tenant_id, t.name AS tenant_name, t.phone AS tenant_phone, \
         a.rent_amount AS assignment_rent, a.start_date, \
         COALESCE((SELECT CAST(SUM({eff} - {paid}) AS BIGINT) \
            FROM invoices i WHERE i.tenant_id = t.id AND i.status = 'issued' AND i.due_date < {today_ph}), 0) AS open_balance \
         FROM rooms r JOIN properties p ON p.id = r.property_id \
         LEFT JOIN room_assignments a ON a.room_id = r.id AND a.active = 1 \
         LEFT JOIN tenants t ON t.id = a.tenant_id"
    )
}

#[derive(Deserialize)]
pub struct RoomParams {
    pub property_id: Option<i64>,
    pub status: Option<String>,
    pub q: Option<String>,
}

pub async fn rooms(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<RoomParams>,
) -> AppResult<Json<Vec<RoomRow>>> {
    user.staff()?;
    let mut q = Qb::new("");
    q.args.push(crate::db::Val::S(time::today_str()));
    q.push(&room_select("$1", st.is_production()));
    q.push(" WHERE p.organization_id = ").bind_i(user.org_id);
    q.push(" AND r.archived_at IS NULL AND p.archived_at IS NULL");
    if let Some(pid) = p.property_id {
        q.push(" AND r.property_id = ").bind_i(pid);
    }
    if let Some(s) = p
        .status
        .as_deref()
        .filter(|s| ["available", "occupied", "maintenance"].contains(s))
    {
        q.push(" AND r.status = ").bind_s(s);
    }
    if let Some(term) = p.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let l = like(term);
        q.push(" AND (LOWER(r.number) LIKE ").bind_s(l.clone());
        q.push(" OR LOWER(COALESCE(t.name, '')) LIKE ").bind_s(l);
        q.push(")");
    }
    q.push(" ORDER BY p.name, r.floor, LENGTH(r.number), r.number");
    Ok(Json(q.query_as::<RoomRow>().fetch_all(&st.db).await?))
}

pub async fn detail(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let mut q = Qb::new(PROPERTY_SELECT);
    q.push(" WHERE p.organization_id = ").bind_i(user.org_id);
    q.push(" AND p.id = ").bind_i(id);
    let property = q
        .query_as::<PropertyRow>()
        .fetch_optional(&st.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let mut rq = Qb::new("");
    rq.args.push(crate::db::Val::S(time::today_str()));
    rq.push(&room_select("$1", st.is_production()));
    rq.push(" WHERE r.property_id = ").bind_i(id);
    rq.push(" AND r.archived_at IS NULL ORDER BY r.floor, LENGTH(r.number), r.number");
    let rooms = rq.query_as::<RoomRow>().fetch_all(&st.db).await?;

    let period = time::Period::current();
    let eff = crate::billing::effective_total_sql("i", st.is_production());
    let paid = crate::billing::paid_sum_sql("i", st.is_production());
    let billed: (i64, i64) = sqlx::query_as(&format!(
        "SELECT COALESCE(CAST(SUM({eff}) AS BIGINT), 0), \
         COALESCE(CAST(SUM({paid}) AS BIGINT), 0) \
         FROM invoices i WHERE i.property_id = $1 AND i.period = $2 AND i.status = 'issued'"
    ))
    .bind(id)
    .bind(period.to_string())
    .fetch_one(&st.db)
    .await?;

    Ok(Json(json!({
        "property": property,
        "rooms": rooms,
        "this_month": { "period": period.to_string(), "billed": billed.0, "collected": billed.1 },
    })))
}

#[derive(Deserialize)]
pub struct RoomBody {
    pub number: String,
    pub floor: Option<i64>,
    pub monthly_rent: i64,
    pub status: Option<String>,
    pub facilities: Option<String>,
    pub notes: Option<String>,
}

fn validate_room(b: &RoomBody) -> AppResult<()> {
    let mut c = Check::new();
    c.require("number", &b.number, "Nomor kamar wajib diisi");
    c.when(
        b.number.trim().chars().count() > 12,
        "number",
        "Nomor kamar maksimal 12 karakter",
    );
    c.when(
        b.monthly_rent <= 0,
        "monthly_rent",
        "Isi harga sewa per bulan",
    );
    if let Some(s) = &b.status {
        c.when(
            !["available", "maintenance"].contains(&s.as_str()),
            "status",
            "Status hanya Tersedia atau Perbaikan",
        );
    }
    c.finish()
}

fn clean_facilities(f: &Option<String>) -> String {
    f.as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take(20)
        .collect::<Vec<_>>()
        .join(", ")
}

async fn owned_property(st: &AppState, user: &CurrentUser, id: i64) -> AppResult<()> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM properties WHERE id = $1 AND organization_id = $2 AND archived_at IS NULL")
        .bind(id)
        .bind(user.org_id)
        .fetch_one(&st.db)
        .await?;
    if n == 0 {
        Err(AppError::NotFound)
    } else {
        Ok(())
    }
}

pub async fn create_room(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(pid): Path<i64>,
    Json(b): Json<RoomBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    validate_room(&b)?;
    owned_property(&st, &user, pid).await?;
    let mut tx = st.db.begin().await?;
    let res = sqlx::query_scalar::<_, i64>(
        "INSERT INTO rooms (property_id, number, floor, monthly_rent, status, facilities, notes, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(pid)
    .bind(b.number.trim())
    .bind(b.floor.unwrap_or(1))
    .bind(b.monthly_rent)
    .bind(b.status.as_deref().unwrap_or("available"))
    .bind(clean_facilities(&b.facilities))
    .bind(opt(&b.notes))
    .bind(time::now_str())
    .fetch_one(&mut *tx)
    .await;
    let id = match res {
        Ok(id) => id,
        Err(e) if crate::error::is_unique_violation(&e) => {
            return Err(AppError::field(
                "number",
                "Nomor kamar ini sudah dipakai di properti yang sama",
            ))
        }
        Err(e) => return Err(e.into()),
    };
    audit::log(
        &mut *tx,
        &user,
        "room.create",
        "room",
        id,
        format!(
            "Menambah kamar {} ({}/bulan)",
            b.number.trim(),
            time::rupiah(b.monthly_rent)
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update_room(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<RoomBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    validate_room(&b)?;
    let current: Option<(String, i64)> = sqlx::query_as(
        "SELECT r.status, r.monthly_rent FROM rooms r JOIN properties p ON p.id = r.property_id \
         WHERE r.id = $1 AND p.organization_id = $2 AND r.archived_at IS NULL",
    )
    .bind(id)
    .bind(user.org_id)
    .fetch_optional(&st.db)
    .await?;
    let (status, old_rent) = current.ok_or(AppError::NotFound)?;
    // Occupied is controlled by tenant assignment, not set by hand.
    let new_status = if status == "occupied" {
        "occupied".to_string()
    } else {
        b.status.clone().unwrap_or(status)
    };
    let mut tx = st.db.begin().await?;
    let res = sqlx::query(
        "UPDATE rooms SET number = $1, floor = $2, monthly_rent = $3, status = $4, facilities = $5, notes = $6 WHERE id = $7",
    )
    .bind(b.number.trim())
    .bind(b.floor.unwrap_or(1))
    .bind(b.monthly_rent)
    .bind(&new_status)
    .bind(clean_facilities(&b.facilities))
    .bind(opt(&b.notes))
    .bind(id)
    .execute(&mut *tx)
    .await;
    match res {
        Ok(_) => {}
        Err(e) if crate::error::is_unique_violation(&e) => {
            return Err(AppError::field(
                "number",
                "Nomor kamar ini sudah dipakai di properti yang sama",
            ))
        }
        Err(e) => return Err(e.into()),
    }
    let mut detail = format!("Mengubah kamar {}", b.number.trim());
    if old_rent != b.monthly_rent {
        detail.push_str(&format!(
            ", sewa {} menjadi {}",
            time::rupiah(old_rent),
            time::rupiah(b.monthly_rent)
        ));
    }
    audit::log(&mut *tx, &user, "room.update", "room", id, detail).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn archive_room(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<super::Ok>> {
    user.owner()?;
    let status: Option<String> = sqlx::query_scalar(
        "SELECT r.status FROM rooms r JOIN properties p ON p.id = r.property_id WHERE r.id = $1 AND p.organization_id = $2 AND r.archived_at IS NULL",
    )
    .bind(id)
    .bind(user.org_id)
    .fetch_optional(&st.db)
    .await?;
    match status.as_deref() {
        None => return Err(AppError::NotFound),
        Some("occupied") => {
            return Err(AppError::conflict(
                "Kamar masih terisi. Selesaikan sewa penyewa terlebih dahulu",
            ))
        }
        _ => {}
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("UPDATE rooms SET archived_at = $1 WHERE id = $2")
        .bind(time::now_str())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::log(
        &mut *tx,
        &user,
        "room.archive",
        "room",
        id,
        "Mengarsipkan kamar",
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}
