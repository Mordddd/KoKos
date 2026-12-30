use super::{
    errors::PaymentError,
    types::{
        BankOption, CreatePaymentRequest, ProviderPaymentResponse, ProviderPaymentStatus,
        RefundRequest, RefundResponse, VerifiedWebhook,
    },
};
use async_trait::async_trait;
use axum::http::HeaderMap;

/// Provider-independent payment gateway abstraction.
#[async_trait]
pub trait PaymentProvider: Send + Sync {
    /// Canonical provider identifier (e.g. `"midtrans"`, `"sandbox_sim"`).
    fn name(&self) -> &'static str;

    /// Returns `true` only for explicit sandbox simulator implementations.
    fn is_test_provider(&self) -> bool;

    /// Dynamic list of bank transfer / Virtual Account options supported by this provider.
    fn supported_banks(&self) -> Vec<BankOption>;

    /// Fee in integer Rupiah charged to the payer for QRIS transactions.
    fn qris_fee(&self, amount: i64) -> i64;

    async fn create_qris_payment(
        &self,
        request: CreatePaymentRequest,
    ) -> Result<ProviderPaymentResponse, PaymentError>;

    async fn create_bank_transfer(
        &self,
        request: CreatePaymentRequest,
    ) -> Result<ProviderPaymentResponse, PaymentError>;

    async fn get_payment_status(
        &self,
        reference: &str,
    ) -> Result<ProviderPaymentStatus, PaymentError>;

    async fn expire_payment(&self, reference: &str) -> Result<(), PaymentError>;

    /// Returns true if the provider supports automated API refunds for this method.
    /// For example, Midtrans supports automated refunds for QRIS but NOT Virtual Account / bank transfer.
    fn supports_automated_refund(&self, payment_method: &str) -> bool {
        payment_method == "qris"
    }

    async fn refund_payment(
        &self,
        request: RefundRequest,
    ) -> Result<RefundResponse, PaymentError>;

    fn verify_webhook(
        &self,
        payload: &[u8],
        headers: &HeaderMap,
    ) -> Result<VerifiedWebhook, PaymentError>;
}
