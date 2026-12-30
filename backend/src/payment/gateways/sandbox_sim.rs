//! Explicit Sandbox Simulator gateway for local development and automated testing.
//!
//! SECURITY RULES:
//! - Never allowed when `PAYMENT_ENVIRONMENT=production` (enforced in `PaymentConfig::validate()`).
//! - Marks every created transaction with `is_test = 1`.
//! - Generates a valid EMVCo dynamic QRIS test payload via `qris::convert_static_to_dynamic`.
//! - Verifies webhooks using real HMAC-SHA256 signature verification (`X-Kosan-Signature`).

use super::super::{
    errors::PaymentError,
    provider::PaymentProvider,
    qris::{self, ConvertOptions},
    types::{
        constant_time_eq, parse_rupiah_decimal, AttemptStatus, BankOption, CreatePaymentRequest,
        ProviderPaymentResponse, ProviderPaymentStatus, RefundRequest, RefundResponse,
        VerifiedWebhook,
    },
};
use crate::time;
use async_trait::async_trait;
use axum::http::HeaderMap;
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

pub const SIGNATURE_HEADER: &str = "x-kosan-signature";

pub struct SandboxSimGateway {
    webhook_secret: String,
}

impl SandboxSimGateway {
    pub fn new(webhook_secret: String) -> Self {
        Self { webhook_secret }
    }

    pub fn sign_payload(payload: &[u8], secret: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
        mac.update(payload);
        hex::encode(mac.finalize().into_bytes())
    }

    fn va_prefix(code: &str) -> &'static str {
        match code {
            "bca" => "39010",
            "bni" => "88088",
            "bri" => "26215",
            "mandiri" => "89508",
            "permata" => "85280",
            _ => "88000",
        }
    }

    fn make_va(bank_code: &str, reference: &str) -> String {
        let hash_digits: String = reference
            .bytes()
            .fold(0u64, |acc, b| acc.wrapping_mul(131).wrapping_add(b as u64))
            .to_string();
        let padded = format!("{hash_digits:0>10}");
        let tail = &padded[padded.len() - 10..];
        format!("{}{tail}", Self::va_prefix(bank_code))
    }

    fn bank_instructions(code: &str) -> Vec<String> {
        match code {
            "mandiri" => vec![
                "Buka Livin' by Mandiri (mode sandbox).".into(),
                "Pilih Bayar > Multipayment, masukkan Kode Perusahaan dan Kode Bayar.".into(),
                "Klik tombol Simulasi Berhasil di bawah untuk memicu webhook sandbox.".into(),
            ],
            _ => vec![
                "Salin nomor Virtual Account sandbox di atas.".into(),
                "Pastikan nominal yang dibayarkan sesuai dengan tagihan.".into(),
                "Klik tombol Simulasi Berhasil di bawah untuk memicu webhook terverifikasi.".into(),
            ],
        }
    }
}

#[async_trait]
impl PaymentProvider for SandboxSimGateway {
    fn name(&self) -> &'static str {
        "sandbox_sim"
    }

    fn is_test_provider(&self) -> bool {
        true
    }

    fn supported_banks(&self) -> Vec<BankOption> {
        vec![
            BankOption {
                code: "bca".into(),
                name: "BCA Virtual Account".into(),
                fee: 0,
                instructions: Self::bank_instructions("bca"),
            },
            BankOption {
                code: "bni".into(),
                name: "BNI Virtual Account".into(),
                fee: 0,
                instructions: Self::bank_instructions("bni"),
            },
            BankOption {
                code: "bri".into(),
                name: "BRI Virtual Account (BRIVA)".into(),
                fee: 0,
                instructions: Self::bank_instructions("bri"),
            },
            BankOption {
                code: "mandiri".into(),
                name: "Mandiri Bill Payment".into(),
                fee: 0,
                instructions: Self::bank_instructions("mandiri"),
            },
            BankOption {
                code: "permata".into(),
                name: "Permata Virtual Account".into(),
                fee: 0,
                instructions: Self::bank_instructions("permata"),
            },
        ]
    }

    fn qris_fee(&self, _amount: i64) -> i64 {
        0
    }

    async fn create_qris_payment(
        &self,
        req: CreatePaymentRequest,
    ) -> Result<ProviderPaymentResponse, PaymentError> {
        let short_name: String = format!("{} SANDBOX", req.merchant_name.to_uppercase())
            .chars()
            .take(25)
            .collect();
        let static_qris = qris::build_test_static_qris(&short_name, "YOGYAKARTA");
        let dynamic_qris = qris::convert_static_to_dynamic(
            &static_qris,
            &ConvertOptions {
                amount: req.total_amount,
                fee: None,
            },
        )
        .map_err(|e| PaymentError::Provider(format!("Gagal membuat QRIS sandbox: {e}")))?;

        let expires_at = (time::now() + chrono::Duration::minutes(req.expiry_minutes))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);

        Ok(ProviderPaymentResponse {
            provider_transaction_id: Some(format!("sim-qris-{}", req.provider_reference)),
            status: AttemptStatus::Pending,
            qr_payload: Some(dynamic_qris),
            qr_image_url: None,
            virtual_account_number: None,
            biller_code: None,
            payment_instructions: Some(vec![
                "Ini adalah kode QRIS dinamis mode SANDBOX (bukan tagihan nyata).".into(),
                "Nominal sudah dikunci otomatis di dalam payload EMVCo/QRIS.".into(),
                "Gunakan tombol Simulasi Berhasil untuk menguji alur verifikasi webhook otomatis."
                    .into(),
            ]),
            expires_at,
        })
    }

    async fn create_bank_transfer(
        &self,
        req: CreatePaymentRequest,
    ) -> Result<ProviderPaymentResponse, PaymentError> {
        let bank = req
            .bank_code
            .as_deref()
            .map(|s| s.to_lowercase())
            .ok_or_else(|| PaymentError::InvalidRequest("Pilih bank tujuan".into()))?;
        if !["bca", "bni", "bri", "mandiri", "permata"].contains(&bank.as_str()) {
            return Err(PaymentError::UnsupportedMethod(format!(
                "Bank '{bank}' tidak tersedia di sandbox"
            )));
        }
        let va = Self::make_va(&bank, &req.provider_reference);
        let biller = (bank == "mandiri").then(|| "70012".to_string());
        let expires_at = (time::now() + chrono::Duration::minutes(req.expiry_minutes))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);

        Ok(ProviderPaymentResponse {
            provider_transaction_id: Some(format!("sim-va-{}", req.provider_reference)),
            status: AttemptStatus::Pending,
            qr_payload: None,
            qr_image_url: None,
            virtual_account_number: Some(va),
            biller_code: biller,
            payment_instructions: Some(Self::bank_instructions(&bank)),
            expires_at,
        })
    }

    async fn get_payment_status(
        &self,
        reference: &str,
    ) -> Result<ProviderPaymentStatus, PaymentError> {
        Ok(ProviderPaymentStatus {
            provider_reference: reference.to_string(),
            provider_transaction_id: Some(format!("sim-{reference}")),
            status: AttemptStatus::Pending,
            amount: None,
            paid_at: None,
        })
    }

    async fn expire_payment(&self, _reference: &str) -> Result<(), PaymentError> {
        Ok(())
    }

    fn supports_automated_refund(&self, payment_method: &str) -> bool {
        // Mirror Midtrans policy so manual VA refund workflows can be tested in sandbox too.
        payment_method == "qris"
    }

    async fn refund_payment(&self, req: RefundRequest) -> Result<RefundResponse, PaymentError> {
        Ok(RefundResponse {
            provider_refund_ref: Some(format!("sim-ref-{}", req.refund_key)),
            status: "succeeded".into(),
        })
    }

    fn verify_webhook(
        &self,
        payload: &[u8],
        headers: &HeaderMap,
    ) -> Result<VerifiedWebhook, PaymentError> {
        let sig = headers
            .get(SIGNATURE_HEADER)
            .and_then(|v| v.to_str().ok())
            .ok_or(PaymentError::InvalidSignature)?;

        let expected = Self::sign_payload(payload, &self.webhook_secret);
        if !constant_time_eq(expected.as_bytes(), sig.to_ascii_lowercase().as_bytes()) {
            return Err(PaymentError::InvalidSignature);
        }

        let data: Value = serde_json::from_slice(payload)
            .map_err(|e| PaymentError::InvalidWebhook(e.to_string()))?;

        let event_id = data["event_id"]
            .as_str()
            .ok_or_else(|| PaymentError::InvalidWebhook("event_id wajib diisi".into()))?;
        let reference = data["reference"]
            .as_str()
            .ok_or_else(|| PaymentError::InvalidWebhook("reference wajib diisi".into()))?;
        let status_str = data["status"]
            .as_str()
            .ok_or_else(|| PaymentError::InvalidWebhook("status wajib diisi".into()))?;
        let status = AttemptStatus::parse(status_str)
            .ok_or_else(|| PaymentError::InvalidWebhook(format!("status tidak dikenal: {status_str}")))?;
        let currency = data["currency"].as_str().unwrap_or("IDR").to_uppercase();
        let amount = match &data["amount"] {
            Value::Number(n) => n
                .as_i64()
                .filter(|v| *v > 0)
                .ok_or_else(|| PaymentError::InvalidAmount("nominal harus bilangan bulat positif".into()))?,
            Value::String(s) => parse_rupiah_decimal(s)?,
            _ => return Err(PaymentError::InvalidWebhook("amount wajib diisi".into())),
        };

        Ok(VerifiedWebhook {
            provider_event_id: event_id.to_string(),
            provider_reference: reference.to_string(),
            provider_transaction_id: data["transaction_id"].as_str().map(String::from),
            event_type: status_str.to_string(),
            status,
            amount,
            currency,
            paid_at: data["paid_at"].as_str().map(String::from),
        })
    }
}
