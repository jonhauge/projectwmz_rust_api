use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use std::collections::HashMap;
use uuid::Uuid;

use crate::abuse::IngressDecision;
use crate::auth::session_extractor::SessionInfo;
use crate::error::WmzError;
use crate::state::AppState;
use crate::tasks::model::{
    RequestDetails, TaskCreateRequest, TaskCreateResponse, TaskEvent, TaskEventType, WmzTask,
};

/// Max request body size: 256 KB.
const MAX_BODY_SIZE: usize = 256 * 1024;

/// POST /api/task -- Create and enqueue a new task.
///
/// Abuse protection pipeline (no DB access):
/// 1. Check body size (413 if too large)
/// 2. Check IP reputation (403 if blocked, 429 if rate limited)
/// 3. Check session bearer exists (401 if missing)
/// 4. Parse and validate TaskCreateRequest
/// 5. Create WmzTask and enqueue to channel
/// 6. Broadcast task.queued event
/// 7. Return 202 Accepted
pub async fn create_task(
    State(state): State<AppState>,
    session: SessionInfo,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl IntoResponse, WmzError> {
    // 1. Check body size
    if body.len() > MAX_BODY_SIZE {
        return Err(WmzError::PayloadTooLarge);
    }

    // 2. Check IP reputation
    if let Some(ip) = session.remote_ip {
        match state.ip_reputation.check_and_increment(ip) {
            IngressDecision::Blocked => return Err(WmzError::Forbidden),
            IngressDecision::RateLimited => return Err(WmzError::RateLimit),
            IngressDecision::Allow => {}
        }
    }

    // 3. Check session bearer exists
    if session.bearer.is_none() {
        return Err(WmzError::Unauthorized);
    }

    // 4. Parse and validate
    let request: TaskCreateRequest = serde_json::from_slice(&body)
        .map_err(|e| WmzError::BadRequest(format!("invalid JSON: {e}")))?;

    request
        .validate()
        .map_err(|e| WmzError::BadRequest(e))?;

    // Build request details for audit/worker
    let mut header_map = HashMap::new();
    for (name, value) in headers.iter() {
        if let Ok(v) = value.to_str() {
            let key = name.as_str();
            if key != "authorization" && key != "cookie" {
                header_map.insert(key.to_string(), v.to_string());
            }
        }
    }

    let user_agent = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let now = time::OffsetDateTime::now_utc();
    let task_guid = Uuid::new_v4();

    let task = WmzTask {
        guid: task_guid,
        client_task_guid: request.client_task_guid,
        task_type: request.task_type.clone(),
        input: request.input,
        priority: request.priority.unwrap_or(5),
        ttl_seconds: request.ttl_seconds,
        idempotency_key: request.idempotency_key,
        metadata: request.metadata,
        request_details: RequestDetails {
            headers: header_map,
            query_params: HashMap::new(),
            remote_ip: session.remote_ip.map(|ip| ip.to_string()),
            user_agent,
        },
        session_bearer: session.bearer,
        remote_ip: session.remote_ip,
        created_utc: now,
    };

    // 5. Enqueue
    state
        .task_channel
        .send(task)
        .await
        .map_err(|_| WmzError::Internal("task channel closed".into()))?;

    // 6. Broadcast task.queued event
    let event = TaskEvent {
        event_id: Uuid::new_v4().to_string(),
        event_type: TaskEventType::Queued,
        task_guid,
        task_type: request.task_type,
        client_task_guid: request.client_task_guid,
        timestamp_utc: format_utc(now),
        data: None,
    };
    state.stream_registry.broadcast(event);

    tracing::debug!(
        task_guid = %task_guid,
        client_task_guid = %request.client_task_guid,
        "task enqueued"
    );

    // 7. Return 202 Accepted
    let response = TaskCreateResponse {
        task_guid,
        client_task_guid: request.client_task_guid,
        status: "queued",
        created_utc: format_utc(now),
    };

    Ok((StatusCode::ACCEPTED, Json(response)))
}

fn format_utc(dt: time::OffsetDateTime) -> String {
    dt.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "unknown".into())
}
