// Session business logic (used by worker).

use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::session_extractor::SessionBearer;
use crate::auth::tokens;

use super::repo;

/// Validated session info returned to the worker.
pub struct ValidatedSession {
    pub session_id: i64,
    pub user_id: i64,
}

/// Validate a session bearer against the database.
/// Returns the session id and user id if valid.
pub async fn validate_session(
    db: &PgPool,
    bearer: &SessionBearer,
    session_pepper: &[u8],
) -> Result<ValidatedSession, String> {
    let (session_guid, secret_part) = match bearer {
        SessionBearer::Cookie(guid_str) => {
            let guid = guid_str
                .parse::<Uuid>()
                .map_err(|_| "invalid session cookie")?;
            (guid, None)
        }
        SessionBearer::Header(token) => {
            let mut parts = token.splitn(2, '.');
            let guid_str = parts.next().ok_or("invalid session token")?;
            let secret = parts.next().ok_or("invalid session token format")?;
            let guid = guid_str
                .parse::<Uuid>()
                .map_err(|_| "invalid session token guid")?;
            (guid, Some(secret.to_string()))
        }
    };

    // Look up session in DB
    let row = repo::find_active_session_by_guid(db, session_guid)
        .await
        .map_err(|e| format!("session lookup failed: {e}"))?
        .ok_or("session not found or expired")?;

    // For native tokens, verify the HMAC secret
    if let Some(ref secret) = secret_part {
        let expected_hash = tokens::hash_session_token(session_pepper, secret);
        if row.session_secret_hash != expected_hash {
            return Err("invalid session secret".into());
        }
    }

    // Check device is not revoked
    let device_active = repo::is_device_active(db, row.device_id)
        .await
        .map_err(|e| format!("device check failed: {e}"))?;
    if !device_active {
        return Err("device revoked".into());
    }

    Ok(ValidatedSession {
        session_id: row.id,
        user_id: row.user_id,
    })
}
