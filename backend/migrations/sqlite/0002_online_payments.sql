-- Online payment gateway, dynamic QRIS, webhook idempotency, reconciliation & refunds (SQLite).
-- All monetary amounts are INTEGER Rupiah (never floating point).

ALTER TABLE organizations ADD COLUMN manual_bank_name TEXT;
ALTER TABLE organizations ADD COLUMN manual_account_holder TEXT;
ALTER TABLE organizations ADD COLUMN manual_account_number TEXT;
ALTER TABLE organizations ADD COLUMN manual_instructions TEXT;

CREATE TABLE payment_attempts (
    id                      INTEGER PRIMARY KEY,
    organization_id         INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    invoice_id              INTEGER NOT NULL REFERENCES invoices(id),
    tenant_id               INTEGER NOT NULL REFERENCES tenants(id),
    provider                TEXT    NOT NULL,
    payment_method          TEXT    NOT NULL CHECK (payment_method IN ('qris', 'bank_transfer')),
    bank_code               TEXT,
    amount                  INTEGER NOT NULL CHECK (amount > 0),
    provider_fee            INTEGER NOT NULL DEFAULT 0 CHECK (provider_fee >= 0),
    total_amount            INTEGER NOT NULL CHECK (total_amount > 0),
    currency                TEXT    NOT NULL DEFAULT 'IDR',
    status                  TEXT    NOT NULL CHECK (status IN ('created', 'pending', 'succeeded', 'failed', 'expired', 'cancelled', 'refunded')),
    provider_reference      TEXT    NOT NULL UNIQUE,
    provider_transaction_id TEXT,
    idempotency_key         TEXT    NOT NULL UNIQUE,
    merchant_name           TEXT,
    qr_payload              TEXT,
    qr_image_url            TEXT,
    virtual_account_number  TEXT,
    biller_code             TEXT,
    payment_instructions    TEXT,
    is_test                 INTEGER NOT NULL DEFAULT 0,
    expires_at              TEXT    NOT NULL,
    paid_at                 TEXT,
    cancelled_at            TEXT,
    failure_reason          TEXT,
    created_by              INTEGER REFERENCES users(id),
    created_at              TEXT    NOT NULL,
    updated_at              TEXT    NOT NULL
);
CREATE INDEX idx_attempts_invoice_status ON payment_attempts(invoice_id, status);
CREATE INDEX idx_attempts_org_created ON payment_attempts(organization_id, created_at);
CREATE INDEX idx_attempts_tenant_created ON payment_attempts(tenant_id, created_at);
CREATE INDEX idx_attempts_provider_ref ON payment_attempts(provider, provider_reference);

-- Extend existing payments ledger (backward compatible with manual/cash payments).
ALTER TABLE payments ADD COLUMN payment_attempt_id INTEGER REFERENCES payment_attempts(id);
ALTER TABLE payments ADD COLUMN provider TEXT;
ALTER TABLE payments ADD COLUMN provider_reference TEXT;
ALTER TABLE payments ADD COLUMN gross_amount INTEGER;
ALTER TABLE payments ADD COLUMN provider_fee INTEGER NOT NULL DEFAULT 0;
ALTER TABLE payments ADD COLUMN net_amount INTEGER;
ALTER TABLE payments ADD COLUMN is_test INTEGER NOT NULL DEFAULT 0;
CREATE UNIQUE INDEX idx_payments_attempt ON payments(payment_attempt_id) WHERE payment_attempt_id IS NOT NULL;

CREATE TABLE payment_webhook_events (
    id                 INTEGER PRIMARY KEY,
    provider           TEXT    NOT NULL,
    provider_event_id  TEXT    NOT NULL,
    provider_reference TEXT,
    event_type         TEXT    NOT NULL,
    signature_verified INTEGER NOT NULL DEFAULT 0,
    processing_status  TEXT    NOT NULL CHECK (processing_status IN ('received', 'processed', 'ignored', 'failed')),
    received_at        TEXT    NOT NULL,
    processed_at       TEXT,
    payload            TEXT    NOT NULL,
    error_message      TEXT,
    UNIQUE (provider, provider_event_id)
);
CREATE INDEX idx_webhooks_ref ON payment_webhook_events(provider_reference, received_at);

CREATE TABLE payment_reconciliations (
    id                 INTEGER PRIMARY KEY,
    organization_id    INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    invoice_id         INTEGER REFERENCES invoices(id),
    payment_attempt_id INTEGER REFERENCES payment_attempts(id),
    payment_id         INTEGER REFERENCES payments(id),
    provider           TEXT    NOT NULL,
    provider_reference TEXT    NOT NULL,
    discrepancy_type   TEXT    NOT NULL CHECK (discrepancy_type IN ('late_payment_after_expiry', 'overpayment_conflict', 'amount_mismatch', 'status_mismatch', 'orphan_webhook')),
    expected_amount    INTEGER NOT NULL DEFAULT 0,
    actual_amount      INTEGER NOT NULL DEFAULT 0,
    status             TEXT    NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved', 'ignored')),
    notes              TEXT,
    resolved_by        INTEGER REFERENCES users(id),
    resolved_at        TEXT,
    created_at         TEXT    NOT NULL
);
CREATE INDEX idx_reconciliations_org_status ON payment_reconciliations(organization_id, status, created_at);

CREATE TABLE payment_refunds (
    id                  INTEGER PRIMARY KEY,
    organization_id     INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    payment_id          INTEGER NOT NULL REFERENCES payments(id),
    payment_attempt_id  INTEGER REFERENCES payment_attempts(id),
    provider            TEXT    NOT NULL,
    provider_refund_ref TEXT,
    amount              INTEGER NOT NULL CHECK (amount > 0),
    reason              TEXT    NOT NULL,
    status              TEXT    NOT NULL CHECK (status IN ('pending', 'succeeded', 'failed')),
    requested_by        INTEGER REFERENCES users(id),
    created_at          TEXT    NOT NULL,
    completed_at        TEXT
);
CREATE INDEX idx_refunds_org_created ON payment_refunds(organization_id, created_at);
CREATE INDEX idx_refunds_payment ON payment_refunds(payment_id);
