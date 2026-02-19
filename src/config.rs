use std::net::SocketAddr;
use std::path::PathBuf;

use secrecy::SecretString;

/// Application configuration loaded from environment variables.
#[derive(Clone)]
pub struct AppConfig {
    pub listen_addr: SocketAddr,
    pub foxids_authority: String,
    pub foxids_client_id: String,
    pub foxids_client_secret: SecretString,
    pub foxids_redirect_uri: String,
    pub foxids_scopes: Vec<String>,
    pub device_pepper: SecretString,
    pub session_pepper: SecretString,
    pub session_cookie_name: String,
    pub debug_dir: PathBuf,
    pub db_local_host: String,
    pub db_local_port: u16,
    pub db_local_user: String,
    pub db_local_password: String,
    pub db_local_database: String,
}

impl AppConfig {
    pub fn from_env() -> Self {
        Self {
            listen_addr: env_or("LISTEN_ADDR", "0.0.0.0:8080")
                .parse()
                .expect("invalid LISTEN_ADDR"),

            foxids_authority: env_or(
                "FOXID_AUTHORITY",
                "https://foxids.com/wmzproject/edmvob45/rust_api('U')/",
            ),
            foxids_client_id: env_or("FOXID_CLIENT_ID", "rust_api"),
            foxids_client_secret: SecretString::from(env_or("FOXID_CLIENT_SECRET", "")),
            foxids_redirect_uri: env_or(
                "FOXID_REDIRECT_URI",
                "http://localhost:8080/api/auth/callback",
            ),
            foxids_scopes: vec![
                "openid".into(),
                "offline_access".into(),
                "profile".into(),
                "email".into(),
                "address".into(),
            ],

            device_pepper: SecretString::from(env_or("DEVICE_PEPPER", "change-me-in-production")),
            session_pepper: SecretString::from(env_or("SESSION_PEPPER", "change-me-session-pepper")),
            session_cookie_name: "sid".into(),

            debug_dir: PathBuf::from(env_or("DEBUG_DIR", "./debug")),

            db_local_host: env_or("DB_LOCAL_HOST", "localhost"),
            db_local_port: env_or("DB_LOCAL_PORT", "5432")
                .parse()
                .expect("invalid DB_LOCAL_PORT"),
            db_local_user: env_or("DB_LOCAL_USER", "postgres"),
            db_local_password: env_or("DB_LOCAL_PASSWORD", "postgres"),
            db_local_database: env_or("DB_LOCAL_DATABASE", "postgres"),
        }
    }

    /// Whether to set the Secure flag on cookies.
    /// Automatically false for localhost/127.0.0.1 development.
    pub fn cookie_secure(&self) -> bool {
        !self.foxids_redirect_uri.starts_with("http://localhost")
            && !self.foxids_redirect_uri.starts_with("http://127.0.0.1")
    }

    /// Build the localhost Postgres connection string.
    pub fn local_db_url(&self) -> String {
        format!(
            "postgres://{}:{}@{}:{}/{}",
            self.db_local_user,
            self.db_local_password,
            self.db_local_host,
            self.db_local_port,
            self.db_local_database,
        )
    }
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}
