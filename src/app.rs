use axum::routing::{get, post};
use axum::Router;
use tower_http::trace::TraceLayer;

use crate::auth::handlers as auth;
use crate::state::AppState;
use crate::stream::{sse, ws};
use crate::tasks::handler as task_handler;

/// Build the complete Axum router with all routes and middleware layers.
pub fn build_router(state: AppState) -> Router {
    let api_routes = Router::new()
        // Auth endpoints
        .route("/auth/login", get(auth::login))
        .route("/auth/callback", get(auth::callback))
        .route("/auth/native/session", post(auth::native_session))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        // Task endpoint (create)
        .route("/task", post(task_handler::create_task))
        // SSE stream (global, filtered via query params)
        .route("/sse", get(sse::get_handler))
        // WebSocket endpoint
        .route("/ws", get(ws::ws_handler));

    Router::new()
        .nest("/api", api_routes)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
