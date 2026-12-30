//! QRIS payload validation.
//!
//! Adapted from QRIS Dinamis (https://github.com/verssache/qris-dinamis)
//! Copyright (c) 2020 QRIS Dinamis — MIT License.

use super::crc16::verify_crc16;
use super::parser::parse_qris;
use super::types::QrisData;
use std::collections::HashSet;

const REQUIRED_TAGS: &[(&str, &str)] = &[
    ("00", "Payload Format Indicator"),
    ("01", "Point of Initiation Method"),
    ("52", "Merchant Category Code"),
    ("53", "Transaction Currency"),
    ("58", "Country Code"),
    ("59", "Merchant Name"),
    ("60", "Merchant City"),
    ("63", "CRC"),
];

/// Validates a QRIS payload string strictly against EMVCo/QRIS Indonesian rules.
/// Returns parsed [`QrisData`] if valid, or a list of validation errors.
pub fn validate_qris(payload: &str) -> Result<QrisData, Vec<String>> {
    let mut errors = Vec::new();
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return Err(vec!["Payload QRIS kosong".into()]);
    }
    if !trimmed.starts_with("000201") {
        errors.push("QRIS harus diawali Payload Format Indicator '000201'".into());
    }
    if trimmed.len() < 20 {
        errors.push("Payload QRIS terlalu pendek".into());
        return Err(errors);
    }
    if let Err(e) = verify_crc16(trimmed) {
        errors.push(e.to_string());
    }
    let parsed = match parse_qris(trimmed) {
        Ok(d) => d,
        Err(e) => {
            errors.push(e.to_string());
            return Err(errors);
        }
    };

    let present: HashSet<&str> = parsed.raw.iter().map(|t| t.tag.as_str()).collect();
    for (tag, name) in REQUIRED_TAGS {
        if !present.contains(tag) {
            errors.push(format!("Tag wajib {tag} ({name}) tidak ditemukan"));
        }
    }

    if let Some(m) = parsed.raw.iter().find(|t| t.tag == "01") {
        if m.value != "11" && m.value != "12" {
            errors.push(format!(
                "Nilai Point of Initiation Method (tag 01) tidak valid: '{}' (harus '11' atau '12')",
                m.value
            ));
        }
    }

    if !parsed.currency.is_empty() && parsed.currency != "360" {
        errors.push(format!(
            "Mata uang tidak didukung: '{}' (QRIS Indonesia wajib kode '360' / IDR)",
            parsed.currency
        ));
    }

    if parsed.merchant_account_info.is_empty() {
        errors.push("Merchant Account Information (tag 26–51) tidak ditemukan".into());
    }

    if let Some(amount) = &parsed.amount {
        let valid_amt = !amount.is_empty()
            && amount.split('.').count() <= 2
            && amount.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        if !valid_amt {
            errors.push(format!("Format nominal (tag 54) tidak valid: '{amount}'"));
        }
    }

    if errors.is_empty() {
        Ok(parsed)
    } else {
        Err(errors)
    }
}
