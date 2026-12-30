use kosan_server::{app, config::Config, db, seed};
use std::{net::SocketAddr, time::Duration};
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
    cfg.validate()
        .map_err(|e| format!("Konfigurasi server tidak aman/tidak valid: {e}"))?;
    std::fs::create_dir_all(&cfg.upload_dir)?;

    let pool = db::connect(&cfg).await?;
    db::migrate(&pool, &cfg).await?;

    // Demo data is strictly opt-in and prohibited in production (enforced by cfg.validate()).
    if cfg.seed_demo {
        let seeded = seed::seed_if_empty(&pool, &cfg.upload_dir).await?;
        if seeded {
            tracing::warn!("data demo Kos Cendana berhasil dibuat (SEED_DEMO=true — jangan gunakan di production)");
        }
    }

    let addr = cfg.bind_addr.clone();
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!(
        addr = %addr,
        sqlite = cfg.is_sqlite(),
        payment_provider = %cfg.payment.provider,
        payment_env = %cfg.payment.environment.as_str(),
        seed_demo = cfg.seed_demo,
        "server Kosan berjalan"
    );

    let state = app::AppState::new(pool.clone(), cfg);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

    // Background worker: durable webhook retry + stale processing recovery (every 30s).
    let wh_state = state.clone();
    let mut wh_rx = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        tick.tick().await;
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    let n = wh_state.payment.retry_pending_webhooks().await;
                    if n > 0 {
                        tracing::info!(retried = n, "webhook retry worker memproses event tertunda");
                    }
                }
                _ = wh_rx.changed() => break,
            }
        }
    });

    // Background worker: periodic reconciliation sweep (every 5 min) + rate-limiter cleanup.
    let rec_state = state.clone();
    let mut rec_rx = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(300));
        tick.tick().await;
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    rec_state.login_email_limiter.cleanup();
                    rec_state.login_ip_limiter.cleanup();
                    rec_state.upload_limiter.cleanup();
                    rec_state.webhook_ip_limiter.cleanup();
                    rec_state.payment_attempt_limiter.cleanup();
                    rec_state.password_change_limiter.cleanup();
                    rec_state.export_limiter.cleanup();
                    if let Ok(org_ids) = sqlx::query_scalar::<_, i64>("SELECT id FROM organizations").fetch_all(&rec_state.db).await {
                        for oid in org_ids {
                            if let Err(e) = rec_state.payment.run_reconciliation_sweep(oid).await {
                                tracing::warn!(org_id = oid, error = %e, "reconciliation sweep gagal");
                            }
                        }
                    }
                }
                _ = rec_rx.changed() => break,
            }
        }
    });

    axum::serve(
        listener,
        app::router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        let _ = shutdown_tx.send(true);
    })
    .await?;

    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("menerima sinyal berhenti, menutup server");
}
