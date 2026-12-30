use crate::config::Config;
use sqlx::any::{AnyPoolOptions, AnyRow};
use sqlx::{Any, AnyPool, Executor, Transaction};
use std::time::Duration;

pub type Db = AnyPool;

/// Returns true if the error indicates SQLite write contention / busy lock.
pub fn is_sqlite_busy(e: &sqlx::Error) -> bool {
    let msg = e.to_string().to_lowercase();
    msg.contains("database is locked")
        || msg.contains("database is busy")
        || msg.contains("sqlite_busy")
}

/// Returns true for transient database/connection errors that should be retried later.
pub fn is_transient_db_error(e: &sqlx::Error) -> bool {
    if is_sqlite_busy(e) {
        return true;
    }
    matches!(
        e,
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_)
    )
}

/// Opens a write-coordinated database transaction.
/// - On SQLite, starts with `BEGIN IMMEDIATE` and retries briefly on `SQLITE_BUSY`
///   so concurrent writers serialize at the database level instead of failing midway.
/// - On PostgreSQL, opens a standard transaction; pair with [`lock_invoice`] (`FOR UPDATE`).
pub async fn begin_write_tx(
    pool: &Db,
    is_sqlite: bool,
) -> Result<Transaction<'_, Any>, sqlx::Error> {
    if !is_sqlite {
        return pool.begin().await;
    }
    let mut attempt = 0u32;
    loop {
        match pool.begin_with("BEGIN IMMEDIATE").await {
            Ok(tx) => return Ok(tx),
            Err(e) if is_sqlite_busy(&e) && attempt < 6 => {
                attempt += 1;
                let backoff_ms = 25u64 * (1u64 << attempt.min(5));
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Acquires an exclusive row lock on `invoices.id` inside an active write transaction.
/// - PostgreSQL: `SELECT id FROM invoices WHERE id = $1 FOR UPDATE`
/// - SQLite: already write-serialized by `BEGIN IMMEDIATE`; verifies row existence.
pub async fn lock_invoice(
    tx: &mut Transaction<'_, Any>,
    is_sqlite: bool,
    invoice_id: i64,
) -> Result<bool, sqlx::Error> {
    let sql = if is_sqlite {
        "SELECT id FROM invoices WHERE id = $1"
    } else {
        "SELECT id FROM invoices WHERE id = $1 FOR UPDATE"
    };
    let found: Option<i64> = sqlx::query_scalar(sql)
        .bind(invoice_id)
        .fetch_optional(&mut **tx)
        .await?;
    Ok(found.is_some())
}

pub async fn connect(cfg: &Config) -> anyhow_lite::Result<Db> {
    sqlx::any::install_default_drivers();
    let sqlite = cfg.is_sqlite();
    let mut url = cfg.database_url.clone();
    if sqlite {
        // Make sure the folder for the database file exists and the file can be created.
        let path = url
            .trim_start_matches("sqlite://")
            .trim_start_matches("sqlite:");
        let path = path.split('?').next().unwrap_or(path);
        if path != ":memory:" {
            if let Some(parent) = std::path::Path::new(path).parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
        }
        if !url.contains("mode=") {
            url.push_str(if url.contains('?') {
                "&mode=rwc"
            } else {
                "?mode=rwc"
            });
        }
    }
    let is_mem = url.contains(":memory:");
    let pool = AnyPoolOptions::new()
        .max_connections(if is_mem {
            1
        } else if sqlite {
            8
        } else {
            16
        })
        .after_connect(move |conn, _| {
            Box::pin(async move {
                if sqlite {
                    conn.execute("PRAGMA foreign_keys = ON").await?;
                    conn.execute("PRAGMA journal_mode = WAL").await?;
                    conn.execute("PRAGMA busy_timeout = 5000").await?;
                    conn.execute("PRAGMA synchronous = NORMAL").await?;
                }
                Ok(())
            })
        })
        .connect(&url)
        .await?;
    Ok(pool)
}

pub async fn migrate(pool: &Db, cfg: &Config) -> anyhow_lite::Result<()> {
    if cfg.is_sqlite() {
        sqlx::migrate!("./migrations/sqlite").run(pool).await?;
    } else {
        sqlx::migrate!("./migrations/postgres").run(pool).await?;
    }
    Ok(())
}

/// A bound value for dynamically built queries.
#[derive(Debug, Clone)]
pub enum Val {
    I(i64),
    S(String),
    NullS,
}

/// Small query builder. Placeholders are numbered `$1..$n`, which both
/// PostgreSQL and SQLite understand, so one SQL string serves both databases.
#[derive(Default)]
pub struct Qb {
    pub sql: String,
    pub args: Vec<Val>,
}

impl Qb {
    pub fn new(sql: &str) -> Self {
        Self {
            sql: sql.to_string(),
            args: Vec::new(),
        }
    }
    pub fn push(&mut self, sql: &str) -> &mut Self {
        self.sql.push_str(sql);
        self
    }
    /// Appends a placeholder for `v` and returns self.
    pub fn bind(&mut self, v: Val) -> &mut Self {
        self.args.push(v);
        let n = self.args.len();
        self.sql.push_str(&format!("${n}"));
        self
    }
    pub fn bind_i(&mut self, v: i64) -> &mut Self {
        self.bind(Val::I(v))
    }
    pub fn bind_s(&mut self, v: impl Into<String>) -> &mut Self {
        self.bind(Val::S(v.into()))
    }

    pub fn query(&self) -> sqlx::query::Query<'_, sqlx::Any, sqlx::any::AnyArguments<'_>> {
        let mut q = sqlx::query(&self.sql);
        for a in &self.args {
            q = match a {
                Val::I(i) => q.bind(*i),
                Val::S(s) => q.bind(s.as_str()),
                Val::NullS => q.bind(None::<String>),
            };
        }
        q
    }

    pub fn query_as<T>(&self) -> sqlx::query::QueryAs<'_, sqlx::Any, T, sqlx::any::AnyArguments<'_>>
    where
        T: for<'r> sqlx::FromRow<'r, AnyRow>,
    {
        let mut q = sqlx::query_as::<_, T>(&self.sql);
        for a in &self.args {
            q = match a {
                Val::I(i) => q.bind(*i),
                Val::S(s) => q.bind(s.as_str()),
                Val::NullS => q.bind(None::<String>),
            };
        }
        q
    }

    pub fn query_scalar<T>(
        &self,
    ) -> sqlx::query::QueryScalar<'_, sqlx::Any, T, sqlx::any::AnyArguments<'_>>
    where
        T: sqlx::Type<sqlx::Any> + for<'r> sqlx::Decode<'r, sqlx::Any>,
        (T,): for<'r> sqlx::FromRow<'r, AnyRow>,
    {
        let mut q = sqlx::query_scalar::<_, T>(&self.sql);
        for a in &self.args {
            q = match a {
                Val::I(i) => q.bind(*i),
                Val::S(s) => q.bind(s.as_str()),
                Val::NullS => q.bind(None::<String>),
            };
        }
        q
    }
}

/// Escapes a user search term for LIKE and wraps it in wildcards.
pub fn like(term: &str) -> String {
    let t = term
        .trim()
        .to_lowercase()
        .replace(['\\', '%'], "")
        .replace('_', " ");
    format!("%{t}%")
}

/// Minimal error type for startup code, so we do not need anyhow.
pub mod anyhow_lite {
    pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
}
