//! Módulo de download de imagens originais.
//!
//! Resolve a URL original, valida o conteúdo (MIME + bytes) e salva
//! em ~/Downloads/Walabi por padrão. Nunca usa miniatura como original.

use crate::core::models::SearchError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Contador para nomes temporários únicos durante a gravação atômica.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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
/// Retorna o MIME detectado pelos magic numbers.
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
    if bytes.starts_with(b"RIFF") && bytes.len() >= 12 && &bytes[8..12] == b"WEBP" {
        return Ok("image/webp");
    }
    if bytes.starts_with(b"BM") {
        return Ok("image/bmp");
    }
    Err(SearchError::Parse("tipo de arquivo não é imagem compatível".to_string()))
}

/// Normaliza um MIME para comparação (minúsculo, sem parâmetros).
fn normalize_mime(mime: &str) -> String {
    mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

fn mime_matches(informed: &str, detected: &str) -> bool {
    if informed == detected {
        return true;
    }
    // JPEG pode vir como image/jpg
    matches!(
        (informed, detected),
        ("image/jpg", "image/jpeg") | ("image/jpeg", "image/jpg")
    )
}

fn extension_for_mime(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        _ => "bin",
    }
}

/// Valida o conteúdo real (magic numbers + dimensões) e o MIME informado.
pub fn validate_image_content(
    informed_mime: Option<&str>,
    bytes: &[u8],
) -> Result<&'static str, SearchError> {
    let detected = validate_image_bytes(bytes)?;

    if let Some(informed) = informed_mime {
        let informed = normalize_mime(informed);
        if !informed.is_empty()
            && informed != "application/octet-stream"
            && !informed.starts_with("image/")
        {
            return Err(SearchError::Parse(format!(
                "servidor informou MIME que não é de imagem: {}",
                informed
            )));
        }
        if informed.starts_with("image/") && !mime_matches(&informed, detected) {
            return Err(SearchError::Parse(format!(
                "MIME informado ({}) não corresponde ao conteúdo real ({})",
                informed, detected
            )));
        }
    }

    // Verifica que a imagem é decodificável e tem dimensões válidas.
    let cursor = std::io::Cursor::new(bytes);
    let reader = image::ImageReader::new(cursor)
        .with_guessed_format()
        .map_err(|e| SearchError::Parse(format!("não foi possível reconhecer a imagem: {}", e)))?;
    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| SearchError::Parse(format!("imagem inválida ou corrompida: {}", e)))?;
    if w == 0 || h == 0 {
        return Err(SearchError::Parse("imagem com dimensões inválidas".to_string()));
    }

    Ok(detected)
}

/// Gera um nome de arquivo seguro a partir da URL final e do MIME detectado.
///
/// Remove diretórios, caracteres de controle, barras e sequências perigosas;
/// garante extensão coerente com o conteúdo real.
pub fn sanitize_filename(url: &url::Url, mime: &str) -> String {
    let raw_segment = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .unwrap_or("");
    let decoded = urlencoding::decode(raw_segment)
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| raw_segment.to_string());

    let (base, original_ext) = match decoded.rsplit_once('.') {
        Some((stem, ext)) => (stem, ext.to_ascii_lowercase()),
        None => (decoded.as_str(), String::new()),
    };

    let mut stem: String = base
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    while stem.starts_with('_') {
        stem.remove(0);
    }
    while stem.ends_with('_') {
        stem.pop();
    }
    if stem.chars().count() > 80 {
        stem = stem.chars().take(80).collect();
    }
    if stem.is_empty() || stem == "." || stem == ".." {
        stem = "image".to_string();
    }

    let canonical_ext = extension_for_mime(mime);
    let ext = match (original_ext.as_str(), canonical_ext) {
        ("jpg" | "jpeg", "jpg") => original_ext.as_str(),
        ("png", "png") => "png",
        ("gif", "gif") => "gif",
        ("webp", "webp") => "webp",
        ("bmp", "bmp") => "bmp",
        _ => canonical_ext,
    };

    format!("{}.{}", stem, ext)
}

/// Escolhe um destino que não sobrescreva arquivos existentes.
fn unique_destination(dest_dir: &Path, filename: &str) -> PathBuf {
    let first = dest_dir.join(filename);
    if !first.exists() {
        return first;
    }

    let path = Path::new(filename);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    let mut i = 1;
    loop {
        let new_name = if ext.is_empty() {
            format!("{}_{}", stem, i)
        } else {
            format!("{}_{}.{}", stem, i, ext)
        };
        let candidate = dest_dir.join(&new_name);
        if !candidate.exists() {
            return candidate;
        }
        i += 1;
    }
}

/// Baixa a imagem a partir de uma URL, valida e salva em `dest_dir`.
/// Retorna o caminho do arquivo salvo, preservando os bytes originais.
pub async fn download_original(
    client: &reqwest::Client,
    url_str: &str,
    dest_dir: &Path,
) -> Result<PathBuf, SearchError> {
    let parsed = url::Url::parse(url_str)
        .map_err(|e| SearchError::Other(format!("URL original inválida: {}", e)))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(SearchError::Other(format!(
            "URL original com esquema não suportado: {}",
            parsed.scheme()
        )));
    }

    ensure_download_dir(dest_dir)?;

    let resp = client
        .get(parsed)
        .send()
        .await
        .map_err(SearchError::Network)?;
    let status = resp.status();
    if !status.is_success() {
        return Err(SearchError::Other(format!(
            "servidor respondeu HTTP {} ao baixar a imagem original",
            status.as_u16()
        )));
    }
    let final_url = resp.url().clone();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let bytes = resp.bytes().await.map_err(SearchError::Network)?;

    let mime = validate_image_content(content_type.as_deref(), &bytes)?;

    let filename = sanitize_filename(&final_url, mime);
    let dest = unique_destination(dest_dir, &filename);

    // Gravação atômica: escreve em temporário e renomeia para o destino.
    let tmp = dest_dir.join(format!(
        ".walabi-part-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    if let Err(e) = std::fs::write(&tmp, &bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(SearchError::Other(format!("erro ao salvar arquivo: {}", e)));
    }
    if let Err(e) = std::fs::rename(&tmp, &dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(SearchError::Other(format!("erro ao finalizar arquivo: {}", e)));
    }

    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn validate_bytes_detects_known_formats() {
        assert_eq!(
            validate_image_bytes(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]).unwrap(),
            "image/png"
        );
        assert_eq!(
            validate_image_bytes(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0]).unwrap(),
            "image/jpeg"
        );
        assert_eq!(
            validate_image_bytes(b"GIF89a1234").unwrap(),
            "image/gif"
        );
        assert_eq!(
            validate_image_bytes(b"RIFF1234WEBP").unwrap(),
            "image/webp"
        );
        assert_eq!(validate_image_bytes(b"BM123456").unwrap(), "image/bmp");
        assert!(validate_image_bytes(b"<html>not image</html>").is_err());
        assert!(validate_image_bytes(b"abc").is_err());
    }

    #[test]
    fn validate_content_accepts_real_png_and_checks_mime() {
        let bytes = png_bytes();
        assert_eq!(
            validate_image_content(Some("image/png"), &bytes).unwrap(),
            "image/png"
        );
        assert_eq!(
            validate_image_content(Some("application/octet-stream"), &bytes).unwrap(),
            "image/png"
        );
        // MIME informado divergente do conteúdo real
        assert!(validate_image_content(Some("image/jpeg"), &bytes).is_err());
        // MIME que não é imagem
        assert!(validate_image_content(Some("text/html"), &bytes).is_err());
        // Bytes que dizem ser PNG mas estão corrompidos
        let corrupt = &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0];
        assert!(validate_image_content(Some("image/png"), corrupt).is_err());
    }

    #[test]
    fn sanitize_filename_removes_paths_and_fixes_extension() {
        let u = url::Url::parse("https://ex.com/dir/foto%20linda.png?x=1").unwrap();
        assert_eq!(sanitize_filename(&u, "image/png"), "foto_linda.png");

        let u = url::Url::parse("https://ex.com/a/b/../../etc/passwd").unwrap();
        assert_eq!(sanitize_filename(&u, "image/jpeg"), "passwd.jpg");

        let u = url::Url::parse("https://ex.com/%2e%2e%2fevil.php").unwrap();
        assert_eq!(sanitize_filename(&u, "image/png"), "evil.png");

        let u = url::Url::parse("https://ex.com/").unwrap();
        assert_eq!(sanitize_filename(&u, "image/gif"), "image.gif");

        let u = url::Url::parse("https://ex.com/foto.JPEG").unwrap();
        assert_eq!(sanitize_filename(&u, "image/jpeg"), "foto.jpeg");
    }

    #[test]
    fn unique_destination_avoids_overwrite() {
        let dir = std::env::temp_dir().join(format!(
            "walabi-dl-test-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let first = unique_destination(&dir, "foto.png");
        assert_eq!(first.file_name().unwrap(), "foto.png");
        std::fs::write(&first, b"x").unwrap();
        let second = unique_destination(&dir, "foto.png");
        assert_eq!(second.file_name().unwrap(), "foto_1.png");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
