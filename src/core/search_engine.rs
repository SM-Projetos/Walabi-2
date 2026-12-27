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

/// Mecanismo DuckDuckGo Images.
pub struct DuckDuckEngine {
    client: Client,
}

impl DuckDuckEngine {
    pub fn new() -> Result<Self, SearchError> {
        Ok(Self { client: build_client()? })
    }

    const BASE_URL: &'static str = "https://lite.duckduckgo.com/i/";

    fn build_search_url(&self, query: &str, page: usize, filters: &SearchFilters) -> String {
        let mut url = format!(
            "{}?q={}&df=&ia=images&o=json&kl=br-mozilla&s={}",
            Self::BASE_URL,
            urlencoding::encode(query),
            page * 32
        );
        // Parâmetros de filtro
        if let Some(sz) = &filters.size {
            url.push_str(&format!("&sz={}", urlencoding::encode(sz)));
        }
        if let Some(color) = &filters.color {
            // DuckDuckGo usa 'medium' para color, 'large' para gray
            let cc = match color.as_str() {
                "color" => "medium",
                "gray" => "large",
                _ => "medium",
            };
            url.push_str(&format!("&fc={}", cc));
        }
        if let Some(t) = &filters.image_type {
            // Mapeamento simplificado
            let tt = match t.as_str() {
                "photo" => "photo",
                "clipart" => "clipart",
                "lineart" => "linedrawing",
                _ => "photo",
            };
            url.push_str(&format!("&ft={}", tt));
        }
        url
    }

    fn parse_results(&self, html: &str) -> Result<Vec<ImageResult>, SearchError> {
        let mut results = Vec::new();

        // DuckDuckGo lite Images retorna JSON. Procura por "items":
        let items_marker = "\"items\":";
        if let Some(idx) = html.find(items_marker) {
            let items_start = idx + items_marker.len();
            let items_str = &html[items_start..];
            // O JSON pode ser um array de objetos. Vamos iterar procurando por { e }
            let mut search_pos = 0;
            while let Some(obj_start) = items_str[search_pos..].find("{") {
                let obj_pos = search_pos + obj_start;
                let obj_str = &items_str[obj_pos..];
                // Encontra o fechamento do objeto correspondente
                let mut depth = 0;
                let mut obj_end = 0;
                for (i, c) in obj_str.char_indices() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                obj_end = i;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if obj_end == 0 {
                    search_pos = obj_start + 1;
                    continue;
                }
                let obj_trimmed = &obj_str[..obj_end];

                // Extrair thumbnail, image e title
                let mut thumbnail_url: Option<String> = None;
                let mut image_url: Option<String> = None;
                let mut title: Option<String> = None;

                // Extrair "thumbnail"
                if let Some(t_idx) = obj_trimmed.find("\"thumbnail\"") {
                    let t_val = &obj_trimmed[t_idx + "\"thumbnail\"".len()..];
                    let t_colon = t_val.find(':').ok_or(SearchError::Other("Formato inválido: thumbnail".to_string()))?;
                    let t_after = &t_val[t_colon + 1..];
                    let t_start = t_after.find('"').ok_or(SearchError::Other("Formato inválido: thumbnail".to_string()))?;
                    let t_end = t_after[t_start + 1..].find('"').ok_or(SearchError::Other("Formato inválido: thumbnail".to_string()))?;
                    thumbnail_url = Some(t_after[t_start + 1..t_start + t_end + 1].to_string());
                }

                // Extrair "image"
                if let Some(i_idx) = obj_trimmed.find("\"image\"") {
                    let i_val = &obj_trimmed[i_idx + "\"image\"".len()..];
                    let i_colon = i_val.find(':').ok_or(SearchError::Other("Formato inválido: image".to_string()))?;
                    let i_after = &i_val[i_colon + 1..];
                    let i_start = i_after.find('"').ok_or(SearchError::Other("Formato inválido: image".to_string()))?;
                    let i_end = i_after[i_start + 1..].find('"').ok_or(SearchError::Other("Formato inválido: image".to_string()))?;
                    image_url = Some(i_after[i_start + 1..i_start + i_end + 1].to_string());
                }

                // Extrair "title"
                if let Some(ti_idx) = obj_trimmed.find("\"title\"") {
                    let ti_val = &obj_trimmed[ti_idx + "\"title\"".len()..];
                    let ti_colon = ti_val.find(':').ok_or(SearchError::Other("Formato inválido: title".to_string()))?;
                    let ti_after = &ti_val[ti_colon + 1..];
                    let ti_start = ti_after.find('"').ok_or(SearchError::Other("Formato inválido: title".to_string()))?;
                    let ti_end = ti_after[ti_start + 1..].find('"').ok_or(SearchError::Other("Formato inválido: title".to_string()))?;
                    title = Some(ti_after[ti_start + 1..ti_start + ti_end + 1].to_string());
                }

                if thumbnail_url.is_some() || image_url.is_some() {
                    results.push(ImageResult {
                        id: crate::core::models::url_id(&format!(
                            "duckduck:{}",
                            image_url.as_deref().unwrap_or("")
                        )),
                        thumbnail_url,
                        image_url,
                        source_page: None,
                        width: None,
                        height: None,
                        title,
                        engine: "duckduckgo".to_string(),
                    });
                }
                search_pos = obj_start + 1;
            }
        }

        Ok(results)
    }
}

impl SearchEngine for DuckDuckEngine {
    fn id(&self) -> &str {
        "duckduckgo"
    }

    fn name(&self) -> &str {
        "DuckDuckGo Images"
    }

    fn color(&self) -> &str {
        "#C1C1E1"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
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
                    "DuckDuckGo respondeu HTTP {}",
                    status
                )));
            }
            let text = resp.text().await.map_err(SearchError::Network)?;
            let engine = DuckDuckEngine { client };
            let results = engine.parse_results(&text)?;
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
                origs.push(url);
                search_pos = abs + end;
            } else {
                break;
            }
        }

        // Coletar títulos
        search_pos = 0;
        let title_marker = "&quot;title&quot;:&quot;";
        while let Some(idx) = html[search_pos..].find(title_marker) {
            let abs = search_pos + idx + title_marker.len();
            if let Some(end) = html[abs..].find("&quot;") {
                let title = html[abs..abs + end].to_string().replace("&quot;", "\"");
                titles.push(title);
                search_pos = abs + end;
            } else {
                break;
            }
        }

        // Montar resultados
        let count = thumbs.len().max(origs.len()).max(titles.len());
        for i in 0..count {
            let mut result = ImageResult {
                id: String::new(),
                thumbnail_url: None,
                image_url: None,
                source_page: None,
                width: None,
                height: None,
                title: None,
                engine: "yandex".to_string(),
            };
            if i < thumbs.len() {
                result.thumbnail_url = Some(thumbs[i].clone());
            }
            if i < origs.len() {
                result.image_url = Some(origs[i].clone());
            }
            if i < titles.len() {
                result.title = Some(titles[i].clone());
            }
            if !result.thumbnail_url.is_none() || !result.image_url.is_none() {
                result.id = crate::core::models::url_id(&format!("yandex:{}", result.image_url.as_deref().unwrap_or("")));
                results.push(result);
            }
        }

        Ok(results)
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

impl Default for YandexEngine {
    fn default() -> Self {
        Self::new().expect("falha ao criar YandexEngine")
    }
}

impl Default for GoogleEngine {
    fn default() -> Self {
        Self::new().expect("falha ao criar GoogleEngine")
    }
}

/// Mecanismo Google Images.
///
/// Limitação conhecida: o Google responde à busca de imagens por HTTP puro
/// com redirecionamento (HTTP 302) para uma página que exige JavaScript.
/// O parser abaixo é um esforço best-effort sobre o HTML retornado; pode
/// não encontrar resultados. A capacidade de busca é declarada, mas a
/// disponibilidade real não é garantida — ver README.
pub struct GoogleEngine {
    client: Client,
}

impl GoogleEngine {
    pub fn new() -> Result<Self, SearchError> {
        Ok(Self { client: build_client()? })
    }

    const BASE_URL: &'static str = "https://www.google.com/search";

    fn build_search_url(&self, query: &str, page: usize, filters: &SearchFilters) -> String {
        // tbm=isch é o parâmetro de imagens; start pagina de 20 em 20.
        let mut url = format!(
            "{}?q={}&tbm=isch&start={}",
            Self::BASE_URL,
            urlencoding::encode(query),
            page * 20
        );
        // Filtros via tbs: isz:<l|m|i> (tamanho), ic:<color|gray> (cor),
        // itp:<photo|clipart|lineart> (tipo).
        let mut tbs = String::new();
        if let Some(sz) = &filters.size {
            let gsz = match sz.as_str() {
                "large" => Some("l"),
                "medium" => Some("m"),
                "small" | "icon" => Some("i"),
                _ => None,
            };
            if let Some(v) = gsz {
                tbs.push_str(&format!("isz:{}", v));
            }
        }
        if let Some(color) = &filters.color {
            if !tbs.is_empty() {
                tbs.push(',');
            }
            match color.as_str() {
                "color" => tbs.push_str("ic:color"),
                "gray" => tbs.push_str("ic:gray"),
                _ => {}
            }
        }
        if let Some(t) = &filters.image_type {
            if !tbs.is_empty() {
                tbs.push(',');
            }
            let gt = match t.as_str() {
                "photo" => Some("photo"),
                "clipart" => Some("clipart"),
                "lineart" => Some("lineart"),
                "gif" | "animatedgif" => Some("animatedgif"),
                _ => None,
            };
            if let Some(v) = gt {
                tbs.push_str(&format!("itp:{}", v));
            }
        }
        if !tbs.is_empty() {
            url.push_str(&format!("&tbs={}", urlencoding::encode(&tbs)));
        }
        // SafeSearch: &safe=off|active
        if let Some(safe) = &filters.safe_search {
            let s = if safe == "off" { "off" } else { "active" };
            url.push_str(&format!("&safe={}", s));
        }
        url
    }

    fn parse_results(&self, html: &str) -> Result<Vec<ImageResult>, SearchError> {
        // Google embute dados das imagens em JSON dentro de scripts
        // (AF_initDataCallback / atributos). Estratégia best-effort:
        // extrair pares de URLs http(s) que pareçam imagens diretas e
        // miniaturas do Google (encrypted-tbn0.gstatic.com).
        let mut results: Vec<ImageResult> = Vec::new();

        // Miniaturas hospedadas pelo Google (tbn).
        let thumb_marker = "\"https://encrypted-tbn";
        let mut thumbs: Vec<String> = Vec::new();
        let mut pos = 0;
        while let Some(idx) = html[pos..].find(thumb_marker) {
            let abs = pos + idx + 1; // pula a aspa
            if let Some(end) = html[abs..].find('"') {
                let url = html[abs..abs + end].replace("\\u003d", "=").replace("\\\"", "\"");
                if url.starts_with("https://") && !url.contains(' ') {
                    if !thumbs.contains(&url) {
                        thumbs.push(url);
                    }
                }
                pos = abs + end;
            } else {
                break;
            }
        }

        // Imagens originais: URLs diretas de imagem citadas no payload.
        let exts = [".jpg", ".jpeg", ".png", ".webp", ".gif"];
        let mut images: Vec<String> = Vec::new();
        for ext in exts {
            let mut pos = 0;
            while let Some(idx) = html[pos..].find("http") {
                let abs = pos + idx;
                if let Some(end) = html[abs..].find('"') {
                    let url = &html[abs..abs + end];
                    let lower = url.to_lowercase();
                    if url.starts_with("http") && !url.contains(' ') && !url.contains('\\')
                        && !url.contains("google.com") && !url.contains("gstatic.com")
                        && lower.contains(ext)
                        && !images.iter().any(|u| u == url)
                    {
                        images.push(url.to_string());
                    }
                    pos = abs + end;
                } else {
                    break;
                }
            }
        }

        let count = thumbs.len().max(images.len());
        for i in 0..count {
            let thumbnail_url = thumbs.get(i).cloned();
            let image_url = images.get(i).cloned();
            if thumbnail_url.is_none() && image_url.is_none() {
                continue;
            }
            let stable_key = image_url
                .clone()
                .or_else(|| thumbnail_url.clone())
                .unwrap_or_default();
            results.push(ImageResult {
                id: crate::core::models::url_id(&format!("google:{}", stable_key)),
                thumbnail_url,
                image_url,
                source_page: None,
                width: None,
                height: None,
                title: None,
                engine: "google".to_string(),
            });
        }

        Ok(results)
    }
}

impl SearchEngine for GoogleEngine {
    fn id(&self) -> &str {
        "google"
    }

    fn name(&self) -> &str {
        "Google Images"
    }

    fn color(&self) -> &str {
        "#4285F4"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            // Google exige JavaScript para renderizar resultados de imagens;
            // por HTTP puro frequentemente redireciona (302). A busca é
            // declarada como best-effort, sem garantia de resultados.
            // Pesquisa reversa não é suportada por HTTP puro.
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
                    "Google respondeu HTTP {}",
                    status
                )));
            }
            let html = resp.text().await.map_err(SearchError::Network)?;
            let engine = GoogleEngine { client };
            let results = engine.parse_results(&html)?;
            // Se o parser não encontrar nada, reporta honestamente
            // em vez de fingir sucesso com lista vazia.
            if results.is_empty() {
                return Err(SearchError::Other(
                    "Google não retornou resultados acessíveis por HTTP puro \
                     (página exige JavaScript). Consulte os outros mecanismos."
                        .to_string(),
                ));
            }
            let has_more = true;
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