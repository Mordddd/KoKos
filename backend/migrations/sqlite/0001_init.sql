-- Kosan schema (SQLite). Money is stored as INTEGER Rupiah, never floating point.
-- Dates are ISO text: dates 'YYYY-MM-DD', periods 'YYYY-MM', timestamps RFC3339 (+07:00).

CREATE TABLE organizations (
    id                INTEGER PRIMARY KEY,
    name              TEXT    NOT NULL,
    phone             TEXT,
    address           TEXT,
    invoice_prefix    TEXT    NOT NULL DEFAULT 'INV',
    reminder_template TEXT    NOT NULL,
    payment_info      TEXT,
    upcoming_days     INTEGER NOT NULL DEFAULT 5,
    created_at        TEXT    NOT NULL
);

CREATE TABLE tenants (
    id                INTEGER PRIMARY KEY,
    organization_id   INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name              TEXT    NOT NULL,
    phone             TEXT,
    email             TEXT,
    id_number         TEXT,
    occupation        TEXT,
    emergency_contact TEXT,
    notes             TEXT,
    archived_at       TEXT,
    created_at        TEXT    NOT NULL
);
CREATE INDEX idx_tenants_org ON tenants(organization_id, archived_at);

CREATE TABLE users (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    tenant_id       INTEGER REFERENCES tenants(id) ON DELETE SET NULL,
    name            TEXT    NOT NULL,
    email           TEXT    NOT NULL UNIQUE,
    password_hash   TEXT    NOT NULL,
    role            TEXT    NOT NULL CHECK (role IN ('owner', 'staff', 'tenant')),
    active          INTEGER NOT NULL DEFAULT 1,
    last_login_at   TEXT,
    created_at      TEXT    NOT NULL
);
CREATE UNIQUE INDEX idx_users_tenant ON users(tenant_id) WHERE tenant_id IS NOT NULL;

CREATE TABLE sessions (
    token_hash TEXT    PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TEXT    NOT NULL,
    created_at TEXT    NOT NULL
);
CREATE INDEX idx_sessions_user ON sessions(user_id);

CREATE TABLE properties (
    id                INTEGER PRIMARY KEY,
    organization_id   INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name              TEXT    NOT NULL,
    address           TEXT,
    city              TEXT,
    notes             TEXT,
    electricity_mode  TEXT    NOT NULL DEFAULT 'included' CHECK (electricity_mode IN ('included', 'fixed', 'metered')),
    electricity_rate  INTEGER NOT NULL DEFAULT 0 CHECK (electricity_rate >= 0),
    water_mode        TEXT    NOT NULL DEFAULT 'included' CHECK (water_mode IN ('included', 'fixed', 'metered')),
    water_rate        INTEGER NOT NULL DEFAULT 0 CHECK (water_rate >= 0),
    internet_fee      INTEGER NOT NULL DEFAULT 0 CHECK (internet_fee >= 0),
    due_day           INTEGER NOT NULL DEFAULT 10 CHECK (due_day BETWEEN 1 AND 28),
    archived_at       TEXT,
    created_at        TEXT    NOT NULL
);
CREATE INDEX idx_properties_org ON properties(organization_id, archived_at);

CREATE TABLE rooms (
    id           INTEGER PRIMARY KEY,
    property_id  INTEGER NOT NULL REFERENCES properties(id) ON DELETE CASCADE,
    number       TEXT    NOT NULL,
    floor        INTEGER NOT NULL DEFAULT 1,
    monthly_rent INTEGER NOT NULL CHECK (monthly_rent >= 0),
    status       TEXT    NOT NULL DEFAULT 'available' CHECK (status IN ('available', 'occupied', 'maintenance')),
    facilities   TEXT    NOT NULL DEFAULT '',
    notes        TEXT,
    archived_at  TEXT,
    created_at   TEXT    NOT NULL
);
CREATE UNIQUE INDEX idx_rooms_number ON rooms(property_id, number) WHERE archived_at IS NULL;
CREATE INDEX idx_rooms_status ON rooms(property_id, status);

CREATE TABLE room_assignments (
    id          INTEGER PRIMARY KEY,
    room_id     INTEGER NOT NULL REFERENCES rooms(id),
    tenant_id   INTEGER NOT NULL REFERENCES tenants(id),
    start_date  TEXT    NOT NULL,
    end_date    TEXT,
    rent_amount INTEGER NOT NULL CHECK (rent_amount >= 0),
    period_months INTEGER NOT NULL DEFAULT 1 CHECK (period_months >= 1),
    active      INTEGER NOT NULL DEFAULT 1,
    created_at  TEXT    NOT NULL
);
-- A room holds one active tenant and a tenant holds one active room.
CREATE UNIQUE INDEX idx_assign_room_active ON room_assignments(room_id) WHERE active = 1;
CREATE UNIQUE INDEX idx_assign_tenant_active ON room_assignments(tenant_id) WHERE active = 1;

CREATE TABLE meter_readings (
    id               INTEGER PRIMARY KEY,
    room_id          INTEGER NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    kind             TEXT    NOT NULL CHECK (kind IN ('electricity', 'water')),
    period           TEXT    NOT NULL,
    previous_reading INTEGER NOT NULL CHECK (previous_reading >= 0),
    current_reading  INTEGER NOT NULL CHECK (current_reading >= 0),
    is_correction    INTEGER NOT NULL DEFAULT 0,
    correction_note  TEXT,
    recorded_by      INTEGER REFERENCES users(id),
    created_at       TEXT    NOT NULL,
    UNIQUE (room_id, kind, period)
);

CREATE TABLE invoices (
    id               INTEGER PRIMARY KEY,
    organization_id  INTEGER NOT NULL REFERENCES organizations(id),
    number           TEXT    NOT NULL UNIQUE,
    tenant_id        INTEGER NOT NULL REFERENCES tenants(id),
    room_id          INTEGER NOT NULL REFERENCES rooms(id),
    property_id      INTEGER NOT NULL REFERENCES properties(id),
    period           TEXT    NOT NULL,
    issue_date       TEXT    NOT NULL,
    due_date         TEXT    NOT NULL,
    status           TEXT    NOT NULL CHECK (status IN ('draft', 'issued', 'cancelled', 'carried')),
    tenant_name      TEXT    NOT NULL,
    property_name    TEXT    NOT NULL,
    room_number      TEXT    NOT NULL,
    subtotal         INTEGER NOT NULL,
    discount         INTEGER NOT NULL DEFAULT 0 CHECK (discount >= 0),
    previous_balance INTEGER NOT NULL DEFAULT 0 CHECK (previous_balance >= 0),
    total            INTEGER NOT NULL CHECK (total >= 0),
    notes            TEXT,
    carried_to_id    INTEGER REFERENCES invoices(id),
    cancel_reason    TEXT,
    created_by       INTEGER REFERENCES users(id),
    created_at       TEXT    NOT NULL,
    updated_at       TEXT    NOT NULL
);
-- One live invoice per tenant per billing period. Cancelled ones do not block re-issuing.
CREATE UNIQUE INDEX idx_invoices_tenant_period ON invoices(tenant_id, period) WHERE status <> 'cancelled';
CREATE INDEX idx_invoices_org_period ON invoices(organization_id, period);
CREATE INDEX idx_invoices_org_due ON invoices(organization_id, status, due_date);
CREATE INDEX idx_invoices_tenant ON invoices(tenant_id);

CREATE TABLE invoice_items (
    id            INTEGER PRIMARY KEY,
    invoice_id    INTEGER NOT NULL REFERENCES invoices(id) ON DELETE CASCADE,
    kind          TEXT    NOT NULL CHECK (kind IN ('rent', 'electricity', 'water', 'internet', 'other', 'previous_balance')),
    description   TEXT    NOT NULL,
    quantity      INTEGER NOT NULL DEFAULT 1,
    unit_price    INTEGER NOT NULL DEFAULT 0,
    amount        INTEGER NOT NULL,
    meter_previous INTEGER,
    meter_current  INTEGER,
    sort_order    INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_items_invoice ON invoice_items(invoice_id);

CREATE TABLE payments (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations(id),
    invoice_id      INTEGER NOT NULL REFERENCES invoices(id),
    receipt_number  TEXT    NOT NULL UNIQUE,
    amount          INTEGER NOT NULL CHECK (amount > 0),
    paid_at         TEXT    NOT NULL,
    method          TEXT    NOT NULL CHECK (method IN ('cash', 'transfer', 'qris', 'other')),
    reference       TEXT,
    notes           TEXT,
    recorded_by     INTEGER REFERENCES users(id),
    voided_at       TEXT,
    void_reason     TEXT,
    created_at      TEXT    NOT NULL
);
CREATE INDEX idx_payments_invoice ON payments(invoice_id, voided_at);
CREATE INDEX idx_payments_org_date ON payments(organization_id, paid_at);

CREATE TABLE payment_proofs (
    id            INTEGER PRIMARY KEY,
    invoice_id    INTEGER NOT NULL REFERENCES invoices(id) ON DELETE CASCADE,
    payment_id    INTEGER REFERENCES payments(id),
    uploaded_by   INTEGER REFERENCES users(id),
    file_name     TEXT    NOT NULL,
    original_name TEXT    NOT NULL,
    mime          TEXT    NOT NULL,
    size_bytes    INTEGER NOT NULL,
    claimed_amount INTEGER,
    status        TEXT    NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'accepted', 'rejected')),
    review_note   TEXT,
    created_at    TEXT    NOT NULL
);
CREATE INDEX idx_proofs_invoice ON payment_proofs(invoice_id);
CREATE INDEX idx_proofs_status ON payment_proofs(status);

CREATE TABLE reminders (
    id         INTEGER PRIMARY KEY,
    invoice_id INTEGER NOT NULL REFERENCES invoices(id) ON DELETE CASCADE,
    kind       TEXT    NOT NULL CHECK (kind IN ('upcoming', 'overdue')),
    channel    TEXT    NOT NULL CHECK (channel IN ('whatsapp', 'copy')),
    message    TEXT    NOT NULL,
    created_by INTEGER REFERENCES users(id),
    created_at TEXT    NOT NULL
);
CREATE INDEX idx_reminders_invoice ON reminders(invoice_id);

CREATE TABLE notifications (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id         INTEGER REFERENCES users(id) ON DELETE CASCADE,
    audience        TEXT    NOT NULL CHECK (audience IN ('staff', 'user')),
    kind            TEXT    NOT NULL,
    title           TEXT    NOT NULL,
    body            TEXT    NOT NULL,
    link            TEXT,
    read_at         TEXT,
    created_at      TEXT    NOT NULL
);
CREATE INDEX idx_notifications_org ON notifications(organization_id, audience, created_at);
CREATE INDEX idx_notifications_user ON notifications(user_id, created_at);

CREATE TABLE activity_logs (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id         INTEGER REFERENCES users(id),
    user_name       TEXT,
    action          TEXT    NOT NULL,
    entity          TEXT    NOT NULL,
    entity_id       INTEGER,
    detail          TEXT    NOT NULL,
    created_at      TEXT    NOT NULL
);
CREATE INDEX idx_activity_org ON activity_logs(organization_id, created_at);
CREATE INDEX idx_activity_entity ON activity_logs(entity, entity_id);

CREATE TABLE expenses (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    property_id     INTEGER REFERENCES properties(id) ON DELETE SET NULL,
    category        TEXT    NOT NULL CHECK (category IN ('maintenance', 'electricity', 'water', 'internet', 'cleaning', 'tax', 'other')),
    description     TEXT    NOT NULL,
    amount          INTEGER NOT NULL CHECK (amount > 0),
    spent_at        TEXT    NOT NULL,
    notes           TEXT,
    recorded_by     INTEGER REFERENCES users(id),
    created_at      TEXT    NOT NULL
);
CREATE INDEX idx_expenses_org_date ON expenses(organization_id, spent_at);
