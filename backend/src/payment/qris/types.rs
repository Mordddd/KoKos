//! QRIS / EMVCo core types.
//!
//! Core TLV/QRIS logic adapted from QRIS Dinamis (https://github.com/verssache/qris-dinamis)
//! Copyright (c) 2020 QRIS Dinamis — licensed under the MIT License.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A single TLV (Tag-Length-Value) element inside a QRIS / EMVCo payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tlv {
    pub tag: String,
    pub name: String,
    pub length: usize,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Tlv>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QrisMethod {
    Static,
    Dynamic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TipIndicator {
    Prompt,
    Fixed,
    Percentage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MerchantAccountInfo {
    pub tag: String,
    pub globally_unique_id: String,
    pub merchant_id: Option<String>,
    pub merchant_criteria: Option<String>,
    pub fields: Vec<Tlv>,
}

/// Parsed QRIS payload metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QrisData {
    pub version: String,
    pub method: QrisMethod,
    pub merchant_account_info: Vec<MerchantAccountInfo>,
    pub merchant_category_code: String,
    pub currency: String,
    pub amount: Option<String>,
    pub tip_indicator: Option<TipIndicator>,
    pub tip_fixed: Option<String>,
    pub tip_percentage: Option<String>,
    pub country_code: String,
    pub merchant_name: String,
    pub merchant_city: String,
    pub postal_code: String,
    pub additional_data: Option<Vec<Tlv>>,
    pub crc: String,
    pub raw: Vec<Tlv>,
}

/// Optional convenience fee encoded in tags 55 + 56 (fixed Rupiah) or 55 + 57 (percentage).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeeOption {
    /// Fixed fee in integer Rupiah (tag 55 = "02", tag 56 = value).
    Fixed(i64),
    /// Percentage fee in basis points (e.g. 70 = 0.70%, 150 = 1.50%, 200 = 2%).
    /// Formatted cleanly without floating-point arithmetic.
    PercentageBps(u32),
}

impl FeeOption {
    pub fn format_percentage_bps(bps: u32) -> String {
        let whole = bps / 100;
        let frac = bps % 100;
        if frac == 0 {
            format!("{whole}")
        } else if frac % 10 == 0 {
            format!("{whole}.{}", frac / 10)
        } else {
            format!("{whole}.{frac:02}")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConvertOptions {
    /// Exact integer Rupiah transaction amount (must be > 0).
    pub amount: i64,
    pub fee: Option<FeeOption>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum QrisError {
    #[error("Payload QRIS kosong")]
    Empty,
    #[error("Format TLV tidak valid pada posisi {pos}: {reason}")]
    MalformedTlv { pos: usize, reason: &'static str },
    #[error("Checksum CRC16 tidak cocok (diharapkan {expected}, diterima {got})")]
    CrcMismatch { expected: String, got: String },
    #[error("Payload QRIS tidak valid: {0}")]
    InvalidPayload(String),
    #[error("Mata uang tidak didukung: {0} (harus IDR / 360)")]
    UnsupportedCurrency(String),
    #[error("Nominal transaksi harus lebih dari Rp0")]
    InvalidAmount,
    #[error("Biaya layanan tidak valid")]
    InvalidFee,
    #[error("Payload QRIS terlalu panjang untuk tag {tag}")]
    ValueTooLong { tag: String },
    #[error("Hanya QRIS statis (tag 01 = 11) yang dapat dikonversi menjadi dinamis")]
    NotStatic,
}
