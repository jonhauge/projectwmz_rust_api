/// FoxIDs OIDC client.
///
/// Handles:
/// - OpenID Connect discovery (/.well-known/openid-configuration)
/// - Authorization URL construction (with PKCE S256)
/// - Token exchange (authorization code -> tokens)
/// - ID token claim extraction (decode JWT payload without signature verification;
///   we trust the token because it came directly from the token endpoint over HTTPS)

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use reqwest::Client;
use serde::Deserialize;

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

/// Subset of the OpenID Connect discovery document that we use.
#[derive(Debug, Clone, Deserialize)]
pub struct OidcDiscovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub userinfo_endpoint: Option<String>,
    #[serde(default)]
    pub end_session_endpoint: Option<String>,
}

// ---------------------------------------------------------------------------
// Token response
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub id_token: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    pub token_type: String,
    #[serde(default)]
    pub expires_in: Option<u64>,
}

// ---------------------------------------------------------------------------
// ID-token claims (decoded, not verified)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct IdTokenClaims {
    pub sub: String,
    pub iss: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: Option<bool>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub preferred_username: Option<String>,
}

// ---------------------------------------------------------------------------
// OidcClient
// ---------------------------------------------------------------------------

pub struct OidcClient {
    http: Client,
    pub discovery: OidcDiscovery,
    pub client_id: String,
    client_secret: String,
}

impl OidcClient {
    /// Perform OIDC discovery and return a ready-to-use client.
    pub async fn discover(
        authority: &str,
        client_id: &str,
        client_secret: &str,
    ) -> Result<Self, String> {
        let http = Client::new();

        let discovery_url = format!(
            "{}/.well-known/openid-configuration",
            authority.trim_end_matches('/')
        );

        let resp = http
            .get(&discovery_url)
            .send()
            .await
            .map_err(|e| format!("OIDC discovery request failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!(
                "OIDC discovery returned status {}",
                resp.status()
            ));
        }

        let discovery: OidcDiscovery = resp
            .json()
            .await
            .map_err(|e| format!("OIDC discovery parse failed: {e}"))?;

        Ok(Self {
            http,
            discovery,
            client_id: client_id.to_string(),
            client_secret: client_secret.to_string(),
        })
    }

    /// Build the full authorization URL for the login redirect.
    pub fn build_authorize_url(
        &self,
        state: &str,
        code_challenge: &str,
        redirect_uri: &str,
        scopes: &[String],
    ) -> String {
        let scope = scopes.join(" ");
        let base = &self.discovery.authorization_endpoint;
        let sep = if base.contains('?') { '&' } else { '?' };

        format!(
            "{base}{sep}response_type=code\
             &client_id={}\
             &redirect_uri={}\
             &scope={}\
             &state={}\
             &code_challenge={}\
             &code_challenge_method=S256",
            percent_encode(&self.client_id),
            percent_encode(redirect_uri),
            percent_encode(&scope),
            percent_encode(state),
            percent_encode(code_challenge),
        )
    }

    /// Exchange an authorization code + PKCE verifier for tokens.
    pub async fn exchange_code(
        &self,
        code: &str,
        code_verifier: &str,
        redirect_uri: &str,
    ) -> Result<TokenResponse, String> {
        let resp = self
            .http
            .post(&self.discovery.token_endpoint)
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("client_id", &self.client_id),
                ("client_secret", &self.client_secret),
                ("code_verifier", code_verifier),
            ])
            .send()
            .await
            .map_err(|e| format!("Token exchange request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!(
                "Token exchange failed: status={status}, body={body}"
            ));
        }

        resp.json::<TokenResponse>()
            .await
            .map_err(|e| format!("Token response parse failed: {e}"))
    }

    /// Decode ID-token claims from the JWT payload (middle segment).
    /// No signature verification — the token came straight from the token endpoint over TLS.
    pub fn decode_id_token_claims(id_token: &str) -> Result<IdTokenClaims, String> {
        let parts: Vec<&str> = id_token.split('.').collect();
        if parts.len() != 3 {
            return Err("Invalid JWT format (expected 3 dot-separated segments)".into());
        }

        // JWT base64 may or may not have padding; URL_SAFE_NO_PAD handles both.
        let payload = URL_SAFE_NO_PAD
            .decode(parts[1])
            .map_err(|e| format!("JWT base64 decode failed: {e}"))?;

        serde_json::from_slice(&payload)
            .map_err(|e| format!("JWT claims parse failed: {e}"))
    }
}

// ---------------------------------------------------------------------------
// Minimal percent-encoding (RFC 3986 unreserved chars)
// ---------------------------------------------------------------------------

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0F) as usize] as char);
            }
        }
    }
    out
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";
