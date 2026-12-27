//! Orquestração de busca concorrente do Walabi.
//!
//! Executa pesquisas simultâneas em múltiplos mecanismos usando
//! `tokio::task::JoinSet`, coletando resultados à medida que cada
//! mecanismo responde, sem bloquear os outros.

use crate::core::models::{
    EngineCapabilities, SearchEngine, SearchError, SearchFilters, SearchResponse,
};
use crate::core::search_engine::{build_client, DuckDuckEngine, GoogleEngine, YandexEngine};
use std::sync::Arc;
use tokio::task::JoinSet;

/// Lista de mecanismos de busca disponíveis.
pub fn available_engines() -> Vec<Arc<dyn SearchEngine>> {
    vec![
        Arc::new(YandexEngine::new().expect("falha ao criar YandexEngine")),
        Arc::new(GoogleEngine::new().expect("falha ao criar GoogleEngine")),
        Arc::new(DuckDuckEngine::new().expect("falha ao criar DuckDuckEngine")),
    ]
}

/// Retorna um `Client` HTTP compartilhado (reutilização de conexões).
pub fn http_client() -> Result<reqwest::Client, SearchError> {
    build_client()
}

/// Executa uma pesquisa simultânea em todos os mecanismos disponíveis.
///
/// Cada mecanismo é consultado em paralelo. Os resultados são coletados
/// à medida que cada mecanismo responde, sem bloquear os outros.
pub async fn search_all(
    engines: &[Arc<dyn SearchEngine>],
    query: &str,
    page: usize,
    filters: &SearchFilters,
) -> Vec<(String, Result<SearchResponse, SearchError>)> {
    let mut set = JoinSet::new();

    for engine in engines {
        let engine = Arc::clone(engine);
        let query = query.to_string();
        let filters = filters.clone();
        set.spawn(async move {
            let id = engine.id().to_string();
            let result = engine.search(&query, page, &filters).await;
            (id, result)
        });
    }

    let mut out = Vec::new();
    while let Some(result) = set.join_next().await {
        if let Ok(item) = result {
            out.push(item);
        }
    }
    out
}

/// Executa uma pesquisa reversa simultânea por URL em todos os mecanismos.
pub async fn reverse_search_all_by_url(
    engines: &[Arc<dyn SearchEngine>],
    image_url: &str,
) -> Vec<(String, Result<SearchResponse, SearchError>)> {
    let mut set = JoinSet::new();

    for engine in engines {
        let engine = Arc::clone(engine);
        let image_url = image_url.to_string();
        set.spawn(async move {
            let id = engine.id().to_string();
            let result = engine.reverse_search_by_url(&image_url).await;
            (id, result)
        });
    }

    let mut out = Vec::new();
    while let Some(result) = set.join_next().await {
        if let Ok(item) = result {
            out.push(item);
        }
    }
    out
}

/// Retorna os mecanismos que suportam pesquisa reversa.
pub fn engines_with_reverse(engines: &[Arc<dyn SearchEngine>]) -> Vec<Arc<dyn SearchEngine>> {
    engines
        .iter()
        .filter(|e| e.capabilities().reverse_search)
        .cloned()
        .collect()
}

/// Retorna as capacidades de cada mecanismo para exibição na interface.
pub fn engine_capabilities(engines: &[Arc<dyn SearchEngine>]) -> Vec<(String, EngineCapabilities)> {
    engines
        .iter()
        .map(|e| (e.id().to_string(), e.capabilities()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn available_engines_returns_three() {
        let engines = available_engines();
        assert_eq!(engines.len(), 3);
        let ids: Vec<&str> = engines.iter().map(|e| e.id()).collect();
        assert!(ids.contains(&"yandex"));
        assert!(ids.contains(&"google"));
        assert!(ids.contains(&"duckduckgo"));
    }

    #[test]
    fn engine_capabilities_reverse() {
        let engines = available_engines();
        let with_reverse: Vec<String> = engines_with_reverse(&engines)
            .iter()
            .map(|e| e.id().to_string())
            .collect();
        // Apenas Yandex suporta reverso por URL entre os mecanismos atuais
        assert_eq!(with_reverse, vec!["yandex"]);
    }
}
