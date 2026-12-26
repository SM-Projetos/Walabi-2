use std::process;
use tokio::runtime::Runtime;

use slint::SharedString;
use std::sync::Arc;

include!(concat!(env!("OUT_DIR"), "/main.rs"));

use walabi::core::models::SearchFilters;
use walabi::core::search::{available_engines, search_all};

fn main() {
    let runtime = Runtime::new().expect("falha ao criar runtime Tokio");
    runtime.block_on(async {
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

        // Conectar callback de pesquisa ao backend
        let weak_search = window.as_weak();
        window.on_search(move |query: SharedString| {
            let weak = weak_search.clone();
            let q = query.to_string();

            // Marcar como carregando
            if let Some(w) = weak.upgrade() {
                w.set_yandex_loading(true);
                w.set_bing_loading(true);
            }

            tokio::spawn(async move {
                let engines = available_engines();
                let filters = SearchFilters::default();
                let results = search_all(&engines, &q, 1, &filters).await;

                let mut y_count = 0i32;
                let mut b_count = 0i32;
                for (engine_id, result) in results {
                    if let Ok(resp) = result {
                        let count = resp.results.len() as i32;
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
                        w.set_yandex_count(y_count);
                        w.set_bing_count(b_count);
                        w.set_yandex_loading(false);
                        w.set_bing_loading(false);
                    }
                });
            });
        });

        window.run().unwrap();
    });
}
