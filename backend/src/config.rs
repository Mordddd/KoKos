use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaymentEnv {
    Sandbox,
    Production,
}

impl PaymentEnv {
    pub fn as_str(&self) -> &'static str {
        match self {
            PaymentEnv::Sandbox => "sandbox",
            PaymentEnv::Production => "production",
        }
    }
    pub fn is_production(&self) -> bool {
        *self == PaymentEnv::Production
    }
}

#[derive(Clone, Debug)]
pub struct PaymentConfig {
    pub provider: String,
    pub environment: PaymentEnv,
    pub server_key: Option<String>,
    pub client_key: Option<String>,
    pub merchant_id: Option<String>,
    pub webhook_secret: Option<String>,
    pub callback_url: Option<String>,
    pub default_expiry_minutes: i64,
    pub enable_qris: bool,
    pub enable_bank_transfer: bool,
    pub enable_manual_transfer: bool,
    pub qris_acquirer: String,
}

impl Default for PaymentConfig {
    fn default() -> Self {
        Self {
            provider: "sandbox_sim".into(),
            environment: PaymentEnv::Sandbox,
            server_key: None,
            client_key: None,
            merchant_id: None,
            webhook_secret: Some("kokos-sandbox-webhook-dev-secret".into()),
            callback_url: None,
            default_expiry_minutes: 30,
            enable_qris: true,
            enable_bank_transfer: true,
            enable_manual_transfer: true,
            qris_acquirer: "gopay".into(),
        }
    }
}

impl PaymentConfig {
    pub fn from_env() -> Self {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let flag_default = |k: &str, def: bool| match get(k).as_deref() {
            Some("1" | "true" | "yes") => true,
            Some("0" | "false" | "no") => false,
            _ => def,
        };
        let env = match get("PAYMENT_ENVIRONMENT").as_deref().map(|s| s.to_lowercase()).as_deref() {
            Some("production" | "prod") => PaymentEnv::Production,
            _ => PaymentEnv::Sandbox,
        };
        let provider = get("PAYMENT_PROVIDER")
            .unwrap_or_else(|| {
                if env.is_production() {
                    "midtrans".into()
                } else {
                    "sandbox_sim".into()
                }
            })
            .to_lowercase();
        let webhook_secret = get("PAYMENT_WEBHOOK_SECRET").or_else(|| {
            if provider == "sandbox_sim" && !env.is_production() {
                Some("kokos-sandbox-webhook-dev-secret".into())
            } else {
                None
            }
        });
        Self {
            provider,
            environment: env,
            server_key: get("PAYMENT_SERVER_KEY").or_else(|| get("PAYMENT_SECRET_KEY")),
            client_key: get("PAYMENT_CLIENT_KEY").or_else(|| get("PAYMENT_API_KEY")),
            merchant_id: get("PAYMENT_MERCHANT_ID"),
            webhook_secret,
            callback_url: get("PAYMENT_CALLBACK_URL"),
            default_expiry_minutes: get("PAYMENT_DEFAULT_EXPIRY_MINUTES")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(30)
                .clamp(5, 1440),
            enable_qris: flag_default("PAYMENT_ENABLE_QRIS", true),
            enable_bank_transfer: flag_default("PAYMENT_ENABLE_BANK_TRANSFER", true),
            enable_manual_transfer: flag_default("PAYMENT_ENABLE_MANUAL_TRANSFER", true),
            qris_acquirer: get("PAYMENT_QRIS_ACQUIRER").unwrap_or_else(|| "gopay".into()),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self.provider.as_str() {
            "sandbox_sim" => {
                if self.environment.is_production() {
                    return Err(
                        "PAYMENT_PROVIDER=sandbox_sim tidak boleh dipakai di mode production"
                            .into(),
                    );
                }
                if self.webhook_secret.as_deref().unwrap_or("").is_empty() {
                    return Err("PAYMENT_WEBHOOK_SECRET wajib diisi untuk sandbox_sim".into());
                }
            }
            "midtrans" => {
                if self.server_key.as_deref().unwrap_or("").trim().is_empty() {
                    return Err(
                        "PAYMENT_SERVER_KEY / PAYMENT_SECRET_KEY wajib diisi untuk provider midtrans"
                            .into(),
                    );
                }
            }
            other => {
                return Err(format!(
                    "PAYMENT_PROVIDER '{other}' tidak dikenal (pilih 'midtrans' atau 'sandbox_sim')"
                ));
            }
        }
        Ok(())
    }

    pub fn is_sandbox_sim(&self) -> bool {
        !self.environment.is_production() && self.provider == "sandbox_sim"
    }

    pub fn is_configured(&self) -> bool {
        match self.provider.as_str() {
            "midtrans" => self.server_key.as_deref().is_some_and(|s| !s.trim().is_empty()),
            "sandbox_sim" => !self.environment.is_production(),
            _ => false,
        }
    }
}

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
    pub payment: PaymentConfig,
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
            payment: PaymentConfig::from_env(),
        }
    }

    pub fn is_sqlite(&self) -> bool {
        self.database_url.starts_with("sqlite:")
    }
}
