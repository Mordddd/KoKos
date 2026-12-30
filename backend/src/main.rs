use kosan_server::{app, config::Config, db, seed};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    dotenvy::dotenv().ok();

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("kosan_server=info,tower_http=info"));
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(false))
        .init();

    let cfg = Config::from_env();
    cfg.payment
        .validate()
        .map_err(|e| format!("Konfigurasi payment gateway gagal: {e}"))?;
    std::fs::create_dir_all(&cfg.upload_dir)?;

    let pool = db::connect(&cfg).await?;
    db::migrate(&pool, &cfg).await?;

    let seed_explicit_off = matches!(
        std::env::var("SEED_DEMO").ok().as_deref(),
        Some("0" | "false" | "no")
    );
    if cfg.seed_demo || !seed_explicit_off {
        let seeded = seed::seed_if_empty(&pool, &cfg.upload_dir).await?;
        if seeded {
            tracing::info!("data demo Kos Cendana berhasil dibuat");
        }
    }

    let addr = cfg.bind_addr.clone();
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!(
        addr = %addr,
        sqlite = cfg.is_sqlite(),
        payment_provider = %cfg.payment.provider,
        payment_env = %cfg.payment.environment.as_str(),
        "server Kosan berjalan"
    );

    let state = app::AppState::new(pool, cfg);
    axum::serve(listener, app::router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("menerima sinyal berhenti, menutup server");
}
