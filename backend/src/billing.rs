//! The billing engine. Pure functions with no database access, so every rule
//! can be unit tested. All amounts are integer Rupiah.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChargeMode {
    /// Already part of the rent, nothing is added.
    Included,
    /// A flat monthly amount.
    Fixed,
    /// Usage from meter readings multiplied by a unit price.
    Metered,
}

impl ChargeMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "included" => Some(Self::Included),
            "fixed" => Some(Self::Fixed),
            "metered" => Some(Self::Metered),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meter {
    pub previous: i64,
    pub current: i64,
}

impl Meter {
    pub fn usage(&self) -> i64 {
        self.current - self.previous
    }
}

#[derive(Debug, Clone, Default)]
pub struct Extra {
    pub description: String,
    pub amount: i64,
}

#[derive(Debug, Clone)]
pub struct BillingInput {
    pub rent: i64,
    pub electricity_mode: ChargeMode,
    pub electricity_rate: i64,
    pub electricity_meter: Option<Meter>,
    pub water_mode: ChargeMode,
    pub water_rate: i64,
    pub water_meter: Option<Meter>,
    pub internet_fee: i64,
    pub extras: Vec<Extra>,
    pub discount: i64,
    pub previous_balance: i64,
    pub period_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineItem {
    pub kind: &'static str,
    pub description: String,
    pub quantity: i64,
    pub unit_price: i64,
    pub amount: i64,
    pub meter_previous: Option<i64>,
    pub meter_current: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BillingResult {
    pub items: Vec<LineItem>,
    /// Sum of this period's charges, before discount and carried balance.
    pub subtotal: i64,
    pub discount: i64,
    pub previous_balance: i64,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BillingError {
    #[error("Meteran listrik periode ini belum dicatat")]
    MissingElectricityMeter,
    #[error("Meteran air periode ini belum dicatat")]
    MissingWaterMeter,
    #[error("Angka meteran {0} sekarang lebih kecil dari angka sebelumnya")]
    MeterWentBackwards(&'static str),
    #[error("Nominal tidak boleh negatif")]
    NegativeAmount,
    #[error("Diskon melebihi total tagihan")]
    DiscountTooLarge,
    #[error("Nominal terlalu besar")]
    Overflow,
}

fn usage_line(
    kind: &'static str,
    label: &str,
    unit: &str,
    mode: ChargeMode,
    rate: i64,
    meter: Option<Meter>,
    missing: BillingError,
) -> Result<Option<LineItem>, BillingError> {
    if rate < 0 {
        return Err(BillingError::NegativeAmount);
    }
    match mode {
        ChargeMode::Included => Ok(None),
        ChargeMode::Fixed => Ok((rate > 0).then(|| LineItem {
            kind,
            description: format!("{label} (tetap)"),
            quantity: 1,
            unit_price: rate,
            amount: rate,
            meter_previous: None,
            meter_current: None,
        })),
        ChargeMode::Metered => {
            let m = meter.ok_or(missing)?;
            if m.previous < 0 || m.current < 0 {
                return Err(BillingError::NegativeAmount);
            }
            if m.current < m.previous {
                return Err(BillingError::MeterWentBackwards(if kind == "electricity" {
                    "listrik"
                } else {
                    "air"
                }));
            }
            let usage = m.usage();
            let amount = usage.checked_mul(rate).ok_or(BillingError::Overflow)?;
            Ok(Some(LineItem {
                kind,
                description: format!("{label} {usage} {unit}"),
                quantity: usage,
                unit_price: rate,
                amount,
                meter_previous: Some(m.previous),
                meter_current: Some(m.current),
            }))
        }
    }
}

pub fn compute(input: &BillingInput) -> Result<BillingResult, BillingError> {
    if input.rent < 0 || input.internet_fee < 0 || input.discount < 0 || input.previous_balance < 0
    {
        return Err(BillingError::NegativeAmount);
    }
    let mut items = vec![LineItem {
        kind: "rent",
        description: format!("Sewa kamar {}", input.period_label),
        quantity: 1,
        unit_price: input.rent,
        amount: input.rent,
        meter_previous: None,
        meter_current: None,
    }];
    if let Some(l) = usage_line(
        "electricity",
        "Listrik",
        "kWh",
        input.electricity_mode,
        input.electricity_rate,
        input.electricity_meter,
        BillingError::MissingElectricityMeter,
    )? {
        items.push(l);
    }
    if let Some(l) = usage_line(
        "water",
        "Air",
        "m³",
        input.water_mode,
        input.water_rate,
        input.water_meter,
        BillingError::MissingWaterMeter,
    )? {
        items.push(l);
    }
    if input.internet_fee > 0 {
        items.push(LineItem {
            kind: "internet",
            description: "Internet".into(),
            quantity: 1,
            unit_price: input.internet_fee,
            amount: input.internet_fee,
            meter_previous: None,
            meter_current: None,
        });
    }
    for e in &input.extras {
        if e.amount < 0 {
            return Err(BillingError::NegativeAmount);
        }
        if e.amount == 0 && e.description.trim().is_empty() {
            continue;
        }
        items.push(LineItem {
            kind: "other",
            description: e.description.trim().to_string(),
            quantity: 1,
            unit_price: e.amount,
            amount: e.amount,
            meter_previous: None,
            meter_current: None,
        });
    }

    let subtotal = items
        .iter()
        .try_fold(0i64, |acc, i| acc.checked_add(i.amount))
        .ok_or(BillingError::Overflow)?;

    if input.previous_balance > 0 {
        items.push(LineItem {
            kind: "previous_balance",
            description: "Sisa tagihan sebelumnya".into(),
            quantity: 1,
            unit_price: input.previous_balance,
            amount: input.previous_balance,
            meter_previous: None,
            meter_current: None,
        });
    }

    let gross = subtotal
        .checked_add(input.previous_balance)
        .ok_or(BillingError::Overflow)?;
    if input.discount > gross {
        return Err(BillingError::DiscountTooLarge);
    }
    Ok(BillingResult {
        items,
        subtotal,
        discount: input.discount,
        previous_balance: input.previous_balance,
        total: gross - input.discount,
    })
}

/// The status a person sees, derived from the stored status, payments and the due date.
pub fn display_status(
    stored: &str,
    total: i64,
    paid: i64,
    due_date: &str,
    today: &str,
) -> &'static str {
    match stored {
        "cancelled" => "cancelled",
        "carried" => "carried",
        "draft" => "draft",
        _ if paid >= total => "paid",
        _ if due_date < today => "overdue",
        _ if paid > 0 => "partial",
        _ => "unpaid",
    }
}

/// The same rule as [`display_status`], as SQL. Expects columns `status`,
/// `total`, `due_date` and `paid` and one bound value for today's date.
pub fn status_sql(today_placeholder: &str) -> String {
    format!(
        "CASE WHEN status = 'cancelled' THEN 'cancelled' \
         WHEN status = 'carried' THEN 'carried' \
         WHEN status = 'draft' THEN 'draft' \
         WHEN paid >= total THEN 'paid' \
         WHEN due_date < {today_placeholder} THEN 'overdue' \
         WHEN paid > 0 THEN 'partial' \
         ELSE 'unpaid' END"
    )
}

/// Validates a new payment against what is still owed.
pub fn check_payment(total: i64, already_paid: i64, amount: i64) -> Result<(), String> {
    if amount <= 0 {
        return Err("Nominal pembayaran harus lebih dari Rp0".into());
    }
    let remaining = total - already_paid;
    if remaining <= 0 {
        return Err("Tagihan ini sudah lunas".into());
    }
    if amount > remaining {
        return Err(format!(
            "Nominal melebihi sisa tagihan ({})",
            crate::time::rupiah(remaining)
        ));
    }
    Ok(())
}

/// SQL predicate that strictly excludes sandbox test records in production.
pub fn env_filter(alias: &str, is_production: bool) -> &'static str {
    if is_production {
        match alias {
            "p" => " AND p.is_test = 0",
            "pp" => " AND pp.is_test = 0",
            "pay" => " AND pay.is_test = 0",
            "adj" => " AND adj.is_test = 0",
            "a" => " AND a.is_test = 0",
            _ => " AND is_test = 0",
        }
    } else {
        ""
    }
}

/// SQL subquery expression for active paid sum of an invoice (scoped by environment).
pub fn paid_sum_sql(inv_alias: &str, is_production: bool) -> String {
    let f = if is_production {
        " AND pp.is_test = 0"
    } else {
        ""
    };
    format!(
        "COALESCE((SELECT CAST(SUM(pp.amount) AS BIGINT) FROM payments pp \
         WHERE pp.invoice_id = {inv_alias}.id AND pp.voided_at IS NULL{f}), 0)"
    )
}

/// SQL expression for effective invoice obligation including audited adjustments
/// (carry-forward void corrections, refund reopenings, write-offs).
pub fn effective_total_sql(inv_alias: &str, is_production: bool) -> String {
    let f = if is_production {
        " AND adj.is_test = 0"
    } else {
        ""
    };
    format!(
        "({inv_alias}.total + COALESCE((SELECT CAST(SUM(adj.amount) AS BIGINT) \
         FROM invoice_adjustments adj WHERE adj.invoice_id = {inv_alias}.id{f}), 0))"
    )
}

/// Centralized sequential receipt number generator shared across online & manual payments.
pub async fn next_receipt_number(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    org_id: i64,
    period: crate::time::Period,
) -> crate::error::AppResult<i64> {
    let stem = format!("KWT-{}-", period.compact());
    let existing: Vec<String> = sqlx::query_scalar(
        "SELECT receipt_number FROM payments WHERE organization_id = $1 AND receipt_number LIKE $2",
    )
    .bind(org_id)
    .bind(format!("{stem}%"))
    .fetch_all(&mut **tx)
    .await?;
    let max = existing
        .iter()
        .filter_map(|r| r.strip_prefix(&stem)?.parse::<i64>().ok())
        .max()
        .unwrap_or(0);
    Ok(max + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> BillingInput {
        BillingInput {
            rent: 1_200_000,
            electricity_mode: ChargeMode::Metered,
            electricity_rate: 1_500,
            electricity_meter: Some(Meter {
                previous: 1_200,
                current: 1_310,
            }),
            water_mode: ChargeMode::Fixed,
            water_rate: 50_000,
            water_meter: None,
            internet_fee: 100_000,
            extras: vec![],
            discount: 0,
            previous_balance: 0,
            period_label: "Januari 2027".into(),
        }
    }

    #[test]
    fn computes_metered_and_fixed_charges() {
        let r = compute(&base()).unwrap();
        // 110 kWh × 1.500 = 165.000
        assert_eq!(r.items[1].amount, 165_000);
        assert_eq!(r.items[1].quantity, 110);
        assert_eq!(r.subtotal, 1_200_000 + 165_000 + 50_000 + 100_000);
        assert_eq!(r.total, r.subtotal);
    }

    #[test]
    fn included_charges_add_nothing() {
        let mut i = base();
        i.electricity_mode = ChargeMode::Included;
        i.water_mode = ChargeMode::Included;
        i.internet_fee = 0;
        let r = compute(&i).unwrap();
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.total, 1_200_000);
    }

    #[test]
    fn discount_extras_and_previous_balance() {
        let mut i = base();
        i.extras = vec![Extra {
            description: "Laundry".into(),
            amount: 75_000,
        }];
        i.discount = 15_000;
        i.previous_balance = 200_000;
        let r = compute(&i).unwrap();
        assert_eq!(r.subtotal, 1_590_000);
        assert_eq!(r.total, 1_590_000 + 200_000 - 15_000);
        assert_eq!(r.items.last().unwrap().kind, "previous_balance");
    }

    #[test]
    fn rejects_backwards_meter() {
        let mut i = base();
        i.electricity_meter = Some(Meter {
            previous: 500,
            current: 499,
        });
        assert_eq!(
            compute(&i),
            Err(BillingError::MeterWentBackwards("listrik"))
        );
    }

    #[test]
    fn requires_meter_when_metered() {
        let mut i = base();
        i.electricity_meter = None;
        assert_eq!(compute(&i), Err(BillingError::MissingElectricityMeter));
    }

    #[test]
    fn rejects_oversized_discount() {
        let mut i = base();
        i.discount = 10_000_000;
        assert_eq!(compute(&i), Err(BillingError::DiscountTooLarge));
    }

    #[test]
    fn zero_usage_is_valid() {
        let mut i = base();
        i.electricity_meter = Some(Meter {
            previous: 800,
            current: 800,
        });
        let r = compute(&i).unwrap();
        assert_eq!(r.items[1].amount, 0);
    }

    #[test]
    fn statuses() {
        let t = "2027-01-15";
        assert_eq!(display_status("issued", 100, 100, "2027-01-10", t), "paid");
        assert_eq!(
            display_status("issued", 100, 40, "2027-01-20", t),
            "partial"
        );
        assert_eq!(
            display_status("issued", 100, 40, "2027-01-10", t),
            "overdue"
        );
        assert_eq!(display_status("issued", 100, 0, "2027-01-15", t), "unpaid");
        assert_eq!(display_status("draft", 100, 0, "2027-01-01", t), "draft");
        assert_eq!(
            display_status("cancelled", 100, 0, "2027-01-01", t),
            "cancelled"
        );
    }

    #[test]
    fn payment_limits() {
        assert!(check_payment(1_000_000, 0, 1_000_000).is_ok());
        assert!(check_payment(1_000_000, 400_000, 600_000).is_ok());
        assert!(check_payment(1_000_000, 400_000, 600_001).is_err());
        assert!(check_payment(1_000_000, 1_000_000, 1).is_err());
        assert!(check_payment(1_000_000, 0, 0).is_err());
    }
}
