# Kosan — Aplikasi Manajemen & Tagihan Kos

Kosan adalah aplikasi web manajemen dan penagihan rumah kos untuk pemilik, staf pengelola, dan penyewa di Indonesia. Seluruh perhitungan uang menggunakan bilangan bulat Rupiah (tanpa floating-point), dengan format Indonesia (`Rp1.500.000`, `DD MMMM YYYY`, zona waktu `Asia/Jakarta`).

## Fitur Utama

- **Ringkasan Keuangan**: Kas masuk bulan ini vs bulan lalu, piutang aktif, keterisian kamar, grafik arus kas 6 bulan, breakdown status tagihan, jatuh tempo terdekat, dan log aktivitas.
- **Properti & Kamar**: Multi-properti dengan pilihan metode tagih listrik & air masing-masing (`Termasuk sewa`, `Biaya tetap`, atau `Sesuai meteran`), denah kamar visual per lantai, dan pencatatan meteran dengan validasi angka mundur & catatan koreksi.
- **Penyewa**: Data lengkap, riwayat penempatan kamar, riwayat tagihan/pembayaran, keluar kamar (otomatis mengubah status kamar menjadi tersedia), serta pembuatan/reset akun portal penyewa.
- **Mesin Tagihan Bulanan**: Pembuatan tagihan massal atau per penyewa dengan pratinjau langsung, pencegahan duplikasi (unik di level database + transaksi), snapshot tarif historis, pemindahan sisa tagihan sebelumnya, editor draf, penerbitan, pembatalan beralasan, dan tampilan cetak.
- **Pembayaran Online & QRIS Dinamis**: Portal penyewa mendukung pemilihan metode **QRIS Dinamis** (QR code + countdown + unduh PNG), **Transfer Bank / Virtual Account** (adapter provider-independent dengan **Midtrans Core API v2**: BCA, BNI, BRI, Mandiri echannel, Permata, CIMB), serta **Transfer Manual** dengan unggah bukti. Verifikasi pembayaran dilakukan otomatis melalui webhook bertanda tangan kriptografis, idempoten, tahan konkurensi, lengkap dengan rekonsiliasi dan refund khusus pemilik.
- **Pembayaran & Bukti Transfer**: Pembayaran penuh atau sebagian, multi-pembayaran per tagihan, validasi agar tidak melebihi sisa tagihan, nomor kuitansi otomatis (`KWT-YYYYMM-0001`), pembatalan (void) khusus pemilik dengan jejak audit, unggah & verifikasi bukti bayar (JPG/PNG/WebP/PDF).
- **Pengeluaran**: Pencatatan biaya operasional per properti dan kategori.
- **Pengingat WhatsApp**: Daftar tagihan jatuh tempo/terlambat dengan templat pesan yang bisa disesuaikan, tombol salin teks, dan tautan `wa.me` siap kirim (riwayat tercatat tanpa mengklaim pengiriman otomatis).
- **Laporan & Ekspor CSV**: Ringkasan pemasukan, pengeluaran, laba bersih, metode pembayaran, okupansi, riwayat penyewa, serta unduhan CSV (`bulanan`, `tagihan`, `pembayaran`, `pengeluaran`, `penyewa`).
- **Portal Penyewa**: Antarmuka sederhana khusus penyewa dengan isolasi data ketat di backend (melihat tagihan sendiri, instruksi bayar, unggah bukti transfer, dan riwayat kuitansi).
- **Keamanan**: Password di-hash menggunakan Argon2, sesi berbasis cookie `HttpOnly` + `SameSite=Lax` (token di-hash SHA-256 di DB), pencabutan sesi aktif lain saat ganti/reset sandi, proteksi CSRF via header `X-Requested-With`, rate-limiter terbatas (IP + email + unggahan), validasi magic-byte + decode & re-encode gambar bukti bayar, dan RBAC (`owner`, `staff`, `tenant`).

## Arsitektur

- **Backend**: Rust, Axum 0.8, Tokio, SQLx (`Any`: SQLite untuk dev, PostgreSQL untuk produksi), Serde, Argon2, Tracing.
- **Frontend**: SvelteKit 2 (Svelte 5, TypeScript, `adapter-static`), CSS design system khusus (warm off-white + muted forest green + selective glassmorphism + mode gelap), ikon Solar linear dari `@iconify-json/solar` (sumber yang sama dengan [icons.d2studio.dev](https://icons.d2studio.dev/)).
- **Database**: Migrasi SQL terpisah untuk SQLite (`backend/migrations/sqlite/`) dan PostgreSQL (`backend/migrations/postgres/`).

## Cara Menjalankan (Lokal dengan SQLite)

### 1. Bangun Frontend

```bash
cd frontend
npm install
npm run build
```

### 2. Jalankan Backend

Pastikan Rust toolchain sudah terpasang. Di direktori `backend/`:

```bash
# Salin contoh env ke .env bila perlu
cd backend
STATIC_DIR=../frontend/build DATABASE_URL=sqlite://data/kosan.db SEED_DEMO=1 cargo run --release
```

Di Windows PowerShell:

```powershell
cd backend
$env:STATIC_DIR = "..\frontend\build"
$env:DATABASE_URL = "sqlite://data/kosan.db"
$env:SEED_DEMO = "1"
cargo run
```

Buka `http://127.0.0.1:8080`.

### Mode Pengembangan (Hot Reload)

1. Jalankan backend di port `8080` (tanpa `STATIC_DIR`).
2. Jalankan frontend di port `5173`:
   ```bash
   cd frontend
   npm run dev
   ```
   Vite otomatis mem-proxy `/api` ke `http://127.0.0.1:8080`.

## Deployment Produksi dengan PostgreSQL

1. Siapkan database PostgreSQL kosong.
2. Atur environment variable:
   ```env
   DATABASE_URL=postgres://user:password@host:5432/kosan
   BIND_ADDR=0.0.0.0:8080
   STATIC_DIR=/path/to/frontend/build
   UPLOAD_DIR=/var/lib/kosan/uploads
   COOKIE_SECURE=true
   SEED_DEMO=false
   PAYMENT_ENVIRONMENT=production
   PAYMENT_PROVIDER=midtrans
   PAYMENT_SERVER_KEY=...
   PAYMENT_SIGNATURE_SECRET_KEY=...
   PAYMENT_MERCHANT_ID=...
   PAYMENT_SINGLE_MERCHANT_MODE=true
   ```
3. Migrasi PostgreSQL dijalankan otomatis saat server pertama kali menyala.

## Akun Demo (Saat `SEED_DEMO=1`)

Data demo membuat organisasi **Kos Cendana** (2 properti, 14 kamar, 10 penyewa, riwayat 6 bulan tagihan & pembayaran, bukti transfer contoh, pengeluaran, dan notifikasi).

| Peran | Email | Kata sandi |
| --- | --- | --- |
| Pemilik | `pemilik@koscendana.id` | `kosan1234` |
| Staf | `staf@koscendana.id` | `kosan1234` |
| Penyewa (Budi, A1) | `budi@penyewa.id` | `kosan1234` |
| Penyewa (Sari, C1) | `sari@penyewa.id` | `kosan1234` |

## Pengujian

```bash
# Unit & integration tests backend (auth, RBAC, isolasi penyewa, tagihan, pembayaran, laporan, CSV)
cd backend
cargo test

# Type-check & build frontend
cd ../frontend
npm run check
npm run build
```

Lihat dokumentasi endpoint lengkap di [docs/API.md](docs/API.md) dan arsitektur pembayaran online di [docs/PAYMENT_FLOW.md](docs/PAYMENT_FLOW.md).

## Atribusi Desain & Referensi

Proses audit, perbaikan hierarki visual, dan penyempurnaan antarmuka aplikasi ini mengikuti panduan **unslop** oleh **Damir Sokolovsky** — [https://github.com/heydamir/unslop](https://github.com/heydamir/unslop) (lisensi CC BY 4.0).

Modul core QRIS (`backend/src/payment/qris/`) mengadaptasi algoritma TLV, validasi, konversi statis ke dinamis, dan CRC16-CCITT dari **QRIS Dinamis** ([https://github.com/verssache/qris-dinamis](https://github.com/verssache/qris-dinamis), Copyright (c) 2020 QRIS Dinamis, lisensi MIT).

Ikon antarmuka menggunakan keluarga **Solar (Linear)** melalui `@iconify-json/solar` (referensi: [https://icons.d2studio.dev/](https://icons.d2studio.dev/)).
