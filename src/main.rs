use std::process;
use tokio::runtime::Runtime;

include!(concat!(env!("OUT_DIR"), "/main.rs"));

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

        window.run().unwrap();
    });
}
