# KoKos Online Payment Flow & Architecture

Dokumen ini menjelaskan arsitektur, siklus hidup transaksi, keamanan webhook, dan strategi konkurensi sistem pembayaran online **KoKos** (QRIS Dinamis, Virtual Account, dan Transfer Manual).

## 1. Arsitektur Provider-Independent

Seluruh logika bisnis pembayaran dipisahkan dari logika tagihan (`invoices`) melalui trait `PaymentProvider` di `backend/src/payment/provider.rs`:

```text
Tenant Portal / Owner UI
        │
        ▼
  routes/online_payments.rs
        │
        ▼
  payment/service.rs  ◄─── Per-invoice async lock + DB transactions
        │
        ├── payment/provider.rs (trait PaymentProvider)
        │     ├── gateways/midtrans.rs     (Midtrans Core API v2: QRIS, BCA/BNI/BRI/Permata/CIMB VA, Mandiri echannel)
        │     └── gateways/sandbox_sim.rs  (Simulator sandbox, ditolak otomatis di production)
        │
        └── payment/qris/     (Core TLV, CRC16-CCITT, parser, validator, converter static→dynamic)
```

- **Midtrans Core API v2** dipilih sebagai integrasi produksi pertama karena mendukung QRIS Dinamis (`qr_string` + expiry), Virtual Account multi-bank (BCA, BNI, BRI, Permata, CIMB, Mandiri echannel), status check API, expire API, refund API, dan verifikasi webhook SHA-512.
- **QRIS Dinamis Core (`backend/src/payment/qris/`)**: Mengadaptasi algoritma TLV/CRC16/validasi/konversi dari [verssache/qris-dinamis](https://github.com/verssache/qris-dinamis) (lisensi MIT). Untuk pembayaran produksi, KoKos memprioritaskan `qr_string` dari payment gateway; konverter statis→dinamis hanya dipakai untuk utilitas validasi/pengujian dan simulator sandbox — **tidak pernah** dipakai untuk mengklaim pembayaran berhasil.

## 2. Siklus Hidup Transaksi (`payment_attempts`)

`payment_attempts` terpisah dari buku besar `payments`:

| Status | Arti |
| --- | --- |
| `created` | Reservasi saldo dibuat sebelum memanggil API gateway |
| `pending` | Kode QRIS / VA aktif dan menunggu pembayaran sebelum `expires_at` |
| `succeeded` | Terverifikasi oleh webhook provider; otomatis tercatat ke tabel `payments` dengan kuitansi `KWT-YYYYMM-XXXX` |
| `failed` | Gagal saat pembuatan di gateway atau ditolak provider |
| `expired` | Melewati `expires_at`; reservasi saldo otomatis dilepas |
| `cancelled` | Dibatalkan oleh penyewa/pengelola; reservasi dilepas |
| `refunded` | Refund penuh berhasil diproses oleh pemilik (`payment_refunds`) |

## 3. Proteksi Konkurensi & Idempotensi

1. **Per-Invoice Async Lock**: `PaymentService` mengunci operasi pembuatan transaksi, pembatalan, sinkronisasi, dan penyelesaian webhook per `invoice_id` sehingga aman di SQLite maupun PostgreSQL.
2. **Reservasi Saldo**: Saat membuat transaksi baru, backend menghitung `available = remaining - SUM(pending attempts)`. Dua request bersamaan untuk nominal penuh menghasilkan tepat `1 × 200 OK` dan `1 × 409 Conflict`.
3. **Idempotency Key**: `payment_attempts.idempotency_key` bersifat `UNIQUE`. Request ulang dengan kunci sama mengembalikan transaksi yang sama tanpa memanggil gateway dua kali.
4. **Deduplikasi Webhook**: `payment_webhook_events` memiliki constraint `UNIQUE (provider, provider_event_id)`. Pengiriman ulang webhook mengembalikan `200 OK` dengan `duplicate: true`.
5. **Indeks Unik Buku Besar**: `idx_payments_attempt` mencegah satu `payment_attempt_id` tercatat lebih dari sekali di tabel `payments`.

## 4. Keamanan Webhook

Endpoint `POST /api/webhooks/payments/{provider}` dipasang di luar middleware CSRF karena autentikasinya menggunakan tanda tangan kriptografis provider:

- **Midtrans**: `SHA512(order_id + status_code + gross_amount + server_key)` dibandingkan dengan *constant-time comparison* (`subtle::ConstantTimeEq`). `merchant_id`, `currency` (`IDR`), dan `gross_amount` (parsing string desimal tanpa float) wajib cocok.
- **Sandbox Simulator**: `HMAC-SHA256` pada header `X-Kosan-Signature` menggunakan `PAYMENT_WEBHOOK_SECRET`.
- Webhook dengan signature tidak valid dicatat dengan `signature_verified = 0` dan ditolak `401 Unauthorized`.

## 5. Penanganan Selisih & Rekonsiliasi (`payment_reconciliations`)

Jika terjadi anomali, transaksi tidak pernah hilang diam-diam atau membuat saldo tagihan salah:

- `amount_mismatch`: Nominal/mata uang webhook berbeda dari transaksi — tidak diselesaikan otomatis, masuk antrean rekonsiliasi.
- `late_payment_after_expiry`: Pembayaran masuk setelah kedaluwarsa/dibatalkan. Jika sisa tagihan masih cukup, otomatis tercatat dan tetap diberi flag rekonsiliasi.
- `overpayment_conflict`: Pembayaran masuk melebihi sisa tagihan saat ini — ditahan untuk ditinjau/refund oleh pemilik.
- `orphan_webhook`: Webhook diterima untuk referensi transaksi yang tidak ditemukan.

## 6. Refund & Pemisahan Mode Sandbox

- Refund hanya dapat dipicu oleh peran `owner` (`POST /api/owner/payments/{id}/refund`).
- Pembayaran asli di tabel `payments` **tidak pernah dihapus**; refund dicatat terpisah di `payment_refunds`.
- `PAYMENT_PROVIDER=sandbox_sim` akan **ditolak saat startup** bila `PAYMENT_ENVIRONMENT=production`.
- Endpoint simulasi `POST /api/sandbox/simulate-webhook` mengembalikan `404` di luar mode sandbox simulator.
