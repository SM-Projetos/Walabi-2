//! Implementações dos mecanismos de busca Yandex e Bing.
//!
//! Realiza requisições HTTP públicas e extrai resultados via HTML.
//! Este é o maior risco técnico do projeto: a estabilidade do scraping
//! depende da estrutura das páginas dos mecanismos, que pode mudar a
//! qualquer momento.

use crate::core::models::{
    EngineCapabilities, ImageResult, SearchEngine, SearchError, SearchFilters, SearchResponse,
};
use reqwest::Client;
use select::document::Document;
use select::predicate::{Class, Name};
use std::pin::Pin;
use std::time::Duration;

const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

type SearchFuture = Pin<
    Box<dyn std::future::Future<Output = Result<SearchResponse, SearchError>> + Send>,
>;

/// Constrói um `Client` compartilhado com timeouts e limite de conexões.
pub fn build_client() -> Result<Client, SearchError> {
    Ok(Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(5)
        .build()?)
}

/// Extrai a URL absoluta a partir de uma possível URL relativa.
fn normalize_url(base: &str, maybe_url: &str) -> Option<String> {
    if maybe_url.is_empty() || maybe_url.starts_with("data:") {
        return None;
    }
    let base_url = match url::Url::parse(base) {
        Ok(u) => u,
        Err(_) => return None,
    };
    if let Ok(u) = url::Url::parse(maybe_url) {
        return Some(u.to_string());
    }
    base_url.join(maybe_url).ok().map(|u| u.to_string())
}

/// Extrai um campo simples de um objeto JSON miniatura (ex: m:{"murl":"..."}).
fn extract_json_field(json: &str, field: &str) -> Option<String> {
    let pattern = format!("\"{}\"", field);
    let start = json.find(&pattern)?;
    let start = start + pattern.len();
    let rest = &json[start..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    if !after_colon.starts_with('"') {
        return None;
    }
    let rest = &after_colon[1..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Mecanismo Yandex Images.
pub struct YandexEngine {
    client: Client,
}

impl YandexEngine {
    pub fn new() -> Result<Self, SearchError> {
        Ok(Self { client: build_client()? })
    }

    const BASE_URL: &'static str = "https://yandex.ru/images/search";

    fn build_search_url(&self, query: &str, page: usize, filters: &SearchFilters) -> String {
        let mut url = format!(
            "{}?text={}&p={}",
            Self::BASE_URL,
            urlencoding::encode(query),
            page
        );
        // Parâmetros reais de filtro do Yandex Images:
        // isize=large|medium|small, icolor=<cor|gray>, type=photo|clipart|lineart,
        // family=yes (SafeSearch/filtro familiar).
        if let Some(sz) = &filters.size {
            url.push_str(&format!("&isize={}", urlencoding::encode(sz)));
        }
        if let Some(color) = &filters.color {
            url.push_str(&format!("&icolor={}", urlencoding::encode(color)));
        }
        if let Some(t) = &filters.image_type {
            url.push_str(&format!("&type={}", urlencoding::encode(t)));
        }
        if let Some(safe) = &filters.safe_search {
            // Yandex Images: family=yes ativa o filtro familiar (SafeSearch).
            // Não há distinção técnica entre moderado e estrito via HTTP puro;
            // ambos enviam family=yes. Apenas "off" omite o parâmetro.
            if safe != "off" {
                url.push_str("&family=yes");
            }
        }
        url
    }

    fn parse_results(&self, html: &str) -> Result<Vec<ImageResult>, SearchError> {
        let mut results = Vec::new();

        // Yandex agora embute os dados em JSON dentro do HTML.
        // Extrair miniaturas: "thumb":{"url":"..."
        // Extrair originais: "origUrl":"..."
        let mut thumbs: Vec<String> = Vec::new();
        let mut origs: Vec<String> = Vec::new();
        let mut titles: Vec<String> = Vec::new();

        // Coletar todas as URLs de miniatura
        let mut search_pos = 0;
        let thumb_marker = "&quot;thumb&quot;:{&quot;url&quot;:&quot;";
        while let Some(idx) = html[search_pos..].find(thumb_marker) {
            let abs = search_pos + idx + thumb_marker.len();
            if let Some(end) = html[abs..].find("&quot;") {
                let mut url = html[abs..abs + end].to_string();
                url = url.replace("&amp;", "&");
                thumbs.push(url);
                search_pos = abs + end;
            } else {
                break;
            }
        }

        // Coletar todas as URLs originais.
        // Na busca normal os itens trazem "origUrl"; na pesquisa reversa
        // (cbirSites) a URL original fica em "originalImage":{"url":"..."}.
        search_pos = 0;
        let orig_marker = "&quot;origUrl&quot;:&quot;";
        while let Some(idx) = html[search_pos..].find(orig_marker) {
            let abs = search_pos + idx + orig_marker.len();
            if let Some(end) = html[abs..].find("&quot;") {
                let mut url = html[abs..abs + end].to_string();
                url = url.replace("&amp;", "&");
                url = url.replace("\\u0026", "&");
                origs.push(url);
                search_pos = abs + end;
            } else {
                break;
            }
        }
        if origs.is_empty() {
            search_pos = 0;
            let orig_img_marker = "&quot;originalImage&quot;:{&quot;url&quot;:&quot;";
            while let Some(idx) = html[search_pos..].find(orig_img_marker) {
                let abs = search_pos + idx + orig_img_marker.len();
                if let Some(end) = html[abs..].find("&quot;") {
                    let mut url = html[abs..abs + end].to_string();
                    url = url.replace("&amp;", "&");
                    url = url.replace("\\u0026", "&");
                    origs.push(url);
                    search_pos = abs + end;
                } else {
                    break;
                }
            }
        }

        // Coletar títulos (alt)
        search_pos = 0;
        let alt_marker = "&quot;alt&quot;:&quot;";
        while let Some(idx) = html[search_pos..].find(alt_marker) {
            let abs = search_pos + idx + alt_marker.len();
            if let Some(end) = html[abs..].find("&quot;") {
                let t = html[abs..abs + end].to_string();
                titles.push(t);
                search_pos = abs + end;
            } else {
                break;
            }
        }

        let count = thumbs.len().max(origs.len());
        for i in 0..count {
            let thumb = thumbs.get(i).cloned();
            let orig = origs.get(i).cloned();
            let title = titles.get(i).cloned();

            let thumbnail_url = thumb.map(|s| {
                if s.starts_with("//") {
                    format!("https:{}", s)
                } else {
                    s
                }
            });
            let image_url = orig.map(|s| {
                if s.starts_with("//") {
                    format!("https:{}", s)
                } else {
                    s
                }
            });

            if thumbnail_url.is_none() && image_url.is_none() {
                continue;
            }

            let stable_key = image_url
                .as_deref()
                .or(thumbnail_url.as_deref())
                .unwrap_or("");
            results.push(ImageResult {
                id: crate::core::models::url_id(&format!("yandex:{}", stable_key)),
                thumbnail_url,
                image_url,
                source_page: None,
                width: None,
                height: None,
                title: if title.as_ref().map(|t| t.is_empty()).unwrap_or(true) {
                    None
                } else {
                    title
                },
                engine: "yandex".to_string(),
            });
        }

        Ok(results)
    }
}

impl Default for YandexEngine {
    fn default() -> Self {
        Self::new().expect("falha ao criar YandexEngine")
    }
}

impl SearchEngine for YandexEngine {
    fn id(&self) -> &str {
        "yandex"
    }

    fn name(&self) -> &str {
        "Yandex Images"
    }

    fn color(&self) -> &str {
        "#FFCC00"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            reverse_search: true,
            filters_size: true,
            filters_color: true,
            filters_type: true,
            safe_search: true,
            pagination: true,
        }
    }

    fn search(
        &self,
        query: &str,
        page: usize,
        filters: &SearchFilters,
    ) -> SearchFuture {
        let client = self.client.clone();
        let url = self.build_search_url(query, page, filters);
        Box::pin(async move {
            let resp = client.get(&url).send().await.map_err(SearchError::Network)?;
            let status = resp.status();
            if status.is_client_error() || status.is_server_error() {
                if status.as_u16() == 429 {
                    return Err(SearchError::RateLimit);
                }
                return Err(SearchError::Other(format!(
                    "Yandex respondeu HTTP {}",
                    status
                )));
            }
            let html = resp.text().await.map_err(SearchError::Network)?;
            let engine = YandexEngine { client };
            let results = engine.parse_results(&html)?;
            let has_more = !results.is_empty();
            Ok(SearchResponse {
                results,
                total: None,
                page,
                has_more,
            })
        }) 
    }

    fn reverse_search_by_url(
        &self,
        image_url: &str,
    ) -> SearchFuture {
        let client = self.client.clone();
        let base = Self::BASE_URL.to_string();
        let encoded = urlencoding::encode(image_url).to_string();
        Box::pin(async move {
            let url = format!("{}?rpt=imageview&url={}", base, encoded);
            let resp = client.get(&url).send().await.map_err(SearchError::Network)?;
            let html = resp.text().await.map_err(SearchError::Network)?;
            let engine = YandexEngine { client };
            let results = engine.parse_results(&html)?;
            let has_more = !results.is_empty();
            Ok(SearchResponse {
                results,
                total: None,
                page: 1,
                has_more,
            })
        }) 
    }

    fn reverse_search_by_file(
        &self,
        _file_bytes: &[u8],
        _mime_type: &str,
    ) -> SearchFuture {
        Box::pin(async move { Err(SearchError::Unsupported) }) as SearchFuture
    }
}

/// Mecanismo Bing Images.
pub struct BingEngine {
    client: Client,
}

impl BingEngine {
    pub fn new() -> Result<Self, SearchError> {
        Ok(Self { client: build_client()? })
    }

    const BASE_URL: &'static str = "https://www.bing.com/images/search";

    fn build_search_url(&self, query: &str, page: usize, filters: &SearchFilters) -> String {
        let first = 1 + (page * 35);
        let mut url = format!(
            "{}?q={}&first={}",
            Self::BASE_URL,
            urlencoding::encode(query),
            first
        );
        // Parâmetros reais de filtro do Bing Images:
        // qft=+filterui:imagesize-{large|medium|small},
        // qft=+filterui:color2-{color|bw},
        // qft=+filterui:photo-{photo|clipart|linedrawing|animatedgif},
        // adlt=strict|off (SafeSearch).
        let mut qft = String::new();
        if let Some(sz) = &filters.size {
            qft.push_str(&format!("+filterui:imagesize-{}", sz));
        }
        if let Some(color) = &filters.color {
            let bing_color = match color.as_str() {
                "color" => Some("color"),
                "gray" => Some("bw"),
                _ => None,
            };
            if let Some(c) = bing_color {
                qft.push_str(&format!("+filterui:color2-{}", c));
            }
        }
        if let Some(t) = &filters.image_type {
            let bing_type = match t.as_str() {
                "photo" => Some("photo"),
                "clipart" => Some("clipart"),
                "lineart" => Some("linedrawing"),
                "gif" | "animatedgif" => Some("animatedgif"),
                _ => None,
            };
            if let Some(t) = bing_type {
                qft.push_str(&format!("+filterui:photo-{}", t));
            }
        }
        if !qft.is_empty() {
            url.push_str(&format!("&qft={}", urlencoding::encode(&qft)));
        }
        if let Some(safe) = &filters.safe_search {
            let adlt = match safe.as_str() {
                "off" => "off",
                "moderate" => "moderate",
                _ => "strict",
            };
            url.push_str(&format!("&adlt={}", adlt));
        }
        url
    }

    fn parse_results(&self, html: &str) -> Result<Vec<ImageResult>, SearchError> {
        let document = Document::from(html);
        let mut results = Vec::new();

        for node in document.find(Class("iusc")) {
            let m_attr = node.attr("m").unwrap_or("{}");
            let murl = extract_json_field(m_attr, "murl");
            let turl = extract_json_field(m_attr, "turl");
            let title = extract_json_field(m_attr, "title");

            let thumbnail_url = turl
                .or_else(|| murl.clone())
                .and_then(|s| normalize_url(Self::BASE_URL, &s));
            let image_url = murl.and_then(|s| normalize_url(Self::BASE_URL, &s));

            if thumbnail_url.is_none() && image_url.is_none() {
                continue;
            }

            let stable_key = image_url
                .as_deref()
                .or(thumbnail_url.as_deref())
                .unwrap_or("");
            let id = crate::core::models::url_id(&format!("bing:{}", stable_key));

            results.push(ImageResult {
                id,
                thumbnail_url,
                image_url,
                source_page: None,
                width: None,
                height: None,
                title: if title.as_ref().map(|t| t.is_empty()).unwrap_or(true) {
                    None
                } else {
                    title
                },
                engine: "bing".to_string(),
            });
        }

        Ok(results)
    }
}

impl Default for BingEngine {
    fn default() -> Self {
        Self::new().expect("falha ao criar BingEngine")
    }
}

impl SearchEngine for BingEngine {
    fn id(&self) -> &str {
        "bing"
    }

    fn name(&self) -> &str {
        "Bing Images"
    }

    fn color(&self) -> &str {
        "#00A1F1"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            // A pesquisa reversa por URL do Bing redireciona para uma página
            // de pesquisa visual dependente de JavaScript; ainda não há
            // extração confiável de resultados por HTTP puro.
            reverse_search: false,
            filters_size: true,
            filters_color: true,
            filters_type: true,
            safe_search: true,
            pagination: true,
        }
    }

    fn search(
        &self,
        query: &str,
        page: usize,
        filters: &SearchFilters,
    ) -> SearchFuture {
        let client = self.client.clone();
        let url = self.build_search_url(query, page, filters);
        Box::pin(async move {
            let resp = client.get(&url).send().await.map_err(SearchError::Network)?;
            let status = resp.status();
            if status.is_client_error() || status.is_server_error() {
                if status.as_u16() == 429 {
                    return Err(SearchError::RateLimit);
                }
                return Err(SearchError::Other(format!(
                    "Bing respondeu HTTP {}",
                    status
                )));
            }
            let html = resp.text().await.map_err(SearchError::Network)?;
            let engine = BingEngine { client };
            let results = engine.parse_results(&html)?;
            let has_more = !results.is_empty();
            Ok(SearchResponse {
                results,
                total: None,
                page,
                has_more,
            })
        }) 
    }

    fn reverse_search_by_url(
        &self,
        _image_url: &str,
    ) -> SearchFuture {
        Box::pin(async move { Err(SearchError::Unsupported) }) as SearchFuture
    }

    fn reverse_search_by_file(
        &self,
        _file_bytes: &[u8],
        _mime_type: &str,
    ) -> SearchFuture {
        Box::pin(async move { Err(SearchError::Unsupported) }) as SearchFuture
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yandex_url_applies_filters() {
        let engine = YandexEngine::new().unwrap();
        let filters = SearchFilters {
            size: Some("large".into()),
            color: Some("color".into()),
            image_type: Some("photo".into()),
            safe_search: Some("strict".into()),
        };
        let url = engine.build_search_url("gato", 0, &filters);
        assert!(url.contains("text=gato"));
        assert!(url.contains("isize=large"), "url={url}");
        assert!(url.contains("icolor=color"), "url={url}");
        assert!(url.contains("type=photo"), "url={url}");
        assert!(url.contains("family=yes"), "url={url}");
    }

    #[test]
    fn yandex_url_omits_family_when_safe_search_off() {
        let engine = YandexEngine::new().unwrap();
        let filters = SearchFilters {
            safe_search: Some("off".into()),
            ..Default::default()
        };
        let url = engine.build_search_url("gato", 0, &filters);
        assert!(!url.contains("family="), "url={url}");
    }

    #[test]
    fn bing_url_applies_filters() {
        let engine = BingEngine::new().unwrap();
        let filters = SearchFilters {
            size: Some("large".into()),
            color: Some("gray".into()),
            image_type: Some("lineart".into()),
            safe_search: Some("strict".into()),
        };
        let url = engine.build_search_url("gato", 0, &filters);
        assert!(url.contains("q=gato"), "url={url}");
        assert!(url.contains("filterui%3Aimagesize-large"), "url={url}");
        assert!(url.contains("color2-bw"), "url={url}");
        assert!(url.contains("photo-linedrawing"), "url={url}");
        assert!(url.contains("adlt=strict"), "url={url}");
    }

    #[test]
    fn bing_url_without_filters_and_safe_search_off() {
        let engine = BingEngine::new().unwrap();
        let url = engine.build_search_url("gato", 0, &SearchFilters::default());
        assert!(url.contains("first=1"), "url={url}");
        assert!(!url.contains("qft="), "url={url}");
        assert!(!url.contains("adlt="), "url={url}");

        let filters = SearchFilters {
            safe_search: Some("off".into()),
            ..Default::default()
        };
        let url = engine.build_search_url("gato", 0, &filters);
        assert!(url.contains("adlt=off"), "url={url}");
    }

    #[test]
    fn yandex_url_safe_search_moderate_adds_family() {
        let engine = YandexEngine::new().unwrap();
        let filters = SearchFilters {
            safe_search: Some("moderate".into()),
            ..Default::default()
        };
        let url = engine.build_search_url("gato", 0, &filters);
        assert!(url.contains("family=yes"), "url={url}");
    }

    #[test]
    fn bing_url_safe_search_moderate_uses_adlt_moderate() {
        let engine = BingEngine::new().unwrap();
        let filters = SearchFilters {
            safe_search: Some("moderate".into()),
            ..Default::default()
        };
        let url = engine.build_search_url("gato", 0, &filters);
        assert!(url.contains("adlt=moderate"), "url={url}");
    }

    #[test]
    fn yandex_reverse_uses_original_image_urls() {
        let engine = YandexEngine::new().unwrap();
        let html = r#"{"title":"&quot;x&quot;"
            &quot;thumb&quot;:{&quot;url&quot;:&quot;//avatars.mds.yandex.net/i?id=abc&amp;w=296&quot;}
            &quot;originalImage&quot;:{&quot;url&quot;:&quot;https://site.example/foto.jpg&quot;}
            &quot;thumb&quot;:{&quot;url&quot;:&quot;https://thumb.example/t2.jpg&quot;}
            &quot;originalImage&quot;:{&quot;url&quot;:&quot;https://site.example/foto2.jpg&quot;}"#;
        let results = engine.parse_results(html).unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].image_url.as_deref(), Some("https://site.example/foto.jpg"));
        assert_eq!(
            results[0].thumbnail_url.as_deref(),
            Some("https://avatars.mds.yandex.net/i?id=abc&w=296")
        );
        assert_eq!(results[1].image_url.as_deref(), Some("https://site.example/foto2.jpg"));
        assert_ne!(results[0].id, results[1].id);
    }
}
