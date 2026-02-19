use axum::extract::ws::{Message, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::response::IntoResponse;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use crate::auth::session_extractor::SessionInfo;
use crate::error::WmzError;
use crate::state::AppState;

/// GET /api/ws - WebSocket endpoint for realtime updates.
///
/// Global communication channel — all TaskEvents are forwarded to the client.
/// Filtering (if needed) is done client-side.
pub async fn ws_handler(
    State(state): State<AppState>,
    session: SessionInfo,
    ws: WebSocketUpgrade,
) -> Result<impl IntoResponse, WmzError> {
    if session.bearer.is_none() {
        return Err(WmzError::Unauthorized);
    }

    let rx = state.stream_registry.subscribe();

    Ok(ws.on_upgrade(move |socket| handle_ws(socket, rx)))
}

async fn handle_ws(
    mut socket: WebSocket,
    rx: tokio::sync::broadcast::Receiver<crate::tasks::model::TaskEvent>,
) {
    let mut stream = BroadcastStream::new(rx);

    loop {
        tokio::select! {
            // Forward broadcast events to the WebSocket client
            Some(result) = stream.next() => {
                let event = match result {
                    Ok(e) => e,
                    Err(_) => continue, // lagged, skip
                };

                let json = match serde_json::to_string(&event) {
                    Ok(j) => j,
                    Err(_) => continue,
                };

                if socket.send(Message::Text(json.into())).await.is_err() {
                    break; // client disconnected
                }
            }
            // Listen for client messages (ping/pong handled by axum, close = break)
            Some(msg) = socket.recv() => {
                match msg {
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(Message::Ping(data)) => {
                        if socket.send(Message::Pong(data)).await.is_err() {
                            break;
                        }
                    }
                    _ => {} // ignore text/binary from client
                }
            }
            else => break,
        }
    }
}
