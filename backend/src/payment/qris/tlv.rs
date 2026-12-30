//! Strict TLV (Tag-Length-Value) parser and encoder for EMVCo / QRIS payloads.
//!
//! Adapted from QRIS Dinamis (https://github.com/verssache/qris-dinamis)
//! Copyright (c) 2020 QRIS Dinamis — MIT License.

use super::types::{QrisError, Tlv};

pub fn tag_name(tag: &str) -> String {
    match tag {
        "00" => "Payload Format Indicator",
        "01" => "Point of Initiation Method",
        "02" | "15" => "Visa",
        "03" | "04" => "Mastercard",
        t if matches!(t.parse::<u8>(), Ok(26..=51)) => "Merchant Account Information",
        "52" => "Merchant Category Code",
        "53" => "Transaction Currency",
        "54" => "Transaction Amount",
        "55" => "Tip or Convenience Indicator",
        "56" => "Value of Convenience Fee (Fixed)",
        "57" => "Value of Convenience Fee (%)",
        "58" => "Country Code",
        "59" => "Merchant Name",
        "60" => "Merchant City",
        "61" => "Postal Code",
        "62" => "Additional Data Field",
        "63" => "CRC",
        _ => return format!("Unknown ({tag})"),
    }
    .to_string()
}

fn is_nested_tag(tag: &str) -> bool {
    tag == "62" || matches!(tag.parse::<u8>(), Ok(26..=51))
}

/// Parses a raw TLV string strictly, returning an error on truncated headers,
/// non-numeric lengths, or out-of-bounds values.
pub fn parse_tlv(data: &str) -> Result<Vec<Tlv>, QrisError> {
    if data.is_empty() {
        return Err(QrisError::Empty);
    }
    let bytes = data.as_bytes();
    let mut elements = Vec::new();
    let mut pos = 0usize;

    while pos < bytes.len() {
        if pos + 4 > bytes.len() {
            return Err(QrisError::MalformedTlv {
                pos,
                reason: "header tag/panjang terpotong",
            });
        }
        let tag =
            std::str::from_utf8(&bytes[pos..pos + 2]).map_err(|_| QrisError::MalformedTlv {
                pos,
                reason: "tag bukan UTF-8 valid",
            })?;
        if !tag.bytes().all(|b| b.is_ascii_digit()) {
            return Err(QrisError::MalformedTlv {
                pos,
                reason: "tag harus berupa 2 digit angka",
            });
        }
        let len_str =
            std::str::from_utf8(&bytes[pos + 2..pos + 4]).map_err(|_| QrisError::MalformedTlv {
                pos,
                reason: "panjang bukan UTF-8 valid",
            })?;
        if !len_str.bytes().all(|b| b.is_ascii_digit()) {
            return Err(QrisError::MalformedTlv {
                pos,
                reason: "panjang harus berupa 2 digit angka",
            });
        }
        let length = len_str
            .parse::<usize>()
            .map_err(|_| QrisError::MalformedTlv {
                pos,
                reason: "panjang tidak valid",
            })?;
        let val_start = pos + 4;
        let val_end = val_start + length;
        if val_end > bytes.len() {
            return Err(QrisError::MalformedTlv {
                pos,
                reason: "panjang nilai melebihi sisa payload",
            });
        }
        let value = std::str::from_utf8(&bytes[val_start..val_end]).map_err(|_| {
            QrisError::MalformedTlv {
                pos: val_start,
                reason: "nilai bukan UTF-8 valid",
            }
        })?;

        let children = if is_nested_tag(tag) && !value.is_empty() {
            Some(parse_tlv(value)?)
        } else {
            None
        };

        elements.push(Tlv {
            tag: tag.to_string(),
            name: tag_name(tag),
            length,
            value: value.to_string(),
            children,
        });
        pos = val_end;
    }

    Ok(elements)
}

/// Encodes a slice of TLV elements back into a canonical EMVCo TLV string.
pub fn encode_tlv(elements: &[Tlv]) -> Result<String, QrisError> {
    let mut out = String::new();
    for el in elements {
        let value = match &el.children {
            Some(ch) => encode_tlv(ch)?,
            None => el.value.clone(),
        };
        if value.len() > 99 {
            return Err(QrisError::ValueTooLong {
                tag: el.tag.clone(),
            });
        }
        out.push_str(&el.tag);
        out.push_str(&format!("{:02}", value.len()));
        out.push_str(&value);
    }
    Ok(out)
}

/// Constructs a single leaf TLV element.
pub fn make_tlv(tag: &str, value: impl Into<String>) -> Result<Tlv, QrisError> {
    let value = value.into();
    if value.len() > 99 {
        return Err(QrisError::ValueTooLong {
            tag: tag.to_string(),
        });
    }
    Ok(Tlv {
        tag: tag.to_string(),
        name: tag_name(tag),
        length: value.len(),
        value,
        children: None,
    })
}
