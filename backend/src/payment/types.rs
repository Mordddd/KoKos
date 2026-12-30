use super::errors::PaymentError;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentMethodKind {
    Qris,
    BankTransfer,
}

impl PaymentMethodKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            PaymentMethodKind::Qris => "qris",
            PaymentMethodKind::BankTransfer => "bank_transfer",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "qris" => Some(PaymentMethodKind::Qris),
            "bank_transfer" => Some(PaymentMethodKind::BankTransfer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptStatus {
    Created,
    Pending,
    Succeeded,
    Failed,
    Expired,
    Cancelled,
    Refunded,
}

impl AttemptStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            AttemptStatus::Created => "created",
            AttemptStatus::Pending => "pending",
            AttemptStatus::Succeeded => "succeeded",
            AttemptStatus::Failed => "failed",
            AttemptStatus::Expired => "expired",
            AttemptStatus::Cancelled => "cancelled",
            AttemptStatus::Refunded => "refunded",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "created" => Some(AttemptStatus::Created),
            "pending" => Some(AttemptStatus::Pending),
            "succeeded" => Some(AttemptStatus::Succeeded),
            "failed" => Some(AttemptStatus::Failed),
            "expired" => Some(AttemptStatus::Expired),
            "cancelled" => Some(AttemptStatus::Cancelled),
            "refunded" => Some(AttemptStatus::Refunded),
            _ => None,
        }
    }
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            AttemptStatus::Succeeded
                | AttemptStatus::Failed
                | AttemptStatus::Expired
                | AttemptStatus::Cancelled
                | AttemptStatus::Refunded
        )
    }
}

/// Effective lifecycle state exposed by the API (combines `status` and `creation_state`
/// without breaking existing SQLite foreign keys on `payment_attempts`).
pub fn effective_attempt_status(status: &str, creation_state: &str) -> String {
    if status == "created" {
        match creation_state {
            "pending_provider" => return "pending_provider".into(),
            "creation_unknown" => return "creation_unknown".into(),
            _ => {}
        }
    }
    status.to_string()
}

/// Explicit refund workflow lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefundWorkflowStatus {
    Requested,
    PendingProvider,
    CreationUnknown,
    Succeeded,
    Failed,
    Rejected,
    ManualProcessing,
}

impl RefundWorkflowStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::PendingProvider => "pending_provider",
            Self::CreationUnknown => "creation_unknown",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Rejected => "rejected",
            Self::ManualProcessing => "manual_processing",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankOption {
    pub code: String,
    pub name: String,
    pub fee: i64,
    pub instructions: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CreatePaymentRequest {
    pub provider_reference: String,
    pub invoice_number: String,
    pub merchant_name: String,
    pub amount: i64,
    pub fee: i64,
    pub total_amount: i64,
    pub bank_code: Option<String>,
    pub customer_name: String,
    pub customer_email: Option<String>,
    pub customer_phone: Option<String>,
    pub description: String,
    pub expiry_minutes: i64,
}

#[derive(Debug, Clone)]
pub struct ProviderPaymentResponse {
    pub provider_transaction_id: Option<String>,
    pub status: AttemptStatus,
    pub qr_payload: Option<String>,
    pub qr_image_url: Option<String>,
    pub virtual_account_number: Option<String>,
    pub biller_code: Option<String>,
    pub payment_instructions: Option<Vec<String>>,
    pub expires_at: String,
}

#[derive(Debug, Clone)]
pub struct ProviderPaymentStatus {
    pub provider_reference: String,
    pub provider_transaction_id: Option<String>,
    pub status: AttemptStatus,
    pub amount: Option<i64>,
    pub paid_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct VerifiedWebhook {
    pub provider_event_id: String,
    pub provider_reference: String,
    pub provider_transaction_id: Option<String>,
    pub event_type: String,
    pub status: AttemptStatus,
    pub amount: i64,
    pub currency: String,
    pub paid_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RefundRequest {
    pub provider_reference: String,
    pub refund_key: String,
    pub amount: i64,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct RefundResponse {
    pub provider_refund_ref: Option<String>,
    pub status: String, // "succeeded" | "pending" | "failed"
}

/// Strictly parses a Rupiah string like `"150000.00"` or `"150000"` into integer `150000`
/// without any floating-point conversion. Rejects non-zero decimals and invalid characters.
pub fn parse_rupiah_decimal(raw: &str) -> Result<i64, PaymentError> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(PaymentError::InvalidAmount("kosong".into()));
    }
    let (whole, frac) = match s.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (s, None),
    };
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return Err(PaymentError::InvalidAmount(format!("bukan angka: '{s}'")));
    }
    if let Some(f) = frac {
        if f.is_empty() || !f.bytes().all(|b| b == b'0') {
            return Err(PaymentError::InvalidAmount(format!(
                "memiliki pecahan sen non-nol: '{s}'"
            )));
        }
    }
    let val = whole
        .parse::<i64>()
        .map_err(|_| PaymentError::InvalidAmount(format!("overflow: '{s}'")))?;
    if val <= 0 {
        return Err(PaymentError::InvalidAmount(format!(
            "harus lebih dari 0: '{s}'"
        )));
    }
    Ok(val)
}

/// Constant-time byte comparison to mitigate timing attacks on webhook signatures.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rupiah_decimals_without_floats() {
        assert_eq!(parse_rupiah_decimal("150000.00").unwrap(), 150_000);
        assert_eq!(parse_rupiah_decimal("150000").unwrap(), 150_000);
        assert_eq!(parse_rupiah_decimal("1750000.0").unwrap(), 1_750_000);
        assert!(parse_rupiah_decimal("150000.50").is_err());
        assert!(parse_rupiah_decimal("-100").is_err());
        assert!(parse_rupiah_decimal("0.00").is_err());
        assert!(parse_rupiah_decimal("abc").is_err());
    }

    #[test]
    fn constant_time_comparison() {
        assert!(constant_time_eq(b"abcdef", b"abcdef"));
        assert!(!constant_time_eq(b"abcdef", b"abcdeg"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }

    #[test]
    fn attempt_status_terminal_flags() {
        assert!(!AttemptStatus::Created.is_terminal());
        assert!(!AttemptStatus::Pending.is_terminal());
        assert!(AttemptStatus::Succeeded.is_terminal());
        assert!(AttemptStatus::Expired.is_terminal());
        assert!(AttemptStatus::Failed.is_terminal());
        assert!(AttemptStatus::Cancelled.is_terminal());
        assert!(AttemptStatus::Refunded.is_terminal());
    }
}
