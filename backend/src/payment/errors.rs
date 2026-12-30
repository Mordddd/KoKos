use thiserror::Error;

#[derive(Debug, Error)]
pub enum PaymentError {
    #[error("Konfigurasi pembayaran tidak valid: {0}")]
    Configuration(String),
    #[error("Permintaan pembayaran tidak valid: {0}")]
    InvalidRequest(String),
    #[error("Provider pembayaran mengembalikan kesalahan: {0}")]
    Provider(String),
    #[error("Koneksi atau respons provider tidak pasti (timeout): {0}")]
    TimeoutOrNetwork(String),
    #[error("Signature webhook tidak valid")]
    InvalidSignature,
    #[error("Payload webhook tidak valid: {0}")]
    InvalidWebhook(String),
    #[error("Nominal tidak valid: {0}")]
    InvalidAmount(String),
    #[error("Metode pembayaran tidak didukung: {0}")]
    UnsupportedMethod(String),
    #[error("Refund otomatis tidak didukung untuk metode ini: {0}")]
    UnsupportedRefund(String),
    #[error("Transaksi tidak ditemukan di provider")]
    NotFound,
}
