use slint::slint;
use tokio::runtime::Runtime;

slint! {
    export component MainWindow inherits Window {
        Rectangle {
            background: black;
            Text {
                text: "Walabi - Pesquisa de Imagens";
                color: white;
                font-size: 24px;
                horizontal-alignment: center;
                vertical-alignment: center;
            }
        }
    }
}

fn main() {
    let runtime = Runtime::new().unwrap();
    runtime.block_on(async {
        let window = MainWindow::new().unwrap();
        window.run().unwrap();
    });
}
