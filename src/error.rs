//! API errors, with the same status codes and format (`{"error": "..."}`) as the Python version.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// 404 `{"error": "introuvable"}`.
    #[error("introuvable")]
    NotFound,
    /// 400: invalid input (ValueError / KeyError / TypeError / IntegrityError in the Python version).
    #[error("{0}")]
    BadRequest(String),
    /// 503: AI busy or failing (RuntimeError in the Python version).
    #[error("{0}")]
    Unavailable(String),
    /// 504: the AI took too long.
    #[error("L'IA a mis trop de temps à répondre.")]
    Timeout,
    /// 401: not signed in.
    #[error("non connecté")]
    Unauthorized,
    /// 403: admins only.
    #[error("réservé aux administrateurs")]
    Forbidden,
    /// 403: no login, and a domain name that could be another website's.
    #[error("Kve ne connaît pas cette adresse : indique-la dans KVE_BASE_URL, ou ouvre Kve par son adresse IP.")]
    UnknownHost,
    /// 429: too many sign-in attempts, or the AI is already busy with another request (worth trying again, unlike a 503).
    #[error("{0}")]
    TooManyRequests(String),
    /// 500: unexpected error (the Python version dropped the connection without a response).
    #[error("{0}")]
    Internal(String),
}

impl ApiError {
    pub fn bad(msg: impl Into<String>) -> Self {
        Self::BadRequest(msg.into())
    }

    /// Message of a Python `KeyError`: the key name in quotes.
    pub fn missing_key(key: &str) -> Self {
        Self::BadRequest(format!("'{key}'"))
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        match &e {
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                Self::BadRequest(e.to_string())
            }
            _ => Self::Internal(e.to_string()),
        }
    }
}

impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        Self::Internal(e.to_string())
    }
}

/// JSON response with the Python version's headers (`charset=utf-8`, `no-store`).
pub fn json_response(status: StatusCode, body: &serde_json::Value) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body.to_string(),
    )
        .into_response()
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Timeout => StatusCode::GATEWAY_TIMEOUT,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden | Self::UnknownHost => StatusCode::FORBIDDEN,
            Self::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::Internal(msg) => {
                tracing::error!(error = %msg, "erreur interne");
                return json_response(StatusCode::INTERNAL_SERVER_ERROR, &json!({"error": "erreur interne"}));
            }
        };
        json_response(status, &json!({"error": self.to_string()}))
    }
}
