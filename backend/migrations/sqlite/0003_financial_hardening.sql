-- Financial hardening, durable webhook retries, idempotent refunds,
-- invoice adjustment ledger, customer credits & reconciliation runs (SQLite).
-- Additive & upgrade-safe from 0001 + 0002 without breaking existing foreign keys.
-- All monetary amounts are INTEGER Rupiah (never floating point).

-- 1. Durable retryable webhook events (no incoming FK references, safe to recreate).
CREATE TABLE payment_webhook_events_new (
    id                    INTEGER PRIMARY KEY,
    provider              TEXT    NOT NULL,
    provider_event_id     TEXT    NOT NULL,
    provider_reference    TEXT,
    event_type            TEXT    NOT NULL,
    signature_verified    INTEGER NOT NULL DEFAULT 0,
    processing_status     TEXT    NOT NULL CHECK (processing_status IN (
        'received', 'processing', 'processed', 'retryable', 'failed_permanent', 'ignored', 'failed'
    )),
    attempt_count         INTEGER NOT NULL DEFAULT 0,
    last_error            TEXT,
    next_retry_at         TEXT,
    processing_started_at TEXT,
    dead_lettered_at      TEXT,
    received_at           TEXT    NOT NULL,
    processed_at          TEXT,
    payload               TEXT    NOT NULL,
    error_message         TEXT,
    UNIQUE (provider, provider_event_id)
);

INSERT INTO payment_webhook_events_new (
    id, provider, provider_event_id, provider_reference, event_type,
    signature_verified, processing_status, attempt_count, last_error,
    received_at, processed_at, payload, error_message
)
SELECT
    id, provider, provider_event_id, provider_reference, event_type,
    signature_verified,
    CASE WHEN processing_status = 'failed' THEN 'failed_permanent' ELSE processing_status END,
    1,
    error_message,
    received_at, processed_at, payload, error_message
FROM payment_webhook_events;

DROP TABLE payment_webhook_events;
ALTER TABLE payment_webhook_events_new RENAME TO payment_webhook_events;
CREATE INDEX idx_webhooks_ref ON payment_webhook_events(provider_reference, received_at);
CREATE INDEX idx_webhooks_retry ON payment_webhook_events(processing_status, next_retry_at);

-- 2. Uncertain request recovery state on payment_attempts.
-- `status` stays compatible with 0002 CHECK while `creation_state` tracks
-- 'created' | 'pending_provider' | 'creation_unknown' | 'confirmed' | 'provider_failed'.
ALTER TABLE payment_attempts ADD COLUMN creation_state TEXT NOT NULL DEFAULT 'confirmed';
ALTER TABLE payment_attempts ADD COLUMN environment TEXT NOT NULL DEFAULT 'sandbox';
UPDATE payment_attempts SET environment = CASE WHEN is_test = 1 THEN 'sandbox' ELSE 'production' END;
CREATE INDEX idx_attempts_creation_state ON payment_attempts(creation_state, status);
CREATE INDEX idx_attempts_env ON payment_attempts(organization_id, environment, status);

-- 3. Explicit environment column on payments ledger for strict isolation.
ALTER TABLE payments ADD COLUMN payment_env TEXT NOT NULL DEFAULT 'production';
UPDATE payments SET payment_env = CASE WHEN is_test = 1 THEN 'sandbox' ELSE 'production' END;
CREATE INDEX idx_payments_env_paid ON payments(organization_id, is_test, paid_at);

-- 4. Refund idempotency, workflow lifecycle & manual refund support (for VA/bank transfer).
-- `workflow_status` tracks:
-- 'requested' | 'pending_provider' | 'creation_unknown' | 'succeeded' | 'failed' | 'rejected' | 'manual_processing'.
ALTER TABLE payment_refunds ADD COLUMN idempotency_key TEXT;
ALTER TABLE payment_refunds ADD COLUMN refund_method TEXT NOT NULL DEFAULT 'gateway';
ALTER TABLE payment_refunds ADD COLUMN workflow_status TEXT NOT NULL DEFAULT 'succeeded';
ALTER TABLE payment_refunds ADD COLUMN destination_account TEXT;
ALTER TABLE payment_refunds ADD COLUMN proof_file_name TEXT;
ALTER TABLE payment_refunds ADD COLUMN approved_by INTEGER REFERENCES users(id);
ALTER TABLE payment_refunds ADD COLUMN updated_at TEXT;
UPDATE payment_refunds
SET workflow_status = status,
    idempotency_key = 'legacy-ref-' || id,
    updated_at = COALESCE(completed_at, created_at)
WHERE idempotency_key IS NULL;
CREATE UNIQUE INDEX idx_refunds_idempotency ON payment_refunds(idempotency_key) WHERE idempotency_key IS NOT NULL;

-- 5. Financial adjustment ledger (carry-forward void corrections, refund reopenings, write-offs).
-- Signed integer Rupiah: positive increases owed obligation, negative decreases it.
CREATE TABLE invoice_adjustments (
    id                INTEGER PRIMARY KEY,
    organization_id   INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    invoice_id        INTEGER NOT NULL REFERENCES invoices(id),
    source_invoice_id INTEGER REFERENCES invoices(id),
    source_payment_id INTEGER REFERENCES payments(id),
    source_refund_id  INTEGER REFERENCES payment_refunds(id),
    kind              TEXT    NOT NULL CHECK (kind IN (
        'void_carry_forward', 'refund_reopen', 'write_off', 'discount_adjustment', 'credit_applied'
    )),
    amount            INTEGER NOT NULL,
    reason            TEXT    NOT NULL,
    idempotency_key   TEXT    NOT NULL UNIQUE,
    is_test           INTEGER NOT NULL DEFAULT 0,
    created_by        INTEGER REFERENCES users(id),
    created_at        TEXT    NOT NULL
);
CREATE INDEX idx_adjustments_invoice ON invoice_adjustments(invoice_id);
CREATE INDEX idx_adjustments_org ON invoice_adjustments(organization_id, created_at);

-- 6. Customer credit / overpayment liability tracking.
CREATE TABLE customer_credits (
    id                 INTEGER PRIMARY KEY,
    organization_id    INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    tenant_id          INTEGER NOT NULL REFERENCES tenants(id),
    invoice_id         INTEGER REFERENCES invoices(id),
    payment_attempt_id INTEGER REFERENCES payment_attempts(id),
    payment_id         INTEGER REFERENCES payments(id),
    amount             INTEGER NOT NULL CHECK (amount > 0),
    remaining_amount   INTEGER NOT NULL CHECK (remaining_amount >= 0),
    reason             TEXT    NOT NULL,
    status             TEXT    NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'applied', 'refunded')),
    is_test            INTEGER NOT NULL DEFAULT 0,
    created_at         TEXT    NOT NULL,
    updated_at         TEXT    NOT NULL
);
CREATE INDEX idx_credits_tenant ON customer_credits(tenant_id, status);
CREATE INDEX idx_credits_org ON customer_credits(organization_id, status);

-- 7. Operational reconciliation run history.
CREATE TABLE reconciliation_runs (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    started_at      TEXT    NOT NULL,
    finished_at     TEXT,
    status          TEXT    NOT NULL CHECK (status IN ('running', 'completed', 'failed')),
    checked_count   INTEGER NOT NULL DEFAULT 0,
    mismatch_count  INTEGER NOT NULL DEFAULT 0,
    error_message   TEXT
);
CREATE INDEX idx_recon_runs_org ON reconciliation_runs(organization_id, started_at);
