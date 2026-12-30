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
    /// Server Key: strictly for Midtrans API Basic Auth (charge, status, expire, refund).
    pub server_key: Option<String>,
    /// Client Key: frontend-only identifier (never used for backend authentication/signatures).
    pub client_key: Option<String>,
    /// Dedicated Signature Secret Key for Midtrans webhook SHA-512 verification
    /// (separate from Server Key per current Midtrans dashboard access key specification).
    pub signature_secret_key: Option<String>,
    pub merchant_id: Option<String>,
    /// HMAC-SHA256 webhook secret for `sandbox_sim` mode only.
    pub webhook_secret: Option<String>,
    pub callback_url: Option<String>,
    pub default_expiry_minutes: i64,
    pub enable_qris: bool,
    pub enable_bank_transfer: bool,
    pub enable_manual_transfer: bool,
    pub qris_acquirer: String,
    /// Explicit deployment mode: one shared merchant configuration supports one organization.
    pub single_merchant_mode: bool,
}

impl Default for PaymentConfig {
    fn default() -> Self {
        Self {
            provider: "sandbox_sim".into(),
            environment: PaymentEnv::Sandbox,
            server_key: None,
            client_key: None,
            signature_secret_key: None,
            merchant_id: None,
            webhook_secret: Some("kokos-sandbox-webhook-dev-secret".into()),
            callback_url: None,
            default_expiry_minutes: 30,
            enable_qris: true,
            enable_bank_transfer: true,
            enable_manual_transfer: true,
            qris_acquirer: "gopay".into(),
            single_merchant_mode: true,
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
        let env = match get("PAYMENT_ENVIRONMENT")
            .or_else(|| get("APP_ENV"))
            .as_deref()
            .map(|s| s.to_lowercase())
            .as_deref()
        {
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
            signature_secret_key: get("PAYMENT_SIGNATURE_SECRET_KEY"),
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
            single_merchant_mode: flag_default("PAYMENT_SINGLE_MERCHANT_MODE", true),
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
                        "PAYMENT_SERVER_KEY wajib diisi untuk provider midtrans".into(),
                    );
                }
                if self
                    .signature_secret_key
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .is_empty()
                {
                    return Err(
                        "PAYMENT_SIGNATURE_SECRET_KEY wajib diisi terpisah dari PAYMENT_SERVER_KEY untuk verifikasi webhook Midtrans"
                            .into(),
                    );
                }
                if self.environment.is_production()
                    && self.merchant_id.as_deref().unwrap_or("").trim().is_empty()
                {
                    return Err(
                        "PAYMENT_MERCHANT_ID wajib diisi untuk Midtrans di mode production".into(),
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
            "midtrans" => {
                self.server_key.as_deref().is_some_and(|s| !s.trim().is_empty())
                    && self
                        .signature_secret_key
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
            }
            "sandbox_sim" => !self.environment.is_production(),
            _ => false,
        }
    }

    pub fn signature_key_configured(&self) -> bool {
        match self.provider.as_str() {
            "midtrans" => self
                .signature_secret_key
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()),
            "sandbox_sim" => self
                .webhook_secret
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()),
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
    pub allow_insecure_cookies: bool,
    pub trust_proxy: bool,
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
            upload_dir: get("UPLOAD_DIR")
                .unwrap_or_else(|| "data/uploads".into())
                .into(),
            static_dir: get("STATIC_DIR").map(PathBuf::from),
            cookie_secure: flag("COOKIE_SECURE"),
            allow_insecure_cookies: flag("ALLOW_INSECURE_COOKIES"),
            trust_proxy: flag("TRUST_PROXY"),
            session_days: get("SESSION_DAYS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(30)
                .clamp(1, 90),
            seed_demo: flag("SEED_DEMO"),
            max_upload_bytes: get("MAX_UPLOAD_MB")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(5)
                .clamp(1, 20)
                * 1024
                * 1024,
            payment: PaymentConfig::from_env(),
        }
    }

    pub fn is_sqlite(&self) -> bool {
        self.database_url.starts_with("sqlite:")
    }

    pub fn is_production(&self) -> bool {
        self.payment.environment.is_production()
    }

    pub fn validate(&self) -> Result<(), String> {
        self.payment.validate()?;
        if self.is_production() && self.seed_demo {
            return Err(
                "SEED_DEMO=true dilarang di mode production. Gunakan database bersih tanpa data demo."
                    .into(),
            );
        }
        if self.is_production() && !self.cookie_secure && !self.allow_insecure_cookies {
            return Err(
                "COOKIE_SECURE=true wajib di mode production (HTTPS). Set ALLOW_INSECURE_COOKIES=true hanya untuk pengujian lokal terisolasi."
                    .into(),
            );
        }
        Ok(())
    }
}
