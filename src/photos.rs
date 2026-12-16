//! Photos d'étiquettes : `data/photos/<32 hex>.jpg`, envoyées déjà redimensionnées par le front.

use std::path::{Path, PathBuf};

use base64::Engine;
use serde_json::{Map, Value};

use crate::compat::require;
use crate::error::ApiError;

/// `^[0-9a-f]{32}\.jpg$`
pub fn is_photo_name(s: &str) -> bool {
    s.len() == 36 && s.ends_with(".jpg") && s[..32].bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn photo_path(dir: &Path, name: &str) -> Option<PathBuf> {
    is_photo_name(name).then(|| dir.join(name))
}

/// Décode `{"data": "<data URL ou base64>"}` et vérifie que c'est un JPEG.
/// Comme `base64.b64decode` de Python, les caractères hors alphabet sont ignorés.
pub fn decode_upload(body: &Map<String, Value>) -> Result<Vec<u8>, ApiError> {
    let data = require(body, "data")?
        .as_str()
        .ok_or_else(|| ApiError::bad("data invalide"))?;
    let b64 = data.split_once(',').map_or(data, |(_, rest)| rest);
    let cleaned: String = b64
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
        .collect();
    let raw = base64::engine::general_purpose::STANDARD
        .decode(cleaned)
        .map_err(|e| ApiError::bad(format!("base64 invalide : {e}")))?;
    if !raw.starts_with(&[0xFF, 0xD8]) {
        return Err(ApiError::bad("JPEG attendu"));
    }
    Ok(raw)
}

/// Enregistre la photo sous un nom aléatoire et renvoie ce nom.
pub async fn save(dir: &Path, raw: &[u8]) -> Result<String, ApiError> {
    let name = format!("{}.jpg", uuid::Uuid::new_v4().simple());
    tokio::fs::write(dir.join(&name), raw).await?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn photo_names() {
        assert!(is_photo_name("0123456789abcdef0123456789abcdef.jpg"));
        assert!(!is_photo_name("0123456789ABCDEF0123456789abcdef.jpg"));
        assert!(!is_photo_name("../3456789abcdef0123456789abcdef.jpg"));
        assert!(!is_photo_name("0123456789abcdef0123456789abcdef.png"));
    }

    #[test]
    fn decodes_data_url_and_checks_jpeg() {
        let body = |s: &str| json!({"data": s}).as_object().cloned().unwrap_or_default();
        assert_eq!(
            decode_upload(&body("data:image/jpeg;base64,/9j/4A==")).ok(),
            Some(vec![0xFF, 0xD8, 0xFF, 0xE0])
        );
        assert!(decode_upload(&body("iVBORw0KGgo=")).is_err()); // PNG
        assert!(decode_upload(&Map::new()).is_err());
    }
}
