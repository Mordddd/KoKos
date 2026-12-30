//! CRC16-CCITT checksum calculation for EMVCo / QRIS payloads.
//! Polynomial: `0x1021`, Init: `0xFFFF`.
//!
//! Adapted from QRIS Dinamis (https://github.com/verssache/qris-dinamis)
//! Copyright (c) 2020 QRIS Dinamis — MIT License.

use super::types::QrisError;

/// Calculates uppercase 4-hex-digit CRC16-CCITT checksum over `input`.
pub fn calculate_crc16(input: &str) -> String {
    let mut crc: u16 = 0xFFFF;
    for byte in input.bytes() {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    format!("{crc:04X}")
}

/// Verifies that the trailing 4 characters of `payload` match the CRC16-CCITT
/// computed over everything preceding them.
pub fn verify_crc16(payload: &str) -> Result<(), QrisError> {
    if payload.len() < 8 {
        return Err(QrisError::InvalidPayload("Payload terlalu pendek".into()));
    }
    if !payload.is_ascii() {
        return Err(QrisError::InvalidPayload(
            "Payload mengandung karakter non-ASCII".into(),
        ));
    }
    let split = payload.len() - 4;
    let body = &payload[..split];
    let declared = payload[split..].to_ascii_uppercase();
    let expected = calculate_crc16(body);
    if declared != expected {
        return Err(QrisError::CrcMismatch {
            expected,
            got: declared,
        });
    }
    Ok(())
}
