use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

/// Central error type for the application.
#[derive(Debug, thiserror::Error)]
pub enum WmzError {
    #[error("unauthorized")]
    Unauthorized,

    #[error("forbidden")]
    Forbidden,

    #[error("bad request: {0}")]
    BadRequest(String),

    #[error("not found")]
    NotFound,

    #[error("rate limited")]
    RateLimit,

    #[error("payload too large")]
    PayloadTooLarge,

    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("oidc error: {0}")]
    Oidc(String),

    #[error("internal error: {0}")]
    Internal(String),
}

impl IntoResponse for WmzError {
    fn into_response(self) -> Response {
        let (status, msg) = match &self {
            WmzError::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            WmzError::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            WmzError::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad request"),
            WmzError::NotFound => (StatusCode::NOT_FOUND, "not found"),
            WmzError::RateLimit => (StatusCode::TOO_MANY_REQUESTS, "rate limited"),
            WmzError::PayloadTooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "payload too large"),
            WmzError::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal error"),
            WmzError::Oidc(_) => (StatusCode::BAD_GATEWAY, "authentication error"),
            WmzError::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal error"),
        };

        // Log server errors at error level
        if status.is_server_error() {
            tracing::error!(error = %self, "server error");
        }

        (status, msg).into_response()
    }
}
