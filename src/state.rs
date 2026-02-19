use std::sync::Arc;

use dashmap::DashMap;
use sqlx::PgPool;

use crate::abuse::IpReputation;
use crate::auth::oidc::OidcClient;
use crate::config::AppConfig;
use crate::debug_dump::DebugDumper;
use crate::stream::StreamRegistry;
use crate::tasks::WmzTaskChannel;

/// Global application state shared across all handlers via Axum `State`.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub db: Option<PgPool>,
    pub task_channel: WmzTaskChannel,
    pub stream_registry: Arc<StreamRegistry>,
    pub ip_reputation: Arc<IpReputation>,
    pub debug_dumper: Arc<DebugDumper>,
    /// Discovered OIDC client (None if discovery failed at startup).
    pub oidc_client: Option<Arc<OidcClient>>,
    /// Pending OIDC login states keyed by `state` parameter.
    pub oidc_pending: Arc<DashMap<String, OidcPendingAuth>>,
}

/// Data stored temporarily during the OIDC login redirect flow.
#[derive(Clone)]
pub struct OidcPendingAuth {
    pub code_verifier: String,
    /// Where to redirect the user after successful callback.
    pub redirect_to: Option<String>,
    pub created_at: time::OffsetDateTime,
}
