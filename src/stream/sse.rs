use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_core::Stream;
use std::convert::Infallible;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use crate::auth::session_extractor::SessionInfo;
use crate::error::WmzError;
use crate::state::AppState;

/// GET /api/sse -- Global SSE event stream.
///
/// Clients connect and receive all TaskEvents in realtime.
/// Requires a session bearer (cookie or Authorization header).
pub async fn get_handler(
    State(state): State<AppState>,
    session: SessionInfo,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, WmzError> {
    if session.bearer.is_none() {
        return Err(WmzError::Unauthorized);
    }

    let rx = state.stream_registry.subscribe();

    let stream = BroadcastStream::new(rx).filter_map(|result| match result {
        Ok(event) => {
            let json = serde_json::to_string(&event).ok()?;
            let sse_event = Event::default()
                .id(event.event_id.clone())
                .event(event.event_type.as_sse_event_name())
                .data(json);
            Some(Ok(sse_event))
        }
        Err(_) => None, // Lagged, skip
    });

    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}
