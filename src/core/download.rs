//! Módulo de download de imagens originais.
//!
//! Resolve a URL original, valida o conteúdo (MIME + bytes) e salva
//! em ~/Downloads/Walabi por padrão. Nunca usa miniatura como original.

use crate::core::models::SearchError;
use std::path::{Path, PathBuf};

/// Pasta padrão de downloads: ~/Downloads/Walabi
pub fn default_download_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join("Downloads").join("Walabi")
}

/// Cria a pasta de downloads recursivamente se não existir.
pub fn ensure_download_dir(dir: &Path) -> Result<(), SearchError> {
    std::fs::create_dir_all(dir)
        .map_err(|e| SearchError::Other(format!("erro ao criar pasta de download: {}", e)))
}

/// Valida que os bytes recebidos são uma imagem compatível.
/// Retorna o MIME detectado.
pub fn validate_image_bytes(bytes: &[u8]) -> Result<&'static str, SearchError> {
    if bytes.len() < 8 {
        return Err(SearchError::Parse("arquivo muito pequeno".to_string()));
    }
    // Magic numbers
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        return Ok("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Ok("image/gif");
    }
    if bytes.starts_with(b"RIFF") && bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
        return Ok("image/webp");
    }
    if bytes.starts_with(b"BM") {
        return Ok("image/bmp");
    }
    Err(SearchError::Parse("tipo de arquivo não é imagem compatível".to_string()))
}

/// Baixa a imagem a partir de uma URL, valida e salva em `dest_dir`.
/// Retorna o caminho do arquivo salvo.
pub async fn download_original(
    client: &reqwest::Client,
    url: &str,
    dest_dir: &Path,
) -> Result<PathBuf, SearchError> {
    ensure_download_dir(dest_dir)?;

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(SearchError::Network)?;
    let bytes = resp.bytes().await.map_err(SearchError::Network)?;
    let mime = validate_image_bytes(&bytes)?;

    // Nome do arquivo a partir da URL ou hash
    let filename = url
        .split('/')
        .last()
        .unwrap_or("image")
        .split('?')
        .next()
        .unwrap_or("image")
        .to_string();
    let filename = if filename.is_empty() || !filename.contains('.') {
        format!("image.{}", mime.split('/').last().unwrap_or("bin"))
    } else {
        filename
    };

    let dest = dest_dir.join(&filename);
    // Evitar sobrescrever: adicionar sufixo se existir
    let mut dest = dest;
    if dest.exists() {
        let stem = dest.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let ext = dest.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
        let mut i = 1;
        loop {
            let new_name = if ext.is_empty() {
                format!("{}_{}", stem, i)
            } else {
                format!("{}_{}.{}", stem, i, ext)
            };
            let candidate = dest_dir.join(&new_name);
            if !candidate.exists() {
                dest = candidate;
                break;
            }
            i += 1;
        }
    }

    std::fs::write(&dest, &bytes)
        .map_err(|e| SearchError::Other(format!("erro ao salvar arquivo: {}", e)))?;

    Ok(dest)
}
