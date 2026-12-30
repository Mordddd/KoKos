use crate::{
    app::AppState,
    auth::CurrentUser,
    db::Qb,
    error::{AppError, AppResult},
    time::{self, Period},
};
use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::Datelike;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize, Default)]
pub struct ReportParams {
    pub from: Option<String>,
    pub to: Option<String>,
    pub property_id: Option<i64>,
}

fn resolve_range(p: &ReportParams) -> (String, String) {
    let today = time::today();
    let default_from = chrono::NaiveDate::from_ymd_opt(today.year(), 1, 1)
        .unwrap_or(today)
        .format("%Y-%m-%d")
        .to_string();
    let default_to = Period::of(today).last_day().format("%Y-%m-%d").to_string();
    let from = p
        .from
        .as_deref()
        .filter(|s| time::parse_date(s).is_some())
        .map(String::from)
        .unwrap_or(default_from);
    let to =
        p.to.as_deref()
            .filter(|s| time::parse_date(s).is_some())
            .map(String::from)
            .unwrap_or(default_to);
    (from, to)
}

pub async fn summary(
    State(st): State<AppState>,
    user: CurrentUser,
    Query(p): Query<ReportParams>,
) -> AppResult<Json<Value>> {
    user.staff()?;
    let (from, to) = resolve_range(&p);
    let today = time::today();
    let today_s = today.format("%Y-%m-%d").to_string();
    let ytd_from = format!("{:04}-01-01", today.year());

    let is_prod = st.is_production();
    let pay_f = crate::billing::env_filter("pay", is_prod);
    let pay_plain_f = crate::billing::env_filter("", is_prod);
    let eff_total = crate::billing::effective_total_sql("i", is_prod);
    let paid_sum = crate::billing::paid_sum_sql("i", is_prod);

    // Income within range
    let mut inc_q = Qb::new(
        "SELECT COALESCE(CAST(SUM(pay.amount) AS BIGINT), 0) FROM payments pay \
         JOIN invoices i ON i.id = pay.invoice_id \
         WHERE pay.organization_id = ",
    );
    inc_q.bind_i(user.org_id);
    inc_q
        .push(&format!(
            " AND pay.voided_at IS NULL{pay_f} AND pay.paid_at >= "
        ))
        .bind_s(&from);
    inc_q.push(" AND pay.paid_at <= ").bind_s(&to);
    if let Some(pid) = p.property_id {
        inc_q.push(" AND i.property_id = ").bind_i(pid);
    }
    let income_period: i64 = inc_q.query_scalar().fetch_one(&st.db).await?;

    // YTD income
    let mut ytd_q = Qb::new(
        "SELECT COALESCE(CAST(SUM(pay.amount) AS BIGINT), 0) FROM payments pay \
         JOIN invoices i ON i.id = pay.invoice_id \
         WHERE pay.organization_id = ",
    );
    ytd_q.bind_i(user.org_id);
    ytd_q
        .push(&format!(
            " AND pay.voided_at IS NULL{pay_f} AND pay.paid_at >= "
        ))
        .bind_s(&ytd_from);
    ytd_q.push(" AND pay.paid_at <= ").bind_s(&today_s);
    if let Some(pid) = p.property_id {
        ytd_q.push(" AND i.property_id = ").bind_i(pid);
    }
    let income_ytd: i64 = ytd_q.query_scalar().fetch_one(&st.db).await?;

    // Expenses within range
    let mut exp_q = Qb::new(
        "SELECT COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM expenses WHERE organization_id = ",
    );
    exp_q.bind_i(user.org_id);
    exp_q.push(" AND spent_at >= ").bind_s(&from);
    exp_q.push(" AND spent_at <= ").bind_s(&to);
    if let Some(pid) = p.property_id {
        exp_q.push(" AND property_id = ").bind_i(pid);
    }
    let expenses_period: i64 = exp_q.query_scalar().fetch_one(&st.db).await?;

    // Outstanding & overdue across issued invoices
    let mut out_q = Qb::new(
        "SELECT \
         COALESCE(CAST(SUM(CASE WHEN total > paid THEN total - paid ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN due_date < ",
    );
    out_q.bind_s(&today_s);
    out_q.push(
        " AND total > paid THEN total - paid ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN due_date < ",
    );
    out_q.bind_s(&today_s);
    out_q.push(&format!(
        " AND total > paid THEN 1 ELSE 0 END) AS BIGINT), 0) \
         FROM ( \
           SELECT {eff_total} AS total, i.due_date, i.property_id, \
             {paid_sum} AS paid \
           FROM invoices i WHERE i.organization_id = "
    ));
    out_q.bind_i(user.org_id);
    out_q.push(" AND i.status = 'issued'");
    if let Some(pid) = p.property_id {
        out_q.push(" AND i.property_id = ").bind_i(pid);
    }
    out_q.push(") x");
    let (outstanding_total, overdue_total, overdue_count): (i64, i64, i64) =
        out_q.query_as().fetch_one(&st.db).await?;

    // Monthly income + expense series within range
    let mut monthly_map: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
    let start_p = time::parse_date(&from)
        .map(Period::of)
        .unwrap_or_else(Period::current);
    let end_p = time::parse_date(&to)
        .map(Period::of)
        .unwrap_or_else(Period::current);
    let mut cursor = start_p;
    for _ in 0..24 {
        if cursor > end_p {
            break;
        }
        monthly_map.insert(cursor.to_string(), (0, 0, 0));
        cursor = cursor.next();
    }

    let mut m_pay_q = Qb::new(
        "SELECT SUBSTR(pay.paid_at, 1, 7) AS ym, COALESCE(CAST(SUM(pay.amount) AS BIGINT), 0) \
         FROM payments pay JOIN invoices i ON i.id = pay.invoice_id \
         WHERE pay.organization_id = ",
    );
    m_pay_q.bind_i(user.org_id);
    m_pay_q
        .push(&format!(
            " AND pay.voided_at IS NULL{pay_f} AND pay.paid_at >= "
        ))
        .bind_s(&from);
    m_pay_q.push(" AND pay.paid_at <= ").bind_s(&to);
    if let Some(pid) = p.property_id {
        m_pay_q.push(" AND i.property_id = ").bind_i(pid);
    }
    m_pay_q.push(" GROUP BY ym");
    let m_pay: Vec<(String, i64)> = m_pay_q.query_as().fetch_all(&st.db).await?;
    for (ym, amt) in m_pay {
        monthly_map.entry(ym).or_default().0 += amt;
    }

    let mut m_bill_q = Qb::new(
        "SELECT period, COALESCE(CAST(SUM(total) AS BIGINT), 0) FROM invoices WHERE organization_id = ",
    );
    m_bill_q.bind_i(user.org_id);
    m_bill_q
        .push(" AND status IN ('issued', 'carried') AND period >= ")
        .bind_s(start_p.to_string());
    m_bill_q.push(" AND period <= ").bind_s(end_p.to_string());
    if let Some(pid) = p.property_id {
        m_bill_q.push(" AND property_id = ").bind_i(pid);
    }
    m_bill_q.push(" GROUP BY period");
    let m_bill: Vec<(String, i64)> = m_bill_q.query_as().fetch_all(&st.db).await?;
    for (ym, amt) in m_bill {
        monthly_map.entry(ym).or_default().1 += amt;
    }

    let mut m_exp_q = Qb::new(
        "SELECT SUBSTR(spent_at, 1, 7) AS ym, COALESCE(CAST(SUM(amount) AS BIGINT), 0) FROM expenses WHERE organization_id = ",
    );
    m_exp_q.bind_i(user.org_id);
    m_exp_q.push(" AND spent_at >= ").bind_s(&from);
    m_exp_q.push(" AND spent_at <= ").bind_s(&to);
    if let Some(pid) = p.property_id {
        m_exp_q.push(" AND property_id = ").bind_i(pid);
    }
    m_exp_q.push(" GROUP BY ym");
    let m_exp: Vec<(String, i64)> = m_exp_q.query_as().fetch_all(&st.db).await?;
    for (ym, amt) in m_exp {
        monthly_map.entry(ym).or_default().2 += amt;
    }

    let monthly_income: Vec<Value> = monthly_map
        .into_iter()
        .map(|(ym, (collected, billed, expenses))| {
            let per = Period::parse(&ym);
            let short = per
                .map(|x| {
                    time::month_name(x.month)
                        .chars()
                        .take(3)
                        .collect::<String>()
                })
                .unwrap_or_else(|| ym.clone());
            let full = per.map(|x| x.label()).unwrap_or_else(|| ym.clone());
            json!({
                "period": ym,
                "label": short,
                "full_label": full,
                "collected": collected,
                "billed": billed,
                "expenses": expenses,
                "net": collected - expenses,
            })
        })
        .collect();

    // Payment method breakdown
    let mut method_q = Qb::new(
        "SELECT pay.method, COUNT(*), COALESCE(CAST(SUM(pay.amount) AS BIGINT), 0) \
         FROM payments pay JOIN invoices i ON i.id = pay.invoice_id \
         WHERE pay.organization_id = ",
    );
    method_q.bind_i(user.org_id);
    method_q
        .push(&format!(
            " AND pay.voided_at IS NULL{pay_f} AND pay.paid_at >= "
        ))
        .bind_s(&from);
    method_q.push(" AND pay.paid_at <= ").bind_s(&to);
    if let Some(pid) = p.property_id {
        method_q.push(" AND i.property_id = ").bind_i(pid);
    }
    method_q.push(" GROUP BY pay.method ORDER BY 3 DESC");
    let method_rows: Vec<(String, i64, i64)> = method_q.query_as().fetch_all(&st.db).await?;
    let by_method: Vec<Value> = method_rows
        .into_iter()
        .map(
            |(method, count, amount)| json!({ "method": method, "count": count, "amount": amount }),
        )
        .collect();

    // Expense category breakdown
    let mut ecat_q = Qb::new(
        "SELECT category, COUNT(*), COALESCE(CAST(SUM(amount) AS BIGINT), 0) \
         FROM expenses WHERE organization_id = ",
    );
    ecat_q.bind_i(user.org_id);
    ecat_q.push(" AND spent_at >= ").bind_s(&from);
    ecat_q.push(" AND spent_at <= ").bind_s(&to);
    if let Some(pid) = p.property_id {
        ecat_q.push(" AND property_id = ").bind_i(pid);
    }
    ecat_q.push(" GROUP BY category ORDER BY 3 DESC");
    let ecat_rows: Vec<(String, i64, i64)> = ecat_q.query_as().fetch_all(&st.db).await?;
    let by_expense_category: Vec<Value> = ecat_rows
        .into_iter()
        .map(|(category, count, amount)| json!({ "category": category, "count": count, "amount": amount }))
        .collect();

    // Occupancy breakdown per property
    let mut occ_q = Qb::new(
        "SELECT p.id, p.name, \
         (SELECT COUNT(*) FROM rooms r WHERE r.property_id = p.id AND r.archived_at IS NULL) AS total, \
         (SELECT COUNT(*) FROM rooms r WHERE r.property_id = p.id AND r.archived_at IS NULL AND r.status = 'occupied') AS occupied, \
         (SELECT COUNT(*) FROM rooms r WHERE r.property_id = p.id AND r.archived_at IS NULL AND r.status = 'available') AS available, \
         (SELECT COUNT(*) FROM rooms r WHERE r.property_id = p.id AND r.archived_at IS NULL AND r.status = 'maintenance') AS maintenance \
         FROM properties p WHERE p.organization_id = ",
    );
    occ_q.bind_i(user.org_id);
    occ_q.push(" AND p.archived_at IS NULL");
    if let Some(pid) = p.property_id {
        occ_q.push(" AND p.id = ").bind_i(pid);
    }
    occ_q.push(" ORDER BY p.name");
    let occ_rows: Vec<(i64, String, i64, i64, i64, i64)> =
        occ_q.query_as().fetch_all(&st.db).await?;
    let total_rooms: i64 = occ_rows.iter().map(|r| r.2).sum();
    let total_occ: i64 = occ_rows.iter().map(|r| r.3).sum();
    let rate_pct = if total_rooms > 0 {
        (total_occ * 100) / total_rooms
    } else {
        0
    };
    let occ_properties: Vec<Value> = occ_rows
        .into_iter()
        .map(|(id, name, tot, occ, avail, maint)| {
            json!({
                "id": id,
                "name": name,
                "total": tot,
                "occupied": occ,
                "available": avail,
                "maintenance": maint,
                "rate_pct": if tot > 0 { (occ * 100) / tot } else { 0 },
            })
        })
        .collect();

    // Tenant payment history summary
    let mut th_q = Qb::new(&format!(
        "SELECT t.id, t.name, COALESCE(r.number, '-') AS room_number, COALESCE(p.name, '-') AS property_name, \
         COALESCE((SELECT CAST(SUM({eff_total}) AS BIGINT) FROM invoices i WHERE i.tenant_id = t.id AND i.status = 'issued'"
    ));
    if let Some(pid) = p.property_id {
        th_q.push(" AND i.property_id = ").bind_i(pid);
    }
    th_q.push(&format!(
        "), 0) AS billed, \
         COALESCE((SELECT CAST(SUM(pay.amount) AS BIGINT) FROM payments pay JOIN invoices i ON i.id = pay.invoice_id WHERE i.tenant_id = t.id AND i.status = 'issued' AND pay.voided_at IS NULL{pay_f}"
    ));
    if let Some(pid) = p.property_id {
        th_q.push(" AND i.property_id = ").bind_i(pid);
    }
    th_q.push(&format!(
        "), 0) AS paid, \
         (SELECT MAX(pay.paid_at) FROM payments pay JOIN invoices i ON i.id = pay.invoice_id WHERE i.tenant_id = t.id AND pay.voided_at IS NULL{pay_f}) AS last_paid_at \
         FROM tenants t \
         LEFT JOIN room_assignments a ON a.tenant_id = t.id AND a.active = 1 \
         LEFT JOIN rooms r ON r.id = a.room_id \
         LEFT JOIN properties p ON p.id = r.property_id \
         WHERE t.organization_id = "
    ));
    th_q.bind_i(user.org_id);
    th_q.push(" AND t.archived_at IS NULL");
    if let Some(pid) = p.property_id {
        th_q.push(" AND (p.id = ").bind_i(pid);
        th_q.push(
            " OR EXISTS (SELECT 1 FROM invoices ii WHERE ii.tenant_id = t.id AND ii.property_id = ",
        )
        .bind_i(pid);
        th_q.push("))");
    }
    th_q.push(" ORDER BY t.name");
    type TenantHistoryRow = (i64, String, String, String, i64, i64, Option<String>);
    let th_rows: Vec<TenantHistoryRow> = th_q.query_as().fetch_all(&st.db).await?;
    let tenant_history: Vec<Value> = th_rows
        .into_iter()
        .map(|(id, name, room, prop, billed, paid, last_paid)| {
            json!({
                "tenant_id": id,
                "tenant_name": name,
                "room_number": room,
                "property_name": prop,
                "billed": billed,
                "paid": paid,
                "outstanding": (billed - paid).max(0),
                "last_paid_at": last_paid,
            })
        })
        .collect();

    // Online payment breakdown (gross, provider fees, net, refunds, sandbox separation)
    let mut on_q = Qb::new(
        "SELECT \
         COALESCE(CAST(SUM(CASE WHEN pay.provider IS NOT NULL AND pay.is_test = 0 AND pay.method = 'qris' THEN pay.amount ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN pay.provider IS NOT NULL AND pay.is_test = 0 AND pay.method = 'transfer' THEN pay.amount ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN pay.provider IS NULL AND pay.is_test = 0 AND pay.method IN ('transfer', 'cash', 'other', 'qris') THEN pay.amount ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN pay.provider IS NOT NULL AND pay.is_test = 0 THEN COALESCE(pay.gross_amount, pay.amount) ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN pay.provider IS NOT NULL AND pay.is_test = 0 THEN pay.provider_fee ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN pay.provider IS NOT NULL AND pay.is_test = 0 THEN COALESCE(pay.net_amount, pay.amount) ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN pay.is_test = 1 THEN pay.amount ELSE 0 END) AS BIGINT), 0) \
         FROM payments pay JOIN invoices i ON i.id = pay.invoice_id \
         WHERE pay.organization_id = ",
    );
    on_q.bind_i(user.org_id);
    on_q.push(" AND pay.voided_at IS NULL AND pay.paid_at >= ")
        .bind_s(&from);
    on_q.push(" AND pay.paid_at <= ").bind_s(&to);
    if let Some(pid) = p.property_id {
        on_q.push(" AND i.property_id = ").bind_i(pid);
    }
    let (
        qris_income,
        va_income,
        manual_income,
        gross_online,
        fees_online,
        net_online,
        sandbox_test_total,
    ): (i64, i64, i64, i64, i64, i64, i64) = on_q.query_as().fetch_one(&st.db).await?;

    let pay_p_f = crate::billing::env_filter("p", is_prod);
    let refunds_total: i64 = sqlx::query_scalar(&format!(
        "SELECT COALESCE(CAST(SUM(r.amount) AS BIGINT), 0) FROM payment_refunds r \
         JOIN payments p ON p.id = r.payment_id \
         WHERE r.organization_id = $1 AND r.workflow_status = 'succeeded'{pay_p_f} \
           AND SUBSTR(r.created_at, 1, 10) >= $2 AND SUBSTR(r.created_at, 1, 10) <= $3"
    ))
    .bind(user.org_id)
    .bind(&from)
    .bind(&to)
    .fetch_one(&st.db)
    .await?;

    let (tx_succeeded, tx_pending, tx_failed): (i64, i64, i64) = sqlx::query_as(&format!(
        "SELECT \
         COALESCE(CAST(SUM(CASE WHEN status = 'succeeded' THEN 1 ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN status IN ('created', 'pending') THEN 1 ELSE 0 END) AS BIGINT), 0), \
         COALESCE(CAST(SUM(CASE WHEN status IN ('failed', 'expired') THEN 1 ELSE 0 END) AS BIGINT), 0) \
         FROM payment_attempts WHERE organization_id = $1{pay_plain_f} \
           AND SUBSTR(created_at, 1, 10) >= $2 AND SUBSTR(created_at, 1, 10) <= $3"
    ))
    .bind(user.org_id)
    .bind(&from)
    .bind(&to)
    .fetch_one(&st.db)
    .await?;

    let by_provider_rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(&format!(
        "SELECT COALESCE(provider, 'manual'), COUNT(*), COALESCE(CAST(SUM(amount) AS BIGINT), 0), \
         COALESCE(CAST(SUM(provider_fee) AS BIGINT), 0) \
         FROM payments WHERE organization_id = $1 AND voided_at IS NULL{pay_plain_f} AND paid_at >= $2 AND paid_at <= $3 \
         GROUP BY COALESCE(provider, 'manual') ORDER BY 3 DESC"
    ))
    .bind(user.org_id)
    .bind(&from)
    .bind(&to)
    .fetch_all(&st.db)
    .await?;
    let by_provider: Vec<Value> = by_provider_rows
        .into_iter()
        .map(|(provider, count, amount, fee)| json!({ "provider": provider, "count": count, "amount": amount, "fee": fee }))
        .collect();

    Ok(Json(json!({
        "from": from,
        "to": to,
        "property_id": p.property_id,
        "income_period": income_period,
        "income_ytd": income_ytd,
        "expenses_period": expenses_period,
        "net_income_period": income_period - expenses_period,
        "collected_total": income_period,
        "outstanding_total": outstanding_total,
        "overdue_total": overdue_total,
        "overdue_count": overdue_count,
        "online_summary": {
            "qris_income": qris_income,
            "bank_transfer_income": va_income,
            "manual_income": manual_income,
            "gross_online": gross_online,
            "provider_fees_total": fees_online,
            "net_received_total": net_online - refunds_total,
            "refunds_total": refunds_total,
            "sandbox_test_total": sandbox_test_total,
            "succeeded_count": tx_succeeded,
            "pending_count": tx_pending,
            "failed_count": tx_failed,
            "by_provider": by_provider,
        },
        "occupancy": {
            "total": total_rooms,
            "occupied": total_occ,
            "rate_pct": rate_pct,
            "properties": occ_properties,
        },
        "monthly_income": monthly_income,
        "by_method": by_method,
        "by_expense_category": by_expense_category,
        "tenant_history": tenant_history,
    })))
}

fn csv_cell(s: &str) -> String {
    let needs = s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r');
    // Guard against spreadsheet formula injection on untrusted text cells.
    let safe =
        if matches!(s.chars().next(), Some('=' | '+' | '-' | '@')) && s.parse::<i64>().is_err() {
            format!("'{s}")
        } else {
            s.to_string()
        };
    if needs {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

fn csv_row(cols: &[String]) -> String {
    let mut line = cols
        .iter()
        .map(|c| csv_cell(c))
        .collect::<Vec<_>>()
        .join(",");
    line.push_str("\r\n");
    line
}

pub async fn export(
    State(st): State<AppState>,
    user: CurrentUser,
    Path(kind): Path<String>,
    Query(p): Query<ReportParams>,
) -> AppResult<Response> {
    user.staff()?;
    if !st
        .export_limiter
        .check_and_hit(&format!("export-user-{}", user.id))
    {
        return Err(AppError::TooManyRequests);
    }
    let (from, to) = resolve_range(&p);
    let mut out = String::from("\u{FEFF}"); // UTF-8 BOM for Excel Indonesia

    let is_prod = st.is_production();
    let pay_f = crate::billing::env_filter("pay", is_prod);
    let eff_total = crate::billing::effective_total_sql("i", is_prod);
    let paid_sum = crate::billing::paid_sum_sql("i", is_prod);
    match kind.as_str() {
        "invoices" => {
            out.push_str(&csv_row(&[
                "Nomor".into(),
                "Periode".into(),
                "Penyewa".into(),
                "Properti".into(),
                "Kamar".into(),
                "Jatuh Tempo".into(),
                "Status".into(),
                "Subtotal".into(),
                "Diskon".into(),
                "Total".into(),
                "Terbayar".into(),
                "Sisa".into(),
            ]));
            let mut q = Qb::new(&format!(
                "SELECT number, period, tenant_name, property_name, room_number, due_date, status, \
                 subtotal, discount, {eff_total}, {paid_sum} AS paid \
                 FROM invoices i WHERE i.organization_id = "
            ));
            q.bind_i(user.org_id);
            q.push(" AND i.issue_date >= ").bind_s(&from);
            q.push(" AND i.issue_date <= ").bind_s(&to);
            if let Some(pid) = p.property_id {
                q.push(" AND i.property_id = ").bind_i(pid);
            }
            q.push(" ORDER BY i.period DESC, i.number DESC");
            type ExportInvoiceRow = (
                String,
                String,
                String,
                String,
                String,
                String,
                String,
                i64,
                i64,
                i64,
                i64,
            );
            let rows: Vec<ExportInvoiceRow> = q.query_as().fetch_all(&st.db).await?;
            for r in rows {
                let rem = if r.6 == "issued" {
                    (r.9 - r.10).max(0)
                } else {
                    0
                };
                out.push_str(&csv_row(&[
                    r.0,
                    r.1,
                    r.2,
                    r.3,
                    r.4,
                    r.5,
                    r.6,
                    r.7.to_string(),
                    r.8.to_string(),
                    r.9.to_string(),
                    r.10.to_string(),
                    rem.to_string(),
                ]));
            }
        }
        "payments" => {
            out.push_str(&csv_row(&[
                "Kuitansi".into(),
                "Tanggal".into(),
                "Nomor Tagihan".into(),
                "Penyewa".into(),
                "Properti".into(),
                "Kamar".into(),
                "Metode".into(),
                "Referensi".into(),
                "Nominal".into(),
                "Status".into(),
            ]));
            let mut q = Qb::new(
                "SELECT pay.receipt_number, pay.paid_at, i.number, i.tenant_name, i.property_name, \
                 i.room_number, pay.method, COALESCE(pay.reference, ''), pay.amount, \
                 CASE WHEN pay.voided_at IS NULL THEN 'aktif' ELSE 'dibatalkan' END \
                 FROM payments pay JOIN invoices i ON i.id = pay.invoice_id WHERE pay.organization_id = ",
            );
            q.bind_i(user.org_id);
            q.push(&format!("{pay_f} AND pay.paid_at >= "))
                .bind_s(&from);
            q.push(" AND pay.paid_at <= ").bind_s(&to);
            if let Some(pid) = p.property_id {
                q.push(" AND i.property_id = ").bind_i(pid);
            }
            q.push(" ORDER BY pay.paid_at DESC, pay.id DESC");
            type ExportPaymentRow = (
                String,
                String,
                String,
                String,
                String,
                String,
                String,
                String,
                i64,
                String,
            );
            let rows: Vec<ExportPaymentRow> = q.query_as().fetch_all(&st.db).await?;
            for r in rows {
                out.push_str(&csv_row(&[
                    r.0,
                    r.1,
                    r.2,
                    r.3,
                    r.4,
                    r.5,
                    r.6,
                    r.7,
                    r.8.to_string(),
                    r.9,
                ]));
            }
        }
        "expenses" => {
            out.push_str(&csv_row(&[
                "Tanggal".into(),
                "Properti".into(),
                "Kategori".into(),
                "Keterangan".into(),
                "Nominal".into(),
                "Catatan".into(),
            ]));
            let mut q = Qb::new(
                "SELECT e.spent_at, COALESCE(p.name, 'Umum'), e.category, e.description, e.amount, COALESCE(e.notes, '') \
                 FROM expenses e LEFT JOIN properties p ON p.id = e.property_id WHERE e.organization_id = ",
            );
            q.bind_i(user.org_id);
            q.push(" AND e.spent_at >= ").bind_s(&from);
            q.push(" AND e.spent_at <= ").bind_s(&to);
            if let Some(pid) = p.property_id {
                q.push(" AND e.property_id = ").bind_i(pid);
            }
            q.push(" ORDER BY e.spent_at DESC, e.id DESC");
            let rows: Vec<(String, String, String, String, i64, String)> =
                q.query_as().fetch_all(&st.db).await?;
            for r in rows {
                out.push_str(&csv_row(&[r.0, r.1, r.2, r.3, r.4.to_string(), r.5]));
            }
        }
        "tenants" => {
            out.push_str(&csv_row(&[
                "Nama".into(),
                "Telepon".into(),
                "Email".into(),
                "Properti".into(),
                "Kamar".into(),
                "Tanggal Masuk".into(),
                "Sewa Bulanan".into(),
                "Tunggakan".into(),
            ]));
            type ExportTenantRow = (String, String, String, String, String, String, i64, i64);
            let rows: Vec<ExportTenantRow> = sqlx::query_as(&format!(
                "SELECT t.name, COALESCE(t.phone, ''), COALESCE(t.email, ''), COALESCE(p.name, ''), \
                 COALESCE(r.number, ''), COALESCE(a.start_date, ''), COALESCE(a.rent_amount, 0), \
                 COALESCE((SELECT CAST(SUM({eff_total} - {paid_sum}) AS BIGINT) \
                   FROM invoices i WHERE i.tenant_id = t.id AND i.status = 'issued'), 0) \
                 FROM tenants t \
                 LEFT JOIN room_assignments a ON a.tenant_id = t.id AND a.active = 1 \
                 LEFT JOIN rooms r ON r.id = a.room_id \
                 LEFT JOIN properties p ON p.id = r.property_id \
                 WHERE t.organization_id = $1 AND t.archived_at IS NULL ORDER BY t.name"
            ))
            .bind(user.org_id)
            .fetch_all(&st.db)
            .await?;
            for r in rows {
                out.push_str(&csv_row(&[
                    r.0,
                    r.1,
                    r.2,
                    r.3,
                    r.4,
                    r.5,
                    r.6.to_string(),
                    r.7.to_string(),
                ]));
            }
        }
        "monthly" => {
            let sum = summary(State(st), user, Query(p)).await?.0;
            out.push_str(&csv_row(&[
                "Periode".into(),
                "Label".into(),
                "Tertagih".into(),
                "Terkumpul".into(),
                "Pengeluaran".into(),
                "Bersih".into(),
            ]));
            if let Some(arr) = sum.get("monthly_income").and_then(|v| v.as_array()) {
                for row in arr {
                    out.push_str(&csv_row(&[
                        row["period"].as_str().unwrap_or("").into(),
                        row["full_label"].as_str().unwrap_or("").into(),
                        row["billed"].as_i64().unwrap_or(0).to_string(),
                        row["collected"].as_i64().unwrap_or(0).to_string(),
                        row["expenses"].as_i64().unwrap_or(0).to_string(),
                        row["net"].as_i64().unwrap_or(0).to_string(),
                    ]));
                }
            }
        }
        _ => return Err(AppError::NotFound),
    }

    let filename = format!("kosan-{kind}-{}.csv", time::today_str());
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        out,
    )
        .into_response())
}
