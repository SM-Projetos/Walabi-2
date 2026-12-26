//! Módulo de persistência SQLite do Walabi.
//!
//! Armazena referências, metadados, favoritos, coleções e histórico.
//! Não armazena cópias permanentes das imagens pesquisadas.

use crate::core::models::SearchError;
use std::path::PathBuf;

/// Caminho do banco de dados: ~/.local/share/walabi/walabi.db
pub fn db_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".local/share/walabi/walabi.db")
}

/// Garante que o diretório do banco exista.
pub fn ensure_db_dir() -> Result<(), SearchError> {
    let path = db_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| SearchError::Other(format!("erro ao criar diretório do banco: {}", e)))?;
    }
    Ok(())
}

/// Esquema SQL inicial (versão 1).
pub const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS schema_version (
    version INTEGER PRIMARY KEY
);

CREATE TABLE IF NOT EXISTS images (
    id TEXT PRIMARY KEY,
    thumbnail_url TEXT,
    image_url TEXT,
    source_page TEXT,
    title TEXT,
    width INTEGER,
    height INTEGER,
    engine TEXT,
    created_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS favorites (
    image_id TEXT PRIMARY KEY,
    created_at TEXT DEFAULT (datetime('now')),
    FOREIGN KEY (image_id) REFERENCES images(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS collections (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    is_hidden INTEGER DEFAULT 0,
    is_protected INTEGER DEFAULT 0,
    salt TEXT,
    created_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS collection_items (
    collection_id TEXT NOT NULL,
    image_id TEXT NOT NULL,
    created_at TEXT DEFAULT (datetime('now')),
    PRIMARY KEY (collection_id, image_id),
    FOREIGN KEY (collection_id) REFERENCES collections(id) ON DELETE CASCADE,
    FOREIGN KEY (image_id) REFERENCES images(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS search_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    query TEXT NOT NULL,
    filters TEXT,
    engines TEXT,
    searched_at TEXT DEFAULT (datetime('now'))
);
"#;

/// Inicializa o banco de dados: cria diretório e aplica schema.
pub fn init_db() -> Result<(), SearchError> {
    ensure_db_dir()?;
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("erro ao abrir banco: {}", e)))?;
    conn.execute(SCHEMA_V1)
        .map_err(|e| SearchError::Other(format!("erro ao aplicar schema: {}", e)))?;

    // Registrar versão do schema
    let mut stmt = conn.prepare("INSERT OR IGNORE INTO schema_version (version) VALUES (1)")
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.next().map_err(|e| SearchError::Other(format!("{}", e)))?;

    Ok(())
}

/// Adiciona uma imagem ao banco (upsert).
pub fn upsert_image(
    id: &str,
    thumbnail_url: Option<&str>,
    image_url: Option<&str>,
    source_page: Option<&str>,
    title: Option<&str>,
    width: Option<u32>,
    height: Option<u32>,
    engine: &str,
) -> Result<(), SearchError> {
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut stmt = conn.prepare("INSERT INTO images (id, thumbnail_url, image_url, source_page, title, width, height, engine) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET \
         thumbnail_url=excluded.thumbnail_url, image_url=excluded.image_url, \
         source_page=excluded.source_page, title=excluded.title, \
         width=excluded.width, height=excluded.height, engine=excluded.engine"
    ).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(1, id).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(2, thumbnail_url).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(3, image_url).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(4, source_page).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(5, title).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(6, width.map(|w| w as i64)).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(7, height.map(|h| h as i64)).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(8, engine).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.next().map_err(|e| SearchError::Other(format!("{}", e)))?;
    Ok(())
}

/// Adiciona uma imagem aos favoritos.
pub fn add_favorite(image_id: &str) -> Result<(), SearchError> {
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut stmt = conn.prepare("INSERT OR IGNORE INTO favorites (image_id) VALUES (?)")
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(1, image_id).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.next().map_err(|e| SearchError::Other(format!("{}", e)))?;
    Ok(())
}

/// Remove uma imagem dos favoritos.
pub fn remove_favorite(image_id: &str) -> Result<(), SearchError> {
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut stmt = conn.prepare("DELETE FROM favorites WHERE image_id = ?")
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(1, image_id).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.next().map_err(|e| SearchError::Other(format!("{}", e)))?;
    Ok(())
}

/// Verifica se uma imagem é favorita.
pub fn is_favorite(image_id: &str) -> Result<bool, SearchError> {
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut stmt = conn.prepare("SELECT 1 FROM favorites WHERE image_id = ? LIMIT 1")
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(1, image_id).map_err(|e| SearchError::Other(format!("{}", e)))?;
    Ok(stmt.next().map_err(|e| SearchError::Other(format!("{}", e)))? == sqlite::State::Row)
}

/// Cria uma coleção.
pub fn create_collection(id: &str, name: &str, is_hidden: bool, is_protected: bool) -> Result<(), SearchError> {
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut stmt = conn.prepare("INSERT INTO collections (id, name, is_hidden, is_protected) VALUES (?, ?, ?, ?)"
    ).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(1, id).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(2, name).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(3, if is_hidden { 1i64 } else { 0i64 }).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(4, if is_protected { 1i64 } else { 0i64 }).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.next().map_err(|e| SearchError::Other(format!("{}", e)))?;
    Ok(())
}

/// Lista todas as coleções (id, name, is_hidden, is_protected).
pub fn list_collections() -> Result<Vec<(String, String, bool, bool)>, SearchError> {
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut stmt = conn.prepare("SELECT id, name, is_hidden, is_protected FROM collections ORDER BY name")
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut out = Vec::new();
    while let Ok(sqlite::State::Row) = stmt.next() {
        let id: String = stmt.read(0).unwrap_or_default();
        let name: String = stmt.read(1).unwrap_or_default();
        let hidden: i64 = stmt.read(2).unwrap_or(0);
        let protected: i64 = stmt.read(3).unwrap_or(0);
        out.push((id, name, hidden != 0, protected != 0));
    }
    Ok(out)
}

/// Lista os image_ids de uma coleção.
pub fn list_collection_items(collection_id: &str) -> Result<Vec<String>, SearchError> {
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut stmt = conn.prepare("SELECT image_id FROM collection_items WHERE collection_id = ?")
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(1, collection_id).map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut out = Vec::new();
    while let Ok(sqlite::State::Row) = stmt.next() {
        let id: String = stmt.read(0).unwrap_or_default();
        out.push(id);
    }
    Ok(out)
}

/// Adiciona uma imagem a uma coleção.
pub fn add_to_collection(collection_id: &str, image_id: &str) -> Result<(), SearchError> {
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut stmt = conn.prepare("INSERT OR IGNORE INTO collection_items (collection_id, image_id) VALUES (?, ?)"
    ).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(1, collection_id).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(2, image_id).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.next().map_err(|e| SearchError::Other(format!("{}", e)))?;
    Ok(())
}

/// Registra um termo no histórico.
pub fn add_search_history(query: &str, filters: Option<&str>, engines: Option<&str>) -> Result<(), SearchError> {
    let conn = sqlite::open(db_path())
        .map_err(|e| SearchError::Other(format!("{}", e)))?;
    let mut stmt = conn.prepare("INSERT INTO search_history (query, filters, engines) VALUES (?, ?, ?)"
    ).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(1, query).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(2, filters).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.bind(3, engines).map_err(|e| SearchError::Other(format!("{}", e)))?;
    stmt.next().map_err(|e| SearchError::Other(format!("{}", e)))?;
    Ok(())
}
