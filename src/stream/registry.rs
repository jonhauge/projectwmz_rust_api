use tokio::sync::broadcast;

use crate::tasks::model::TaskEvent;

/// Buffer size for the broadcast channel.
const BROADCAST_CAPACITY: usize = 1024;

/// Registry for SSE/WebSocket connections.
/// Uses a single global broadcast channel. Clients filter on their side
/// based on query params (task_guid, client_task_guid, task_type_prefix).
pub struct StreamRegistry {
    tx: broadcast::Sender<TaskEvent>,
}

impl StreamRegistry {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self { tx }
    }

    /// Broadcast a TaskEvent to all connected SSE/WebSocket clients.
    pub fn broadcast(&self, event: TaskEvent) {
        // Ignore error (means no active receivers)
        let _ = self.tx.send(event);
    }

    /// Subscribe to the global event stream. Returns a receiver.
    pub fn subscribe(&self) -> broadcast::Receiver<TaskEvent> {
        self.tx.subscribe()
    }
}
