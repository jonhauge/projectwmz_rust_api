use tokio::sync::mpsc;

use super::model::WmzTask;

const CHANNEL_BUFFER_SIZE: usize = 1024;

/// Channel for sending tasks from ingress handlers to the background worker.
/// Wraps tokio::sync::mpsc (analogous to C# Channel<T>).
#[derive(Clone)]
pub struct WmzTaskChannel {
    tx: mpsc::Sender<WmzTask>,
}

impl WmzTaskChannel {
    /// Create a new task channel. Returns the sender wrapper and the receiver for the worker.
    pub fn new() -> (Self, mpsc::Receiver<WmzTask>) {
        let (tx, rx) = mpsc::channel(CHANNEL_BUFFER_SIZE);
        (Self { tx }, rx)
    }

    /// Enqueue a task for async processing. Returns error if the channel is full or closed.
    pub async fn send(&self, task: WmzTask) -> Result<(), mpsc::error::SendError<WmzTask>> {
        self.tx.send(task).await
    }
}
