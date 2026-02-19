// sqlx queries for session management (used by worker, not by ingress handlers).

use sqlx::PgPool;
use uuid::Uuid;

/// Active session row returned by find queries.
#[derive(sqlx::FromRow)]
pub struct ActiveSessionRow {
    pub id: i64,
    pub user_id: i64,
    pub device_id: i64,
    pub session_secret_hash: Vec<u8>,
}

/// Find an active (non-revoked, non-expired) session by its GUID.
pub async fn find_active_session_by_guid(
    db: &PgPool,
    session_guid: Uuid,
) -> Result<Option<ActiveSessionRow>, sqlx::Error> {
    sqlx::query_as::<_, ActiveSessionRow>(
        "SELECT id, user_id, device_id, session_secret_hash \
         FROM root.sessions \
         WHERE guid = $1 AND revoked_utc IS NULL AND expires_utc > now()",
    )
    .bind(session_guid)
    .fetch_optional(db)
    .await
}

/// Update last_seen timestamp and IP for a session.
pub async fn update_last_seen(
    db: &PgPool,
    session_id: i64,
    ip: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE root.sessions SET last_seen_utc = now(), ip_last = $2::inet WHERE id = $1",
    )
    .bind(session_id)
    .bind(ip)
    .execute(db)
    .await?;
    Ok(())
}

/// Check that the device associated with a session is not revoked.
pub async fn is_device_active(
    db: &PgPool,
    device_id: i64,
) -> Result<bool, sqlx::Error> {
    let active: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM root.devices WHERE id = $1 AND revoked_utc IS NULL)")
            .bind(device_id)
            .fetch_one(db)
            .await?;
    Ok(active)
}

/// Persist a task to the database. Returns the DB row id.
pub async fn insert_task(
    db: &PgPool,
    guid: Uuid,
    payload: &serde_json::Value,
    payload_type: &str,
    request_details: &serde_json::Value,
    status: &str,
) -> Result<i64, sqlx::Error> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO root.task (guid, payload, payload_type, request_details, status) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING id",
    )
    .bind(guid)
    .bind(payload)
    .bind(payload_type)
    .bind(request_details)
    .bind(status)
    .fetch_one(db)
    .await?;
    Ok(id)
}

/// Update a task's status and result.
pub async fn update_task_result(
    db: &PgPool,
    guid: Uuid,
    status: &str,
    result: Option<&serde_json::Value>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE root.task SET status = $2, result = $3, updated_utc = now() WHERE guid = $1",
    )
    .bind(guid)
    .bind(status)
    .bind(result)
    .execute(db)
    .await?;
    Ok(())
}
