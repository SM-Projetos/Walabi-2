use tokio::runtime::Runtime;

include!(concat!(env!("OUT_DIR"), "/main.rs"));

fn main() {
    let runtime = Runtime::new().expect("falha ao criar runtime Tokio");
    runtime.block_on(async {
        let window = MainWindow::new().unwrap();
        window.run().unwrap();
    });
}
