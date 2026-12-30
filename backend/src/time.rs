use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Utc};

/// Asia/Jakarta has no daylight saving time, so a fixed +07:00 offset is exact.
pub fn jakarta() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).expect("valid offset")
}

pub fn now() -> DateTime<FixedOffset> {
    Utc::now().with_timezone(&jakarta())
}

pub fn now_str() -> String {
    now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

pub fn today() -> NaiveDate {
    now().date_naive()
}

pub fn today_str() -> String {
    today().format("%Y-%m-%d").to_string()
}

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

/// A billing period in the form YYYY-MM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Period {
    pub year: i32,
    pub month: u32,
}

impl Period {
    pub fn parse(s: &str) -> Option<Self> {
        let (y, m) = s.trim().split_once('-')?;
        if y.len() != 4 || m.len() != 2 {
            return None;
        }
        let year: i32 = y.parse().ok()?;
        let month: u32 = m.parse().ok()?;
        if !(1..=12).contains(&month) || !(2000..=2100).contains(&year) {
            return None;
        }
        Some(Self { year, month })
    }
    pub fn of(d: NaiveDate) -> Self {
        Self {
            year: d.year(),
            month: d.month(),
        }
    }
    pub fn current() -> Self {
        Self::of(today())
    }
    pub fn prev(self) -> Self {
        if self.month == 1 {
            Self {
                year: self.year - 1,
                month: 12,
            }
        } else {
            Self {
                year: self.year,
                month: self.month - 1,
            }
        }
    }
    pub fn next(self) -> Self {
        if self.month == 12 {
            Self {
                year: self.year + 1,
                month: 1,
            }
        } else {
            Self {
                year: self.year,
                month: self.month + 1,
            }
        }
    }
    pub fn first_day(self) -> NaiveDate {
        NaiveDate::from_ymd_opt(self.year, self.month, 1).expect("valid period")
    }
    pub fn last_day(self) -> NaiveDate {
        self.next().first_day().pred_opt().expect("valid date")
    }
    /// Due date inside this period, clamped to the end of the month.
    pub fn day(self, day: u32) -> NaiveDate {
        let last = self.last_day().day();
        NaiveDate::from_ymd_opt(self.year, self.month, day.clamp(1, last)).expect("valid date")
    }
    pub fn compact(self) -> String {
        format!("{:04}{:02}", self.year, self.month)
    }
    pub fn label(self) -> String {
        format!("{} {}", month_name(self.month), self.year)
    }
}

impl std::fmt::Display for Period {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}

pub fn month_name(m: u32) -> &'static str {
    [
        "Januari",
        "Februari",
        "Maret",
        "April",
        "Mei",
        "Juni",
        "Juli",
        "Agustus",
        "September",
        "Oktober",
        "November",
        "Desember",
    ][(m.clamp(1, 12) - 1) as usize]
}

/// 15 Januari 2026
pub fn date_label(d: NaiveDate) -> String {
    format!("{} {} {}", d.day(), month_name(d.month()), d.year())
}

pub fn date_label_str(s: &str) -> String {
    parse_date(s)
        .map(date_label)
        .unwrap_or_else(|| s.to_string())
}

/// Rp1.500.000, the Indonesian convention: dot as thousands separator, no decimals.
pub fn rupiah(amount: i64) -> String {
    let neg = amount < 0;
    let digits = amount.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    format!("{}Rp{}", if neg { "-" } else { "" }, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_rupiah() {
        assert_eq!(rupiah(0), "Rp0");
        assert_eq!(rupiah(950), "Rp950");
        assert_eq!(rupiah(1_500_000), "Rp1.500.000");
        assert_eq!(rupiah(12_345_678), "Rp12.345.678");
        assert_eq!(rupiah(-25_000), "-Rp25.000");
    }

    #[test]
    fn periods() {
        let p = Period::parse("2026-02").unwrap();
        assert_eq!(p.prev().to_string(), "2026-01");
        assert_eq!(
            Period::parse("2026-12").unwrap().next().to_string(),
            "2027-01"
        );
        assert_eq!(p.day(31).to_string(), "2026-02-28");
        assert_eq!(p.label(), "Februari 2026");
        assert!(Period::parse("2026-13").is_none());
        assert!(Period::parse("26-01").is_none());
    }

    #[test]
    fn date_labels() {
        assert_eq!(date_label_str("2026-08-17"), "17 Agustus 2026");
    }
}
