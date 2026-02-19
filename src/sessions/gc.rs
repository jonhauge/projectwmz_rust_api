// Session garbage collection - periodic cleanup of expired sessions.

use sqlx::PgPool;
use tracing::{debug, warn};

/// Revoke sessions that have expired (expires_utc < now) but are still not revoked.
/// Also revokes sessions whose device has been revoked.
pub async fn cleanup_expired_sessions(db: &PgPool) {
    // 1. Revoke expired sessions
    match sqlx::query(
        "UPDATE root.sessions SET revoked_utc = now(), logout_reason = 'expired' \
         WHERE revoked_utc IS NULL AND expires_utc < now()",
    )
    .execute(db)
    .await
    {
        Ok(result) => {
            if result.rows_affected() > 0 {
                debug!(count = result.rows_affected(), "revoked expired sessions");
            }
        }
        Err(e) => warn!(error = %e, "session gc: failed to revoke expired sessions"),
    }

    // 2. Revoke sessions whose device has been revoked
    match sqlx::query(
        "UPDATE root.sessions s SET revoked_utc = now(), logout_reason = 'device_revoked' \
         FROM root.devices d \
         WHERE s.device_id = d.id AND d.revoked_utc IS NOT NULL AND s.revoked_utc IS NULL",
    )
    .execute(db)
    .await
    {
        Ok(result) => {
            if result.rows_affected() > 0 {
                debug!(count = result.rows_affected(), "revoked sessions for revoked devices");
            }
        }
        Err(e) => warn!(error = %e, "session gc: failed to revoke device sessions"),
    }
}

/// Run session GC on a periodic interval.
pub async fn run_session_gc(db: PgPool) {
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(5 * 60));
    loop {
        interval.tick().await;
        cleanup_expired_sessions(&db).await;
        debug!("session gc: cycle complete");
    }
}
