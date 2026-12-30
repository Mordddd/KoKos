use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub bind_addr: String,
    pub upload_dir: PathBuf,
    pub static_dir: Option<PathBuf>,
    pub cookie_secure: bool,
    pub session_days: i64,
    pub seed_demo: bool,
    pub max_upload_bytes: usize,
}

impl Config {
    pub fn from_env() -> Self {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let flag = |k: &str| matches!(get(k).as_deref(), Some("1" | "true" | "yes"));
        Self {
            database_url: get("DATABASE_URL").unwrap_or_else(|| "sqlite://data/kosan.db".into()),
            bind_addr: get("BIND_ADDR").unwrap_or_else(|| "127.0.0.1:8080".into()),
            upload_dir: get("UPLOAD_DIR").unwrap_or_else(|| "data/uploads".into()).into(),
            static_dir: get("STATIC_DIR").map(PathBuf::from),
            cookie_secure: flag("COOKIE_SECURE"),
            session_days: get("SESSION_DAYS").and_then(|v| v.parse().ok()).unwrap_or(30),
            seed_demo: flag("SEED_DEMO"),
            max_upload_bytes: get("MAX_UPLOAD_MB")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(5)
                * 1024
                * 1024,
        }
    }

    pub fn is_sqlite(&self) -> bool {
        self.database_url.starts_with("sqlite:")
    }
}
