use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::IpAddr;
use uuid::Uuid;

use crate::auth::session_extractor::SessionBearer;

// ── TaskCreateRequest (from client JSON) ────────────────────────────

/// Incoming request body for POST /api/task.
/// Validated against the task_api_v1 JSON Schema.
#[derive(Debug, Clone, Deserialize)]
pub struct TaskCreateRequest {
    /// Namespaced type: domain.handler.action[@vN], e.g. "llm.chat.generate@v1"
    pub task_type: String,

    /// Task-specific input payload.
    pub input: serde_json::Value,

    /// Mandatory client-side correlation ID. Echoed on all SSE events.
    pub client_task_guid: Uuid,

    /// Optional TTL in seconds (max 30 days = 2592000).
    pub ttl_seconds: Option<u32>,

    /// Priority 0-10, default 5.
    pub priority: Option<u8>,

    /// Optional idempotency key to prevent duplicate task creation.
    pub idempotency_key: Option<String>,

    /// Optional caller-defined metadata (trace_id, tenant_id, etc.).
    pub metadata: Option<serde_json::Value>,
}

/// task_type pattern: lowercase, dots, at least 3 segments, optional @vN
const TASK_TYPE_PATTERN: &str = r"^[a-z][a-z0-9_-]*(\.[a-z][a-z0-9_-]*){2,}(@v[0-9]+)?$";

impl TaskCreateRequest {
    /// Validate the request beyond what serde gives us.
    pub fn validate(&self) -> Result<(), String> {
        // task_type length
        if self.task_type.len() < 3 || self.task_type.len() > 120 {
            return Err("task_type must be 3-120 characters".into());
        }

        // task_type pattern (simple check without regex crate)
        if !is_valid_task_type(&self.task_type) {
            return Err(format!(
                "task_type must match pattern {TASK_TYPE_PATTERN}: got '{}'",
                self.task_type
            ));
        }

        // ttl_seconds range
        if let Some(ttl) = self.ttl_seconds {
            if ttl == 0 || ttl > 2_592_000 {
                return Err("ttl_seconds must be 1-2592000".into());
            }
        }

        // priority range
        if let Some(p) = self.priority {
            if p > 10 {
                return Err("priority must be 0-10".into());
            }
        }

        // idempotency_key length
        if let Some(ref key) = self.idempotency_key {
            if key.is_empty() || key.len() > 200 {
                return Err("idempotency_key must be 1-200 characters".into());
            }
        }

        Ok(())
    }
}

/// Validate task_type without pulling in the regex crate.
/// Pattern: lowercase start, segments separated by dots (min 3 segments), optional @vN suffix.
fn is_valid_task_type(s: &str) -> bool {
    // Strip optional @vN suffix
    let base = if let Some(idx) = s.rfind('@') {
        let version_part = &s[idx + 1..];
        if !version_part.starts_with('v')
            || version_part.len() < 2
            || !version_part[1..].chars().all(|c| c.is_ascii_digit())
        {
            return false;
        }
        &s[..idx]
    } else {
        s
    };

    // Must have at least 3 dot-separated segments
    let segments: Vec<&str> = base.split('.').collect();
    if segments.len() < 3 {
        return false;
    }

    // Each segment: starts with lowercase letter, rest is lowercase alphanumeric or _ or -
    for seg in &segments {
        if seg.is_empty() {
            return false;
        }
        let mut chars = seg.chars();
        let first = chars.next().unwrap();
        if !first.is_ascii_lowercase() {
            return false;
        }
        if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
            return false;
        }
    }

    true
}

// ── WmzTask (internal, enriched) ────────────────────────────────────

/// A task as it flows through the system (enriched with server-side data).
#[derive(Debug, Clone)]
pub struct WmzTask {
    /// Server-assigned unique ID for this task.
    pub guid: Uuid,

    /// Client-assigned correlation ID (echoed on all events).
    pub client_task_guid: Uuid,

    /// Namespaced task type for routing.
    pub task_type: String,

    /// Task-specific input payload.
    pub input: serde_json::Value,

    /// Priority 0-10.
    pub priority: u8,

    /// Optional TTL in seconds.
    pub ttl_seconds: Option<u32>,

    /// Optional idempotency key.
    pub idempotency_key: Option<String>,

    /// Optional caller metadata.
    pub metadata: Option<serde_json::Value>,

    /// Details about the original HTTP request.
    pub request_details: RequestDetails,

    /// Session bearer (cookie or header), for worker validation.
    pub session_bearer: Option<SessionBearer>,

    /// Remote IP of the client.
    pub remote_ip: Option<IpAddr>,

    /// When the task was created.
    pub created_utc: time::OffsetDateTime,
}

/// Details about the original HTTP request that created this task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestDetails {
    pub headers: HashMap<String, String>,
    pub query_params: HashMap<String, String>,
    pub remote_ip: Option<String>,
    pub user_agent: Option<String>,
}

// ── TaskCreateResponse ──────────────────────────────────────────────

/// Response body for POST /api/task (202 Accepted).
#[derive(Debug, Serialize)]
pub struct TaskCreateResponse {
    pub task_guid: Uuid,
    pub client_task_guid: Uuid,
    pub status: &'static str,
    pub created_utc: String,
}

// ── TaskEvent (SSE) ─────────────────────────────────────────────────

/// Event types for SSE/WebSocket streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskEventType {
    #[serde(rename = "task.created")]
    Created,
    #[serde(rename = "task.queued")]
    Queued,
    #[serde(rename = "task.started")]
    Started,
    #[serde(rename = "task.progress")]
    Progress,
    #[serde(rename = "task.delta")]
    Delta,
    #[serde(rename = "task.succeeded")]
    Succeeded,
    #[serde(rename = "task.failed")]
    Failed,
    #[serde(rename = "task.cancelled")]
    Cancelled,
    #[serde(rename = "task.timed_out")]
    TimedOut,
}

impl TaskEventType {
    /// SSE `event:` field value.
    pub fn as_sse_event_name(&self) -> &'static str {
        match self {
            Self::Created => "task.created",
            Self::Queued => "task.queued",
            Self::Started => "task.started",
            Self::Progress => "task.progress",
            Self::Delta => "task.delta",
            Self::Succeeded => "task.succeeded",
            Self::Failed => "task.failed",
            Self::Cancelled => "task.cancelled",
            Self::TimedOut => "task.timed_out",
        }
    }
}

/// A task event sent via SSE/WebSocket.
#[derive(Debug, Clone, Serialize)]
pub struct TaskEvent {
    pub event_id: String,
    pub event_type: TaskEventType,
    pub task_guid: Uuid,
    pub task_type: String,
    pub client_task_guid: Uuid,
    pub timestamp_utc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_task_types() {
        assert!(is_valid_task_type("llm.chat.generate"));
        assert!(is_valid_task_type("llm.chat.generate@v1"));
        assert!(is_valid_task_type("db.schema.create-table@v2"));
        assert!(is_valid_task_type("my-app.users.list_all"));
        assert!(is_valid_task_type("a.b.c"));
    }

    #[test]
    fn invalid_task_types() {
        assert!(!is_valid_task_type(""));
        assert!(!is_valid_task_type("ab")); // too short / too few segments
        assert!(!is_valid_task_type("a.b")); // only 2 segments
        assert!(!is_valid_task_type("A.b.c")); // uppercase
        assert!(!is_valid_task_type("a.B.c")); // uppercase in segment
        assert!(!is_valid_task_type("a.b.c@")); // empty version
        assert!(!is_valid_task_type("a.b.c@1")); // missing 'v'
        assert!(!is_valid_task_type(".b.c")); // starts with dot
        assert!(!is_valid_task_type("a..c")); // empty segment
    }

    #[test]
    fn validate_request_ok() {
        let req = TaskCreateRequest {
            task_type: "llm.chat.generate@v1".into(),
            input: serde_json::json!({"prompt": "hello"}),
            client_task_guid: Uuid::new_v4(),
            ttl_seconds: Some(3600),
            priority: Some(5),
            idempotency_key: None,
            metadata: None,
        };
        assert!(req.validate().is_ok());
    }

    #[test]
    fn validate_request_bad_task_type() {
        let req = TaskCreateRequest {
            task_type: "bad".into(),
            input: serde_json::json!({}),
            client_task_guid: Uuid::new_v4(),
            ttl_seconds: None,
            priority: None,
            idempotency_key: None,
            metadata: None,
        };
        assert!(req.validate().is_err());
    }

    #[test]
    fn validate_request_bad_priority() {
        let req = TaskCreateRequest {
            task_type: "a.b.c".into(),
            input: serde_json::json!({}),
            client_task_guid: Uuid::new_v4(),
            ttl_seconds: None,
            priority: Some(11),
            idempotency_key: None,
            metadata: None,
        };
        assert!(req.validate().is_err());
    }

    #[test]
    fn task_event_serializes_correctly() {
        let event = TaskEvent {
            event_id: "abc123".into(),
            event_type: TaskEventType::Progress,
            task_guid: Uuid::nil(),
            task_type: "llm.chat.generate@v1".into(),
            client_task_guid: Uuid::nil(),
            timestamp_utc: "2026-02-17T12:00:00Z".into(),
            data: Some(serde_json::json!({"progress": 0.42})),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("\"event_type\":\"task.progress\""));
        assert!(json.contains("\"progress\":0.42"));
    }
}
