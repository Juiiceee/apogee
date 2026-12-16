//! Erreurs de l'API, avec les mêmes codes et le même format (`{"error": "..."}`) que la version Python.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// 404 `{"error": "introuvable"}`.
    #[error("introuvable")]
    NotFound,
    /// 400 : entrée invalide (équivalent de ValueError / KeyError / TypeError / IntegrityError côté Python).
    #[error("{0}")]
    BadRequest(String),
    /// 503 : IA occupée ou en erreur (RuntimeError côté Python).
    #[error("{0}")]
    Unavailable(String),
    /// 504 : le CLI Claude a dépassé le délai.
    #[error("L'IA a mis trop de temps à répondre.")]
    Timeout,
    /// 401 : pas connecté.
    #[error("non connecté")]
    Unauthorized,
    /// 403 : réservé aux administrateurs.
    #[error("réservé aux administrateurs")]
    Forbidden,
    /// 429 : trop de tentatives de connexion.
    #[error("{0}")]
    TooManyRequests(String),
    /// 500 : erreur inattendue (le Python coupait la connexion sans réponse).
    #[error("{0}")]
    Internal(String),
}

impl ApiError {
    pub fn bad(msg: impl Into<String>) -> Self {
        Self::BadRequest(msg.into())
    }

    /// Message d'un `KeyError` Python : le nom de la clé entre quotes.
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

/// Réponse JSON avec les en-têtes du Python (`charset=utf-8`, `no-store`).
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
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::Internal(msg) => {
                tracing::error!(error = %msg, "erreur interne");
                return json_response(StatusCode::INTERNAL_SERVER_ERROR, &json!({"error": "erreur interne"}));
            }
        };
        json_response(status, &json!({"error": self.to_string()}))
    }
}
