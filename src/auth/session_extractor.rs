use axum::extract::ConnectInfo;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use std::net::{IpAddr, SocketAddr};

const SESSION_COOKIE_NAME: &str = "sid";
const AUTH_HEADER_PREFIX: &str = "Session ";

/// Session bearer extracted from cookie or Authorization header.
/// No database access -- just parses the request.
#[derive(Debug, Clone)]
pub enum SessionBearer {
    /// Session ID from cookie (web browser)
    Cookie(String),
    /// Session token from Authorization header (native app)
    Header(String),
}

/// Extracted session info from a request. Available to all handlers.
#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub bearer: Option<SessionBearer>,
    pub remote_ip: Option<IpAddr>,
}

impl<S: Send + Sync> FromRequestParts<S> for SessionInfo {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl std::future::Future<Output = Result<Self, Self::Rejection>> + Send {
        async move {
            // Extract remote IP from ConnectInfo if available
            let remote_ip = parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|ci| ci.0.ip());

            // 1. Check Authorization header first (wins if both exist)
            if let Some(auth_value) = parts.headers.get("authorization") {
                if let Ok(auth_str) = auth_value.to_str() {
                    if let Some(token) = auth_str.strip_prefix(AUTH_HEADER_PREFIX) {
                        let token = token.trim();
                        if !token.is_empty() {
                            return Ok(SessionInfo {
                                bearer: Some(SessionBearer::Header(token.to_string())),
                                remote_ip,
                            });
                        }
                    }
                }
            }

            // 2. Check cookie
            if let Some(cookie_header) = parts.headers.get("cookie") {
                if let Ok(cookie_str) = cookie_header.to_str() {
                    for pair in cookie_str.split(';') {
                        let pair = pair.trim();
                        if let Some(value) = pair.strip_prefix(SESSION_COOKIE_NAME) {
                            let value = value.trim_start_matches('=').trim();
                            if !value.is_empty() {
                                return Ok(SessionInfo {
                                    bearer: Some(SessionBearer::Cookie(value.to_string())),
                                    remote_ip,
                                });
                            }
                        }
                    }
                }
            }

            // No session bearer found
            Ok(SessionInfo {
                bearer: None,
                remote_ip,
            })
        }
    }
}
