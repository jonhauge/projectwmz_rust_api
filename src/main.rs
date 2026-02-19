#![allow(dead_code)]

mod abuse;
mod app;
mod audit;
mod auth;
mod config;
mod db;
mod debug_dump;
mod error;
mod sessions;
mod state;
mod stream;
mod tasks;

use std::sync::Arc;

use dashmap::DashMap;
use secrecy::ExposeSecret;
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::abuse::IpReputation;
use crate::auth::oidc::OidcClient;
use crate::config::AppConfig;
use crate::debug_dump::DebugDumper;
use crate::state::AppState;
use crate::stream::StreamRegistry;
use crate::tasks::WmzTaskChannel;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 0. Load .env file (if present)
    dotenvy::dotenv().ok();

    // 1. Init tracing
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| {
            EnvFilter::new("projectwmz_rust_api=debug,tower_http=debug,info")
        }))
        .init();

    info!("Project WMZ Rust API starting up");

    // 2. Load config
    let config = AppConfig::from_env();

    // 3. Set up debug dumper and install panic hook
    let debug_dumper = Arc::new(DebugDumper::new(config.debug_dir.clone()));
    debug_dumper.clone().install_panic_hook();
    info!(debug_dir = %config.debug_dir.display(), "debug error dumping enabled");

    // 4. Connect to database (optional - API runs without DB)
    let db = db::connect_db(&config).await;

    // 4.5. Discover OIDC endpoints (graceful fallback if FoxIDs unreachable)
    let oidc_client = match OidcClient::discover(
        &config.foxids_authority,
        &config.foxids_client_id,
        config.foxids_client_secret.expose_secret(),
    )
    .await
    {
        Ok(client) => {
            info!(issuer = %client.discovery.issuer, "OIDC discovery succeeded");
            Some(Arc::new(client))
        }
        Err(e) => {
            tracing::warn!(error = %e, "OIDC discovery failed — auth endpoints will return 500");
            None
        }
    };

    // 5. Create task channel
    let (task_channel, task_rx) = WmzTaskChannel::new();

    // 6. Create shared state
    let stream_registry = Arc::new(StreamRegistry::new());
    let ip_reputation = Arc::new(IpReputation::new());

    let state = AppState {
        config: Arc::new(config.clone()),
        db: db.clone(),
        task_channel,
        stream_registry: stream_registry.clone(),
        ip_reputation: ip_reputation.clone(),
        debug_dumper: debug_dumper.clone(),
        oidc_client,
        oidc_pending: Arc::new(DashMap::new()),
    };

    // 7. Spawn background worker
    tokio::spawn(tasks::worker::run_worker(
        task_rx,
        db.clone(),
        state.config.clone(),
        stream_registry,
        ip_reputation.clone(),
        debug_dumper,
    ));

    // 7.5. Spawn session GC (every 5 minutes)
    if let Some(ref pool) = db {
        tokio::spawn(sessions::gc::run_session_gc(pool.clone()));
    }

    // 8. Spawn IP reputation eviction task (every 10 minutes)
    {
        let ip_rep = ip_reputation;
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(10 * 60));
            loop {
                interval.tick().await;
                ip_rep.evict_stale();
                tracing::debug!("ip reputation: stale entries evicted");
            }
        });
    }

    // 8.5. Spawn OIDC pending state cleanup (every 5 minutes, remove entries > 10 min old)
    {
        let pending = state.oidc_pending.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(5 * 60));
            loop {
                interval.tick().await;
                let now = time::OffsetDateTime::now_utc();
                pending.retain(|_key, val| {
                    (now - val.created_at).whole_seconds() < 600
                });
                tracing::debug!("oidc pending: stale entries cleaned");
            }
        });
    }

    // 9. Build router
    let app = app::build_router(state);

    // 10. Start server
    let listener = tokio::net::TcpListener::bind(config.listen_addr).await?;
    info!(addr = %config.listen_addr, "listening");

    axum::serve(listener, app).await?;

    Ok(())
}
