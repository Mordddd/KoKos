use super::{ok, opt, ListParams};
use crate::{
    app::AppState,
    audit,
    auth::CurrentUser,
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

const CATEGORIES: [&str; 7] = [
    "maintenance",
    "electricity",
    "water",
    "internet",
    "cleaning",
    "tax",
    "other",
];

#[derive(Serialize, sqlx::FromRow)]
pub struct ExpenseRow {
    pub id: i64,
    pub property_id: Option<i64>,
    pub property_name: Option<String>,
    pub category: String,
    pub description: String,
    pub amount: i64,
    pub spent_at: String,
    pub notes: Option<String>,
    pub recorded_by_name: Option<String>,
    pub created_at: String,
}

#[derive(Deserialize, Default)]
pub struct ExpenseParams {
    pub q: Option<String>,
    pub category: Option<String>,
    pub property_id: Option<i64>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

pub async fn list(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ExpenseParams>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let lp = ListParams {
        page: p.page,
        per_page: p.per_page,
        ..Default::default()
    };

    let mut w = Qb::new(" WHERE e.organization_id = ");
    w.bind_i(user.org_id);
    if let Some(cat) = p.category.as_deref().filter(|c| CATEGORIES.contains(c)) {
        w.push(" AND e.category = ").bind_s(cat);
    }
    if let Some(pid) = p.property_id {
        w.push(" AND e.property_id = ").bind_i(pid);
    }
    if let Some(from) = p.from.as_deref().filter(|s| time::parse_date(s).is_some()) {
        w.push(" AND e.spent_at >= ").bind_s(from);
    }
    if let Some(to) = p.to.as_deref().filter(|s| time::parse_date(s).is_some()) {
        w.push(" AND e.spent_at <= ").bind_s(to);
    }
    if let Some(term) = p.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let l = like(term);
        w.push(" AND (LOWER(e.description) LIKE ").bind_s(l.clone());
        w.push(" OR LOWER(COALESCE(e.notes, '')) LIKE ").bind_s(l);
        w.push(")");
    }

    let (total, total_amount): (i64, i64) = Qb {
        sql: format!(
            "SELECT COUNT(*), COALESCE(CAST(SUM(e.amount) AS BIGINT), 0) FROM expenses e{}",
            w.sql
        ),
        args: w.args.clone(),
    }
    .query_as()
    .fetch_one(&st.db)
    .await?;

    let mut q = Qb {
        sql: format!(
            "SELECT e.id, e.property_id, p.name AS property_name, e.category, e.description, \
             e.amount, e.spent_at, e.notes, u.name AS recorded_by_name, e.created_at \
             FROM expenses e \
             LEFT JOIN properties p ON p.id = e.property_id \
             LEFT JOIN users u ON u.id = e.recorded_by{} \
             ORDER BY e.spent_at DESC, e.id DESC LIMIT ",
            w.sql
        ),
        args: w.args,
    };
    q.bind_i(lp.per_page());
    q.push(" OFFSET ").bind_i(lp.offset());
    let items = q.query_as::<ExpenseRow>().fetch_all(&st.db).await?;

    Ok(Json(json!({
        "items": items,
        "total": total,
        "total_amount": total_amount,
        "page": lp.page(),
        "per_page": lp.per_page(),
    })))
}

#[derive(Deserialize)]
pub struct ExpenseBody {
    pub property_id: Option<i64>,
    pub category: String,
    pub description: String,
    pub amount: i64,
    pub spent_at: String,
    pub notes: Option<String>,
}

fn validate(b: &ExpenseBody) -> AppResult<()> {
    let mut c = Check::new();
    c.when(
        !CATEGORIES.contains(&b.category.as_str()),
        "category",
        "Pilih kategori pengeluaran",
    );
    c.require("description", &b.description, "Isi keterangan pengeluaran");
    c.when(b.amount <= 0, "amount", "Nominal harus lebih dari Rp0");
    c.when(
        time::parse_date(&b.spent_at).is_none(),
        "spent_at",
        "Pilih tanggal pengeluaran",
    );
    c.finish()
}

pub async fn create(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<ExpenseBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    validate(&b)?;
    if let Some(pid) = b.property_id {
        let ok: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM properties WHERE id = $1 AND organization_id = $2",
        )
        .bind(pid)
        .bind(user.org_id)
        .fetch_one(&st.db)
        .await?;
        if ok == 0 {
            return Err(AppError::field("property_id", "Properti tidak ditemukan"));
        }
    }
    let mut tx = st.db.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO expenses (organization_id, property_id, category, description, amount, spent_at, notes, recorded_by, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(user.org_id)
    .bind(b.property_id)
    .bind(&b.category)
    .bind(b.description.trim())
    .bind(b.amount)
    .bind(b.spent_at.trim())
    .bind(opt(&b.notes))
    .bind(user.id)
    .bind(time::now_str())
    .fetch_one(&mut *tx)
    .await?;

    audit::log(
        &mut *tx,
        &user,
        "expense.create",
        "expense",
        id,
        format!(
            "Mencatat pengeluaran {}: {}",
            b.description.trim(),
            time::rupiah(b.amount)
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<ExpenseBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    validate(&b)?;
    if let Some(pid) = b.property_id {
        let ok: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM properties WHERE id = $1 AND organization_id = $2",
        )
        .bind(pid)
        .bind(user.org_id)
        .fetch_one(&st.db)
        .await?;
        if ok == 0 {
            return Err(AppError::field("property_id", "Properti tidak ditemukan"));
        }
    }
    let mut tx = st.db.begin().await?;
    let n = sqlx::query(
        "UPDATE expenses SET property_id = $1, category = $2, description = $3, amount = $4, spent_at = $5, notes = $6 \
         WHERE id = $7 AND organization_id = $8",
    )
    .bind(b.property_id)
    .bind(&b.category)
    .bind(b.description.trim())
    .bind(b.amount)
    .bind(b.spent_at.trim())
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
        "expense.update",
        "expense",
        id,
        format!(
            "Mengubah pengeluaran {}: {}",
            b.description.trim(),
            time::rupiah(b.amount)
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn remove(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<super::Ok>> {
    user.owner()?;
    let mut tx = st.db.begin().await?;
    let row: Option<(String, i64)> = sqlx::query_as(
        "SELECT description, amount FROM expenses WHERE id = $1 AND organization_id = $2",
    )
    .bind(id)
    .bind(user.org_id)
    .fetch_optional(&mut *tx)
    .await?;
    let (desc, amount) = row.ok_or(AppError::NotFound)?;
    sqlx::query("DELETE FROM expenses WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::log(
        &mut *tx,
        &user,
        "expense.delete",
        "expense",
        id,
        format!("Menghapus pengeluaran {desc} ({})", time::rupiah(amount)),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}
