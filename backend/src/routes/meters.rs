use crate::{
    app::AppState,
    audit,
    auth::CurrentUser,
    error::{AppError, AppResult, Check},
    time::{self, Period},
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize)]
pub struct SheetParams {
    pub period: Option<String>,
}

#[derive(sqlx::FromRow, Serialize)]
struct PropModes {
    id: i64,
    name: String,
    electricity_mode: String,
    electricity_rate: i64,
    water_mode: String,
    water_rate: i64,
}

#[derive(sqlx::FromRow)]
struct RoomMini {
    id: i64,
    number: String,
    floor: i64,
    status: String,
    tenant_name: Option<String>,
}

#[derive(sqlx::FromRow)]
struct ReadingRow {
    previous_reading: i64,
    current_reading: i64,
    is_correction: i64,
    correction_note: Option<String>,
    created_at: String,
}

pub async fn sheet(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(property_id): Path<i64>,
    Query(params): Query<SheetParams>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let period = params
        .period
        .as_deref()
        .and_then(Period::parse)
        .unwrap_or_else(Period::current);
    let period_s = period.to_string();

    let prop: PropModes = sqlx::query_as(
        "SELECT id, name, electricity_mode, electricity_rate, water_mode, water_rate \
         FROM properties WHERE id = $1 AND organization_id = $2 AND archived_at IS NULL",
    )
    .bind(property_id)
    .bind(user.org_id)
    .fetch_optional(&st.db)
    .await?
    .ok_or(AppError::NotFound)?;

    let rooms: Vec<RoomMini> = sqlx::query_as(
        "SELECT r.id, r.number, r.floor, r.status, t.name AS tenant_name \
         FROM rooms r \
         LEFT JOIN room_assignments a ON a.room_id = r.id AND a.active = 1 \
         LEFT JOIN tenants t ON t.id = a.tenant_id \
         WHERE r.property_id = $1 AND r.archived_at IS NULL \
         ORDER BY r.floor, LENGTH(r.number), r.number",
    )
    .bind(property_id)
    .fetch_all(&st.db)
    .await?;

    let mut rows = Vec::with_capacity(rooms.len());
    for room in rooms {
        let electricity = load_slot(&st, room.id, "electricity", &period_s).await?;
        let water = load_slot(&st, room.id, "water", &period_s).await?;
        rows.push(json!({
            "room_id": room.id,
            "room_number": room.number,
            "floor": room.floor,
            "status": room.status,
            "tenant_name": room.tenant_name,
            "electricity": electricity,
            "water": water,
        }));
    }

    Ok(Json(json!({
        "property": prop,
        "period": period_s,
        "period_label": period.label(),
        "rooms": rows,
    })))
}

async fn load_slot(st: &AppState, room_id: i64, kind: &str, period_s: &str) -> AppResult<Value> {
    let current: Option<ReadingRow> = sqlx::query_as(
        "SELECT previous_reading, current_reading, is_correction, correction_note, created_at \
         FROM meter_readings WHERE room_id = $1 AND kind = $2 AND period = $3",
    )
    .bind(room_id)
    .bind(kind)
    .bind(period_s)
    .fetch_optional(&st.db)
    .await?;

    let last_prev: Option<i64> = sqlx::query_scalar(
        "SELECT current_reading FROM meter_readings \
         WHERE room_id = $1 AND kind = $2 AND period < $3 \
         ORDER BY period DESC LIMIT 1",
    )
    .bind(room_id)
    .bind(kind)
    .bind(period_s)
    .fetch_optional(&st.db)
    .await?;

    match current {
        Some(r) => Ok(json!({
            "recorded": true,
            "previous_reading": r.previous_reading,
            "current_reading": r.current_reading,
            "usage": r.current_reading - r.previous_reading,
            "is_correction": r.is_correction == 1,
            "correction_note": r.correction_note,
            "suggested_previous": last_prev.unwrap_or(r.previous_reading),
            "updated_at": r.created_at,
        })),
        None => Ok(json!({
            "recorded": false,
            "previous_reading": last_prev.unwrap_or(0),
            "current_reading": Value::Null,
            "usage": Value::Null,
            "is_correction": false,
            "correction_note": Value::Null,
            "suggested_previous": last_prev.unwrap_or(0),
            "updated_at": Value::Null,
        })),
    }
}

#[derive(Deserialize)]
pub struct SaveBody {
    pub period: String,
    pub readings: Vec<ReadingInput>,
}

#[derive(Deserialize)]
pub struct ReadingInput {
    pub room_id: i64,
    pub kind: String,
    pub previous_reading: i64,
    pub current_reading: i64,
    #[serde(default)]
    pub is_correction: bool,
    pub correction_note: Option<String>,
}

pub async fn save(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(property_id): Path<i64>,
    Json(b): Json<SaveBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let period = Period::parse(&b.period)
        .ok_or_else(|| AppError::field("period", "Pilih periode pencatatan"))?;
    let period_s = period.to_string();

    let exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM properties WHERE id = $1 AND organization_id = $2 AND archived_at IS NULL",
    )
    .bind(property_id)
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;
    if exists == 0 {
        return Err(AppError::NotFound);
    }

    if b.readings.is_empty() {
        return Err(AppError::bad("Belum ada angka meteran untuk disimpan"));
    }

    let mut c = Check::new();
    for (idx, r) in b.readings.iter().enumerate() {
        let p = format!("readings.{idx}");
        c.when(
            r.kind != "electricity" && r.kind != "water",
            &format!("{p}.kind"),
            "Jenis meteran tidak valid",
        );
        c.when(
            r.previous_reading < 0 || r.current_reading < 0,
            &format!("{p}.current_reading"),
            "Angka meteran tidak boleh negatif",
        );
        if r.current_reading < r.previous_reading {
            if !r.is_correction {
                c.add(
                    &format!("{p}.current_reading"),
                    "Angka sekarang lebih kecil dari sebelumnya. Aktifkan koreksi jika meteran diganti",
                );
            } else if r
                .correction_note
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                c.add(
                    &format!("{p}.correction_note"),
                    "Tuliskan alasan koreksi meteran",
                );
            }
        }
    }
    c.finish()?;

    let mut tx = st.db.begin().await?;
    let now = time::now_str();
    let mut saved = 0i64;

    for r in &b.readings {
        let room_num: Option<String> = sqlx::query_scalar(
            "SELECT number FROM rooms WHERE id = $1 AND property_id = $2 AND archived_at IS NULL",
        )
        .bind(r.room_id)
        .bind(property_id)
        .fetch_optional(&mut *tx)
        .await?;
        let room_num = room_num
            .ok_or_else(|| AppError::bad("Ada kamar yang tidak sesuai dengan properti ini"))?;

        let existing_id: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM meter_readings WHERE room_id = $1 AND kind = $2 AND period = $3",
        )
        .bind(r.room_id)
        .bind(&r.kind)
        .bind(&period_s)
        .fetch_optional(&mut *tx)
        .await?;

        let corr = if r.is_correction && r.current_reading < r.previous_reading {
            1i64
        } else {
            if r.is_correction {
                1
            } else {
                0
            }
        };
        let note = r
            .correction_note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        match existing_id {
            Some(rid) => {
                sqlx::query(
                    "UPDATE meter_readings SET previous_reading = $1, current_reading = $2, \
                     is_correction = $3, correction_note = $4, recorded_by = $5, created_at = $6 \
                     WHERE id = $7",
                )
                .bind(r.previous_reading)
                .bind(r.current_reading)
                .bind(corr)
                .bind(note)
                .bind(user.id)
                .bind(&now)
                .bind(rid)
                .execute(&mut *tx)
                .await?;
            }
            None => {
                sqlx::query(
                    "INSERT INTO meter_readings (room_id, kind, period, previous_reading, current_reading, \
                     is_correction, correction_note, recorded_by, created_at) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
                )
                .bind(r.room_id)
                .bind(&r.kind)
                .bind(&period_s)
                .bind(r.previous_reading)
                .bind(r.current_reading)
                .bind(corr)
                .bind(note)
                .bind(user.id)
                .bind(&now)
                .execute(&mut *tx)
                .await?;
            }
        }
        let kind_label = if r.kind == "electricity" {
            "listrik"
        } else {
            "air"
        };
        let detail = if corr == 1 {
            format!(
                "Koreksi meteran {kind_label} kamar {room_num} ({}): {} -> {} ({})",
                period.label(),
                r.previous_reading,
                r.current_reading,
                note.unwrap_or("koreksi")
            )
        } else {
            format!(
                "Mencatat meteran {kind_label} kamar {room_num} ({}): {} -> {}",
                period.label(),
                r.previous_reading,
                r.current_reading
            )
        };
        audit::log(&mut *tx, &user, "meter.save", "room", r.room_id, detail).await?;
        saved += 1;
    }

    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "saved": saved })))
}
