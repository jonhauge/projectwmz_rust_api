use axum::extract::{Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tracing::{info, warn};
use uuid::Uuid;

use crate::auth::device;
use crate::auth::oidc::OidcClient;
use crate::auth::session_extractor::{SessionBearer, SessionInfo};
use crate::auth::tokens;
use crate::error::WmzError;
use crate::state::{AppState, OidcPendingAuth};

// ─── Constants ───────────────────────────────────────────────────────────────

const SESSION_EXPIRY_DAYS: i64 = 30;
const OIDC_STATE_MAX_AGE_SECS: i64 = 300; // 5 minutes

// ─── Query / Request / Response structs ──────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct LoginParams {
    /// Where to redirect after successful callback (defaults to "/").
    pub redirect_to: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CallbackParams {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct NativeSessionRequest {
    pub code: String,
    pub code_verifier: String,
    /// The redirect_uri the native app used in the authorize request.
    pub redirect_uri: String,
    pub device_type: Option<String>,
    pub device_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NativeSessionResponse {
    pub session_token: String,
    pub session_guid: Uuid,
    pub user_guid: Uuid,
    pub expires_utc: String,
}

#[derive(Debug, Serialize)]
pub struct MeResponse {
    pub user_guid: Uuid,
    pub display_name: Option<String>,
    pub primary_email: Option<String>,
    pub status: String,
    pub session: MeSessionInfo,
}

#[derive(Debug, Serialize)]
pub struct MeSessionInfo {
    pub session_guid: Uuid,
    pub created_utc: String,
    pub expires_utc: String,
}

// ─── DB row helpers (runtime query_as, no compile-time check) ────────────────

#[derive(sqlx::FromRow)]
struct UserRow {
    id: i64,
    guid: Uuid,
}

#[derive(sqlx::FromRow)]
struct ExistingIdentityRow {
    user_id: i64,
    user_guid: Uuid,
}

#[derive(sqlx::FromRow)]
struct DeviceRow {
    id: i64,
    #[allow(dead_code)]
    guid: Uuid,
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    #[allow(dead_code)]
    id: i64,
    guid: Uuid,
}

#[derive(sqlx::FromRow)]
struct MeRow {
    user_guid: Uuid,
    display_name: Option<String>,
    primary_email: Option<String>,
    status: String,
    session_guid: Uuid,
    session_created: time::OffsetDateTime,
    session_expires: time::OffsetDateTime,
    session_secret_hash: Vec<u8>,
}

// ═════════════════════════════════════════════════════════════════════════════
// Handlers
// ═════════════════════════════════════════════════════════════════════════════

/// GET /api/auth/login — Redirect to FoxIDs authorization endpoint.
///
/// Generates state + PKCE, stores in oidc_pending, returns 303 redirect.
pub async fn login(
    State(state): State<AppState>,
    Query(params): Query<LoginParams>,
) -> Result<Redirect, WmzError> {
    let oidc = state
        .oidc_client
        .as_ref()
        .ok_or_else(|| WmzError::Internal("OIDC client not available".into()))?;

    // Generate state + PKCE
    let oauth_state = Uuid::new_v4().to_string();
    let (code_verifier, code_challenge) = tokens::generate_pkce();

    // Store for callback validation
    state.oidc_pending.insert(
        oauth_state.clone(),
        OidcPendingAuth {
            code_verifier,
            redirect_to: params.redirect_to,
            created_at: time::OffsetDateTime::now_utc(),
        },
    );

    let authorize_url = oidc.build_authorize_url(
        &oauth_state,
        &code_challenge,
        &state.config.foxids_redirect_uri,
        &state.config.foxids_scopes,
    );

    info!("redirecting user to FoxIDs for login");
    Ok(Redirect::to(&authorize_url))
}

/// GET /api/auth/callback — OIDC redirect callback from FoxIDs.
///
/// Validates state, exchanges code for tokens, upserts user/device/session,
/// sets `sid` cookie, and redirects the user.
pub async fn callback(
    State(state): State<AppState>,
    Query(params): Query<CallbackParams>,
) -> Result<Response, WmzError> {
    // ── Check for OIDC error ────────────────────────────────────────────
    if let Some(ref err) = params.error {
        let desc = params.error_description.as_deref().unwrap_or("unknown");
        warn!(error = %err, description = %desc, "OIDC callback received error");
        return Err(WmzError::Oidc(format!("{err}: {desc}")));
    }

    let code = params
        .code
        .as_deref()
        .ok_or_else(|| WmzError::BadRequest("missing code parameter".into()))?;
    let oauth_state = params
        .state
        .as_deref()
        .ok_or_else(|| WmzError::BadRequest("missing state parameter".into()))?;

    // ── Validate pending state ──────────────────────────────────────────
    let (_, pending) = state
        .oidc_pending
        .remove(oauth_state)
        .ok_or_else(|| WmzError::BadRequest("invalid or expired login state".into()))?;

    let elapsed = time::OffsetDateTime::now_utc() - pending.created_at;
    if elapsed.whole_seconds() > OIDC_STATE_MAX_AGE_SECS {
        return Err(WmzError::BadRequest("login state expired".into()));
    }

    // ── Exchange code for tokens ────────────────────────────────────────
    let oidc = state
        .oidc_client
        .as_ref()
        .ok_or_else(|| WmzError::Internal("OIDC client not available".into()))?;

    let token_resp = oidc
        .exchange_code(code, &pending.code_verifier, &state.config.foxids_redirect_uri)
        .await
        .map_err(WmzError::Oidc)?;

    let id_token = token_resp
        .id_token
        .as_deref()
        .ok_or_else(|| WmzError::Oidc("no id_token in token response".into()))?;

    let claims =
        OidcClient::decode_id_token_claims(id_token).map_err(WmzError::Oidc)?;

    // ── Create session (requires DB) ────────────────────────────────────
    let db = state
        .db
        .as_ref()
        .ok_or_else(|| WmzError::Internal("database not available".into()))?;

    let session_pepper = state.config.session_pepper.expose_secret().as_bytes();
    let device_pepper = state.config.device_pepper.expose_secret().as_bytes();

    let (user_guid, session_guid) =
        create_web_session(db, &claims, session_pepper, device_pepper, &token_resp)
            .await?;

    info!(%user_guid, %session_guid, "web session created via OIDC callback");

    // ── Set cookie + redirect ───────────────────────────────────────────
    // sid=<session_guid>; HttpOnly; [Secure;] SameSite=Strict; Path=/api
    let max_age = SESSION_EXPIRY_DAYS * 86400;
    let secure = if state.config.cookie_secure() { " Secure;" } else { "" };
    let cookie_header = format!(
        "{}={};{} HttpOnly; SameSite=Strict; Path=/api; Max-Age={}",
        state.config.session_cookie_name, session_guid, secure, max_age,
    );

    let redirect_to = pending.redirect_to.as_deref().unwrap_or("/api/auth/me");
    let mut response = Redirect::to(redirect_to).into_response();
    response
        .headers_mut()
        .insert(SET_COOKIE, cookie_header.parse().unwrap());

    Ok(response)
}

/// POST /api/auth/native/session — JSON session for native apps (Flutter etc.).
///
/// The native app performs the OIDC browser redirect itself, captures the
/// authorization code, and POSTs it here together with its PKCE verifier.
/// Returns a session token for `Authorization: Session <token>`.
pub async fn native_session(
    State(state): State<AppState>,
    Json(req): Json<NativeSessionRequest>,
) -> Result<Json<NativeSessionResponse>, WmzError> {
    let oidc = state
        .oidc_client
        .as_ref()
        .ok_or_else(|| WmzError::Internal("OIDC client not available".into()))?;

    // Exchange code (using the native app's redirect_uri)
    let token_resp = oidc
        .exchange_code(&req.code, &req.code_verifier, &req.redirect_uri)
        .await
        .map_err(WmzError::Oidc)?;

    let id_token = token_resp
        .id_token
        .as_deref()
        .ok_or_else(|| WmzError::Oidc("no id_token in token response".into()))?;

    let claims =
        OidcClient::decode_id_token_claims(id_token).map_err(WmzError::Oidc)?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| WmzError::Internal("database not available".into()))?;

    let session_pepper = state.config.session_pepper.expose_secret().as_bytes();
    let device_pepper = state.config.device_pepper.expose_secret().as_bytes();
    let device_type = req.device_type.as_deref().unwrap_or("native");

    let (user_guid, session_guid, session_token, expires_utc) = create_native_session(
        db,
        &claims,
        session_pepper,
        device_pepper,
        device_type,
        req.device_name.as_deref(),
        &token_resp,
    )
    .await?;

    info!(%user_guid, %session_guid, "native session created");

    let expires_str = expires_utc
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "unknown".into());

    Ok(Json(NativeSessionResponse {
        session_token,
        session_guid,
        user_guid,
        expires_utc: expires_str,
    }))
}

/// POST /api/auth/logout — Revoke current session.
pub async fn logout(
    State(state): State<AppState>,
    session: SessionInfo,
) -> Result<Response, WmzError> {
    let bearer = session.bearer.ok_or(WmzError::Unauthorized)?;
    let db = state
        .db
        .as_ref()
        .ok_or_else(|| WmzError::Internal("database not available".into()))?;

    let session_guid = resolve_session_guid(&bearer)?;

    // For native sessions, verify the token secret before revoking
    if let SessionBearer::Header(ref token) = bearer {
        verify_native_token(db, session_guid, token, &state).await?;
    }

    // Revoke session
    sqlx::query(
        "UPDATE root.sessions SET revoked_utc = now(), logout_reason = 'user_logout' \
         WHERE guid = $1 AND revoked_utc IS NULL",
    )
    .bind(session_guid)
    .execute(db)
    .await
    .map_err(WmzError::Database)?;

    info!(%session_guid, "session revoked via logout");

    // For web sessions, clear the cookie by setting Max-Age=0
    if matches!(bearer, SessionBearer::Cookie(_)) {
        let secure = if state.config.cookie_secure() { " Secure;" } else { "" };
        let cookie_header = format!(
            "{}=;{} HttpOnly; SameSite=Strict; Path=/api; Max-Age=0",
            state.config.session_cookie_name, secure,
        );
        let mut response = StatusCode::OK.into_response();
        response
            .headers_mut()
            .insert(SET_COOKIE, cookie_header.parse().unwrap());
        return Ok(response);
    }

    Ok(StatusCode::OK.into_response())
}

/// GET /api/auth/me — Current user info.
///
/// Exception to "no DB on ingress" rule (decisions.md #6).
pub async fn me(
    State(state): State<AppState>,
    session: SessionInfo,
) -> Result<Json<MeResponse>, WmzError> {
    let bearer = session.bearer.ok_or(WmzError::Unauthorized)?;
    let db = state
        .db
        .as_ref()
        .ok_or_else(|| WmzError::Internal("database not available".into()))?;

    let session_guid = resolve_session_guid(&bearer)?;

    let row: MeRow = sqlx::query_as(
        "SELECT u.guid as user_guid, u.display_name, u.primary_email, u.status, \
         s.guid as session_guid, s.created_utc as session_created, \
         s.expires_utc as session_expires, s.session_secret_hash \
         FROM root.sessions s \
         JOIN root.users u ON u.id = s.user_id \
         WHERE s.guid = $1 AND s.revoked_utc IS NULL AND s.expires_utc > now()",
    )
    .bind(session_guid)
    .fetch_optional(db)
    .await
    .map_err(WmzError::Database)?
    .ok_or(WmzError::Unauthorized)?;

    // For native sessions, verify the token secret
    if let SessionBearer::Header(ref token) = bearer {
        let secret_part = token.split('.').nth(1).ok_or(WmzError::Unauthorized)?;
        let pepper = state.config.session_pepper.expose_secret().as_bytes();
        let expected_hash = tokens::hash_session_token(pepper, secret_part);
        if row.session_secret_hash != expected_hash {
            return Err(WmzError::Unauthorized);
        }
    }

    let fmt = &time::format_description::well_known::Rfc3339;

    Ok(Json(MeResponse {
        user_guid: row.user_guid,
        display_name: row.display_name,
        primary_email: row.primary_email,
        status: row.status,
        session: MeSessionInfo {
            session_guid: row.session_guid,
            created_utc: row.session_created.format(fmt).unwrap_or_default(),
            expires_utc: row.session_expires.format(fmt).unwrap_or_default(),
        },
    }))
}

// ═════════════════════════════════════════════════════════════════════════════
// Internal helpers
// ═════════════════════════════════════════════════════════════════════════════

/// Extract session GUID from bearer.
/// - Cookie: the value IS the session GUID.
/// - Header (native): format `{session_guid}.{secret}`, extract the GUID part.
fn resolve_session_guid(bearer: &SessionBearer) -> Result<Uuid, WmzError> {
    match bearer {
        SessionBearer::Cookie(guid_str) => {
            guid_str.parse::<Uuid>().map_err(|_| WmzError::Unauthorized)
        }
        SessionBearer::Header(token) => {
            let guid_str = token.split('.').next().ok_or(WmzError::Unauthorized)?;
            guid_str.parse::<Uuid>().map_err(|_| WmzError::Unauthorized)
        }
    }
}

/// Verify the secret part of a native session token against the stored hash.
async fn verify_native_token(
    db: &PgPool,
    session_guid: Uuid,
    token: &str,
    state: &AppState,
) -> Result<(), WmzError> {
    let secret_part = token.split('.').nth(1).ok_or(WmzError::Unauthorized)?;
    let pepper = state.config.session_pepper.expose_secret().as_bytes();
    let expected = tokens::hash_session_token(pepper, secret_part);

    let stored: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT session_secret_hash FROM root.sessions \
         WHERE guid = $1 AND revoked_utc IS NULL",
    )
    .bind(session_guid)
    .fetch_optional(db)
    .await
    .map_err(WmzError::Database)?;

    match stored {
        Some(h) if h == expected => Ok(()),
        _ => Err(WmzError::Unauthorized),
    }
}

/// Upsert user + external identity. Returns (user_id, user_guid).
async fn upsert_user(
    db: &PgPool,
    claims: &crate::auth::oidc::IdTokenClaims,
) -> Result<(i64, Uuid), WmzError> {
    // Try to find existing user by OIDC identity (issuer + subject)
    let existing: Option<ExistingIdentityRow> = sqlx::query_as(
        "SELECT ei.user_id, u.guid as user_guid \
         FROM root.external_identities ei \
         JOIN root.users u ON u.id = ei.user_id \
         WHERE ei.issuer = $1 AND ei.subject = $2",
    )
    .bind(&claims.iss)
    .bind(&claims.sub)
    .fetch_optional(db)
    .await
    .map_err(WmzError::Database)?;

    if let Some(row) = existing {
        // Update last_login
        sqlx::query(
            "UPDATE root.users SET last_login_utc = now(), updated_utc = now() WHERE id = $1",
        )
        .bind(row.user_id)
        .execute(db)
        .await
        .map_err(WmzError::Database)?;

        return Ok((row.user_id, row.user_guid));
    }

    // New user
    let user: UserRow = sqlx::query_as(
        "INSERT INTO root.users (status, primary_email, display_name, last_login_utc) \
         VALUES ('active', $1, $2, now()) \
         RETURNING id, guid",
    )
    .bind(&claims.email)
    .bind(&claims.name)
    .fetch_one(db)
    .await
    .map_err(WmzError::Database)?;

    // Create external identity link
    sqlx::query(
        "INSERT INTO root.external_identities \
         (user_id, issuer, subject, provider, email, email_verified) \
         VALUES ($1, $2, $3, 'foxids', $4, $5)",
    )
    .bind(user.id)
    .bind(&claims.iss)
    .bind(&claims.sub)
    .bind(&claims.email)
    .bind(claims.email_verified.unwrap_or(false))
    .execute(db)
    .await
    .map_err(WmzError::Database)?;

    Ok((user.id, user.guid))
}

/// Create a web session (cookie-based). Returns (user_guid, session_guid).
async fn create_web_session(
    db: &PgPool,
    claims: &crate::auth::oidc::IdTokenClaims,
    session_pepper: &[u8],
    device_pepper: &[u8],
    token_resp: &crate::auth::oidc::TokenResponse,
) -> Result<(Uuid, Uuid), WmzError> {
    let (user_id, user_guid) = upsert_user(db, claims).await?;

    // Create device (web, server-side key — plaintext discarded)
    let (_device_key, device_key_hash) = device::generate_device_key(device_pepper);

    let device: DeviceRow = sqlx::query_as(
        "INSERT INTO root.devices (user_id, device_key_hash, device_type) \
         VALUES ($1, $2, 'web') \
         RETURNING id, guid",
    )
    .bind(user_id)
    .bind(&device_key_hash)
    .fetch_one(db)
    .await
    .map_err(WmzError::Database)?;

    // Create session (token generated for hash but plaintext discarded for web)
    let (_session_token, session_secret_hash) =
        tokens::generate_session_token(session_pepper);
    let expires_utc =
        time::OffsetDateTime::now_utc() + time::Duration::days(SESSION_EXPIRY_DAYS);

    let auth_context = serde_json::json!({
        "access_token": token_resp.access_token,
        "refresh_token": token_resp.refresh_token,
    });

    let session: SessionRow = sqlx::query_as(
        "INSERT INTO root.sessions \
         (user_id, device_id, session_secret_hash, expires_utc, auth_context) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING id, guid",
    )
    .bind(user_id)
    .bind(device.id)
    .bind(&session_secret_hash)
    .bind(expires_utc)
    .bind(&auth_context)
    .fetch_one(db)
    .await
    .map_err(WmzError::Database)?;

    Ok((user_guid, session.guid))
}

/// Create a native session (token-based).
/// Returns (user_guid, session_guid, session_token, expires_utc).
///
/// The session_token format is `{session_guid}.{secret}` — the GUID enables
/// O(1) lookup and the secret authenticates the holder.
async fn create_native_session(
    db: &PgPool,
    claims: &crate::auth::oidc::IdTokenClaims,
    session_pepper: &[u8],
    device_pepper: &[u8],
    device_type: &str,
    device_name: Option<&str>,
    token_resp: &crate::auth::oidc::TokenResponse,
) -> Result<(Uuid, Uuid, String, time::OffsetDateTime), WmzError> {
    let (user_id, user_guid) = upsert_user(db, claims).await?;

    // Create device
    let (_device_key, device_key_hash) = device::generate_device_key(device_pepper);

    let device: DeviceRow = sqlx::query_as(
        "INSERT INTO root.devices \
         (user_id, device_key_hash, device_type, display_name) \
         VALUES ($1, $2, $3, $4) \
         RETURNING id, guid",
    )
    .bind(user_id)
    .bind(&device_key_hash)
    .bind(device_type)
    .bind(device_name)
    .fetch_one(db)
    .await
    .map_err(WmzError::Database)?;

    // Generate session secret (hash stored, plaintext given to client)
    let (secret, session_secret_hash) = tokens::generate_session_token(session_pepper);
    let expires_utc =
        time::OffsetDateTime::now_utc() + time::Duration::days(SESSION_EXPIRY_DAYS);

    let auth_context = serde_json::json!({
        "access_token": token_resp.access_token,
        "refresh_token": token_resp.refresh_token,
    });

    let session: SessionRow = sqlx::query_as(
        "INSERT INTO root.sessions \
         (user_id, device_id, session_secret_hash, expires_utc, auth_context) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING id, guid",
    )
    .bind(user_id)
    .bind(device.id)
    .bind(&session_secret_hash)
    .bind(expires_utc)
    .bind(&auth_context)
    .fetch_one(db)
    .await
    .map_err(WmzError::Database)?;

    // Native token format: "{session_guid}.{secret}"
    let session_token = format!("{}.{}", session.guid, secret);

    Ok((user_guid, session.guid, session_token, expires_utc))
}
