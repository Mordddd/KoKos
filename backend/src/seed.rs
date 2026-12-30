//! Idempotent demonstration dataset: Kos Cendana (Yogyakarta).
//! Populates realistic Indonesian properties, rooms, tenants, 6 months of
//! meter readings, invoices, payments, expenses, reminders, and notifications.

use crate::{
    auth,
    db::Db,
    time::{self, Period},
};
use std::path::Path;

/// A valid 1×1 soft-sage PNG (68 bytes) used as the seeded sample proof file
/// so previewing payment proofs works offline without external assets.
const SAMPLE_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0x58, 0x8C, 0x6E, 0x00,
    0x00, 0x01, 0x03, 0x00, 0xA8, 0x71, 0xF7, 0xD2, 0x58, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

pub async fn seed_if_empty(
    db: &Db,
    upload_dir: &Path,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM organizations")
        .fetch_one(db)
        .await?;
    if count > 0 {
        return Ok(false);
    }

    let now = time::now_str();
    let cur = Period::current();
    let mut tx = db.begin().await?;

    let org_id: i64 = sqlx::query_scalar(
        "INSERT INTO organizations (name, phone, address, invoice_prefix, reminder_template, payment_info, upcoming_days, \
         manual_bank_name, manual_account_holder, manual_account_number, manual_instructions, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) RETURNING id",
    )
    .bind("Kos Cendana")
    .bind("0812 2700 4410")
    .bind("Jl. Kaliurang Km 5,5, Sleman, Yogyakarta")
    .bind("INV")
    .bind("Halo [Nama], ini pengingat pembayaran kos untuk periode [Periode] sebesar [Nominal]. Jatuh tempo pembayaran pada [Tanggal]. Terima kasih.")
    .bind("BCA 037-441-8820 a.n. Hendra Wijaya\nPembayaran online QRIS Dinamis & Virtual Account tersedia langsung di Portal Penyewa")
    .bind(5i64)
    .bind("BCA")
    .bind("Hendra Wijaya")
    .bind("037-441-8820")
    .bind("Cantumkan nomor kamar pada berita transfer, lalu unggah bukti transfer agar pengelola dapat memverifikasi.")
    .bind(&now)
    .fetch_one(&mut *tx)
    .await?;

    let pw_hash = auth::hash_password("kosan1234")?;

    let owner_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (organization_id, name, email, password_hash, role, active, created_at) \
         VALUES ($1, $2, $3, $4, 'owner', 1, $5) RETURNING id",
    )
    .bind(org_id)
    .bind("Hendra Wijaya")
    .bind("pemilik@koscendana.id")
    .bind(&pw_hash)
    .bind(&now)
    .fetch_one(&mut *tx)
    .await?;

    let staff_id: i64 = sqlx::query_scalar(
        "INSERT INTO users (organization_id, name, email, password_hash, role, active, created_at) \
         VALUES ($1, $2, $3, $4, 'staff', 1, $5) RETURNING id",
    )
    .bind(org_id)
    .bind("Rina Kusuma")
    .bind("staf@koscendana.id")
    .bind(&pw_hash)
    .bind(&now)
    .fetch_one(&mut *tx)
    .await?;

    // Two properties with different utility billing methods
    let prop_putra: i64 = sqlx::query_scalar(
        "INSERT INTO properties (organization_id, name, address, city, notes, electricity_mode, electricity_rate, water_mode, water_rate, internet_fee, due_day, created_at) \
         VALUES ($1, $2, $3, $4, $5, 'metered', 1500, 'fixed', 50000, 100000, 10, $6) RETURNING id",
    )
    .bind(org_id)
    .bind("Kos Cendana Putra")
    .bind("Jl. Pandega Marta No. 18, Depok")
    .bind("Yogyakarta")
    .bind("Akses 24 jam, parkir motor beratap, meteran listrik per kamar")
    .bind(&now)
    .fetch_one(&mut *tx)
    .await?;

    let prop_putri: i64 = sqlx::query_scalar(
        "INSERT INTO properties (organization_id, name, address, city, notes, electricity_mode, electricity_rate, water_mode, water_rate, internet_fee, due_day, created_at) \
         VALUES ($1, $2, $3, $4, $5, 'fixed', 125000, 'included', 0, 75000, 12, $6) RETURNING id",
    )
    .bind(org_id)
    .bind("Kos Cendana Putri")
    .bind("Jl. Pogung Baru Blok C4, Mlati")
    .bind("Yogyakarta")
    .bind("Gerbang tutup pukul 23.00, dapur bersama lantai 1")
    .bind(&now)
    .fetch_one(&mut *tx)
    .await?;

    // 8 rooms in Putra, 6 rooms in Putri
    let putra_specs = [
        (
            "A1",
            1,
            1_350_000i64,
            "occupied",
            "AC, Kamar mandi dalam, Kasur queen, Meja belajar, WiFi",
        ),
        (
            "A2",
            1,
            1_350_000,
            "occupied",
            "AC, Kamar mandi dalam, Kasur single, Lemari, WiFi",
        ),
        (
            "A3",
            1,
            1_200_000,
            "occupied",
            "Kipas angin, Kamar mandi dalam, Meja belajar, WiFi",
        ),
        (
            "A4",
            1,
            1_200_000,
            "available",
            "Kipas angin, Kamar mandi dalam, Lemari, WiFi",
        ),
        (
            "B1",
            2,
            1_500_000,
            "occupied",
            "AC, Kamar mandi dalam, Balkon, Kasur queen, WiFi",
        ),
        (
            "B2",
            2,
            1_500_000,
            "occupied",
            "AC, Kamar mandi dalam, Balkon, Meja belajar, WiFi",
        ),
        (
            "B3",
            2,
            1_400_000,
            "occupied",
            "AC, Kamar mandi dalam, Kasur single, Lemari, WiFi",
        ),
        (
            "B4",
            2,
            1_400_000,
            "maintenance",
            "AC, Kamar mandi dalam, Kasur single, WiFi",
        ),
    ];
    let mut putra_rooms = vec![];
    for (num, floor, rent, status, fac) in putra_specs {
        let rid: i64 = sqlx::query_scalar(
            "INSERT INTO rooms (property_id, number, floor, monthly_rent, status, facilities, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
        )
        .bind(prop_putra)
        .bind(num)
        .bind(floor)
        .bind(rent)
        .bind(status)
        .bind(fac)
        .bind(&now)
        .fetch_one(&mut *tx)
        .await?;
        putra_rooms.push((rid, num, rent));
    }

    let putri_specs = [
        (
            "C1",
            1,
            1_450_000i64,
            "occupied",
            "AC, Kamar mandi dalam, Kasur queen, WiFi",
        ),
        (
            "C2",
            1,
            1_450_000,
            "occupied",
            "AC, Kamar mandi dalam, Meja rias, WiFi",
        ),
        (
            "C3",
            1,
            1_300_000,
            "available",
            "Kipas angin, Kamar mandi dalam, Lemari, WiFi",
        ),
        (
            "D1",
            2,
            1_600_000,
            "occupied",
            "AC, Water heater, Balkon, Kasur queen, WiFi",
        ),
        (
            "D2",
            2,
            1_550_000,
            "occupied",
            "AC, Kamar mandi dalam, Balkon, WiFi",
        ),
        (
            "D3",
            2,
            1_550_000,
            "available",
            "AC, Kamar mandi dalam, Lemari besar, WiFi",
        ),
    ];
    let mut putri_rooms = vec![];
    for (num, floor, rent, status, fac) in putri_specs {
        let rid: i64 = sqlx::query_scalar(
            "INSERT INTO rooms (property_id, number, floor, monthly_rent, status, facilities, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
        )
        .bind(prop_putri)
        .bind(num)
        .bind(floor)
        .bind(rent)
        .bind(status)
        .bind(fac)
        .bind(&now)
        .fetch_one(&mut *tx)
        .await?;
        putri_rooms.push((rid, num, rent));
    }

    type SeedTenantSpec<'a> = (
        &'a str,
        &'a str,
        &'a str,
        &'a str,
        i64,
        &'a str,
        i64,
        i64,
        &'a str,
        bool,
        Option<&'a str>,
    );
    // 10 active tenants (6 Putra + 4 Putri)
    let tenant_specs: Vec<SeedTenantSpec<'_>> = vec![
        (
            "Budi Santoso",
            "081234567801",
            "budi@penyewa.id",
            "Mahasiswa S2",
            prop_putra,
            "A1",
            putra_rooms[0].0,
            putra_rooms[0].2,
            "Kos Cendana Putra",
            true,
            Some("budi@penyewa.id"),
        ),
        (
            "Dimas Pratama",
            "081234567802",
            "dimas@mail.id",
            "Software Engineer",
            prop_putra,
            "A2",
            putra_rooms[1].0,
            putra_rooms[1].2,
            "Kos Cendana Putra",
            false,
            None,
        ),
        (
            "Fajar Nugroho",
            "081234567803",
            "fajar@mail.id",
            "Desainer Grafis",
            prop_putra,
            "A3",
            putra_rooms[2].0,
            putra_rooms[2].2,
            "Kos Cendana Putra",
            false,
            None,
        ),
        (
            "Bagas Saputra",
            "081234567804",
            "bagas@mail.id",
            "Mahasiswa S1",
            prop_putra,
            "B1",
            putra_rooms[4].0,
            putra_rooms[4].2,
            "Kos Cendana Putra",
            false,
            None,
        ),
        (
            "Rizky Ramadhan",
            "081234567805",
            "rizky@mail.id",
            "Akuntan",
            prop_putra,
            "B2",
            putra_rooms[5].0,
            putra_rooms[5].2,
            "Kos Cendana Putra",
            false,
            None,
        ),
        (
            "Arif Hidayat",
            "081234567806",
            "arif@mail.id",
            "Teknisi Jaringan",
            prop_putra,
            "B3",
            putra_rooms[6].0,
            putra_rooms[6].2,
            "Kos Cendana Putra",
            false,
            None,
        ),
        (
            "Sari Wulandari",
            "081345678901",
            "sari@penyewa.id",
            "Mahasiswi Kedokteran",
            prop_putri,
            "C1",
            putri_rooms[0].0,
            putri_rooms[0].2,
            "Kos Cendana Putri",
            true,
            Some("sari@penyewa.id"),
        ),
        (
            "Nadia Putri",
            "081345678902",
            "nadia@mail.id",
            "Apoteker",
            prop_putri,
            "C2",
            putri_rooms[1].0,
            putri_rooms[1].2,
            "Kos Cendana Putri",
            false,
            None,
        ),
        (
            "Dewi Lestari",
            "081345678903",
            "dewi@mail.id",
            "Analis Data",
            prop_putri,
            "D1",
            putri_rooms[3].0,
            putri_rooms[3].2,
            "Kos Cendana Putri",
            false,
            None,
        ),
        (
            "Intan Permata",
            "081345678904",
            "intan@mail.id",
            "Arsitek",
            prop_putri,
            "D2",
            putri_rooms[4].0,
            putri_rooms[4].2,
            "Kos Cendana Putri",
            false,
            None,
        ),
    ];

    let start_date = cur
        .prev()
        .prev()
        .prev()
        .prev()
        .prev()
        .prev()
        .first_day()
        .format("%Y-%m-%d")
        .to_string();
    let mut tenants = vec![];
    for (idx, t) in tenant_specs.iter().enumerate() {
        let tid: i64 = sqlx::query_scalar(
            "INSERT INTO tenants (organization_id, name, phone, email, occupation, emergency_contact, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
        )
        .bind(org_id)
        .bind(t.0)
        .bind(t.1)
        .bind(t.2)
        .bind(t.3)
        .bind(format!("Keluarga {} — 0856000011{:02}", t.0.split(' ').next().unwrap_or("Wali"), idx + 1))
        .bind(&now)
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO room_assignments (room_id, tenant_id, start_date, rent_amount, period_months, active, created_at) \
             VALUES ($1, $2, $3, $4, 1, 1, $5)",
        )
        .bind(t.6)
        .bind(tid)
        .bind(&start_date)
        .bind(t.7)
        .bind(&now)
        .execute(&mut *tx)
        .await?;

        if let Some(portal_email) = t.10 {
            sqlx::query(
                "INSERT INTO users (organization_id, tenant_id, name, email, password_hash, role, active, created_at) \
                 VALUES ($1, $2, $3, $4, $5, 'tenant', 1, $6)",
            )
            .bind(org_id)
            .bind(tid)
            .bind(t.0)
            .bind(portal_email)
            .bind(&pw_hash)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
        }
        tenants.push((tid, t.0, t.4, t.5, t.6, t.7, t.8));
    }

    // Build 6 billing periods (5 past + current)
    let mut periods = vec![];
    let mut p = cur;
    for _ in 0..6 {
        periods.push(p);
        p = p.prev();
    }
    periods.reverse();

    let mut inv_seqs: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut kwt_seqs: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let methods = ["transfer", "qris", "transfer", "cash"];
    let mut budi_open_inv: Option<(i64, String, i64)> = None;
    let mut sari_open_inv: Option<(i64, String)> = None;
    let mut overdue_inv: Option<(i64, String, String, i64)> = None;

    for (pi, per) in periods.iter().enumerate() {
        let is_current = pi == periods.len() - 1;
        let ps = per.to_string();
        let issue_date = per.day(1).format("%Y-%m-%d").to_string();

        for (ti, &(tid, tname, pid, rnum, rid, rent, pname)) in tenants.iter().enumerate() {
            let is_putra = pid == prop_putra;
            let due_day = if is_putra { 10 } else { 12 };
            let due_date = per.day(due_day).format("%Y-%m-%d").to_string();

            // Meter readings for Putra rooms
            let mut elec_prev = 0i64;
            let mut elec_curr = 0i64;
            let elec_amount: i64;
            let water_amount: i64;
            let net_amount: i64;

            if is_putra {
                let usage = 65 + ((ti as i64 * 17 + pi as i64 * 11) % 55);
                elec_prev = 1100 + ti as i64 * 180 + pi as i64 * 85;
                elec_curr = elec_prev + usage;
                elec_amount = usage * 1500;
                water_amount = 50_000;
                net_amount = 100_000;

                sqlx::query(
                    "INSERT INTO meter_readings (room_id, kind, period, previous_reading, current_reading, is_correction, recorded_by, created_at) \
                     VALUES ($1, 'electricity', $2, $3, $4, 0, $5, $6)",
                )
                .bind(rid)
                .bind(&ps)
                .bind(elec_prev)
                .bind(elec_curr)
                .bind(staff_id)
                .bind(&now)
                .execute(&mut *tx)
                .await?;
            } else {
                elec_amount = 125_000;
                water_amount = 0;
                net_amount = 75_000;
            }

            let subtotal = rent + elec_amount + water_amount + net_amount;
            let total = subtotal;

            // Current month mix: paid, partial, unpaid, overdue, draft
            let (stored_status, pay_kind, use_due) = if !is_current {
                ("issued", "full", due_date.clone())
            } else {
                match ti {
                    // Budi Santoso: partial payment with a pending proof uploaded
                    0 => (
                        "issued",
                        "partial",
                        per.day(28).format("%Y-%m-%d").to_string(),
                    ),
                    // Dimas: paid
                    1 => ("issued", "full", due_date.clone()),
                    // Fajar: overdue
                    2 => (
                        "issued",
                        "none",
                        cur.prev().day(25).format("%Y-%m-%d").to_string(),
                    ),
                    // Bagas: paid
                    3 => ("issued", "full", due_date.clone()),
                    // Rizky: upcoming unpaid
                    4 => (
                        "issued",
                        "none",
                        (time::today() + chrono::Duration::days(3))
                            .format("%Y-%m-%d")
                            .to_string(),
                    ),
                    // Arif: draft
                    5 => ("draft", "none", due_date.clone()),
                    // Sari Wulandari: unpaid upcoming
                    6 => (
                        "issued",
                        "none",
                        (time::today() + chrono::Duration::days(4))
                            .format("%Y-%m-%d")
                            .to_string(),
                    ),
                    // Nadia: paid
                    7 => ("issued", "full", due_date.clone()),
                    // Dewi: overdue partial
                    8 => (
                        "issued",
                        "partial",
                        cur.prev().day(22).format("%Y-%m-%d").to_string(),
                    ),
                    // Intan: paid
                    _ => ("issued", "full", due_date.clone()),
                }
            };

            let seq = inv_seqs.entry(per.compact()).or_insert(0);
            *seq += 1;
            let inv_num = format!("INV-{}-{seq:04}", per.compact());

            let inv_id: i64 = sqlx::query_scalar(
                "INSERT INTO invoices (organization_id, number, tenant_id, room_id, property_id, period, issue_date, due_date, status, \
                 tenant_name, property_name, room_number, subtotal, discount, previous_balance, total, created_by, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, 0, 0, $14, $15, $16, $16) RETURNING id",
            )
            .bind(org_id)
            .bind(&inv_num)
            .bind(tid)
            .bind(rid)
            .bind(pid)
            .bind(&ps)
            .bind(&issue_date)
            .bind(&use_due)
            .bind(stored_status)
            .bind(tname)
            .bind(pname)
            .bind(rnum)
            .bind(subtotal)
            .bind(total)
            .bind(owner_id)
            .bind(&now)
            .fetch_one(&mut *tx)
            .await?;

            // Snapshot line items
            sqlx::query(
                "INSERT INTO invoice_items (invoice_id, kind, description, quantity, unit_price, amount, sort_order) \
                 VALUES ($1, 'rent', $2, 1, $3, $3, 0)",
            )
            .bind(inv_id)
            .bind(format!("Sewa kamar {}", per.label()))
            .bind(rent)
            .execute(&mut *tx)
            .await?;

            if is_putra {
                let usage = elec_curr - elec_prev;
                sqlx::query(
                    "INSERT INTO invoice_items (invoice_id, kind, description, quantity, unit_price, amount, meter_previous, meter_current, sort_order) \
                     VALUES ($1, 'electricity', $2, $3, 1500, $4, $5, $6, 1)",
                )
                .bind(inv_id)
                .bind(format!("Listrik {usage} kWh"))
                .bind(usage)
                .bind(elec_amount)
                .bind(elec_prev)
                .bind(elec_curr)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "INSERT INTO invoice_items (invoice_id, kind, description, quantity, unit_price, amount, sort_order) \
                     VALUES ($1, 'water', 'Air (tetap)', 1, 50000, 50000, 2)",
                )
                .bind(inv_id)
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query(
                    "INSERT INTO invoice_items (invoice_id, kind, description, quantity, unit_price, amount, sort_order) \
                     VALUES ($1, 'electricity', 'Listrik (tetap)', 1, 125000, 125000, 1)",
                )
                .bind(inv_id)
                .execute(&mut *tx)
                .await?;
            }

            sqlx::query(
                "INSERT INTO invoice_items (invoice_id, kind, description, quantity, unit_price, amount, sort_order) \
                 VALUES ($1, 'internet', 'Internet', 1, $2, $2, 3)",
            )
            .bind(inv_id)
            .bind(net_amount)
            .execute(&mut *tx)
            .await?;

            if pay_kind == "full" || pay_kind == "partial" {
                let pay_amt = if pay_kind == "full" { total } else { 800_000 };
                let pay_day = if is_current {
                    time::today().format("%Y-%m-%d").to_string()
                } else {
                    per.day((4 + (ti as u32 % 6)).min(28))
                        .format("%Y-%m-%d")
                        .to_string()
                };
                let pay_p = time::parse_date(&pay_day).map(Period::of).unwrap_or(*per);
                let ks = kwt_seqs.entry(pay_p.compact()).or_insert(0);
                *ks += 1;
                let kwt = format!("KWT-{}-{ks:04}", pay_p.compact());
                let method = methods[(ti + pi) % methods.len()];

                sqlx::query(
                    "INSERT INTO payments (organization_id, invoice_id, receipt_number, amount, paid_at, method, reference, recorded_by, created_at) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
                )
                .bind(org_id)
                .bind(inv_id)
                .bind(&kwt)
                .bind(pay_amt)
                .bind(&pay_day)
                .bind(method)
                .bind((method == "transfer").then(|| format!("TRF{}{:03}", per.compact(), ti + 1)))
                .bind(if ti % 2 == 0 { owner_id } else { staff_id })
                .bind(&now)
                .execute(&mut *tx)
                .await?;
            }

            if is_current {
                if ti == 0 {
                    budi_open_inv = Some((inv_id, inv_num.clone(), total - 800_000));
                } else if ti == 2 {
                    overdue_inv = Some((inv_id, inv_num.clone(), tname.to_string(), total));
                } else if ti == 6 {
                    sari_open_inv = Some((inv_id, inv_num.clone()));
                }
            }
        }
    }

    // Seed one sample proof file for Budi's remaining balance
    std::fs::create_dir_all(upload_dir)?;
    let proof_file = "sample-proof-bca.png";
    std::fs::write(upload_dir.join(proof_file), SAMPLE_PNG)?;
    if let Some((b_inv_id, b_num, rem)) = budi_open_inv {
        sqlx::query(
            "INSERT INTO payment_proofs (invoice_id, uploaded_by, file_name, original_name, mime, size_bytes, claimed_amount, status, created_at) \
             SELECT $1, u.id, $2, 'bukti-transfer-bca.png', 'image/png', $3, $4, 'pending', $5 \
             FROM users u WHERE u.email = 'budi@penyewa.id'",
        )
        .bind(b_inv_id)
        .bind(proof_file)
        .bind(SAMPLE_PNG.len() as i64)
        .bind(rem)
        .bind(&now)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO notifications (organization_id, user_id, audience, kind, title, body, link, created_at) \
             VALUES ($1, NULL, 'staff', 'proof.uploaded', 'Bukti bayar menunggu verifikasi', $2, '/pembayaran?tab=proofs', $3)",
        )
        .bind(org_id)
        .bind(format!("Budi Santoso mengunggah bukti untuk {b_num} (A1)"))
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }

    if let Some((o_inv_id, o_num, o_name, o_amt)) = overdue_inv {
        sqlx::query(
            "INSERT INTO reminders (invoice_id, kind, channel, message, created_by, created_at) \
             VALUES ($1, 'overdue', 'whatsapp', $2, $3, $4)",
        )
        .bind(o_inv_id)
        .bind(format!(
            "Halo {o_name}, ini pengingat pembayaran kos untuk periode {} sebesar {}. Tagihan telah melewati jatuh tempo. Terima kasih.",
            cur.label(),
            time::rupiah(o_amt)
        ))
        .bind(staff_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO notifications (organization_id, user_id, audience, kind, title, body, link, created_at) \
             VALUES ($1, NULL, 'staff', 'invoice.overdue', 'Tagihan melewati jatuh tempo', $2, $3, $4)",
        )
        .bind(org_id)
        .bind(format!("{o_name} ({o_num}) belum menyelesaikan tagihan {}", time::rupiah(o_amt)))
        .bind(format!("/tagihan/{o_inv_id}"))
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }

    if let Some((s_inv_id, s_num)) = sari_open_inv {
        sqlx::query(
            "INSERT INTO notifications (organization_id, user_id, audience, kind, title, body, link, created_at) \
             SELECT $1, u.id, 'user', 'invoice.issued', $2, $3, $4, $5 \
             FROM users u WHERE u.email = 'sari@penyewa.id'",
        )
        .bind(org_id)
        .bind(format!("Tagihan {} terbit", cur.label()))
        .bind(format!("Tagihan {s_num} untuk kamar C1 sudah tersedia"))
        .bind(format!("/portal/tagihan/{s_inv_id}"))
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }

    // Expenses across the last 6 months
    for (pi, per) in periods.iter().enumerate() {
        let expenses = [
            (
                Some(prop_putra),
                "electricity",
                "Token listrik area umum Putra",
                420_000i64,
                5u32,
            ),
            (
                Some(prop_putra),
                "internet",
                "Langganan IndiHome Putra 100 Mbps",
                385_000,
                8,
            ),
            (
                Some(prop_putri),
                "internet",
                "Langganan IndiHome Putri 100 Mbps",
                365_000,
                8,
            ),
            (
                None,
                "cleaning",
                "Jasa kebersihan & angkut sampah",
                250_000,
                15,
            ),
        ];
        for (prop, cat, desc, amt, day) in expenses {
            sqlx::query(
                "INSERT INTO expenses (organization_id, property_id, category, description, amount, spent_at, recorded_by, created_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(org_id)
            .bind(prop)
            .bind(cat)
            .bind(desc)
            .bind(amt)
            .bind(per.day(day).format("%Y-%m-%d").to_string())
            .bind(staff_id)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
        }
        if pi % 2 == 1 {
            sqlx::query(
                "INSERT INTO expenses (organization_id, property_id, category, description, amount, spent_at, notes, recorded_by, created_at) \
                 VALUES ($1, $2, 'maintenance', $3, $4, $5, $6, $7, $8)",
            )
            .bind(org_id)
            .bind(prop_putra)
            .bind(if pi == 5 { "Perbaikan AC kamar B4" } else { "Ganti kran & lampu lorong" })
            .bind(if pi == 5 { 475_000i64 } else { 185_000i64 })
            .bind(per.day(18).format("%Y-%m-%d").to_string())
            .bind("Nota tersimpan di arsip pengelola")
            .bind(owner_id)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
        }
    }

    // Initial activity log entries
    let logs = [
        (
            "property.create",
            "property",
            prop_putra,
            "Menambah properti Kos Cendana Putra",
        ),
        (
            "property.create",
            "property",
            prop_putri,
            "Menambah properti Kos Cendana Putri",
        ),
        (
            "invoice.create",
            "invoice",
            1i64,
            "Membuat tagihan bulanan periode berjalan",
        ),
        (
            "payment.record",
            "payment",
            1i64,
            "Mencatat pembayaran lunas untuk Dimas Pratama (A2)",
        ),
        (
            "expense.create",
            "expense",
            1i64,
            "Mencatat perbaikan AC kamar B4 sebesar Rp475.000",
        ),
    ];
    for (act, ent, eid, detail) in logs {
        sqlx::query(
            "INSERT INTO activity_logs (organization_id, user_id, user_name, action, entity, entity_id, detail, created_at) \
             VALUES ($1, $2, 'Hendra Wijaya', $3, $4, $5, $6, $7)",
        )
        .bind(org_id)
        .bind(owner_id)
        .bind(act)
        .bind(ent)
        .bind(eid)
        .bind(detail)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(true)
}
