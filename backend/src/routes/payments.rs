use super::{invoices::load_invoice, ok, opt, ListParams, Page};
use crate::{
    app::AppState,
    audit,
    auth::CurrentUser,
    billing,
    db::{self, like, Qb},
    error::{AppError, AppResult, Check},
    time::{self, Period},
};
use axum::{
    body::Body,
    extract::{Multipart, Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Cursor;

const METHODS: [&str; 4] = ["cash", "transfer", "qris", "other"];
const MAX_IMAGE_DIM: u32 = 4096;
const MAX_IMAGE_PIXELS: u64 = 16_000_000;

#[derive(Serialize, sqlx::FromRow)]
pub struct PaymentListRow {
    pub id: i64,
    pub receipt_number: String,
    pub invoice_id: i64,
    pub invoice_number: String,
    pub period: String,
    pub tenant_id: i64,
    pub tenant_name: String,
    pub property_id: i64,
    pub property_name: String,
    pub room_number: String,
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

const PAYMENT_SELECT: &str = "SELECT p.id, p.receipt_number, p.invoice_id, i.number AS invoice_number, i.period, \
    i.tenant_id, i.tenant_name, i.property_id, i.property_name, i.room_number, p.amount, p.paid_at, p.method, \
    p.reference, p.notes, p.voided_at, p.void_reason, u.name AS recorded_by_name, p.created_at \
    FROM payments p \
    JOIN invoices i ON i.id = p.invoice_id \
    LEFT JOIN users u ON u.id = p.recorded_by";

pub async fn list(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<Page<PaymentListRow>>> {
    user.staff()?;
    let mut w = Qb::new(" WHERE p.organization_id = ");
    w.bind_i(user.org_id);
    if st.is_production() {
        w.push(" AND p.is_test = 0");
    }
    if let Some(m) = p.method.as_deref().filter(|m| METHODS.contains(m)) {
        w.push(" AND p.method = ").bind_s(m);
    }
    if let Some(pid) = p.property_id {
        w.push(" AND i.property_id = ").bind_i(pid);
    }
    if let Some(from) = p.from.as_deref().filter(|s| time::parse_date(s).is_some()) {
        w.push(" AND p.paid_at >= ").bind_s(from);
    }
    if let Some(to) = p.to.as_deref().filter(|s| time::parse_date(s).is_some()) {
        w.push(" AND p.paid_at <= ").bind_s(to);
    }
    match p.status.as_deref() {
        Some("active") => {
            w.push(" AND p.voided_at IS NULL");
        }
        Some("voided") => {
            w.push(" AND p.voided_at IS NOT NULL");
        }
        _ => {}
    }
    if let Some(term) = p.q() {
        let l = like(term);
        w.push(" AND (LOWER(p.receipt_number) LIKE ")
            .bind_s(l.clone());
        w.push(" OR LOWER(i.number) LIKE ").bind_s(l.clone());
        w.push(" OR LOWER(i.tenant_name) LIKE ").bind_s(l.clone());
        w.push(" OR LOWER(COALESCE(p.reference, '')) LIKE ")
            .bind_s(l);
        w.push(")");
    }

    let total: i64 = Qb {
        sql: format!(
            "SELECT COUNT(*) FROM payments p JOIN invoices i ON i.id = p.invoice_id{}",
            w.sql
        ),
        args: w.args.clone(),
    }
    .query_scalar()
    .fetch_one(&st.db)
    .await?;

    let order = p.order(
        &[
            ("paid_at", "p.paid_at"),
            ("amount", "p.amount"),
            ("receipt", "p.receipt_number"),
            ("tenant", "i.tenant_name"),
            ("method", "p.method"),
        ],
        "p.paid_at",
    );
    let mut q = Qb {
        sql: format!(
            "{PAYMENT_SELECT}{} ORDER BY {order}, p.id DESC LIMIT ",
            w.sql
        ),
        args: w.args,
    };
    q.bind_i(p.per_page());
    q.push(" OFFSET ").bind_i(p.offset());
    let items = q.query_as::<PaymentListRow>().fetch_all(&st.db).await?;
    Ok(Json(Page {
        items,
        total,
        page: p.page(),
        per_page: p.per_page(),
    }))
}

pub async fn detail(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let mut q = Qb::new(PAYMENT_SELECT);
    q.push(" WHERE p.id = ").bind_i(id);
    q.push(" AND p.organization_id = ").bind_i(user.org_id);
    let payment = q
        .query_as::<PaymentListRow>()
        .fetch_optional(&st.db)
        .await?
        .ok_or(AppError::NotFound)?;

    if !user.is_staff() {
        let tid = user.tenant()?;
        if payment.tenant_id != tid {
            return Err(AppError::NotFound);
        }
    }

    let inv = load_invoice(&st, &user, payment.invoice_id).await?;
    let items: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT description, quantity, unit_price, amount FROM invoice_items WHERE invoice_id = $1 ORDER BY sort_order, id",
    )
    .bind(payment.invoice_id)
    .fetch_all(&st.db)
    .await?;
    let org: (String, Option<String>, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT name, phone, address, payment_info FROM organizations WHERE id = $1",
    )
    .bind(user.org_id)
    .fetch_one(&st.db)
    .await?;

    let proofs: Vec<(i64, String, String, i64, String, String)> = sqlx::query_as(
        "SELECT id, original_name, mime, size_bytes, status, created_at \
         FROM payment_proofs WHERE payment_id = $1 ORDER BY created_at DESC",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;

    Ok(Json(json!({
        "payment": payment,
        "invoice": inv,
        "items": items.into_iter().map(|(d, q, u, a)| json!({
            "description": d, "quantity": q, "unit_price": u, "amount": a
        })).collect::<Vec<_>>(),
        "organization": { "name": org.0, "phone": org.1, "address": org.2, "payment_info": org.3 },
        "proofs": proofs.into_iter().map(|(pid, name, mime, size, status, at)| json!({
            "id": pid, "original_name": name, "mime": mime, "size_bytes": size, "status": status, "created_at": at
        })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct RecordPaymentBody {
    pub amount: i64,
    pub paid_at: String,
    pub method: String,
    pub reference: Option<String>,
    pub notes: Option<String>,
    pub proof_id: Option<i64>,
}

pub async fn record(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(invoice_id): Path<i64>,
    Json(b): Json<RecordPaymentBody>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let mut c = Check::new();
    let paid_date = time::parse_date(&b.paid_at);
    c.when(paid_date.is_none(), "paid_at", "Pilih tanggal pembayaran");
    c.when(
        !METHODS.contains(&b.method.as_str()),
        "method",
        "Pilih metode pembayaran",
    );
    c.when(b.amount <= 0, "amount", "Nominal harus lebih dari Rp0");
    c.finish()?;

    let is_sqlite = st.cfg.is_sqlite();
    let is_prod = st.is_production();
    let mut tx = db::begin_write_tx(&st.db, is_sqlite).await?;
    if !db::lock_invoice(&mut tx, is_sqlite, invoice_id).await? {
        return Err(AppError::NotFound);
    }

    let eff_total_sql = billing::effective_total_sql("i", is_prod);
    let paid_sql = billing::paid_sum_sql("i", is_prod);
    type RecordInvoiceRow = (i64, String, i64, String, String, String, i64, i64);
    let inv: Option<RecordInvoiceRow> =
        sqlx::query_as(&format!(
            "SELECT i.id, i.number, i.tenant_id, i.tenant_name, i.period, i.status, {eff_total_sql}, {paid_sql} \
             FROM invoices i WHERE i.id = $1 AND i.organization_id = $2"
        ))
        .bind(invoice_id)
        .bind(user.org_id)
        .fetch_optional(&mut *tx)
        .await?;
    let (id, inv_number, tenant_id, tenant_name, period_s, status, total, already_paid) =
        inv.ok_or(AppError::NotFound)?;

    if status != "issued" {
        return Err(AppError::conflict(match status.as_str() {
            "draft" => "Terbitkan tagihan terlebih dahulu sebelum mencatat pembayaran",
            "cancelled" => "Tagihan yang sudah dibatalkan tidak bisa dibayar",
            "carried" => "Sisa tagihan ini sudah dipindahkan ke periode berikutnya",
            _ => "Tagihan tidak bisa dibayar",
        }));
    }

    if let Err(msg) = billing::check_payment(total, already_paid, b.amount) {
        return Err(AppError::field("amount", &msg));
    }

    let p = Period::of(paid_date.expect("validated"));
    let seq = billing::next_receipt_number(&mut tx, user.org_id, p).await?;
    let receipt_number = format!("KWT-{}-{seq:04}", p.compact());
    let now = time::now_str();

    let payment_id: i64 = sqlx::query_scalar(
        "INSERT INTO payments (organization_id, invoice_id, receipt_number, amount, paid_at, method, \
         reference, notes, recorded_by, is_test, payment_env, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 0, $10, $11) RETURNING id",
    )
    .bind(user.org_id)
    .bind(id)
    .bind(&receipt_number)
    .bind(b.amount)
    .bind(b.paid_at.trim())
    .bind(&b.method)
    .bind(opt(&b.reference))
    .bind(opt(&b.notes))
    .bind(user.id)
    .bind(st.payment.cfg.environment.as_str())
    .bind(&now)
    .fetch_one(&mut *tx)
    .await?;

    if let Some(proof_id) = b.proof_id {
        let updated = sqlx::query(
            "UPDATE payment_proofs SET payment_id = $1, status = 'accepted', review_note = $2 \
             WHERE id = $3 AND invoice_id = $4 AND status = 'pending'",
        )
        .bind(payment_id)
        .bind(format!("Diverifikasi ke kuitansi {receipt_number}"))
        .bind(proof_id)
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if updated == 0 {
            return Err(AppError::bad(
                "Bukti pembayaran tidak ditemukan atau sudah diproses",
            ));
        }
    }

    let new_paid = already_paid + b.amount;
    let state_word = if new_paid >= total {
        "lunas"
    } else {
        "sebagian"
    };
    audit::log(
        &mut *tx,
        &user,
        "payment.record",
        "invoice",
        id,
        format!(
            "Mencatat pembayaran {} ({}) dari {} via {} ({})",
            time::rupiah(b.amount),
            receipt_number,
            tenant_name,
            method_label(&b.method),
            state_word
        ),
    )
    .await?;
    audit::log(
        &mut *tx,
        &user,
        "payment.record",
        "payment",
        payment_id,
        format!(
            "Pembayaran {} untuk tagihan {}",
            time::rupiah(b.amount),
            inv_number
        ),
    )
    .await?;

    let period_lbl = Period::parse(&period_s)
        .map(|x| x.label())
        .unwrap_or(period_s);
    audit::notify_tenant(
        &mut *tx,
        user.org_id,
        tenant_id,
        "payment.recorded",
        &format!("Pembayaran {period_lbl} dicatat"),
        &format!(
            "{} diterima dengan kuitansi {receipt_number} ({state_word})",
            time::rupiah(b.amount)
        ),
        &format!("/portal/tagihan/{id}"),
    )
    .await?;

    tx.commit().await?;
    Ok(Json(json!({
        "id": payment_id,
        "receipt_number": receipt_number,
        "remaining": total - new_paid,
    })))
}

#[derive(Deserialize)]
pub struct VoidBody {
    pub reason: String,
}

pub async fn void(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<VoidBody>,
) -> AppResult<Json<super::Ok>> {
    user.owner()?;
    if b.reason.trim().is_empty() {
        return Err(AppError::field(
            "reason",
            "Tuliskan alasan pembatalan pembayaran",
        ));
    }
    let is_sqlite = st.cfg.is_sqlite();
    let mut tx = db::begin_write_tx(&st.db, is_sqlite).await?;
    let row: Option<(i64, String, i64, Option<String>, i64)> = sqlx::query_as(
        "SELECT invoice_id, receipt_number, amount, voided_at, is_test FROM payments WHERE id = $1 AND organization_id = $2",
    )
    .bind(id)
    .bind(user.org_id)
    .fetch_optional(&mut *tx)
    .await?;
    let (invoice_id, receipt_number, amount, voided_at, is_test) = row.ok_or(AppError::NotFound)?;
    if voided_at.is_some() {
        return Err(AppError::conflict(
            "Pembayaran ini sudah dibatalkan sebelumnya",
        ));
    }

    db::lock_invoice(&mut tx, is_sqlite, invoice_id).await?;
    let active_refunds: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM payment_refunds \
         WHERE payment_id = $1 AND workflow_status IN ('requested', 'pending_provider', 'creation_unknown', 'manual_processing', 'succeeded')",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if active_refunds > 0 {
        return Err(AppError::conflict(
            "Pembayaran ini sudah memiliki catatan refund. Gunakan alur refund/penyesuaian agar saldo tidak terbuka ganda",
        ));
    }
    let now = time::now_str();
    sqlx::query("UPDATE payments SET voided_at = $1, void_reason = $2 WHERE id = $3")
        .bind(&now)
        .bind(b.reason.trim())
        .bind(id)
        .execute(&mut *tx)
        .await?;

    // Carry-forward consistency: walk down any `carried_to_id` chain and post an explicit,
    // audited, idempotent adjustment on the active downstream invoice so its balance reflects
    // the voided historical payment WITHOUT rewriting issued invoice snapshots.
    let mut cur_id = invoice_id;
    let mut dest_id: Option<i64> = None;
    for _ in 0..24 {
        let next: Option<i64> =
            sqlx::query_scalar("SELECT carried_to_id FROM invoices WHERE id = $1")
                .bind(cur_id)
                .fetch_optional(&mut *tx)
                .await?
                .flatten();
        match next {
            Some(nid) => {
                dest_id = Some(nid);
                cur_id = nid;
            }
            None => break,
        }
    }

    let mut cf_note = String::new();
    if let Some(target_inv_id) = dest_id {
        db::lock_invoice(&mut tx, is_sqlite, target_inv_id).await?;
        let target_num: String = sqlx::query_scalar("SELECT number FROM invoices WHERE id = $1")
            .bind(target_inv_id)
            .fetch_one(&mut *tx)
            .await?;
        let adj_key = format!("void-cf-{id}-{target_inv_id}");
        sqlx::query(
            "INSERT INTO invoice_adjustments (organization_id, invoice_id, source_invoice_id, \
             source_payment_id, kind, amount, reason, idempotency_key, is_test, created_by, created_at) \
             VALUES ($1, $2, $3, $4, 'void_carry_forward', $5, $6, $7, $8, $9, $10)",
        )
        .bind(user.org_id)
        .bind(target_inv_id)
        .bind(invoice_id)
        .bind(id)
        .bind(amount)
        .bind(format!(
            "Penyesuaian saldo bawaan akibat pembatalan kuitansi {receipt_number}: {}",
            b.reason.trim()
        ))
        .bind(&adj_key)
        .bind(is_test)
        .bind(user.id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        cf_note = format!(" (penyesuaian carry-forward ditambahkan ke {target_num})");
        audit::log(
            &mut *tx,
            &user,
            "invoice.adjustment",
            "invoice",
            target_inv_id,
            format!(
                "Menambah penyesuaian {} karena pembayaran {receipt_number} di tagihan sebelumnya dibatalkan",
                time::rupiah(amount)
            ),
        )
        .await?;
        audit::notify_staff(
            &mut *tx,
            user.org_id,
            "invoice.adjustment",
            "Penyesuaian saldo bawaan",
            &format!(
                "Pembatalan {receipt_number} ({}) menambah kewajiban di {target_num}",
                time::rupiah(amount)
            ),
            &format!("/tagihan/{target_inv_id}"),
        )
        .await?;
    }

    let detail = format!(
        "Membatalkan pembayaran {receipt_number} ({}): {}{cf_note}",
        time::rupiah(amount),
        b.reason.trim()
    );
    audit::log(&mut *tx, &user, "payment.void", "payment", id, &detail).await?;
    audit::log(
        &mut *tx,
        &user,
        "payment.void",
        "invoice",
        invoice_id,
        &detail,
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

// ---------- Payment proofs ----------

#[derive(Serialize, sqlx::FromRow)]
pub struct ProofListRow {
    pub id: i64,
    pub invoice_id: i64,
    pub invoice_number: String,
    pub period: String,
    pub tenant_name: String,
    pub property_name: String,
    pub room_number: String,
    pub invoice_total: i64,
    pub invoice_paid: i64,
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

pub async fn proofs(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<Vec<ProofListRow>>> {
    user.staff()?;
    let paid_sql = billing::paid_sum_sql("i", st.is_production());
    let eff_total_sql = billing::effective_total_sql("i", st.is_production());
    let mut q = Qb::new(&format!(
        "SELECT pr.id, pr.invoice_id, i.number AS invoice_number, i.period, i.tenant_name, \
         i.property_name, i.room_number, {eff_total_sql} AS invoice_total, \
         {paid_sql} AS invoice_paid, \
         pr.payment_id, pr.original_name, pr.mime, pr.size_bytes, pr.claimed_amount, pr.status, pr.review_note, \
         u.name AS uploaded_by_name, pr.created_at \
         FROM payment_proofs pr \
         JOIN invoices i ON i.id = pr.invoice_id \
         LEFT JOIN users u ON u.id = pr.uploaded_by \
         WHERE i.organization_id = "
    ));
    q.bind_i(user.org_id);
    if let Some(s) = p
        .status
        .as_deref()
        .filter(|s| ["pending", "accepted", "rejected"].contains(s))
    {
        q.push(" AND pr.status = ").bind_s(s);
    }
    q.push(
        " ORDER BY CASE WHEN pr.status = 'pending' THEN 0 ELSE 1 END, pr.created_at DESC LIMIT 100",
    );
    Ok(Json(q.query_as::<ProofListRow>().fetch_all(&st.db).await?))
}

/// Validates uploaded file purely by magic bytes & real decoding (never trusting
/// client Content-Type or filename extension). Images are decoded, dimension-checked,
/// and re-encoded to strip metadata and neutralize polyglot payloads.
fn sanitize_proof_upload(raw: &[u8]) -> Result<(Vec<u8>, &'static str, &'static str), AppError> {
    if raw.len() >= 5 && &raw[0..5] == b"%PDF-" {
        return Ok((raw.to_vec(), "application/pdf", "pdf"));
    }

    let (format, mime, ext) = if raw.len() >= 3
        && raw[0] == 0xFF
        && raw[1] == 0xD8
        && raw[2] == 0xFF
    {
        (image::ImageFormat::Jpeg, "image/jpeg", "jpg")
    } else if raw.len() >= 8 && &raw[0..8] == b"\x89PNG\r\n\x1a\n" {
        (image::ImageFormat::Png, "image/png", "png")
    } else if raw.len() >= 12 && &raw[0..4] == b"RIFF" && &raw[8..12] == b"WEBP" {
        (image::ImageFormat::WebP, "image/webp", "webp")
    } else {
        return Err(AppError::field(
            "file",
            "Format berkas tidak valid. Hanya gambar JPG, PNG, WebP asli atau PDF yang diperbolehkan",
        ));
    };

    // Strict header dimension check to reject decompression bombs before full decode.
    let reader = image::ImageReader::with_format(Cursor::new(raw), format);
    let (w, h) = reader
        .into_dimensions()
        .map_err(|_| AppError::field("file", "Berkas gambar rusak atau tidak dapat dibaca"))?;
    if w == 0
        || h == 0
        || w > MAX_IMAGE_DIM
        || h > MAX_IMAGE_DIM
        || (w as u64) * (h as u64) > MAX_IMAGE_PIXELS
    {
        return Err(AppError::field(
            "file",
            "Dimensi gambar melebihi batas maksimal 4096×4096 piksel (16 MP)",
        ));
    }

    let img = image::load_from_memory_with_format(raw, format)
        .map_err(|_| AppError::field("file", "Berkas gambar rusak atau bukan gambar valid"))?;

    // Re-encode safely (strips EXIF / polyglot trailing data). WebP re-encodes to PNG.
    let mut out = Cursor::new(Vec::new());
    match format {
        image::ImageFormat::Jpeg => {
            img.write_to(&mut out, image::ImageFormat::Jpeg)
                .map_err(|_| AppError::field("file", "Gagal memproses gambar JPEG"))?;
            Ok((out.into_inner(), mime, ext))
        }
        _ => {
            img.write_to(&mut out, image::ImageFormat::Png)
                .map_err(|_| AppError::field("file", "Gagal memproses gambar PNG"))?;
            Ok((out.into_inner(), "image/png", "png"))
        }
    }
}

pub async fn upload_proof(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(invoice_id): Path<i64>,
    mut mp: Multipart,
) -> AppResult<Json<Value>> {
    if !st
        .upload_limiter
        .check_and_hit(&format!("upload-user-{}", user.id))
    {
        return Err(AppError::TooManyRequests);
    }
    let inv = load_invoice(&st, &user, invoice_id).await?;
    if inv.status != "issued" {
        return Err(AppError::conflict(
            "Bukti pembayaran hanya bisa diunggah untuk tagihan aktif",
        ));
    }

    let mut file_bytes: Option<Vec<u8>> = None;
    let mut original_name = String::new();
    let mut claimed_amount: Option<i64> = None;

    while let Some(field) = mp
        .next_field()
        .await
        .map_err(|_| AppError::bad("Gagal membaca berkas"))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "claimed_amount" {
            let txt = field.text().await.unwrap_or_default();
            let digits: String = txt.chars().filter(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                claimed_amount = digits.parse::<i64>().ok().filter(|v| *v > 0);
            }
        } else if name == "file" {
            original_name = field.file_name().unwrap_or("bukti").to_string();
            let data = field
                .bytes()
                .await
                .map_err(|_| AppError::bad("Berkas terlalu besar atau rusak"))?;
            if data.len() > st.cfg.max_upload_bytes {
                return Err(AppError::bad("Ukuran berkas melebihi batas maksimal 5 MB"));
            }
            if data.is_empty() {
                return Err(AppError::bad("Berkas kosong"));
            }
            file_bytes = Some(data.to_vec());
        }
    }

    let raw_bytes =
        file_bytes.ok_or_else(|| AppError::field("file", "Pilih berkas bukti pembayaran"))?;
    let (sanitized_bytes, mime, ext) =
        tokio::task::spawn_blocking(move || sanitize_proof_upload(&raw_bytes))
            .await
            .map_err(AppError::internal)??;

    let mut rnd = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut rnd);
    let stored_name = format!("{}.{ext}", hex::encode(rnd));
    std::fs::create_dir_all(&st.cfg.upload_dir).map_err(AppError::internal)?;
    let full_path = st.cfg.upload_dir.join(&stored_name);
    tokio::fs::write(&full_path, &sanitized_bytes)
        .await
        .map_err(AppError::internal)?;

    let clean_name: String = original_name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' '))
        .take(120)
        .collect();
    let clean_name = if clean_name.trim().is_empty() {
        format!("bukti.{ext}")
    } else {
        clean_name
    };

    let db_res: AppResult<i64> = async {
        let mut tx = db::begin_write_tx(&st.db, st.cfg.is_sqlite()).await?;
        let proof_id: i64 = sqlx::query_scalar(
            "INSERT INTO payment_proofs (invoice_id, uploaded_by, file_name, original_name, mime, \
             size_bytes, claimed_amount, status, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending', $8) RETURNING id",
        )
        .bind(invoice_id)
        .bind(user.id)
        .bind(&stored_name)
        .bind(&clean_name)
        .bind(mime)
        .bind(sanitized_bytes.len() as i64)
        .bind(claimed_amount)
        .bind(time::now_str())
        .fetch_one(&mut *tx)
        .await?;

        let amount_note = claimed_amount
            .map(|a| format!(" sebesar {}", time::rupiah(a)))
            .unwrap_or_default();
        audit::log(
            &mut *tx,
            &user,
            "proof.upload",
            "invoice",
            invoice_id,
            format!("Mengunggah bukti pembayaran{amount_note} ({clean_name})"),
        )
        .await?;
        if !user.is_staff() {
            audit::notify_staff(
                &mut *tx,
                user.org_id,
                "proof.uploaded",
                "Bukti bayar baru masuk",
                &format!(
                    "{} mengunggah bukti untuk {} ({})",
                    inv.tenant_name, inv.number, inv.room_number
                ),
                "/pembayaran?tab=proofs",
            )
            .await?;
        }
        tx.commit().await?;
        Ok(proof_id)
    }
    .await;

    let proof_id = match db_res {
        Ok(id) => id,
        Err(e) => {
            // Orphaned-file cleanup on database failure.
            let _ = tokio::fs::remove_file(&full_path).await;
            return Err(e);
        }
    };

    Ok(Json(
        json!({ "id": proof_id, "original_name": clean_name, "mime": mime }),
    ))
}

pub async fn proof_file(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let row: Option<(String, String, String, i64, i64)> = sqlx::query_as(
        "SELECT pr.file_name, pr.original_name, pr.mime, i.organization_id, i.tenant_id \
         FROM payment_proofs pr JOIN invoices i ON i.id = pr.invoice_id WHERE pr.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let (file_name, original_name, mime, org_id, tenant_id) = row.ok_or(AppError::NotFound)?;

    if org_id != user.org_id {
        return Err(AppError::NotFound);
    }
    if !user.is_staff() && tenant_id != user.tenant()? {
        return Err(AppError::NotFound);
    }

    // Prevent any path traversal even though file_name is server-generated.
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return Err(AppError::NotFound);
    }
    let path = st.cfg.upload_dir.join(&file_name);
    let data = tokio::fs::read(&path)
        .await
        .map_err(|_| AppError::NotFound)?;

    let safe_disp = original_name.replace('"', "");
    let disp = if mime == "application/pdf" {
        format!("attachment; filename=\"{safe_disp}\"")
    } else {
        format!("inline; filename=\"{safe_disp}\"")
    };
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            (header::CONTENT_DISPOSITION, disp),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_string(),
            ),
        ],
        Body::from(data),
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct RejectBody {
    pub review_note: String,
}

pub async fn reject_proof(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(id): Path<i64>,
    Json(b): Json<RejectBody>,
) -> AppResult<Json<super::Ok>> {
    user.staff()?;
    if b.review_note.trim().is_empty() {
        return Err(AppError::field(
            "review_note",
            "Tuliskan alasan penolakan bukti",
        ));
    }
    if b.review_note.chars().count() > 500 {
        return Err(AppError::field(
            "review_note",
            "Alasan penolakan maksimal 500 karakter",
        ));
    }
    let mut tx = db::begin_write_tx(&st.db, st.cfg.is_sqlite()).await?;
    let proof_sql = if st.cfg.is_sqlite() {
        "SELECT pr.invoice_id, i.tenant_id, i.number, pr.status \
         FROM payment_proofs pr JOIN invoices i ON i.id = pr.invoice_id \
         WHERE pr.id = $1 AND i.organization_id = $2"
    } else {
        "SELECT pr.invoice_id, i.tenant_id, i.number, pr.status \
         FROM payment_proofs pr JOIN invoices i ON i.id = pr.invoice_id \
         WHERE pr.id = $1 AND i.organization_id = $2 FOR UPDATE OF pr"
    };
    let row: Option<(i64, i64, String, String)> = sqlx::query_as(proof_sql)
        .bind(id)
        .bind(user.org_id)
        .fetch_optional(&mut *tx)
        .await?;
    let (invoice_id, tenant_id, inv_number, status) = row.ok_or(AppError::NotFound)?;
    if status != "pending" {
        return Err(AppError::conflict("Bukti ini sudah diproses sebelumnya"));
    }

    let updated = sqlx::query(
        "UPDATE payment_proofs SET status = 'rejected', review_note = $1 WHERE id = $2 AND status = 'pending'",
    )
    .bind(b.review_note.trim())
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(AppError::conflict("Bukti ini sudah diproses sebelumnya"));
    }
    audit::log(
        &mut *tx,
        &user,
        "proof.reject",
        "invoice",
        invoice_id,
        format!(
            "Menolak bukti pembayaran untuk {inv_number}: {}",
            b.review_note.trim()
        ),
    )
    .await?;
    audit::notify_tenant(
        &mut *tx,
        user.org_id,
        tenant_id,
        "proof.rejected",
        "Bukti pembayaran perlu dikirim ulang",
        &format!("Tagihan {inv_number}: {}", b.review_note.trim()),
        &format!("/portal/tagihan/{invoice_id}"),
    )
    .await?;
    tx.commit().await?;
    Ok(ok())
}

pub fn method_label(m: &str) -> &'static str {
    match m {
        "cash" => "Tunai",
        "transfer" => "Transfer bank",
        "qris" => "QRIS",
        _ => "Lainnya",
    }
}
