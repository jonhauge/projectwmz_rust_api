use std::sync::Arc;

use secrecy::ExposeSecret;
use sqlx::PgPool;
use tokio::sync::mpsc;
use tracing::{info, warn};
use uuid::Uuid;

use super::model::{TaskEvent, TaskEventType, WmzTask};
use crate::abuse::IpReputation;
use crate::config::AppConfig;
use crate::debug_dump::DebugDumper;
use crate::sessions::{repo as session_repo, service as session_service};
use crate::stream::StreamRegistry;

/// Background worker that processes tasks from the channel.
pub async fn run_worker(
    mut rx: mpsc::Receiver<WmzTask>,
    db: Option<PgPool>,
    config: Arc<AppConfig>,
    stream_registry: Arc<StreamRegistry>,
    ip_reputation: Arc<IpReputation>,
    _debug_dumper: Arc<DebugDumper>,
) {
    info!("worker started, listening for tasks");

    while let Some(task) = rx.recv().await {
        info!(
            task_guid = %task.guid,
            task_type = %task.task_type,
            client_task_guid = %task.client_task_guid,
            "received task"
        );

        // Broadcast task.started
        broadcast_event(&stream_registry, &task, TaskEventType::Started, None);

        // Process the task
        let result = process_task(&task, &db, &config, &ip_reputation).await;

        match result {
            Ok(result_data) => {
                broadcast_event(
                    &stream_registry,
                    &task,
                    TaskEventType::Succeeded,
                    result_data,
                );
            }
            Err(error_msg) => {
                let error_data = serde_json::json!({ "error": error_msg });
                broadcast_event(
                    &stream_registry,
                    &task,
                    TaskEventType::Failed,
                    Some(error_data),
                );
            }
        }
    }

    warn!("worker channel closed, shutting down");
}

/// Process a single task: validate session, persist, execute (stub), update result.
async fn process_task(
    task: &WmzTask,
    db: &Option<PgPool>,
    config: &AppConfig,
    ip_reputation: &IpReputation,
) -> Result<Option<serde_json::Value>, String> {
    let db = db.as_ref().ok_or("database not available")?;

    // 1. Validate session
    let bearer = task
        .session_bearer
        .as_ref()
        .ok_or("no session bearer on task")?;

    let session_pepper = config.session_pepper.expose_secret().as_bytes();

    let validated = match session_service::validate_session(db, bearer, session_pepper).await {
        Ok(v) => {
            // Report success to IP reputation
            if let Some(ip) = task.remote_ip {
                ip_reputation.report_validation_ok(ip);
            }
            v
        }
        Err(e) => {
            // Report failure to IP reputation
            if let Some(ip) = task.remote_ip {
                ip_reputation.report_validation_failed(ip);
            }
            return Err(format!("session validation failed: {e}"));
        }
    };

    // 2. Update session last_seen
    let ip_str = task.remote_ip.map(|ip| ip.to_string());
    if let Err(e) =
        session_repo::update_last_seen(db, validated.session_id, ip_str.as_deref()).await
    {
        warn!(error = %e, "failed to update session last_seen");
    }

    // 3. Persist task to DB (status = 'processing')
    let payload = serde_json::json!({
        "input": task.input,
        "metadata": task.metadata,
    });
    let request_details_json = serde_json::to_value(&task.request_details)
        .unwrap_or_else(|_| serde_json::json!({}));

    if let Err(e) = session_repo::insert_task(
        db,
        task.guid,
        &payload,
        &task.task_type,
        &request_details_json,
        "processing",
    )
    .await
    {
        warn!(error = %e, task_guid = %task.guid, "failed to persist task");
    }

    // 4. Execute task (stub — Phase 7 will add task type routing)
    info!(
        task_guid = %task.guid,
        task_type = %task.task_type,
        user_id = validated.user_id,
        "executing task"
    );

    let result_data = serde_json::json!({
        "message": "task processed successfully",
        "task_type": task.task_type,
    });

    // 5. Update task status in DB
    if let Err(e) =
        session_repo::update_task_result(db, task.guid, "succeeded", Some(&result_data)).await
    {
        warn!(error = %e, task_guid = %task.guid, "failed to update task result");
    }

    Ok(Some(result_data))
}

fn broadcast_event(
    registry: &StreamRegistry,
    task: &WmzTask,
    event_type: TaskEventType,
    data: Option<serde_json::Value>,
) {
    registry.broadcast(TaskEvent {
        event_id: Uuid::new_v4().to_string(),
        event_type,
        task_guid: task.guid,
        task_type: task.task_type.clone(),
        client_task_guid: task.client_task_guid,
        timestamp_utc: format_utc_now(),
        data,
    });
}

fn format_utc_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "unknown".into())
}
