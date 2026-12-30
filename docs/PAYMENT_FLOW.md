# KoKos Online Payment Flow & Architecture (Hardened)

Dokumen ini menjelaskan arsitektur, siklus hidup transaksi, keamanan webhook, reliabilitas retry, konkurensi database, dan model akuntansi sistem pembayaran online **KoKos** (QRIS Dinamis, Virtual Account, dan Transfer Manual).

## 1. Arsitektur Provider-Independent & Single-Merchant Policy

Seluruh logika bisnis pembayaran dipisahkan dari logika tagihan (`invoices`) melalui trait `PaymentProvider` di `backend/src/payment/provider.rs`:

```text
Tenant Portal / Owner UI
        │
        ▼
  routes/online_payments.rs
        │
        ▼
  payment/service.rs  ◄─── DB write locks (Postgres FOR UPDATE / SQLite BEGIN IMMEDIATE)
        │
        ├── payment/provider.rs (trait PaymentProvider)
        │     ├── gateways/midtrans.rs     (Midtrans Core API v2: QRIS, VA, Mandiri echannel)
        │     └── gateways/sandbox_sim.rs  (Simulator sandbox, ditolak otomatis di production)
        │
        └── payment/qris/     (Core TLV, CRC16-CCITT, parser, validator, converter static→dynamic)
```

- **Midtrans Core API v2** memisahkan kredensial sesuai tujuan:
  - `PAYMENT_SERVER_KEY`: hanya untuk HTTP Basic Auth API Midtrans.
  - `PAYMENT_SIGNATURE_SECRET_KEY`: khusus untuk verifikasi SHA-512 webhook (`Settings > Access Keys`).
  - `PAYMENT_CLIENT_KEY`: opsional untuk identifikasi frontend (tidak pernah dipakai sebagai secret server).
  - `PAYMENT_MERCHANT_ID`: wajib cocok dengan payload webhook saat mode produksi.
- **Mode Single-Merchant**: Dalam konfigurasi global saat ini (`PAYMENT_SINGLE_MERCHANT_MODE=true`), satu deployment produksi melayani **satu merchant / satu organisasi utama**. Upaya organisasi tambahan membuat transaksi live akan ditolak eksplisit hingga kredensial per-organisasi dikonfigurasi.
- **QRIS Dinamis Core (`backend/src/payment/qris/`)**: Mengadaptasi algoritma TLV/CRC16/validasi/konversi dari [verssache/qris-dinamis](https://github.com/verssache/qris-dinamis) (lisensi MIT). Untuk pembayaran produksi, KoKos memprioritaskan `qr_string` dari payment gateway; konverter lokal tidak pernah dipakai untuk mengklaim pembayaran berhasil.

## 2. Siklus Hidup Transaksi (`payment_attempts` & `creation_state`)

`payment_attempts` terpisah dari buku besar `payments`:

| Status efektif API | Arti |
| --- | --- |
| `created` / `pending_provider` | Intent & reservasi saldo sudah tersimpan di DB sebelum HTTP call ke provider |
| `creation_unknown` | HTTP call timeout/terputus; reservasi **ditahan** dan dipulihkan via `get_payment_status` (tidak membuat tagihan ganda) |
| `pending` | Kode QRIS / VA aktif menunggu pembayaran sebelum `expires_at` |
| `succeeded` | Terverifikasi oleh webhook provider; otomatis tercatat ke `payments` dengan kuitansi `KWT-YYYYMM-XXXX` |
| `failed` | Gagal definitif di provider |
| `expired` | Melewati `expires_at`; reservasi saldo dilepas |
| `cancelled` | Dibatalkan oleh penyewa/pengelola; reservasi dilepas |
| `refunded` | Refund penuh berhasil diproses oleh pemilik (`payment_refunds`) |

## 3. Proteksi Konkurensi Database-Level & Idempotensi

1. **Database-Level Locking**: `db::begin_write_tx` + `db::lock_invoice` menggantikan kunci mutex lokal proses:
   - **PostgreSQL**: transaksi standar + `SELECT id FROM invoices WHERE id = $1 FOR UPDATE`.
   - **SQLite**: `BEGIN IMMEDIATE` dengan retry terbatas untuk `SQLITE_BUSY` + `busy_timeout = 5000`.
2. **Reservasi Saldo**: `available = effective_total - paid - SUM(pending attempts)`.
3. **Stable Idempotency Key**: Frontend menyimpan kunci idempoten stabil di `sessionStorage` per intent pembayaran (`invoice_id + method + bank + amount`). Retry jaringan tidak pernah membuat kunci baru (`Date.now()` sudah dihapus).
4. **Isolasi Sandbox vs Production**: `payments.payment_env` dan `is_test` memisahkan dana uji dari dana nyata. Di mode produksi, semua query saldo tagihan, dashboard, laporan, pengingat, dan ekspor CSV mengecualikan `is_test = 1`, dan webhook sandbox ditolak.

## 4. Webhook Security & Durable Retry Pipeline

Endpoint `POST /api/webhooks/payments/{provider}` memverifikasi signature secara kriptografis:

- **Midtrans**: `SHA512(order_id + status_code + gross_amount + PAYMENT_SIGNATURE_SECRET_KEY)` dengan *constant-time comparison*, validasi 3-digit `status_code`, `merchant_id`, `currency == "IDR"`, whitelist `transaction_status`, dan aturan ketat `capture` (`fraud_status == "accept"` hanya untuk metode kartu; QRIS/VA wajib `settlement`).
- **Siklus Event (`payment_webhook_events`)**:
  - `received` → `processing` (klaim atomik dengan `processing_started_at` untuk pemulihan worker crash) → `processed`.
  - Kegagalan transien → `retryable` dengan *exponential backoff + jitter* (`next_retry_at`). Worker latar belakang memproses ulang otomatis tiap 30 detik.
  - Melebihi batas percobaan (8×) atau error permanen/signature tidak valid → `failed_permanent` (*dead-letter*). Pemilik dapat meninjau dan memicu ulang event terverifikasi lewat `GET /api/owner/webhooks` & `POST /api/owner/webhooks/{id}/retry`.

## 5. Buku Besar Penyesuaian, Refund & Carry-Forward

- **`invoice_adjustments`** (signed integer Rupiah): mencatat penyesuaian eksplisit tanpa menulis ulang snapshot tagihan terbit:
  - `refund_reopen`: membuka kembali kewajiban tagihan sebesar refund yang berhasil.
  - `void_carry_forward`: menyinkronkan saldo tagihan periode lanjutan saat pembayaran periode lama dibatalkan (`void`).
- **`customer_credits`**: mencatat kewajiban kredit penyewa ketika terjadi `overpayment_conflict` sehingga dana masuk tidak pernah hilang diam-diam.
- **Kebijakan Refund Midtrans**:
  - **QRIS**: mendukung refund otomatis via API (`refund_method = 'gateway'`) dengan `idempotency_key` dan pemulihan `creation_unknown`.
  - **Virtual Account / Bank Transfer**: Midtrans tidak mendukung refund API otomatis → masuk alur `manual_processing` (`refund_method = 'manual'`) yang wajib menyertakan rekening tujuan dan konfirmasi referensi transfer oleh pemilik (`POST /api/owner/refunds/{id}/complete`).

## 6. Rekonsiliasi Latar Belakang

Worker rekonsiliasi berjalan setiap 5 menit (dan dapat dipicu manual oleh pemilik lewat `POST /api/owner/reconciliation/run`), mencatat riwayat di `reconciliation_runs`, serta mendeteksi transaksi `succeeded` tanpa entri `payments`, `creation_unknown` menggantung, dan anomali `is_test = 1` di produksi tanpa mengubah catatan ambigu secara otomatis.
