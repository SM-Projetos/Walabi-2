//! Modelo de resultado de imagem e trait comum para mecanismos de busca.
//!
//! Cada mecanismo de busca deve implementar o trait `SearchEngine`, que
//! fornece `id()`, `search()` e `reverse_search()`. Os resultados são
//! normalizados na estrutura `ImageResult`.

use std::pin::Pin;

use serde::{Deserialize, Serialize};
use url::Url;

/// Resultado de imagem normalizado, comum a todos os mecanismos.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageResult {
    /// Identificador único do resultado (gerado pelo mecanismo ou derivado da URL).
    pub id: String,
    /// URL da miniatura usada na grade.
    pub thumbnail_url: Option<String>,
    /// URL da imagem original ou da maior versão disponível (opcional).
    pub image_url: Option<String>,
    /// Página de origem do resultado (opcional).
    pub source_page: Option<String>,
    /// Largura da imagem, quando disponível.
    pub width: Option<u32>,
    /// Altura da imagem, quando disponível.
    pub height: Option<u32>,
    /// Título ou descrição da imagem, quando disponível.
    pub title: Option<String>,
    /// Mecanismo de origem.
    pub engine: String,
}

/// Capacidades que um mecanismo pode ou não suportar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineCapabilities {
    pub reverse_search: bool,
    pub filters_size: bool,
    pub filters_color: bool,
    pub filters_type: bool,
    pub safe_search: bool,
    pub pagination: bool,
}

/// Resultado de uma pesquisa de um mecanismo.
#[derive(Debug, Clone)]
pub struct SearchResponse {
    pub results: Vec<ImageResult>,
    pub total: Option<usize>,
    pub page: usize,
    pub has_more: bool,
}

/// Erros de busca.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error("erro de rede: {0}")]
    Network(#[from] reqwest::Error),
    #[error("erro de parsing: {0}")]
    Parse(String),
    #[error("mecanismo não suporta esta operação")]
    Unsupported,
    #[error("rate limit atingido")]
    RateLimit,
    #[error("timeout")]
    Timeout,
    #[error("outro erro: {0}")]
    Other(String),
}

/// Trait comum para mecanismos de busca de imagens.
///
/// Os métodos assíncronos retornam `Box<dyn Future>` para que o trait
/// seja objeto-seguro (dyn compat), permitindo `Vec<Arc<dyn SearchEngine>>`.
pub trait SearchEngine: Send + Sync {
    /// Identificador curto do mecanismo (ex: "yandex", "bing").
    fn id(&self) -> &str;

    /// Nome amigável do mecanismo.
    fn name(&self) -> &str;

    /// Cor de identificação visual do mecanismo (hex).
    fn color(&self) -> &str;

    /// Capacidades suportadas por este mecanismo.
    fn capabilities(&self) -> EngineCapabilities;

    /// Executa uma pesquisa de imagens.
    fn search(
        &self,
        query: &str,
        page: usize,
        filters: &SearchFilters,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<SearchResponse, SearchError>> + Send>>;

    /// Executa uma pesquisa reversa por URL pública.
    fn reverse_search_by_url(
        &self,
        image_url: &str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<SearchResponse, SearchError>> + Send>>;

    /// Executa uma pesquisa reversa por arquivo local (bytes da imagem).
    fn reverse_search_by_file(
        &self,
        file_bytes: &[u8],
        mime_type: &str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<SearchResponse, SearchError>> + Send>>;
}

/// Filtros compartilhados entre os mecanismos.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchFilters {
    pub size: Option<String>,
    pub color: Option<String>,
    pub image_type: Option<String>,
    pub safe_search: Option<String>,
}

/// Resolve e valida uma URL, retornando Option<Url>.
pub fn resolve_url(url_str: &str) -> Option<Url> {
    Url::parse(url_str).ok()
}

/// Extrai um identificador estável de uma URL (hash simples).
pub fn url_id(url: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}
