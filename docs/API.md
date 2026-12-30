# Kosan API Documentation

Semua endpoint berada di bawah prefix `/api`. Respons dan body menggunakan JSON kecuali unggah berkas (`multipart/form-data`), unduhan bukti bayar, dan ekspor CSV (`text/csv`).

## Keamanan & Konvensi

- **Autentikasi**: Cookie sesi `kosan_session` (`HttpOnly`, `SameSite=Lax`).
- **Proteksi CSRF**: Semua request non-`GET` wajib menyertakan header `X-Requested-With: Kosan`.
- **Peran**: `owner` (Pemilik), `staff` (Staf), `tenant` (Penyewa).
- **Format Uang**: Seluruh nominal berupa integer Rupiah (contoh: `1500000` untuk `Rp1.500.000`).
- **Format Tanggal**: ISO `YYYY-MM-DD` (tanggal) dan `YYYY-MM` (periode).
- **Format Error**:
  ```json
  {
    "error": {
      "code": "validation",
      "message": "Data belum lengkap",
      "fields": { "amount": "Nominal melebihi sisa tagihan (Rp500.000)" }
    }
  }
  ```

## Auth

| Method | Path | Akses | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/api/health` | Publik | Pemeriksaan status server (`ok`) |
| `POST` | `/api/auth/login` | Publik | Masuk dengan `{ email, password }`, set cookie sesi |
| `POST` | `/api/auth/logout` | Autentikasi | Menghapus sesi & cookie |
| `GET` | `/api/auth/me` | Autentikasi | Profil user aktif & organisasi |
| `POST` | `/api/auth/password` | Autentikasi | Ganti kata sandi `{ current, new }`, mencabut seluruh sesi aktif lain & mencatat audit |

## Dashboard & Pencarian

| Method | Path | Akses | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/api/dashboard` | Staff+ | Metrik utama, seri 6 bulan, breakdown status, jatuh tempo, pembayaran terbaru, aktivitas |
| `GET` | `/api/search?q=...` | Staff+ | Pencarian cepat properti, kamar, penyewa, dan tagihan |

## Properti, Kamar & Meteran

| Method | Path | Akses | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/api/properties?archived=false` | Staff+ | Daftar properti beserta statistik kamar |
| `POST` | `/api/properties` | Owner | Tambah properti baru |
| `GET` | `/api/properties/{id}` | Staff+ | Detail properti, daftar kamar, ringkasan bulan ini |
| `PUT` | `/api/properties/{id}` | Owner | Ubah properti & skema tarif (tidak mengubah tagihan lama) |
| `POST` | `/api/properties/{id}/archive` | Owner | Arsipkan properti tanpa kamar terisi |
| `DELETE` | `/api/properties/{id}` | Owner | Hapus permanen (hanya bila belum punya riwayat sewa/tagihan) |
| `POST` | `/api/properties/{id}/rooms` | Staff+ | Tambah kamar |
| `GET` | `/api/properties/{id}/meters?period=YYYY-MM` | Staff+ | Lembar pembacaan meteran per periode |
| `POST` | `/api/properties/{id}/meters` | Staff+ | Simpan pembacaan meteran (tolak angka mundur kecuali koreksi + catatan) |
| `GET` | `/api/rooms` | Staff+ | Daftar kamar lintas properti (`property_id`, `status`, `q`) |
| `PUT` | `/api/rooms/{id}` | Staff+ | Ubah kamar |
| `POST` | `/api/rooms/{id}/archive` | Owner | Arsipkan kamar kosong |

## Penyewa

| Method | Path | Akses | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/api/tenants` | Staff+ | Daftar paginasi penyewa (`q`, `status`, `property_id`, `sort`, `dir`, `page`, `per_page`) |
| `POST` | `/api/tenants` | Staff+ | Tambah penyewa (bisa langsung dengan `assign`) |
| `GET` | `/api/tenants/{id}` | Staff+ | Detail penyewa, riwayat kamar, tagihan, pembayaran, akun portal |
| `PUT` | `/api/tenants/{id}` | Staff+ | Ubah profil penyewa |
| `POST` | `/api/tenants/{id}/assign` | Staff+ | Tempatkan penyewa ke kamar tersedia |
| `POST` | `/api/tenants/{id}/checkout` | Staff+ | Catat tanggal keluar & bebaskan kamar |
| `POST` | `/api/tenants/{id}/archive` | Owner | Arsipkan penyewa tanpa kamar & tunggakan |
| `POST` | `/api/tenants/{id}/account` | Staff+ | Buat / atur ulang akun login portal penyewa |

## Tagihan (Invoices)

| Method | Path | Akses | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/api/invoices` | Staff+ | Daftar paginasi + jumlah per status (`status`, `period`, `property_id`, `q`) |
| `POST` | `/api/invoices/preview` | Staff+ | Pratinjau kalkulasi tagihan sebelum disimpan |
| `POST` | `/api/invoices/generate` | Staff+ | Buat tagihan massal/terpilih secara transaksional & idempoten |
| `GET` | `/api/invoices/{id}` | Staff+ / Penyewa pemilik | Detail lengkap tagihan, item, pembayaran, bukti, aktivitas |
| `PUT` | `/api/invoices/{id}` | Staff+ | Ubah draf tagihan (biaya tambahan, diskon, jatuh tempo, catatan) |
| `POST` | `/api/invoices/{id}/issue` | Staff+ | Terbitkan draf tagihan |
| `POST` | `/api/invoices/{id}/cancel` | Staff+ (draf) / Owner (terbit) | Batalkan tagihan tanpa pembayaran |

## Pembayaran & Bukti Transfer

| Method | Path | Akses | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/api/payments` | Staff+ | Daftar paginasi pembayaran (`q`, `method`, `status`, `from`, `to`, `property_id`) |
| `GET` | `/api/payments/{id}` | Staff+ / Penyewa pemilik | Detail kuitansi pembayaran |
| `POST` | `/api/invoices/{id}/payments` | Staff+ | Catat pembayaran (penuh/sebagian, cegah lebih bayar, opsional `proof_id`) |
| `POST` | `/api/payments/{id}/void` | Owner | Batalkan pembayaran beralasan (tidak dihapus dari DB) |
| `GET` | `/api/proofs` | Staff+ | Daftar bukti pembayaran |
| `POST` | `/api/invoices/{id}/proofs` | Staff+ / Penyewa pemilik | Unggah bukti bayar (`multipart/form-data`: `file`, opsional `claimed_amount`) |
| `GET` | `/api/proofs/{id}/file` | Staff+ / Penyewa pemilik | Streaming berkas bukti bayar |
| `POST` | `/api/proofs/{id}/reject` | Staff+ | Tolak bukti pembayaran dengan `review_note` |

## Pengeluaran, Pengingat, Laporan & Pengaturan

| Method | Path | Akses | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/api/expenses` | Staff+ | Daftar paginasi pengeluaran + `total_amount` |
| `POST` | `/api/expenses` | Staff+ | Catat pengeluaran |
| `PUT` | `/api/expenses/{id}` | Staff+ | Ubah pengeluaran |
| `DELETE` | `/api/expenses/{id}` | Owner | Hapus pengeluaran |
| `GET` | `/api/reminders` | Staff+ | Tagihan jatuh tempo/terlambat dengan teks siap kirim & tautan WhatsApp |
| `POST` | `/api/reminders` | Staff+ | Catat aksi persiapan pengingat (`whatsapp` / `copy`) |
| `GET` | `/api/reminders/history` | Staff+ | Riwayat pengingat |
| `GET` | `/api/reports/summary` | Staff+ | Ringkasan laporan keuangan & okupansi (`from`, `to`, `property_id`) |
| `GET` | `/api/reports/export/{kind}` | Staff+ | Ekspor CSV (`invoices`, `payments`, `expenses`, `tenants`, `monthly`) |
| `GET` | `/api/notifications` | Autentikasi | Notifikasi sesuai peran user |
| `POST` | `/api/notifications/read` | Autentikasi | Tandai notifikasi dibaca (`id` atau `all: true`) |
| `GET` | `/api/activity` | Staff+ | Paginasi log audit |
| `GET` | `/api/settings` | Staff+ | Pengaturan usaha kos |
| `PUT` | `/api/settings` | Owner | Ubah pengaturan usaha kos |
| `GET` | `/api/users` | Owner | Daftar akun pemilik & staf |
| `POST` | `/api/users` | Owner | Tambah akun tim |
| `PUT` | `/api/users/{id}` | Owner | Ubah / nonaktifkan akun tim |
| `GET` | `/api/portal` | Tenant | Ringkasan portal khusus penyewa yang sedang masuk |

## Pembayaran Online, QRIS Dinamis, Webhook & Rekonsiliasi

| Method | Path | Akses | Keterangan |
| --- | --- | --- | --- |
| `GET` | `/api/payments/methods` | Autentikasi | Daftar metode aktif (`qris`, `bank_transfer`, `manual_transfer`), daftar bank provider, status sandbox, & rekening manual |
| `GET` | `/api/invoices/{id}/payment-attempts` | Staff+ / Penyewa pemilik | Daftar transaksi online untuk sebuah tagihan |
| `POST` | `/api/invoices/{id}/payment-attempts` | Staff+ / Penyewa pemilik | Buat transaksi QRIS Dinamis / VA `{ payment_method, bank_code?, amount?, idempotency_key? }` |
| `GET` | `/api/payment-attempts/{id}` | Staff+ / Penyewa pemilik | Detail transaksi online beserta kuitansi bila sudah lunas |
| `GET` | `/api/payment-attempts/{id}/status` | Staff+ / Penyewa pemilik | Status ringkas & sisa waktu untuk polling frontend (auto-expire) |
| `POST` | `/api/payment-attempts/{id}/cancel` | Staff+ / Penyewa pemilik | Batalkan transaksi menunggu & lepas reservasi saldo |
| `POST` | `/api/webhooks/payments/{provider}` | Signature Provider | Webhook verifikasi otomatis (tanpa CSRF/sesi; wajib signature valid) |
| `POST` | `/api/sandbox/simulate-webhook` | Sandbox Only (`404` di prod) | Simulasi webhook HMAC-SHA256 (`succeeded` / `failed` / `expired`) |
| `GET` | `/api/owner/payments` | Staff+ | Statistik pembayaran online + tabel paginasi `payment_attempts` |
| `GET` | `/api/owner/payments/{id}` | Staff+ | Detail transaksi, log event webhook, dan riwayat refund |
| `POST` | `/api/owner/payments/{id}/sync` | Staff+ | Sinkronisasi status langsung ke provider |
| `POST` | `/api/owner/payments/{id}/refund` | Owner | Proses refund (QRIS otomatis / VA `manual_processing` + `destination_account`, idempoten, membuka kembali saldo via `invoice_adjustments`) |
| `POST` | `/api/owner/refunds/{id}/complete` | Owner | Finalisasi refund manual VA dengan `{ reference }` |
| `GET` | `/api/owner/webhooks` | Owner | Monitoring event webhook, retry tertunda, dan dead-letter |
| `POST` | `/api/owner/webhooks/{id}/retry` | Owner | Memicu ulang pemrosesan event webhook terverifikasi |
| `GET` | `/api/owner/reconciliation/runs` | Staff+ | Riwayat eksekusi sweep rekonsiliasi |
| `POST` | `/api/owner/reconciliation/run` | Owner | Menjalankan sweep rekonsiliasi manual |
| `GET` | `/api/owner/payments/reconciliation` | Staff+ | Daftar selisih rekonsiliasi (`open` / `resolved` / `ignored`) |
| `POST` | `/api/owner/payments/reconciliation/{id}/resolve` | Owner | Selesaikan atau abaikan item rekonsiliasi dengan catatan |
