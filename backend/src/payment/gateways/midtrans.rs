//! Official Midtrans Core API v2 adapter.
//!
//! Reference:
//! - Charge API: `POST /v2/charge` (QRIS, `bank_transfer`, `echannel`)
//! - Status API: `GET /v2/{order_id}/status`
//! - Expire API: `POST /v2/{order_id}/expire`
//! - Refund API: `POST /v2/{order_id}/refund`
//! - Webhook Signature: `SHA512(order_id + status_code + gross_amount + signature_secret_key)`
//! - Automated Refund API: supported for QRIS / e-wallets / cards, NOT for bank_transfer / echannel (VA).

use super::super::{
    errors::PaymentError,
    provider::PaymentProvider,
    qris,
    types::{
        constant_time_eq, parse_rupiah_decimal, AttemptStatus, BankOption, CreatePaymentRequest,
        ProviderPaymentResponse, ProviderPaymentStatus, RefundRequest, RefundResponse,
        VerifiedWebhook,
    },
};
use crate::{config::PaymentEnv, time};
use async_trait::async_trait;
use axum::http::HeaderMap;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};

pub struct MidtransGateway {
    client: reqwest::Client,
    base_url: &'static str,
    server_key: String,
    signature_secret_key: String,
    merchant_id: Option<String>,
    qris_acquirer: String,
    is_sandbox: bool,
}

impl MidtransGateway {
    pub fn new(
        env: PaymentEnv,
        server_key: String,
        signature_secret_key: String,
        merchant_id: Option<String>,
        qris_acquirer: String,
    ) -> Self {
        let base_url = if env.is_production() {
            "https://api.midtrans.com"
        } else {
            "https://api.sandbox.midtrans.com"
        };
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .expect("reqwest client");
        Self {
            client,
            base_url,
            server_key,
            signature_secret_key,
            merchant_id,
            qris_acquirer,
            is_sandbox: !env.is_production(),
        }
    }

    fn auth_header(&self) -> String {
        let raw = format!("{}:", self.server_key);
        format!("Basic {}", STANDARD.encode(raw.as_bytes()))
    }

    fn format_midtrans_time(dt: chrono::DateTime<chrono::FixedOffset>) -> String {
        dt.format("%Y-%m-%d %H:%M:%S %z").to_string()
    }

    fn parse_midtrans_expiry(s: &str, fallback_minutes: i64) -> String {
        // Midtrans returns "YYYY-MM-DD HH:MM:SS" in WIB (+07:00)
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S") {
            if let Some(dt) = naive.and_local_timezone(time::jakarta()).single() {
                return dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
            }
        }
        (time::now() + chrono::Duration::minutes(fallback_minutes))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    }

    /// Strict status mapper enforcing official Midtrans transaction semantics.
    /// Rejects unknown statuses instead of silently treating them as `pending`.
    pub fn map_status_strict(
        transaction_status: &str,
        fraud_status: Option<&str>,
        payment_type: Option<&str>,
    ) -> Result<AttemptStatus, PaymentError> {
        match transaction_status {
            "settlement" => Ok(AttemptStatus::Succeeded),
            "capture" => {
                // QRIS and Virtual Account settle via `settlement`; `capture` only applies
                // to explicitly identified capture-capable payment types (credit_card)
                // with fraud_status == "accept".
                if payment_type != Some("credit_card") {
                    return Ok(AttemptStatus::Pending);
                }
                match fraud_status {
                    Some("accept") => Ok(AttemptStatus::Succeeded),
                    Some("deny") => Ok(AttemptStatus::Failed),
                    Some("challenge") | None => Ok(AttemptStatus::Pending),
                    Some(other) => Err(PaymentError::InvalidWebhook(format!(
                        "fraud_status tidak dikenal: '{other}'"
                    ))),
                }
            }
            "pending" => Ok(AttemptStatus::Pending),
            "expire" => Ok(AttemptStatus::Expired),
            "cancel" => Ok(AttemptStatus::Cancelled),
            "deny" | "failure" => Ok(AttemptStatus::Failed),
            "refund" | "partial_refund" => Ok(AttemptStatus::Refunded),
            other => Err(PaymentError::InvalidWebhook(format!(
                "transaction_status tidak dikenal: '{other}'"
            ))),
        }
    }

    pub fn map_status(transaction_status: &str, fraud_status: Option<&str>) -> AttemptStatus {
        Self::map_status_strict(transaction_status, fraud_status, None)
            .unwrap_or(AttemptStatus::Pending)
    }

    pub fn compute_signature(
        order_id: &str,
        status_code: &str,
        gross_amount: &str,
        signature_secret_key: &str,
    ) -> String {
        let raw = format!("{order_id}{status_code}{gross_amount}{signature_secret_key}");
        hex::encode(Sha512::digest(raw.as_bytes()))
    }

    fn bank_instructions(code: &str) -> Vec<String> {
        match code {
            "bca" => vec![
                "Buka BCA Mobile (m-BCA) atau myBCA.".into(),
                "Pilih menu m-Transfer > BCA Virtual Account.".into(),
                "Masukkan nomor Virtual Account yang tertera di atas.".into(),
                "Pastikan nominal dan nama tagihan sesuai, lalu konfirmasi dengan PIN.".into(),
            ],
            "bni" => vec![
                "Buka BNI Mobile Banking atau wondr by BNI.".into(),
                "Pilih Transfer > Virtual Account Billing.".into(),
                "Masukkan nomor Virtual Account, periksa nominal, lalu selesaikan pembayaran."
                    .into(),
            ],
            "bri" => vec![
                "Buka BRImo.".into(),
                "Pilih menu BRIVA > Pembayaran Baru.".into(),
                "Masukkan nomor BRIVA, periksa detail tagihan, lalu konfirmasi dengan PIN.".into(),
            ],
            "mandiri" => vec![
                "Buka Livin' by Mandiri.".into(),
                "Pilih menu Bayar > Multipayment.".into(),
                "Masukkan kode perusahaan (biller code) dan kode bayar (bill key).".into(),
                "Periksa nominal tagihan lalu konfirmasi pembayaran.".into(),
            ],
            "permata" => vec![
                "Buka PermataMobile X atau aplikasi bank lain (transfer online).".into(),
                "Pilih menu Bayar Tagihan > Virtual Account (Bank Permata).".into(),
                "Masukkan nomor Virtual Account dan selesaikan pembayaran.".into(),
            ],
            "cimb" => vec![
                "Buka OCTO Mobile.".into(),
                "Pilih Transfer > Virtual Account.".into(),
                "Masukkan nomor Virtual Account CIMB Niaga dan konfirmasi.".into(),
            ],
            _ => vec![
                "Buka aplikasi mobile banking pilihan Anda.".into(),
                "Masukkan nomor Virtual Account sesuai nominal yang tertera.".into(),
            ],
        }
    }
}

#[async_trait]
impl PaymentProvider for MidtransGateway {
    fn name(&self) -> &'static str {
        "midtrans"
    }

    fn is_test_provider(&self) -> bool {
        self.is_sandbox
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
            BankOption {
                code: "cimb".into(),
                name: "CIMB Niaga Virtual Account".into(),
                fee: 0,
                instructions: Self::bank_instructions("cimb"),
            },
        ]
    }

    fn qris_fee(&self, _amount: i64) -> i64 {
        // Default: no surcharge added to tenant (merchant absorbs MDR unless configured otherwise).
        0
    }

    async fn create_qris_payment(
        &self,
        req: CreatePaymentRequest,
    ) -> Result<ProviderPaymentResponse, PaymentError> {
        let now = time::now();
        let body = json!({
            "payment_type": "qris",
            "transaction_details": {
                "order_id": req.provider_reference,
                "gross_amount": req.total_amount
            },
            "qris": {
                "acquirer": self.qris_acquirer
            },
            "customer_details": {
                "first_name": req.customer_name,
                "email": req.customer_email,
                "phone": req.customer_phone
            },
            "custom_expiry": {
                "order_time": Self::format_midtrans_time(now),
                "expiry_duration": req.expiry_minutes,
                "unit": "minute"
            }
        });

        let resp = self
            .client
            .post(format!("{}/v2/charge", self.base_url))
            .header("Authorization", self.auth_header())
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| PaymentError::TimeoutOrNetwork(format!("Koneksi Midtrans gagal: {e}")))?;

        let data: Value = resp.json().await.map_err(|e| {
            PaymentError::TimeoutOrNetwork(format!("Respons Midtrans terputus/tidak valid: {e}"))
        })?;

        let code = data["status_code"].as_str().unwrap_or("");
        if code != "201" && code != "200" {
            let msg = data["status_message"]
                .as_str()
                .unwrap_or("Gagal membuat transaksi QRIS di Midtrans");
            return Err(PaymentError::Provider(format!("{code}: {msg}")));
        }

        let qr_payload = data["qr_string"].as_str().map(String::from);
        if let Some(ref qr) = qr_payload {
            if let Err(errs) = qris::validate_qris(qr) {
                tracing::warn!(errors = ?errs, "qr_string Midtrans tidak lolos validasi lokal");
            }
        }
        let qr_image_url = data["actions"].as_array().and_then(|arr| {
            arr.iter()
                .find(|a| a["name"].as_str() == Some("generate-qr-code"))
                .and_then(|a| a["url"].as_str())
                .map(String::from)
        });
        let expires_at = data["expiry_time"]
            .as_str()
            .map(|s| Self::parse_midtrans_expiry(s, req.expiry_minutes))
            .unwrap_or_else(|| {
                (now + chrono::Duration::minutes(req.expiry_minutes))
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
            });

        Ok(ProviderPaymentResponse {
            provider_transaction_id: data["transaction_id"].as_str().map(String::from),
            status: AttemptStatus::Pending,
            qr_payload,
            qr_image_url,
            virtual_account_number: None,
            biller_code: None,
            payment_instructions: Some(vec![
                "Buka aplikasi m-banking atau e-wallet yang mendukung QRIS.".into(),
                "Pilih menu Scan / Bayar QRIS lalu pindai kode QR di layar.".into(),
                "Periksa nama merchant dan nominal sudah sesuai, lalu konfirmasi pembayaran."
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
        if !["bca", "bni", "bri", "mandiri", "permata", "cimb"].contains(&bank.as_str()) {
            return Err(PaymentError::UnsupportedMethod(format!(
                "Bank '{bank}' tidak didukung oleh Midtrans"
            )));
        }

        let now = time::now();
        let mut body = if bank == "mandiri" {
            json!({
                "payment_type": "echannel",
                "transaction_details": {
                    "order_id": req.provider_reference,
                    "gross_amount": req.total_amount
                },
                "echannel": {
                    "bill_info1": "Tagihan Kos:",
                    "bill_info2": req.invoice_number
                },
                "customer_details": {
                    "first_name": req.customer_name,
                    "email": req.customer_email,
                    "phone": req.customer_phone
                }
            })
        } else {
            json!({
                "payment_type": "bank_transfer",
                "transaction_details": {
                    "order_id": req.provider_reference,
                    "gross_amount": req.total_amount
                },
                "bank_transfer": {
                    "bank": bank
                },
                "customer_details": {
                    "first_name": req.customer_name,
                    "email": req.customer_email,
                    "phone": req.customer_phone
                }
            })
        };
        body["custom_expiry"] = json!({
            "order_time": Self::format_midtrans_time(now),
            "expiry_duration": req.expiry_minutes,
            "unit": "minute"
        });

        let resp = self
            .client
            .post(format!("{}/v2/charge", self.base_url))
            .header("Authorization", self.auth_header())
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| PaymentError::TimeoutOrNetwork(format!("Koneksi Midtrans gagal: {e}")))?;

        let data: Value = resp.json().await.map_err(|e| {
            PaymentError::TimeoutOrNetwork(format!("Respons Midtrans terputus/tidak valid: {e}"))
        })?;

        let code = data["status_code"].as_str().unwrap_or("");
        if code != "201" && code != "200" {
            let msg = data["status_message"]
                .as_str()
                .unwrap_or("Gagal membuat Virtual Account di Midtrans");
            return Err(PaymentError::Provider(format!("{code}: {msg}")));
        }

        let (va_number, biller_code) = if bank == "mandiri" {
            (
                data["bill_key"].as_str().map(String::from),
                data["biller_code"].as_str().map(String::from),
            )
        } else if bank == "permata" {
            (data["permata_va_number"].as_str().map(String::from), None)
        } else {
            let va = data["va_numbers"]
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(|v| v["va_number"].as_str())
                .map(String::from);
            (va, None)
        };

        let expires_at = data["expiry_time"]
            .as_str()
            .map(|s| Self::parse_midtrans_expiry(s, req.expiry_minutes))
            .unwrap_or_else(|| {
                (now + chrono::Duration::minutes(req.expiry_minutes))
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
            });

        Ok(ProviderPaymentResponse {
            provider_transaction_id: data["transaction_id"].as_str().map(String::from),
            status: AttemptStatus::Pending,
            qr_payload: None,
            qr_image_url: None,
            virtual_account_number: va_number,
            biller_code,
            payment_instructions: Some(Self::bank_instructions(&bank)),
            expires_at,
        })
    }

    async fn get_payment_status(
        &self,
        reference: &str,
    ) -> Result<ProviderPaymentStatus, PaymentError> {
        let resp = self
            .client
            .get(format!("{}/v2/{reference}/status", self.base_url))
            .header("Authorization", self.auth_header())
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| PaymentError::Provider(format!("Gagal memeriksa status Midtrans: {e}")))?;

        let data: Value = resp
            .json()
            .await
            .map_err(|e| PaymentError::Provider(format!("Respons status tidak valid: {e}")))?;

        if data["status_code"].as_str() == Some("404") {
            return Err(PaymentError::NotFound);
        }
        let tx_status = data["transaction_status"].as_str().unwrap_or("pending");
        let fraud = data["fraud_status"].as_str();
        let ptype = data["payment_type"].as_str();
        let amount = data["gross_amount"]
            .as_str()
            .and_then(|s| parse_rupiah_decimal(s).ok());
        let paid_at = data["settlement_time"]
            .as_str()
            .map(|s| Self::parse_midtrans_expiry(s, 0));

        Ok(ProviderPaymentStatus {
            provider_reference: reference.to_string(),
            provider_transaction_id: data["transaction_id"].as_str().map(String::from),
            status: Self::map_status_strict(tx_status, fraud, ptype)?,
            amount,
            paid_at,
        })
    }

    fn supports_automated_refund(&self, payment_method: &str) -> bool {
        // Per official Midtrans docs: QRIS supports automated Refund API; Virtual Account / bank_transfer does NOT.
        payment_method == "qris"
    }

    async fn expire_payment(&self, reference: &str) -> Result<(), PaymentError> {
        let resp = self
            .client
            .post(format!("{}/v2/{reference}/expire", self.base_url))
            .header("Authorization", self.auth_header())
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| PaymentError::Provider(format!("Gagal membatalkan di Midtrans: {e}")))?;
        if !resp.status().is_success() {
            tracing::warn!(ref = %reference, status = %resp.status(), "midtrans expire returned non-2xx");
        }
        Ok(())
    }

    async fn refund_payment(&self, req: RefundRequest) -> Result<RefundResponse, PaymentError> {
        let body = json!({
            "refund_key": req.refund_key,
            "amount": req.amount,
            "reason": req.reason
        });
        let resp = self
            .client
            .post(format!(
                "{}/v2/{}/refund",
                self.base_url, req.provider_reference
            ))
            .header("Authorization", self.auth_header())
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                PaymentError::TimeoutOrNetwork(format!("Gagal mengirim refund ke Midtrans: {e}"))
            })?;
        let data: Value = resp.json().await.map_err(|e| {
            PaymentError::TimeoutOrNetwork(format!("Respons refund tidak valid: {e}"))
        })?;
        let code = data["status_code"].as_str().unwrap_or("");
        if code != "200" && code != "201" {
            let msg = data["status_message"]
                .as_str()
                .unwrap_or("Refund ditolak provider");
            return Err(PaymentError::Provider(format!("{code}: {msg}")));
        }
        Ok(RefundResponse {
            provider_refund_ref: data["refund_key"]
                .as_str()
                .or_else(|| data["transaction_id"].as_str())
                .map(String::from),
            status: "succeeded".into(),
        })
    }

    fn verify_webhook(
        &self,
        payload: &[u8],
        _headers: &HeaderMap,
    ) -> Result<VerifiedWebhook, PaymentError> {
        let data: Value = serde_json::from_slice(payload)
            .map_err(|e| PaymentError::InvalidWebhook(e.to_string()))?;

        let order_id = data["order_id"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| PaymentError::InvalidWebhook("order_id tidak ditemukan".into()))?;
        let status_code = data["status_code"]
            .as_str()
            .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
            .ok_or_else(|| PaymentError::InvalidWebhook("status_code tidak valid".into()))?;
        let gross_amount = data["gross_amount"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| PaymentError::InvalidWebhook("gross_amount tidak ditemukan".into()))?;
        let incoming_sig = data["signature_key"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or(PaymentError::InvalidSignature)?;

        // Always verify with dedicated Signature Secret Key (never Server Key).
        let expected = Self::compute_signature(
            order_id,
            status_code,
            gross_amount,
            &self.signature_secret_key,
        );
        if !constant_time_eq(
            expected.as_bytes(),
            incoming_sig.trim().to_ascii_lowercase().as_bytes(),
        ) {
            return Err(PaymentError::InvalidSignature);
        }

        // Strict merchant identity validation when configured.
        if let Some(ref expected_merchant) = self.merchant_id {
            let got_merchant = data["merchant_id"]
                .as_str()
                .ok_or_else(|| PaymentError::InvalidWebhook("merchant_id wajib ada".into()))?;
            if !constant_time_eq(expected_merchant.as_bytes(), got_merchant.as_bytes()) {
                return Err(PaymentError::InvalidWebhook(
                    "merchant_id tidak sesuai".into(),
                ));
            }
        }

        let currency = match data["currency"].as_str() {
            Some(c) => c.trim().to_uppercase(),
            None => "IDR".into(),
        };
        if currency != "IDR" {
            return Err(PaymentError::InvalidWebhook(format!(
                "Mata uang '{currency}' tidak didukung (hanya IDR)"
            )));
        }

        let amount = parse_rupiah_decimal(gross_amount)?;
        let tx_status = data["transaction_status"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                PaymentError::InvalidWebhook("transaction_status tidak ditemukan".into())
            })?;
        let fraud = data["fraud_status"].as_str();
        let payment_type = data["payment_type"].as_str();
        let mapped = Self::map_status_strict(tx_status, fraud, payment_type)?;
        // Guard against inconsistent status_code vs settlement status.
        if mapped == AttemptStatus::Succeeded && !status_code.starts_with('2') {
            return Err(PaymentError::InvalidWebhook(format!(
                "status_code '{status_code}' tidak konsisten dengan status '{tx_status}'"
            )));
        }
        let tx_id = data["transaction_id"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(order_id);
        let paid_at = data["settlement_time"]
            .as_str()
            .map(|s| Self::parse_midtrans_expiry(s, 0));

        Ok(VerifiedWebhook {
            provider_event_id: format!("{tx_id}:{tx_status}:{status_code}"),
            provider_reference: order_id.to_string(),
            provider_transaction_id: Some(tx_id.to_string()),
            event_type: tx_status.to_string(),
            status: mapped,
            amount,
            currency,
            paid_at,
        })
    }
}
