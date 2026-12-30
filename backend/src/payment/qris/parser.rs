//! High-level QRIS payload parser.
//!
//! Adapted from QRIS Dinamis (https://github.com/verssache/qris-dinamis)
//! Copyright (c) 2020 QRIS Dinamis — MIT License.

use super::tlv::parse_tlv;
use super::types::{MerchantAccountInfo, QrisData, QrisError, QrisMethod, TipIndicator, Tlv};

fn find_tag<'a>(elements: &'a [Tlv], tag: &str) -> Option<&'a Tlv> {
    elements.iter().find(|t| t.tag == tag)
}

/// Parses a raw QRIS string into structured [`QrisData`].
pub fn parse_qris(payload: &str) -> Result<QrisData, QrisError> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return Err(QrisError::Empty);
    }
    let raw = parse_tlv(trimmed)?;

    let method = match find_tag(&raw, "01").map(|t| t.value.as_str()) {
        Some("12") => QrisMethod::Dynamic,
        _ => QrisMethod::Static,
    };

    let tip_indicator = match find_tag(&raw, "55").map(|t| t.value.as_str()) {
        Some("01") => Some(TipIndicator::Prompt),
        Some("02") => Some(TipIndicator::Fixed),
        Some("03") => Some(TipIndicator::Percentage),
        _ => None,
    };

    let merchant_account_info = raw
        .iter()
        .filter(|t| matches!(t.tag.parse::<u8>(), Ok(26..=51)))
        .map(|t| {
            let fields = t.children.clone().unwrap_or_default();
            let globally_unique_id = find_tag(&fields, "00")
                .map(|f| f.value.clone())
                .unwrap_or_default();
            let merchant_id = find_tag(&fields, "01")
                .or_else(|| find_tag(&fields, "02"))
                .map(|f| f.value.clone());
            let merchant_criteria = find_tag(&fields, "03").map(|f| f.value.clone());
            MerchantAccountInfo {
                tag: t.tag.clone(),
                globally_unique_id,
                merchant_id,
                merchant_criteria,
                fields,
            }
        })
        .collect();

    Ok(QrisData {
        version: find_tag(&raw, "00")
            .map(|t| t.value.clone())
            .unwrap_or_default(),
        method,
        merchant_account_info,
        merchant_category_code: find_tag(&raw, "52")
            .map(|t| t.value.clone())
            .unwrap_or_default(),
        currency: find_tag(&raw, "53")
            .map(|t| t.value.clone())
            .unwrap_or_default(),
        amount: find_tag(&raw, "54").map(|t| t.value.clone()),
        tip_indicator,
        tip_fixed: find_tag(&raw, "56").map(|t| t.value.clone()),
        tip_percentage: find_tag(&raw, "57").map(|t| t.value.clone()),
        country_code: find_tag(&raw, "58")
            .map(|t| t.value.clone())
            .unwrap_or_default(),
        merchant_name: find_tag(&raw, "59")
            .map(|t| t.value.clone())
            .unwrap_or_default(),
        merchant_city: find_tag(&raw, "60")
            .map(|t| t.value.clone())
            .unwrap_or_default(),
        postal_code: find_tag(&raw, "61")
            .map(|t| t.value.clone())
            .unwrap_or_default(),
        additional_data: find_tag(&raw, "62").and_then(|t| t.children.clone()),
        crc: find_tag(&raw, "63")
            .map(|t| t.value.clone())
            .unwrap_or_default(),
        raw,
    })
}
