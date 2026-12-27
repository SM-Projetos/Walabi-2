use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::Semaphore;

use slint::SharedString;

include!(concat!(env!("OUT_DIR"), "/main.rs"));

use walabi::core::download;
use walabi::core::models::SearchFilters;
use walabi::core::search::{available_engines, search_all};
use walabi::core::database;

/// Geração da pesquisa atual; respostas de pesquisas antigas são descartadas.
static SEARCH_GENERATION: AtomicU64 = AtomicU64::new(0);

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

/// Inicia uma pesquisa assíncrona em todos os mecanismos.
fn start_search(weak: slint::Weak<MainWindow>, query: String) {
    let trimmed = query.trim().to_string();
    if trimmed.is_empty() {
        return;
    }

    let Some(w) = weak.upgrade() else {
        return;
    };
    w.set_yandex_loading(true);
    w.set_bing_loading(true);
    let filters = filters_from_ui(&w);
    drop(w);

    let generation = SEARCH_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;

    tokio::spawn(async move {
        let engines = available_engines();
        let results = search_all(&engines, &trimmed, 1, &filters).await;

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        // Armazenar bytes das miniaturas + metadados (Send-safe)
        struct ItemData {
            id: String,
            thumb_bytes: Option<Vec<u8>>,
            title: String,
            image_url: String,
        }
        let mut y_data: Vec<ItemData> = Vec::new();
        let mut b_data: Vec<ItemData> = Vec::new();
        let mut y_count = 0i32;
        let mut b_count = 0i32;

        // Baixar miniaturas com concorrência limitada e timeout para não
        // bloquear a finalização da pesquisa por causa de uma URL lenta.
        let semaphore = Arc::new(Semaphore::new(8));
        let mut tasks = tokio::task::JoinSet::new();

        for (engine_id, result) in results {
            if let Ok(resp) = result {
                let count = resp.results.len() as i32;
                if engine_id == "yandex" {
                    y_count = count;
                } else if engine_id == "bing" {
                    b_count = count;
                }

                for r in resp.results {
                    let client = client.clone();
                    let semaphore = Arc::clone(&semaphore);
                    let engine_id = engine_id.clone();
                    tasks.spawn(async move {
                        let _permit = semaphore.acquire_owned().await.ok();
                        let thumb_bytes = if let Some(url) = &r.thumbnail_url {
                            match client.get(url).send().await {
                                Ok(resp) => resp.bytes().await.ok().map(|b| b.to_vec()),
                                Err(_) => None,
                            }
                        } else {
                            None
                        };
                        let item = ItemData {
                            id: r.id,
                            thumb_bytes,
                            title: r.title.unwrap_or_default(),
                            image_url: r.image_url.unwrap_or_default(),
                        };
                        (engine_id, item)
                    });
                }
            }
        }

        while let Some(joined) = tasks.join_next().await {
            if let Ok((engine_id, item)) = joined {
                if engine_id == "yandex" {
                    y_data.push(item);
                } else if engine_id == "bing" {
                    b_data.push(item);
                }
            }
        }

        let weak2 = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if SEARCH_GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            if let Some(w) = weak2.upgrade() {
                let mut y_items: Vec<SearchResult> = Vec::new();
                for d in y_data {
                    let img = d
                        .thumb_bytes
                        .and_then(|b| slint::Image::load_from_data(&b, None).ok())
                        .unwrap_or_default();
                    y_items.push(SearchResult {
                        id: d.id.into(),
                        thumbnail: img,
                        title: d.title.into(),
                        image_url: d.image_url.into(),
                        engine_color: slint::Color::from_rgb_u8(255, 204, 0),
                    });
                }
                let mut b_items: Vec<SearchResult> = Vec::new();
                for d in b_data {
                    let img = d
                        .thumb_bytes
                        .and_then(|b| slint::Image::load_from_data(&b, None).ok())
                        .unwrap_or_default();
                    b_items.push(SearchResult {
                        id: d.id.into(),
                        thumbnail: img,
                        title: d.title.into(),
                        image_url: d.image_url.into(),
                        engine_color: slint::Color::from_rgb_u8(0, 161, 241),
                    });
                }
                let y_model = slint::VecModel::from(y_items);
                let b_model = slint::VecModel::from(b_items);
                w.set_yandex_results(slint::ModelRc::new(y_model));
                w.set_bing_results(slint::ModelRc::new(b_model));
                w.set_yandex_count(y_count);
                w.set_bing_count(b_count);
                w.set_yandex_loading(false);
                w.set_bing_loading(false);
            }
        });
    });
}

fn main() {
    let runtime = Runtime::new().expect("falha ao criar runtime Tokio");
    runtime.block_on(async {
        let _ = database::init_db();
        let window = MainWindow::new().unwrap();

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
        window.on_search(move |query: SharedString| {
            start_search(weak_search.clone(), query.to_string());
        });

        // Alterações nos filtros/SafeSearch iniciam nova pesquisa se houver termo.
        let weak_filters = window.as_weak();
        window.on_filters_changed(move || {
            let Some(w) = weak_filters.upgrade() else {
                return;
            };
            let q = w.get_search_query().to_string();
            drop(w);
            if !q.trim().is_empty() {
                start_search(weak_filters.clone(), q);
            }
        });

        // Conectar callback de download
        let weak_dl = window.as_weak();
        window.on_download_requested(move |url: SharedString| {
            let weak = weak_dl.clone();
            let u = url.to_string();
            tokio::spawn(async move {
                let client = reqwest::Client::new();
                let dir = download::default_download_dir();
                match download::download_original(&client, &u, &dir).await {
                    Ok(path) => {
                        println!("Download concluído: {}", path.display());
                    }
                    Err(e) => {
                        eprintln!("Erro no download: {}", e);
                    }
                }
                let _ = weak;
            });
        });

        // Conectar callback de favoritar
        let weak_fav = window.as_weak();
        window.on_favorite_requested(move |id: SharedString| {
            let _ = weak_fav.clone();
            let image_id = id.to_string();
            tokio::spawn(async move {
                let _ = database::add_favorite(&image_id);
            });
        });

        window.run().unwrap();
    });
}
