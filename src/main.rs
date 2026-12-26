use slint::slint;
use tokio::runtime::Runtime;

slint! {
    export component MainWindow inherits Window {
        title: "Walabi - Pesquisa de Imagens";
        preferred-width: 1920px;
        preferred-height: 1080px;
        min-width: 1024px;
        min-height: 720px;
        background: #0a0a0a;

        Rectangle {
            width: parent.width;
            height: parent.height;
            background: #0a0a0a;

            Text {
                text: "Walabi";
                color: #ffffff;
                font-size: 48px;
                horizontal-alignment: center;
                vertical-alignment: center;
            }

            Text {
                text: "Pesquisa e organização de imagens";
                color: #a8a8a8;
                font-size: 18px;
                y: 60px;
                horizontal-alignment: center;
            }
        }
    }
}

fn main() {
    let runtime = Runtime::new().expect("falha ao criar runtime Tokio");
    runtime.block_on(async {
        let window = MainWindow::new().unwrap();
        window.run().unwrap();
    });
}
