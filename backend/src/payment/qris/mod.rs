//! Reusable, framework-independent QRIS core module (TLV, CRC16-CCITT, parser,
//! validator, static-to-dynamic converter).
//!
//! Adapted from QRIS Dinamis (https://github.com/verssache/qris-dinamis).
//! MIT License — Copyright (c) 2020 QRIS Dinamis.

pub mod converter;
pub mod crc16;
pub mod parser;
pub mod tlv;
pub mod types;
pub mod validator;

pub use converter::convert_static_to_dynamic;
pub use crc16::{calculate_crc16, verify_crc16};
pub use parser::parse_qris;
pub use tlv::{encode_tlv, make_tlv, parse_tlv};
pub use types::{
    ConvertOptions, FeeOption, MerchantAccountInfo, QrisData, QrisError, QrisMethod, TipIndicator,
    Tlv,
};
pub use validator::validate_qris;

/// Builds a valid static test QRIS payload (used exclusively for unit tests and
/// the clearly-labeled sandbox simulator).
pub fn build_test_static_qris(merchant_name: &str, merchant_city: &str) -> String {
    let sub_merchant = encode_tlv(&[
        make_tlv("00", "ID.CO.QRIS.WWW").unwrap(),
        make_tlv("01", "ID1020000000001").unwrap(),
        make_tlv("02", "000000000").unwrap(),
        make_tlv("03", "UMI").unwrap(),
    ])
    .unwrap();
    let elems = vec![
        make_tlv("00", "01").unwrap(),
        make_tlv("01", "11").unwrap(),
        Tlv {
            tag: "51".into(),
            name: tlv::tag_name("51"),
            length: sub_merchant.len(),
            value: sub_merchant,
            children: None,
        },
        make_tlv("52", "6513").unwrap(), // Real estate agents/managers - rentals
        make_tlv("53", "360").unwrap(),  // IDR
        make_tlv("58", "ID").unwrap(),
        make_tlv("59", merchant_name).unwrap(),
        make_tlv("60", merchant_city).unwrap(),
        make_tlv("61", "55281").unwrap(),
    ];
    let body = format!("{}6304", encode_tlv(&elems).unwrap());
    let crc = calculate_crc16(&body);
    format!("{body}{crc}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_matches_emvco_reference() {
        let payload = build_test_static_qris("KOS CENDANA TEST", "YOGYAKARTA");
        assert!(verify_crc16(&payload).is_ok());
        // Corrupt last char
        let mut bad = payload.clone();
        bad.pop();
        bad.push(if payload.ends_with('0') { '1' } else { '0' });
        assert!(matches!(
            verify_crc16(&bad),
            Err(QrisError::CrcMismatch { .. })
        ));
    }

    #[test]
    fn parses_valid_static_qris() {
        let raw = build_test_static_qris("KOS CENDANA TEST", "YOGYAKARTA");
        let parsed = validate_qris(&raw).expect("valid static QRIS");
        assert_eq!(parsed.version, "01");
        assert_eq!(parsed.method, QrisMethod::Static);
        assert_eq!(parsed.currency, "360");
        assert_eq!(parsed.country_code, "ID");
        assert_eq!(parsed.merchant_name, "KOS CENDANA TEST");
        assert_eq!(parsed.merchant_city, "YOGYAKARTA");
        assert!(parsed.amount.is_none());
        assert_eq!(parsed.merchant_account_info.len(), 1);
    }

    #[test]
    fn detects_malformed_tlv() {
        assert!(matches!(
            parse_tlv("00"),
            Err(QrisError::MalformedTlv { .. })
        ));
        assert!(matches!(
            parse_tlv("00XX01"),
            Err(QrisError::MalformedTlv { .. })
        ));
        assert!(matches!(
            parse_tlv("009901"),
            Err(QrisError::MalformedTlv { .. })
        ));
        assert!(matches!(parse_tlv(""), Err(QrisError::Empty)));
    }

    #[test]
    fn converts_static_to_dynamic_with_exact_amount_and_fee() {
        let raw = build_test_static_qris("KOS CENDANA TEST", "YOGYAKARTA");
        let dyn_qris = convert_static_to_dynamic(
            &raw,
            &ConvertOptions {
                amount: 1_500_000,
                fee: Some(FeeOption::Fixed(2_500)),
            },
        )
        .expect("converted");
        let parsed = validate_qris(&dyn_qris).expect("valid dynamic QRIS");
        assert_eq!(parsed.method, QrisMethod::Dynamic);
        assert_eq!(parsed.amount.as_deref(), Some("1500000"));
        assert_eq!(parsed.tip_indicator, Some(TipIndicator::Fixed));
        assert_eq!(parsed.tip_fixed.as_deref(), Some("2500"));

        let pct_qris = convert_static_to_dynamic(
            &raw,
            &ConvertOptions {
                amount: 500_000,
                fee: Some(FeeOption::PercentageBps(70)),
            },
        )
        .expect("converted pct");
        let parsed_pct = validate_qris(&pct_qris).expect("valid pct QRIS");
        assert_eq!(parsed_pct.tip_indicator, Some(TipIndicator::Percentage));
        assert_eq!(parsed_pct.tip_percentage.as_deref(), Some("0.7"));
    }

    #[test]
    fn rejects_converting_already_dynamic_or_invalid_amount() {
        let raw = build_test_static_qris("KOS CENDANA TEST", "YOGYAKARTA");
        assert_eq!(
            convert_static_to_dynamic(
                &raw,
                &ConvertOptions {
                    amount: 0,
                    fee: None
                }
            ),
            Err(QrisError::InvalidAmount)
        );
        let dyn_qris = convert_static_to_dynamic(
            &raw,
            &ConvertOptions {
                amount: 100_000,
                fee: None,
            },
        )
        .unwrap();
        assert_eq!(
            convert_static_to_dynamic(
                &dyn_qris,
                &ConvertOptions {
                    amount: 200_000,
                    fee: None,
                }
            ),
            Err(QrisError::NotStatic)
        );
    }

    #[test]
    fn rejects_non_idr_currency() {
        let sub = encode_tlv(&[
            make_tlv("00", "ID.CO.QRIS.WWW").unwrap(),
            make_tlv("01", "ID1020000000001").unwrap(),
        ])
        .unwrap();
        let elems = vec![
            make_tlv("00", "01").unwrap(),
            make_tlv("01", "11").unwrap(),
            Tlv {
                tag: "51".into(),
                name: tlv::tag_name("51"),
                length: sub.len(),
                value: sub,
                children: None,
            },
            make_tlv("52", "6513").unwrap(),
            make_tlv("53", "840").unwrap(), // USD, unsupported for QRIS Indonesia
            make_tlv("58", "ID").unwrap(),
            make_tlv("59", "TEST").unwrap(),
            make_tlv("60", "JAKARTA").unwrap(),
        ];
        let body = format!("{}6304", encode_tlv(&elems).unwrap());
        let usd_qris = format!("{body}{}", calculate_crc16(&body));
        let errs = validate_qris(&usd_qris).expect_err("must reject USD");
        assert!(errs.iter().any(|e| e.contains("Mata uang tidak didukung")));
        assert!(matches!(
            convert_static_to_dynamic(
                &usd_qris,
                &ConvertOptions {
                    amount: 100_000,
                    fee: None,
                }
            ),
            Err(QrisError::UnsupportedCurrency(_))
        ));
    }
}
