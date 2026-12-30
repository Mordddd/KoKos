use super::{ok, opt};
use crate::{
    app::AppState,
    audit,
    auth::{self, CurrentUser},
    error::{AppError, AppResult, Check},
    time,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, sqlx::FromRow)]
pub struct OrgSettings {
    pub id: i64,
    pub name: String,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub invoice_prefix: String,
    pub reminder_template: String,
    pub payment_info: Option<String>,
    pub upcoming_days: i64,
    pub manual_bank_name: Option<String>,
    pub manual_account_holder: Option<String>,
    pub manual_account_number: Option<String>,
    pub manual_instructions: Option<String>,
}

pub async fn get(State(st): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.staff()?;
    let org: OrgSettings = sqlx::query_as(
        "SELECT id, name, phone, address, invoice_prefix, reminder_template, payment_info, upcoming_days, \
         manual_bank_name, manual_account_holder, manual_account_number, manual_instructions \
         FROM organizations WHERE id = $1",
    )
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;
    let pcfg = &st.payment.cfg;
    let mut val = serde_json::to_value(org).unwrap_or(json!({}));
    val["gateway"] = json!({
        "provider": st.payment.provider.name(),
        "environment": pcfg.environment.as_str(),
        "configured": pcfg.is_configured(),
        "signature_key_configured": pcfg.signature_key_configured(),
        "single_merchant_mode": pcfg.single_merchant_mode,
        "enable_qris": pcfg.enable_qris,
        "enable_bank_transfer": pcfg.enable_bank_transfer,
        "enable_manual_transfer": pcfg.enable_manual_transfer,
        "default_expiry_minutes": pcfg.default_expiry_minutes,
    });
    Ok(Json(val))
}

#[derive(Deserialize)]
pub struct SettingsBody {
    pub name: String,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub invoice_prefix: String,
    pub reminder_template: String,
    pub payment_info: Option<String>,
    pub upcoming_days: i64,
    pub manual_bank_name: Option<String>,
    pub manual_account_holder: Option<String>,
    pub manual_account_number: Option<String>,
    pub manual_instructions: Option<String>,
}

pub async fn update(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<SettingsBody>,
) -> AppResult<Json<super::Ok>> {
    user.owner()?;
    let prefix = b.invoice_prefix.trim().to_uppercase();
    let mut c = Check::new();
    c.require("name", &b.name, "Nama usaha kos wajib diisi");
    c.when(
        b.name.chars().count() > 120,
        "name",
        "Nama usaha kos maksimal 120 karakter",
    );
    c.when(
        b.phone.as_deref().is_some_and(|s| s.chars().count() > 40),
        "phone",
        "Nomor telepon maksimal 40 karakter",
    );
    c.when(
        b.address
            .as_deref()
            .is_some_and(|s| s.chars().count() > 500),
        "address",
        "Alamat maksimal 500 karakter",
    );
    c.when(
        prefix.is_empty()
            || prefix.len() > 8
            || !prefix.chars().all(|ch| ch.is_ascii_alphanumeric()),
        "invoice_prefix",
        "Awalan tagihan 1–8 huruf atau angka tanpa spasi",
    );
    c.require(
        "reminder_template",
        &b.reminder_template,
        "Templat pengingat tidak boleh kosong",
    );
    c.when(
        b.reminder_template.chars().count() > 2000,
        "reminder_template",
        "Templat pengingat maksimal 2000 karakter",
    );
    c.when(
        b.payment_info
            .as_deref()
            .is_some_and(|s| s.chars().count() > 1000),
        "payment_info",
        "Info pembayaran maksimal 1000 karakter",
    );
    c.when(
        b.manual_bank_name
            .as_deref()
            .is_some_and(|s| s.chars().count() > 100)
            || b.manual_account_holder
                .as_deref()
                .is_some_and(|s| s.chars().count() > 120)
            || b.manual_account_number
                .as_deref()
                .is_some_and(|s| s.chars().count() > 60)
            || b.manual_instructions
                .as_deref()
                .is_some_and(|s| s.chars().count() > 500),
        "manual_instructions",
        "Informasi transfer manual terlalu panjang",
    );
    c.when(
        !(1..=30).contains(&b.upcoming_days),
        "upcoming_days",
        "Rentang pengingat antara 1 dan 30 hari",
    );
    c.finish()?;

    let mut tx = st.db.begin().await?;
    sqlx::query(
        "UPDATE organizations SET name = $1, phone = $2, address = $3, invoice_prefix = $4, \
         reminder_template = $5, payment_info = $6, upcoming_days = $7, \
         manual_bank_name = $8, manual_account_holder = $9, manual_account_number = $10, manual_instructions = $11 \
         WHERE id = $12",
    )
    .bind(b.name.trim())
    .bind(opt(&b.phone))
    .bind(opt(&b.address))
    .bind(&prefix)
    .bind(b.reminder_template.trim())
    .bind(opt(&b.payment_info))
    .bind(b.upcoming_days)
    .bind(opt(&b.manual_bank_name))
    .bind(opt(&b.manual_account_holder))
    .bind(opt(&b.manual_account_number))
    .bind(opt(&b.manual_instructions))
    .bind(user.org_id)
    .execute(&mut *tx)
    .await?;
    audit::log(
        &mut *tx,
        &user,
        "settings.update",
        "organization",
        user.org_id,
        "Memperbarui pengaturan usaha kos",
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

#[derive(Serialize, sqlx::FromRow)]
pub struct UserListRow {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub role: String,
    pub active: i64,
    pub last_login_at: Option<String>,
    pub created_at: String,
}

pub async fn users(
    State(st): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<Vec<UserListRow>>> {
    user.owner()?;
    let rows: Vec<UserListRow> = sqlx::query_as(
        "SELECT id, name, email, role, active, last_login_at, created_at FROM users \
         WHERE organization_id = $1 AND role IN ('owner', 'staff') ORDER BY role, name",
    )
    .bind(user.org_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct CreateUserBody {
    pub name: String,
    pub email: String,
    pub role: String,
    pub password: String,
}

pub async fn create_user(
    State(st): State<AppState>,
    user: CurrentUser,
    Json(b): Json<CreateUserBody>,
) -> AppResult<Json<Value>> {
    user.owner()?;
    let email = b.email.trim().to_lowercase();
    let mut c = Check::new();
    c.require("name", &b.name, "Nama wajib diisi");
    c.when(
        !email.contains('@') || !email.contains('.'),
        "email",
        "Format email tidak valid",
    );
    c.when(
        !["owner", "staff"].contains(&b.role.as_str()),
        "role",
        "Pilih peran Pemilik atau Staf",
    );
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

    let hash = auth::hash_password(&b.password)?;
    let mut tx = st.db.begin().await?;
    let res = sqlx::query_scalar::<_, i64>(
        "INSERT INTO users (organization_id, name, email, password_hash, role, active, created_at) \
         VALUES ($1, $2, $3, $4, $5, 1, $6) RETURNING id",
    )
    .bind(user.org_id)
    .bind(b.name.trim())
    .bind(&email)
    .bind(&hash)
    .bind(&b.role)
    .bind(time::now_str())
    .fetch_one(&mut *tx)
    .await;
    let id = match res {
        Ok(id) => id,
        Err(e) if crate::error::is_unique_violation(&e) => {
            return Err(AppError::field("email", "Email ini sudah terdaftar"))
        }
        Err(e) => return Err(e.into()),
    };
    audit::log(
        &mut *tx,
        &user,
        "user.create",
        "user",
        id,
        format!("Menambah akun {} ({})", b.name.trim(), b.role),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
pub struct UpdateUserBody {
    pub name: String,
    pub role: String,
    pub active: bool,
    pub password: Option<String>,
}

pub async fn update_user(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<UpdateUserBody>,
) -> AppResult<Json<super::Ok>> {
    user.owner()?;
    let mut c = Check::new();
    c.require("name", &b.name, "Nama wajib diisi");
    c.when(
        !["owner", "staff"].contains(&b.role.as_str()),
        "role",
        "Peran tidak valid",
    );
    if let Some(pw) = b.password.as_deref().filter(|s| !s.is_empty()) {
        c.when(
            pw.chars().count() < 8,
            "password",
            "Kata sandi minimal 8 karakter",
        );
        c.when(
            pw.len() > auth::MAX_PASSWORD_LEN,
            "password",
            "Kata sandi maksimal 128 karakter",
        );
    }
    c.finish()?;

    if id == user.id && !b.active {
        return Err(AppError::conflict(
            "Anda tidak dapat menonaktifkan akun sendiri",
        ));
    }

    // Perform owner-count check and update inside a serialized write transaction
    // so two concurrent owners cannot deactivate/demote each other leaving 0 owners.
    let mut tx = crate::db::begin_write_tx(&st.db, st.cfg.is_sqlite()).await?;
    let target_sql = if st.cfg.is_sqlite() {
        "SELECT role, active FROM users WHERE id = $1 AND organization_id = $2 AND role IN ('owner', 'staff')"
    } else {
        "SELECT role, active FROM users WHERE id = $1 AND organization_id = $2 AND role IN ('owner', 'staff') FOR UPDATE"
    };
    let target: Option<(String, i64)> = sqlx::query_as(target_sql)
        .bind(id)
        .bind(user.org_id)
        .fetch_optional(&mut *tx)
        .await?;
    let (old_role, old_active) = target.ok_or(AppError::NotFound)?;

    // Keep at least one active owner
    if old_role == "owner" && old_active == 1 && (b.role != "owner" || !b.active) {
        let owners_sql = if st.cfg.is_sqlite() {
            "SELECT id FROM users WHERE organization_id = $1 AND role = 'owner' AND active = 1"
        } else {
            "SELECT id FROM users WHERE organization_id = $1 AND role = 'owner' AND active = 1 FOR UPDATE"
        };
        let owner_ids: Vec<i64> = sqlx::query_scalar(owners_sql)
            .bind(user.org_id)
            .fetch_all(&mut *tx)
            .await?;
        if owner_ids.len() <= 1 {
            return Err(AppError::conflict(
                "Minimal harus ada satu akun pemilik aktif",
            ));
        }
    }

    let mut pw_changed = false;
    if let Some(pw) = b.password.as_deref().filter(|s| !s.is_empty()) {
        pw_changed = true;
        let hash = auth::hash_password(pw)?;
        sqlx::query(
            "UPDATE users SET name = $1, role = $2, active = $3, password_hash = $4 WHERE id = $5",
        )
        .bind(b.name.trim())
        .bind(&b.role)
        .bind(if b.active { 1i64 } else { 0 })
        .bind(hash)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query("UPDATE users SET name = $1, role = $2, active = $3 WHERE id = $4")
            .bind(b.name.trim())
            .bind(&b.role)
            .bind(if b.active { 1i64 } else { 0 })
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if !b.active || pw_changed {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    let detail = if pw_changed {
        format!(
            "Memperbarui akun {} dan mereset kata sandi (semua sesi dicabut)",
            b.name.trim()
        )
    } else {
        format!("Memperbarui akun {}", b.name.trim())
    };
    audit::log(&mut *tx, &user, "user.update", "user", id, detail).await?;
    tx.commit().await?;
    Ok(ok())
}
