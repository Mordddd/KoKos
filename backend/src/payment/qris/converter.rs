//! Static-to-dynamic QRIS payload converter.
//!
//! IMPORTANT: Converting a static merchant QRIS payload to dynamic ONLY encodes
//! the amount and recalculates CRC16-CCITT. It does NOT register a transaction
//! with an acquirer or guarantee automatic payment reconciliation. For
//! production payments, prefer gateway-generated dynamic QRIS.
//!
//! Adapted from QRIS Dinamis (https://github.com/verssache/qris-dinamis)
//! Copyright (c) 2020 QRIS Dinamis — MIT License.

use super::crc16::calculate_crc16;
use super::tlv::{encode_tlv, make_tlv};
use super::types::{ConvertOptions, FeeOption, QrisError, QrisMethod, Tlv};
use super::validator::validate_qris;

/// Converts a valid static Indonesian QRIS payload (`tag 01 = "11"`, `tag 53 = "360"`)
/// into a dynamic QRIS payload (`tag 01 = "12"`) with exact integer Rupiah amount
/// and optional convenience fee.
pub fn convert_static_to_dynamic(
    static_qris: &str,
    options: &ConvertOptions,
) -> Result<String, QrisError> {
    if options.amount <= 0 {
        return Err(QrisError::InvalidAmount);
    }

    let data = validate_qris(static_qris).map_err(|errs| {
        if let Some(cur) = errs.iter().find(|e| e.contains("Mata uang tidak didukung")) {
            QrisError::UnsupportedCurrency(cur.clone())
        } else {
            QrisError::InvalidPayload(errs.join("; "))
        }
    })?;

    if data.currency != "360" {
        return Err(QrisError::UnsupportedCurrency(data.currency));
    }
    if data.method != QrisMethod::Static {
        return Err(QrisError::NotStatic);
    }

    let mut result: Vec<Tlv> = Vec::with_capacity(data.raw.len() + 3);
    let mut amount_inserted = false;

    for el in &data.raw {
        // Skip managed tags; we re-insert 54..57 and 63 cleanly.
        if matches!(el.tag.as_str(), "54" | "55" | "56" | "57" | "63") {
            continue;
        }
        if el.tag == "01" {
            result.push(make_tlv("01", "12")?);
            continue;
        }
        if el.tag == "58" && !amount_inserted {
            result.push(make_tlv("54", options.amount.to_string())?);
            if let Some(fee) = options.fee {
                match fee {
                    FeeOption::Fixed(v) => {
                        if v <= 0 {
                            return Err(QrisError::InvalidFee);
                        }
                        result.push(make_tlv("55", "02")?);
                        result.push(make_tlv("56", v.to_string())?);
                    }
                    FeeOption::PercentageBps(bps) => {
                        if bps == 0 || bps > 10_000 {
                            return Err(QrisError::InvalidFee);
                        }
                        result.push(make_tlv("55", "03")?);
                        result.push(make_tlv("57", FeeOption::format_percentage_bps(bps))?);
                    }
                }
            }
            amount_inserted = true;
        }
        result.push(el.clone());
    }

    if !amount_inserted {
        return Err(QrisError::InvalidPayload(
            "Tag 58 (Country Code) tidak ditemukan".into(),
        ));
    }

    let without_crc = encode_tlv(&result)?;
    let crc_input = format!("{without_crc}6304");
    let crc = calculate_crc16(&crc_input);
    Ok(format!("{crc_input}{crc}"))
}
