use std::cell::RefCell;
use std::collections::HashSet;
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::Semaphore;

use slint::{ModelRc, SharedString, VecModel};

include!(concat!(env!("OUT_DIR"), "/main.rs"));

use walabi::core::database;
use walabi::core::download;
use walabi::core::models::{ImageResult, SearchEngine, SearchError, SearchFilters};
use walabi::core::search::{available_engines, engines_with_reverse, reverse_search_all_by_url};

const ENGINE_YANDEX: usize = 0;
const ENGINE_GOOGLE: usize = 1;
const ENGINE_DUCKDUCKGO: usize = 2;
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

/// Gera identificadores únicos para cada requisição (pesquisa, carregamento de
/// página, imagem original, pesquisa reversa). Respostas com id antigo são
/// descartadas para que resultados obsoletos não sobrescrevam os atuais.
static REQUEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_request_id() -> u64 {
    REQUEST_COUNTER.fetch_add(1, Ordering::SeqCst) + 1
}

struct UiItem {
    meta: ImageResult,
    thumb_bytes: Option<Vec<u8>>,
}

struct ExpansionState {
    meta: ImageResult,
    favorite: bool,
    favorite_busy: bool,
    original_request_id: u64,
    reverse_request_id: u64,
}

#[derive(Default)]
struct EngineState {
    results: Vec<UiItem>,
    query: String,
    filters: SearchFilters,
    last_page: usize,
    has_more: bool,
    loading: bool,
    error: Option<String>,
    request_id: u64,
    expansion: Option<ExpansionState>,
}

struct AppState {
    engines: [EngineState; 3],
    last_expanded: Option<usize>,
}

impl AppState {
    fn new() -> Self {
        Self {
            engines: [EngineState::default(), EngineState::default(), EngineState::default()],
            last_expanded: None,
        }
    }
}

type SharedState = Arc<Mutex<AppState>>;

struct DisplayImage {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

/// Converte os índices dos filtros da interface em `SearchFilters`.
fn filters_from_ui(w: &MainWindow) -> SearchFilters {
    let size = match w.get_filter_size_index() {
        1 => Some("large".to_string()),
        2 => Some("medium".to_string()),
        3 => Some("small".to_string()),
        _ => None,
    };
    let color = match w.get_filter_color_index() {
        1 => Some("color".to_string()),
        2 => Some("gray".to_string()),
        _ => None,
    };
    let image_type = match w.get_filter_type_index() {
        1 => Some("photo".to_string()),
        2 => Some("clipart".to_string()),
        3 => Some("lineart".to_string()),
        _ => None,
    };
    let safe_search = Some(if w.get_safe_search() {
        "strict".to_string()
    } else {
        "off".to_string()
    });

    SearchFilters {
        size,
        color,
        image_type,
        safe_search,
    }
}

fn user_error(err: &SearchError) -> String {
    match err {
        SearchError::Network(e) => format!("falha de rede: {}", e),
        SearchError::Parse(msg) => format!("resposta inválida do mecanismo: {}", msg),
        SearchError::Unsupported => "operação não suportada por este mecanismo".to_string(),
        SearchError::RateLimit => {
            "limite de requisições do mecanismo atingido; tente novamente em instantes".to_string()
        }
        SearchError::Timeout => "tempo limite esgotado ao consultar o mecanismo".to_string(),
        SearchError::Other(msg) => msg.clone(),
    }
}

fn color_for_engine_name(engine: &str) -> slint::Color {
    match engine {
        "yandex" => slint::Color::from_rgb_u8(255, 204, 0),
        "google" => slint::Color::from_rgb_u8(66, 133, 244),
        "duckduckgo" => slint::Color::from_rgb_u8(00, 171, 236),
        _ => slint::Color::from_rgb_u8(0, 161, 241)
    }
}

fn empty_results_model() -> ModelRc<SearchResult> {
    ModelRc::new(VecModel::<SearchResult>::from(Vec::new()))
}

thread_local! {
    /// Cache de miniaturas já decodificadas, usado apenas na thread da
    /// interface (slint::Image não é Send/Sync).
    static THUMB_CACHE: RefCell<std::collections::HashMap<String, slint::Image>> =
        RefCell::new(std::collections::HashMap::new());
}

fn thumb_image(id: &str, bytes: Option<&[u8]>) -> slint::Image {
    THUMB_CACHE.with(|cache| {
        if let Some(img) = cache.borrow().get(id) {
            return img.clone();
        }
        let img = bytes
            .and_then(|b| slint::Image::load_from_data(b, None).ok())
            .unwrap_or_default();
        cache.borrow_mut().insert(id.to_string(), img.clone());
        img
    })
}

fn clear_thumb_cache() {
    THUMB_CACHE.with(|cache| cache.borrow_mut().clear());
}

fn ui_item_to_result(item: &UiItem) -> SearchResult {
    SearchResult {
        id: item.meta.id.clone().into(),
        thumbnail: thumb_image(&item.meta.id, item.thumb_bytes.as_deref()),
        title: item.meta.title.clone().unwrap_or_default().into(),
        image_url: item.meta.image_url.clone().unwrap_or_default().into(),
        engine_color: color_for_engine_name(&item.meta.engine),
    }
}

// ---------- Helpers de propriedades por mecanismo ----------

fn set_engine_loading(w: &MainWindow, engine: usize, loading: bool) {
    match engine {
        ENGINE_YANDEX => w.set_yandex_loading(loading),
        ENGINE_GOOGLE => w.set_google_loading(loading),
        ENGINE_DUCKDUCKGO => w.set_duckduckgo_loading(loading),
        _ => {}
    }
}

fn set_engine_error(w: &MainWindow, engine: usize, msg: &str) {
    let msg: SharedString = msg.to_string().into();
    match engine {
        ENGINE_YANDEX => w.set_yandex_error(msg),
        ENGINE_GOOGLE => w.set_google_error(msg),
        ENGINE_DUCKDUCKGO => w.set_duckduckgo_error(msg),
        _ => {}
    }
}

fn set_engine_count(w: &MainWindow, engine: usize, count: i32) {
    match engine {
        ENGINE_YANDEX => w.set_yandex_count(count),
        ENGINE_GOOGLE => w.set_google_count(count),
        ENGINE_DUCKDUCKGO => w.set_duckduckgo_count(count),
        _ => {}
    }
}

fn set_engine_has_more(w: &MainWindow, engine: usize, has_more: bool) {
    match engine {
        ENGINE_YANDEX => w.set_yandex_has_more(has_more),
        ENGINE_GOOGLE => w.set_google_has_more(has_more),
        ENGINE_DUCKDUCKGO => w.set_duckduckgo_has_more(has_more),
        _ => {}
    }
}

/// Reseta a posição de controle de rolagem infinita de um mecanismo.
fn reset_scroll_load_pos(w: &MainWindow, engine: usize) {
    match engine {
        ENGINE_YANDEX => w.set_yandex_scroll_load_pos(0.0),
        ENGINE_GOOGLE => w.set_google_scroll_load_pos(0.0),
        ENGINE_DUCKDUCKGO => w.set_duckduckgo_scroll_load_pos(0.0),
        _ => {}
    }
}



fn set_column_models(
    w: &MainWindow,
    engine: usize,
    before: ModelRc<SearchResult>,
    after: ModelRc<SearchResult>,
) {
    if engine == ENGINE_YANDEX {
        w.set_yandex_results_before(before);
        w.set_yandex_results_after(after);
    } else {
        w.set_google_results_before(before);
        w.set_google_results_after(after);
    }
}

/// Reconstrói os modelos antes/depois da expansão para uma coluna, mantendo
/// a imagem expandida fora da grade e na posição original do resultado.
fn sync_column_models(w: &MainWindow, state: &SharedState, engine: usize) {
    let (before, after) = {
        let st = state.lock().unwrap();
        let eng = &st.engines[engine];
        let expanded_id = eng.expansion.as_ref().map(|e| e.meta.id.as_str());
        let split = expanded_id.and_then(|id| eng.results.iter().position(|r| r.meta.id == id));
        let (b, a): (&[UiItem], &[UiItem]) = match split {
            Some(idx) => (&eng.results[..idx], &eng.results[idx + 1..]),
            None => (&eng.results[..], &[]),
        };
        let before: Vec<SearchResult> = b.iter().map(ui_item_to_result).collect();
        let after: Vec<SearchResult> = a.iter().map(ui_item_to_result).collect();
        (before, after)
    };
    set_column_models(
        w,
        engine,
        ModelRc::new(VecModel::from(before)),
        ModelRc::new(VecModel::from(after)),
    );
}

fn set_expanded_header(
    w: &MainWindow,
    engine: usize,
    index: i32,
    title: &str,
    thumbnail: slint::Image,
) {
    let title: SharedString = title.to_string().into();
    if engine == ENGINE_YANDEX {
        w.set_expanded_yandex_index(index);
        w.set_expanded_yandex_title(title);
        w.set_expanded_yandex_thumbnail(thumbnail);
    } else {
        w.set_expanded_google_index(index);
        w.set_expanded_google_title(title);
        w.set_expanded_google_thumbnail(thumbnail);
    }
}

fn set_expanded_status(w: &MainWindow, engine: usize, msg: &str) {
    let msg: SharedString = msg.to_string().into();
    match engine {
        ENGINE_YANDEX => w.set_expanded_yandex_status(msg),
        ENGINE_GOOGLE => w.set_expanded_google_status(msg),
        ENGINE_DUCKDUCKGO => w.set_expanded_duckduckgo_status(msg),
        _ => {}
    }
}

fn set_expanded_favorite_ui(w: &MainWindow, engine: usize, favorite: bool) {
    match engine {
        ENGINE_YANDEX => w.set_expanded_yandex_favorite(favorite),
        ENGINE_GOOGLE => w.set_expanded_google_favorite(favorite),
        ENGINE_DUCKDUCKGO => w.set_expanded_duckduckgo_favorite(favorite),
        _ => {}
    }
}

fn set_expanded_image_loading(w: &MainWindow, engine: usize, loading: bool, note: &str) {
    let note: SharedString = note.to_string().into();
    match engine {
        ENGINE_YANDEX => {
            w.set_expanded_yandex_image_loading(loading);
            w.set_expanded_yandex_image_note(note);
        }
        ENGINE_GOOGLE => {
            w.set_expanded_google_image_loading(loading);
            w.set_expanded_google_image_note(note);
        }
        ENGINE_DUCKDUCKGO => {
            w.set_expanded_duckduckgo_image_loading(loading);
            w.set_expanded_duckduckgo_image_note(note);
        }
        _ => {}
    }
}

fn set_expanded_image_loaded(w: &MainWindow, engine: usize, image: slint::Image) {
    match engine {
        ENGINE_YANDEX => {
            w.set_expanded_yandex_image(image);
            w.set_expanded_yandex_image_loaded(true);
            w.set_expanded_yandex_image_loading(false);
            w.set_expanded_yandex_image_note("".into());
        }
        ENGINE_GOOGLE => {
            w.set_expanded_google_image(image);
            w.set_expanded_google_image_loaded(true);
            w.set_expanded_google_image_loading(false);
            w.set_expanded_google_image_note("".into());
        }
        ENGINE_DUCKDUCKGO => {
            w.set_expanded_duckduckgo_image(image);
            w.set_expanded_duckduckgo_image_loaded(true);
            w.set_expanded_duckduckgo_image_loading(false);
            w.set_expanded_duckduckgo_image_note("".into());
        }
        _ => {}
    }
}

fn set_reverse_loading(w: &MainWindow, engine: usize, loading: bool) {
    match engine {
        ENGINE_YANDEX => w.set_expanded_yandex_reverse_loading(loading),
        ENGINE_GOOGLE => w.set_expanded_google_reverse_loading(loading),
        ENGINE_DUCKDUCKGO => w.set_expanded_duckduckgo_reverse_loading(loading),
        _ => {}
    }
}

fn set_reverse_note(w: &MainWindow, engine: usize, note: &str) {
    let note: SharedString = note.to_string().into();
    match engine {
        ENGINE_YANDEX => w.set_expanded_yandex_reverse_note(note),
        ENGINE_GOOGLE => w.set_expanded_google_reverse_note(note),
        ENGINE_DUCKDUCKGO => w.set_expanded_duckduckgo_reverse_note(note),
        _ => {}
    }
}

fn set_reverse_results(w: &MainWindow, engine: usize, model: ModelRc<SearchResult>) {
    match engine {
        ENGINE_YANDEX => w.set_expanded_yandex_reverse_results(model),
        ENGINE_GOOGLE => w.set_expanded_google_reverse_results(model),
        ENGINE_DUCKDUCKGO => w.set_expanded_duckduckgo_reverse_results(model),
        _ => {}
    }
}

/// Limpa os detalhes da expansão (imagem original, favorito, status, reversa)
/// sem mexer no índice/título/miniatura definidos pelo Slint ao clicar.
fn reset_expansion_action_ui(w: &MainWindow, engine: usize, has_original: bool, favorite: bool) {
    set_expanded_image_loading(w, engine, has_original, if has_original {
        ""
    } else {
        "Imagem original não identificada; exibindo miniatura."
    });
    set_expanded_favorite_ui(w, engine, favorite);
    set_expanded_status(w, engine, "");
    set_reverse_loading(w, engine, false);
    set_reverse_note(w, engine, "");
    set_reverse_results(w, engine, empty_results_model());
    match engine {
        ENGINE_YANDEX => {
            w.set_expanded_yandex_image(slint::Image::default());
            w.set_expanded_yandex_image_loaded(false);
            w.set_expanded_yandex_has_original_url(has_original);
        }
        ENGINE_GOOGLE => {
            w.set_expanded_google_image(slint::Image::default());
            w.set_expanded_google_image_loaded(false);
            w.set_expanded_google_has_original_url(has_original);
        }
        ENGINE_DUCKDUCKGO => {
            w.set_expanded_duckduckgo_image(slint::Image::default());
            w.set_expanded_duckduckgo_image_loaded(false);
            w.set_expanded_duckduckgo_has_original_url(has_original);
        }
        _ => {}
    }
}

/// Fecha e limpa completamente a expansão de um mecanismo na interface.
fn clear_expansion_ui(w: &MainWindow, engine: usize) {
    reset_expansion_action_ui(w, engine, false, false);
    match engine {
        ENGINE_YANDEX => {
            w.set_expanded_yandex_index(-1);
            w.set_expanded_yandex_thumbnail(slint::Image::default());
            w.set_expanded_yandex_title("".into());
        }
        ENGINE_GOOGLE => {
            w.set_expanded_google_index(-1);
            w.set_expanded_google_thumbnail(slint::Image::default());
            w.set_expanded_google_title("".into());
        }
        ENGINE_DUCKDUCKGO => {
            w.set_expanded_duckduckgo_index(-1);
            w.set_expanded_duckduckgo_thumbnail(slint::Image::default());
            w.set_expanded_duckduckgo_title("".into());
        }
        _ => {}
    }
}

fn clear_expansion_state(state: &SharedState, engine: usize) {
    let mut st = state.lock().unwrap();
    st.engines[engine].expansion = None;
    if st.last_expanded == Some(engine) {
        st.last_expanded = if engine > 0 && st.engines[0].expansion.is_some() {
            Some(0)
        } else if engine < 2 && st.engines[2].expansion.is_some() {
            Some(2)
        } else if engine != 1 && st.engines[1].expansion.is_some() {
            Some(1)
        } else {
            None
        };
    }
}

// ---------- Download de miniaturas ----------

fn thumb_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Baixa miniaturas com concorrência limitada, preservando a ordem original.
async fn fetch_items(results: Vec<ImageResult>, existing_ids: HashSet<String>) -> Vec<UiItem> {
    let pending: Vec<ImageResult> = results
        .into_iter()
        .filter(|r| !existing_ids.contains(&r.id))
        .collect();
    if pending.is_empty() {
        return Vec::new();
    }

    let semaphore = Arc::new(Semaphore::new(8));
    let mut tasks = tokio::task::JoinSet::new();
    let total = pending.len();

    for (index, r) in pending.into_iter().enumerate() {
        let semaphore = Arc::clone(&semaphore);
        tasks.spawn(async move {
            let _permit = semaphore.acquire_owned().await.ok();
            let thumb_bytes = if let Some(url) = r.thumbnail_url.as_deref() {
                match thumb_client().get(url).send().await {
                    Ok(resp) if resp.status().is_success() => {
                        resp.bytes().await.ok().map(|b| b.to_vec())
                    }
                    _ => None,
                }
            } else {
                None
            };
            (index, UiItem { meta: r, thumb_bytes })
        });
    }

    let mut ordered: Vec<Option<UiItem>> = (0..total).map(|_| None).collect();
    while let Some(joined) = tasks.join_next().await {
        if let Ok((index, item)) = joined {
            ordered[index] = Some(item);
        }
    }
    ordered.into_iter().flatten().collect()
}

// ---------- Pesquisa por mecanismo ----------

fn spawn_engine_page(
    weak: slint::Weak<MainWindow>,
    state: SharedState,
    engine_idx: usize,
    engine: Arc<dyn SearchEngine>,
    request_id: u64,
    query: String,
    filters: SearchFilters,
    page: usize,
) {
    tokio::spawn(async move {
        let existing_ids: HashSet<String> = {
            let st = state.lock().unwrap();
            st.engines[engine_idx]
                .results
                .iter()
                .map(|r| r.meta.id.clone())
                .collect()
        };

        let outcome = match engine.search(&query, page, &filters).await {
            Err(e) => Err(user_error(&e)),
            Ok(resp) => {
                let has_more = resp.has_more && !resp.results.is_empty();
                let items = fetch_items(resp.results, existing_ids).await;
                Ok((items, has_more))
            }
        };

        let weak2 = weak.clone();
        let state2 = state.clone();
        let _ = slint::invoke_from_event_loop(move || {
            apply_engine_page(&weak2, &state2, engine_idx, request_id, page, outcome);
        });
    });
}

fn apply_engine_page(
    weak: &slint::Weak<MainWindow>,
    state: &SharedState,
    engine_idx: usize,
    request_id: u64,
    page: usize,
    outcome: Result<(Vec<UiItem>, bool), String>,
) {
    let Some(w) = weak.upgrade() else {
        return;
    };

    enum UiUpdate {
        Items { count: i32, has_more: bool },
        Error { message: String, count: i32, has_more: bool },
    }

    let update = {
        let mut st = state.lock().unwrap();
        let eng = &mut st.engines[engine_idx];
        if eng.request_id != request_id {
            return;
        }
        eng.loading = false;

        match outcome {
            Ok((items, has_more)) => {
                for item in items {
                    if eng.results.iter().any(|r| r.meta.id == item.meta.id) {
                        continue;
                    }
                    eng.results.push(item);
                }
                eng.last_page = page;
                eng.has_more = has_more;
                eng.error = None;
                UiUpdate::Items {
                    count: eng.results.len() as i32,
                    has_more,
                }
            }
            Err(message) => {
                eng.error = Some(message.clone());
                UiUpdate::Error {
                    message,
                    count: eng.results.len() as i32,
                    has_more: eng.has_more,
                }
            }
        }
    };

    match update {
        UiUpdate::Items { count, has_more } => {
            sync_column_models(&w, state, engine_idx);
            set_engine_loading(&w, engine_idx, false);
            set_engine_error(&w, engine_idx, "");
            set_engine_count(&w, engine_idx, count);
            set_engine_has_more(&w, engine_idx, has_more);
        }
        UiUpdate::Error { message, count, has_more } => {
            set_engine_loading(&w, engine_idx, false);
            set_engine_error(&w, engine_idx, &message);
            set_engine_count(&w, engine_idx, count);
            set_engine_has_more(&w, engine_idx, has_more);
        }
    }
}

/// Inicia uma nova pesquisa nos dois mecanismos, em tarefas independentes.
fn start_search(weak: slint::Weak<MainWindow>, state: SharedState, query: String) {
    let trimmed = query.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    let Some(w) = weak.upgrade() else {
        return;
    };
    let filters = filters_from_ui(&w);
    let engines = available_engines();

    // Limpa resultados anteriores e estados de expansão.
    clear_thumb_cache();
    set_column_models(
        &w,
        ENGINE_YANDEX,
        empty_results_model(),
        empty_results_model(),
    );
    set_column_models(&w, ENGINE_GOOGLE, empty_results_model(), empty_results_model());
    set_engine_loading(&w, ENGINE_YANDEX, true);
    set_engine_loading(&w, ENGINE_GOOGLE, true);
    set_engine_error(&w, ENGINE_YANDEX, "");
    set_engine_error(&w, ENGINE_GOOGLE, "");
    set_engine_count(&w, ENGINE_YANDEX, 0);
    set_engine_count(&w, ENGINE_GOOGLE, 0);
    set_engine_has_more(&w, ENGINE_YANDEX, false);
    set_engine_has_more(&w, ENGINE_GOOGLE, false);
    reset_scroll_load_pos(&w, ENGINE_YANDEX);
    reset_scroll_load_pos(&w, ENGINE_GOOGLE);
    clear_expansion_ui(&w, ENGINE_YANDEX);
    clear_expansion_ui(&w, ENGINE_GOOGLE);
    clear_expansion_ui(&w, ENGINE_DUCKDUCKGO);

    let jobs: Vec<(usize, u64)> = {
        let mut st = state.lock().unwrap();
        st.last_expanded = None;
        (0..3)
            .map(|idx| {
                let rid = next_request_id();
                let eng = &mut st.engines[idx];
                eng.results.clear();
                eng.query = trimmed.clone();
                eng.filters = filters.clone();
                eng.last_page = 0;
                eng.has_more = false;
                eng.loading = true;
                eng.error = None;
                eng.request_id = rid;
                eng.expansion = None;
                (idx, rid)
            })
            .collect()
    };
    drop(w);

    for (idx, request_id) in jobs {
        spawn_engine_page(
            weak.clone(),
            state.clone(),
            idx,
            engines[idx].clone(),
            request_id,
            trimmed.clone(),
            filters.clone(),
            0,
        );
    }
}

/// Carrega a próxima página de um mecanismo sem afetar o outro.
fn load_more(weak: slint::Weak<MainWindow>, state: SharedState, engine_idx: usize) {
    let Some(w) = weak.upgrade() else {
        return;
    };

    let job = {
        let mut st = state.lock().unwrap();
        let eng = &mut st.engines[engine_idx];
        if eng.loading || !eng.has_more || eng.query.is_empty() {
            return;
        }
        eng.loading = true;
        eng.error = None;
        let rid = next_request_id();
        eng.request_id = rid;
        (
            rid,
            eng.query.clone(),
            eng.filters.clone(),
            eng.last_page + 1,
        )
    };

    set_engine_loading(&w, engine_idx, true);
    set_engine_error(&w, engine_idx, "");
    drop(w);

    let engines = available_engines();
    let (rid, query, filters, page) = job;
    spawn_engine_page(
        weak,
        state,
        engine_idx,
        engines[engine_idx].clone(),
        rid,
        query,
        filters,
        page,
    );
}

// ---------- Imagem original para visualização ----------

async fn fetch_original_display(url_str: &str) -> Result<DisplayImage, String> {
    let parsed = url::Url::parse(url_str).map_err(|e| format!("URL inválida: {}", e))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(format!("esquema de URL não suportado: {}", parsed.scheme()));
    }

    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get(parsed)
        .send()
        .await
        .map_err(|e| format!("erro de rede: {}", e))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("erro ao ler imagem: {}", e))?
        .to_vec();

    tokio::task::spawn_blocking(move || decode_for_display(&bytes))
        .await
        .map_err(|e| format!("falha interna ao processar imagem: {}", e))?
}

fn decode_for_display(bytes: &[u8]) -> Result<DisplayImage, String> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("formato de imagem não suportado: {}", e))?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err("imagem sem dimensões válidas".to_string());
    }

    // Limita o tamanho de exibição para não sobrecarregar o renderer.
    let max_side = 2400u32;
    let img = if w.max(h) > max_side {
        let scale = max_side as f32 / w.max(h) as f32;
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        img.resize(nw, nh, image::imageops::FilterType::Triangle)
    } else {
        img
    };

    let rgba = img.to_rgba8();
    let (dw, dh) = (rgba.width(), rgba.height());
    Ok(DisplayImage {
        rgba: rgba.into_raw(),
        width: dw,
        height: dh,
    })
}

fn display_image_to_slint(img: DisplayImage) -> slint::Image {
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(img.width, img.height);
    buffer.make_mut_bytes().copy_from_slice(&img.rgba);
    slint::Image::from_rgba8(buffer)
}

// ---------- Área de transferência ----------

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    thread_local! {
        // Mantém a instância viva durante toda a execução para que o servidor
        // X11 do arboard continue atendendo solicitações do conteúdo copiado.
        static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
    }
    CLIPBOARD.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.is_none() {
            *guard = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        guard
            .as_mut()
            .expect("clipboard inicializado")
            .set_text(text.to_string())
            .map_err(|e| e.to_string())
    })
}

// ---------- Ações da imagem expandida ----------

fn copy_url_for_engine(weak: &slint::Weak<MainWindow>, state: &SharedState, engine_idx: usize) {
    let Some(w) = weak.upgrade() else {
        return;
    };
    let meta = {
        let st = state.lock().unwrap();
        st.engines[engine_idx]
            .expansion
            .as_ref()
            .map(|e| e.meta.clone())
    };
    let Some(meta) = meta else {
        return;
    };

    let original = meta
        .image_url
        .as_deref()
        .map(|u| !u.is_empty())
        .unwrap_or(false);
    let url = meta
        .image_url
        .clone()
        .filter(|u| !u.is_empty())
        .or_else(|| meta.thumbnail_url.clone().filter(|u| !u.is_empty()));
    let Some(url) = url else {
        set_expanded_status(&w, engine_idx, "URL indisponível para esta imagem.");
        return;
    };

    match copy_to_clipboard(&url) {
        Ok(()) => {
            let msg = if original {
                "URL da imagem original copiada.".to_string()
            } else {
                "URL da miniatura copiada (imagem original não identificada).".to_string()
            };
            set_expanded_status(&w, engine_idx, &msg);
        }
        Err(e) => {
            set_expanded_status(
                &w,
                engine_idx,
                &format!("Não foi possível copiar a URL: {}", e),
            );
        }
    }
}

fn download_for_engine(weak: &slint::Weak<MainWindow>, state: SharedState, engine_idx: usize) {
    let Some(w) = weak.upgrade() else {
        return;
    };
    let meta = {
        let st = state.lock().unwrap();
        st.engines[engine_idx]
            .expansion
            .as_ref()
            .map(|e| e.meta.clone())
    };
    let Some(meta) = meta else {
        return;
    };
    let Some(url) = meta.image_url.clone().filter(|u| !u.is_empty()) else {
        set_expanded_status(
            &w,
            engine_idx,
            "URL da imagem original não identificada; download cancelado para não salvar a miniatura como original.",
        );
        return;
    };

    set_expanded_status(&w, engine_idx, "Baixando imagem original…");
    drop(w);

    let weak2 = weak.clone();
    tokio::spawn(async move {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(60))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let dir = download::default_download_dir();
        let outcome = download::download_original(&client, &url, &dir).await;

        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak2.upgrade() else {
                return;
            };
            let still_current = {
                let st = state.lock().unwrap();
                st.engines[engine_idx]
                    .expansion
                    .as_ref()
                    .map(|e| e.meta.id == meta.id)
                    .unwrap_or(false)
            };
            if !still_current {
                return;
            }
            match outcome {
                Ok(path) => {
                    set_expanded_status(
                        &w,
                        engine_idx,
                        &format!("Imagem original salva em {}", path.display()),
                    );
                }
                Err(e) => {
                    set_expanded_status(
                        &w,
                        engine_idx,
                        &format!("Falha no download: {}", e),
                    );
                }
            }
        });
    });
}

fn toggle_favorite_for_engine(
    weak: &slint::Weak<MainWindow>,
    state: &SharedState,
    engine_idx: usize,
) {
    let Some(w) = weak.upgrade() else {
        return;
    };

    let (meta, new_value) = {
        let mut st = state.lock().unwrap();
        let Some(exp) = st.engines[engine_idx].expansion.as_mut() else {
            return;
        };
        if exp.favorite_busy {
            return;
        }
        exp.favorite_busy = true;
        (exp.meta.clone(), !exp.favorite)
    };

    set_expanded_favorite_ui(&w, engine_idx, new_value);
    set_expanded_status(
        &w,
        engine_idx,
        if new_value {
            "Adicionando aos favoritos…"
        } else {
            "Removendo dos favoritos…"
        },
    );
    drop(w);

    let weak2 = weak.clone();
    let state2 = state.clone();
    let meta_id = meta.id.clone();
    tokio::spawn(async move {
        let outcome: Result<(), String> = tokio::task::spawn_blocking(move || -> Result<(), String> {
            if new_value {
                database::upsert_image(
                    &meta.id,
                    meta.thumbnail_url.as_deref(),
                    meta.image_url.as_deref(),
                    meta.source_page.as_deref(),
                    meta.title.as_deref(),
                    meta.width,
                    meta.height,
                    &meta.engine,
                )
                .map_err(|e| e.to_string())?;
                database::add_favorite(&meta.id).map_err(|e| e.to_string())
            } else {
                database::remove_favorite(&meta.id).map_err(|e| e.to_string())
            }
        })
        .await
        .unwrap_or_else(|e| Err(format!("falha interna: {}", e)));

        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak2.upgrade() else {
                return;
            };
            let current = {
                let mut st = state2.lock().unwrap();
                let Some(exp) = st.engines[engine_idx].expansion.as_mut() else {
                    return;
                };
                if exp.meta.id != meta_id {
                    return;
                }
                exp.favorite_busy = false;
                if outcome.is_ok() {
                    exp.favorite = new_value;
                }
                exp.favorite
            };
            set_expanded_favorite_ui(&w, engine_idx, current);
            match outcome {
                Ok(()) => {
                    set_expanded_status(
                        &w,
                        engine_idx,
                        if new_value {
                            "Adicionado aos favoritos."
                        } else {
                            "Removido dos favoritos."
                        },
                    );
                }
                Err(e) => {
                    set_expanded_status(
                        &w,
                        engine_idx,
                        &format!("Falha ao atualizar favoritos: {}", e),
                    );
                }
            }
        });
    });
}

fn reverse_search_for_engine(
    weak: &slint::Weak<MainWindow>,
    state: SharedState,
    engine_idx: usize,
) {
    let Some(w) = weak.upgrade() else {
        return;
    };

    let (meta, rid) = {
        let mut st = state.lock().unwrap();
        let Some(exp) = st.engines[engine_idx].expansion.as_mut() else {
            return;
        };
        let rid = next_request_id();
        exp.reverse_request_id = rid;
        (exp.meta.clone(), rid)
    };

    let Some(url) = meta.image_url.clone().filter(|u| !u.is_empty()) else {
        set_reverse_loading(&w, engine_idx, false);
        set_reverse_results(&w, engine_idx, empty_results_model());
        set_reverse_note(
            &w,
            engine_idx,
            "Pesquisa reversa indisponível: URL da imagem original não identificada.",
        );
        return;
    };
    if let Err(e) = url::Url::parse(&url) {
        set_reverse_loading(&w, engine_idx, false);
        set_reverse_results(&w, engine_idx, empty_results_model());
        set_reverse_note(
            &w,
            engine_idx,
            &format!("Pesquisa reversa indisponível: URL original inválida ({}).", e),
        );
        return;
    }

    set_reverse_loading(&w, engine_idx, true);
    set_reverse_note(&w, engine_idx, "");
    set_reverse_results(&w, engine_idx, empty_results_model());
    drop(w);

    let weak2 = weak.clone();
    tokio::spawn(async move {
        let all_engines = available_engines();
        let mut notes: Vec<String> = Vec::new();
        for engine in &all_engines {
            if !engine.capabilities().reverse_search {
                notes.push(format!(
                    "{}: pesquisa reversa por URL não suportada",
                    engine.name()
                ));
            }
        }
        let supported = engines_with_reverse(&all_engines);

        let mut collected: Vec<ImageResult> = Vec::new();
        if !supported.is_empty() {
            let responses = reverse_search_all_by_url(&supported, &url).await;
            for (engine_id, res) in responses {
                let display = match engine_id.as_str() {
            "yandex" => "Yandex",
            "google" => "Google",
            "duckduckgo" => "DuckDuckGo",
            _ => engine_id.as_str(),
        };
                match res {
                    Ok(resp) => {
                        if resp.results.is_empty() {
                            notes.push(format!(
                                "{}: nenhum resultado de pesquisa reversa",
                                display
                            ));
                        } else {
                            collected.extend(resp.results.into_iter().take(12));
                        }
                    }
                    Err(e) => notes.push(format!("{}: {}", display, user_error(&e))),
                }
            }
        }
        collected.truncate(24);

        let items = fetch_items(collected, HashSet::new()).await;
        let note = notes.join(" · ");

        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak2.upgrade() else {
                return;
            };
            let still_current = {
                let st = state.lock().unwrap();
                st.engines[engine_idx]
                    .expansion
                    .as_ref()
                    .map(|e| e.reverse_request_id == rid)
                    .unwrap_or(false)
            };
            if !still_current {
                return;
            }
            let ui_items: Vec<SearchResult> = items.iter().map(ui_item_to_result).collect();
            let has_items = !ui_items.is_empty();
            let model = VecModel::from(ui_items);
            set_reverse_results(&w, engine_idx, ModelRc::new(model));
            set_reverse_loading(&w, engine_idx, false);
            let final_note = if !has_items && note.is_empty() {
                "Nenhum resultado de pesquisa reversa.".to_string()
            } else {
                note
            };
            set_reverse_note(&w, engine_idx, &final_note);
        });
    });
}

fn main() {
    let runtime = Runtime::new().expect("falha ao criar runtime Tokio");
    runtime.block_on(async {
        let _ = database::init_db();
        let window = MainWindow::new().unwrap();
        let state: SharedState = Arc::new(Mutex::new(AppState::new()));

        let weak_min = window.as_weak();
        window.on_minimize_window(move || {
            if let Some(w) = weak_min.upgrade() {
                let _ = w.hide();
            }
        });

        let weak_max = window.as_weak();
        window.on_maximize_window(move || {
            let _ = weak_max;
        });

        let weak_close = window.as_weak();
        window.on_close_window(move || {
            let _ = weak_close;
            process::exit(0);
        });

        let weak_search = window.as_weak();
        let state_search = state.clone();
        window.on_search(move |query: SharedString| {
            start_search(weak_search.clone(), state_search.clone(), query.to_string());
        });

        // Alterações nos filtros/SafeSearch iniciam nova pesquisa se houver termo.
        let weak_filters = window.as_weak();
        let state_filters = state.clone();
        window.on_filters_changed(move || {
            let Some(w) = weak_filters.upgrade() else {
                return;
            };
            let q = w.get_search_query().to_string();
            drop(w);
            if !q.trim().is_empty() {
                start_search(weak_filters.clone(), state_filters.clone(), q);
            }
        });

        // Expansão inline: carrega a imagem original em melhor resolução.
        let weak_expand = window.as_weak();
        let state_expand = state.clone();
        window.on_engine_expand(move |engine: i32, id: SharedString| {
            if engine < 0 || engine > 1 {
                return;
            }
            let engine_idx = engine as usize;
            let Some(w) = weak_expand.upgrade() else {
                return;
            };
            let id = id.to_string();
            eprintln!("[debug] engine-expand engine={} id={}", engine_idx, id);

            let found = {
                let st = state_expand.lock().unwrap();
                let eng = &st.engines[engine_idx];
                eng.results
                    .iter()
                    .position(|r| r.meta.id == id)
                    .map(|idx| (idx, eng.results[idx].meta.clone(), eng.results[idx].thumb_bytes.clone()))
            };
            let Some((idx, meta, thumb_bytes)) = found else {
                return;
            };

            let favorite = database::is_favorite(&meta.id).unwrap_or(false);
            let has_original = meta
                .image_url
                .as_deref()
                .map(|u| !u.is_empty())
                .unwrap_or(false);
            let rid = next_request_id();

            {
                let mut st = state_expand.lock().unwrap();
                st.last_expanded = Some(engine_idx);
                st.engines[engine_idx].expansion = Some(ExpansionState {
                    meta: meta.clone(),
                    favorite,
                    favorite_busy: false,
                    original_request_id: rid,
                    reverse_request_id: 0,
                });
            }

            let thumb = thumb_image(&meta.id, thumb_bytes.as_deref());
            set_expanded_header(
                &w,
                engine_idx,
                idx as i32,
                meta.title.as_deref().unwrap_or(""),
                thumb,
            );
            reset_expansion_action_ui(&w, engine_idx, has_original, favorite);
            sync_column_models(&w, &state_expand, engine_idx);
            reset_scroll_load_pos(&w, engine_idx);
            drop(w);

            if !has_original {
                return;
            }
            let url = meta.image_url.clone().unwrap_or_default();
            let weak2 = weak_expand.clone();
            let state2 = state_expand.clone();
            let meta_id = meta.id.clone();
            tokio::spawn(async move {
                let outcome = fetch_original_display(&url).await;
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(w) = weak2.upgrade() else {
                        return;
                    };
                    let still_current = {
                        let st = state2.lock().unwrap();
                        st.engines[engine_idx]
                            .expansion
                            .as_ref()
                            .map(|e| e.meta.id == meta_id && e.original_request_id == rid)
                            .unwrap_or(false)
                    };
                    if !still_current {
                        return;
                    }
                    match outcome {
                        Ok(img) => {
                            let slint_img = display_image_to_slint(img);
                            set_expanded_image_loaded(&w, engine_idx, slint_img);
                        }
                        Err(e) => {
                            set_expanded_image_loading(
                                &w,
                                engine_idx,
                                false,
                                &format!(
                                    "Não foi possível carregar a imagem original ({}); exibindo miniatura.",
                                    e
                                ),
                            );
                        }
                    }
                });
            });
        });

        let weak_collapse = window.as_weak();
        let state_collapse = state.clone();
        window.on_collapse_requested(move |engine: i32| {
            if engine < 0 || engine > 1 {
                return;
            }
            let engine_idx = engine as usize;
            clear_expansion_state(&state_collapse, engine_idx);
            if let Some(w) = weak_collapse.upgrade() {
                clear_expansion_ui(&w, engine_idx);
                sync_column_models(&w, &state_collapse, engine_idx);
                reset_scroll_load_pos(&w, engine_idx);
            }
        });

        let weak_collapse_all = window.as_weak();
        let state_collapse_all = state.clone();
        window.on_collapse_all_requested(move || {
            {
                let mut st = state_collapse_all.lock().unwrap();
                st.engines[ENGINE_YANDEX].expansion = None;
                st.engines[ENGINE_GOOGLE].expansion = None;
                st.engines[ENGINE_DUCKDUCKGO].expansion = None;
                st.last_expanded = None;
            }
            if let Some(w) = weak_collapse_all.upgrade() {
                clear_expansion_ui(&w, ENGINE_YANDEX);
                clear_expansion_ui(&w, ENGINE_GOOGLE);
                clear_expansion_ui(&w, ENGINE_DUCKDUCKGO);
                sync_column_models(&w, &state_collapse_all, ENGINE_YANDEX);
                sync_column_models(&w, &state_collapse_all, ENGINE_GOOGLE);
                sync_column_models(&w, &state_collapse_all, ENGINE_DUCKDUCKGO);
                reset_scroll_load_pos(&w, ENGINE_YANDEX);
                reset_scroll_load_pos(&w, ENGINE_GOOGLE);
                reset_scroll_load_pos(&w, ENGINE_DUCKDUCKGO);
            }
        });

        let weak_more = window.as_weak();
        let state_more = state.clone();
        window.on_load_more_requested(move |engine: i32| {
            if engine < 0 || engine > 1 {
                return;
            }
            let engine_idx = engine as usize;
            load_more(weak_more.clone(), state_more.clone(), engine_idx);
        });

        let weak_dl = window.as_weak();
        let state_dl = state.clone();
        window.on_download_requested(move |engine: i32| {
            if engine < 0 || engine > 2 {
                return;
            }
            let engine_idx = engine as usize;
            download_for_engine(&weak_dl, state_dl.clone(), engine_idx);
        });

        let weak_fav = window.as_weak();
        let state_fav = state.clone();
        window.on_favorite_requested(move |engine: i32| {
            if engine < 0 || engine > 2 {
                return;
            }
            let engine_idx = engine as usize;
            toggle_favorite_for_engine(&weak_fav, &state_fav, engine_idx);
        });

        let weak_copy = window.as_weak();
        let state_copy = state.clone();
        window.on_copy_url_requested(move |engine: i32| {
            if engine < 0 || engine > 2 {
                return;
            }
            let engine_idx = engine as usize;
            copy_url_for_engine(&weak_copy, &state_copy, engine_idx);
        });

        let weak_rev = window.as_weak();
        let state_rev = state.clone();
        window.on_reverse_search_requested(move |engine: i32| {
            if engine < 0 || engine > 2 {
                return;
            }
            let engine_idx = engine as usize;
            reverse_search_for_engine(&weak_rev, state_rev.clone(), engine_idx);
        });

        let weak_refresh = window.as_weak();
        let state_refresh = state.clone();
        window.on_refresh_requested(move || {
            let Some(w) = weak_refresh.upgrade() else {
                return;
            };
            let q = w.get_search_query().to_string();
            drop(w);
            if !q.trim().is_empty() {
                start_search(weak_refresh.clone(), state_refresh.clone(), q);
            }
        });

        let weak_sc_copy = window.as_weak();
        let state_sc_copy = state.clone();
        window.on_shortcut_copy(move || {
            let engine = state_sc_copy.lock().unwrap().last_expanded;
            if let Some(e) = engine {
                copy_url_for_engine(&weak_sc_copy, &state_sc_copy, e);
            }
        });

        let weak_sc_save = window.as_weak();
        let state_sc_save = state.clone();
        window.on_shortcut_save(move || {
            let engine = state_sc_save.lock().unwrap().last_expanded;
            if let Some(e) = engine {
                download_for_engine(&weak_sc_save, state_sc_save.clone(), e);
            }
        });

        window.run().unwrap();
    });
}
