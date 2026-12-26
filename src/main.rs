use std::process;
use tokio::runtime::Runtime;

use slint::SharedString;
use std::sync::Arc;

include!(concat!(env!("OUT_DIR"), "/main.rs"));

use walabi::core::models::SearchFilters;
use walabi::core::search::{available_engines, search_all};
use walabi::core::database;
use walabi::core::download;

fn main() {
    let runtime = Runtime::new().expect("falha ao criar runtime Tokio");
    runtime.block_on(async {
        let _ = database::init_db();
        let window = MainWindow::new().unwrap();

        let weak_min = window.as_weak();
        window.on_minimize_window(move || {
            if let Some(w) = weak_min.upgrade() {
                w.hide();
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
            let weak = weak_search.clone();
            let q = query.to_string();

            if let Some(w) = weak.upgrade() {
                w.set_yandex_loading(true);
                w.set_bing_loading(true);
            }

            tokio::spawn(async move {
                let engines = available_engines();
                let filters = SearchFilters::default();
                let results = search_all(&engines, &q, 1, &filters).await;

                let client = reqwest::Client::new();
                // Armazenar bytes das miniaturas + metadados (Send-safe)
                struct ItemData { id: String, thumb_bytes: Option<Vec<u8>>, title: String, image_url: String }
                let mut y_data: Vec<ItemData> = Vec::new();
                let mut b_data: Vec<ItemData> = Vec::new();
                let mut y_count = 0i32;
                let mut b_count = 0i32;

                for (engine_id, result) in results {
                    if let Ok(resp) = result {
                        let count = resp.results.len() as i32;
                        for r in resp.results {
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

                            if engine_id == "yandex" {
                                y_data.push(item);
                            } else if engine_id == "bing" {
                                b_data.push(item);
                            }
                        }
                        if engine_id == "yandex" {
                            y_count = count;
                        } else if engine_id == "bing" {
                            b_count = count;
                        }
                    }
                }

                let weak2 = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak2.upgrade() {
                        let mut y_items: Vec<SearchResult> = Vec::new();
                        for d in y_data {
                            let img = d.thumb_bytes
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
                            let img = d.thumb_bytes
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
