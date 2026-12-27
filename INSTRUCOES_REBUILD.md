# Instruções para Recriação do Walabi — Formato Original (Yandex + Bing)

## Visão Geral

Este documento contém as instruções para recriar o aplicativo **Walabi** utilizando uma interface Slint já pronta, focando apenas nos dois motores de pesquisa originais: **Yandex Images** e **Bing Images**. 

O Google e DuckDuckGo não funcionaram e foram removidos. Apenas o formato original com 2 colunas (Yandex + Bing) deve ser mantido.

---

## 1. Estrutura do Projeto

```
walabi/
├── Cargo.toml
├── build.rs
├── src/
│   ├── main.rs
│   ├── lib.rs
│   └── core/
│       ├── mod.rs
│       ├── models.rs
│       ├── search.rs
│       ├── search_engine.rs
│       ├── download.rs
│       ├── security.rs
│       ├── database.rs
│       └── ui/
│           └── main.slint
├── README.md
└── AGENTS.md
```

---

## 2. Dependências (Cargo.toml)

```toml
[package]
name = "walabi"
version = "0.1.0"
edition = "2024"

[dependencies]
slint = "1.19.1"
tokio = { version = "1", features = ["full"] }
reqwest = { version = "0.12", features = ["json", "rustls-tls"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
sqlx = { version = "0.8", features = ["runtime-tokio", "sqlite"] }
select = "0.6"
url = "2"
urlencoding = "2"
image = "0.25"
argon2 = "0.5"
chacha20poly1305 = "0.10"
rand = "0.8"
zeroize = "1"
```

---

## 3. Constantes e Configuração

### main.rs — Constantes de engenharia

```rust
const ENGINE_YANDEX: usize = 0;
const ENGINE_BING: usize = 1;
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";
```

### main.slint — Propriedades de tema

```slint
in-out property <color> accent-yandex: #ffcc00;
in-out property <color> accent-bing: #00a1f1;
in-out property <length> sidebar-width: 182px;  // Reduzido 30% (era 260px)
```

---

## 4. Estrutura de Dados

### AppState

```rust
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
    engines: [EngineState; 2],  // Apenas Yandex e Bing
    last_expanded: Option<usize>,
}
```

### ImageResult (models.rs)

```rust
pub struct ImageResult {
    pub id: String,
    pub thumbnail_url: Option<String>,
    pub image_url: Option<String>,
    pub source_page: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub title: Option<String>,
    pub engine: String,
}
```

---

## 5. SearchEngine Trait

```rust
pub trait SearchEngine {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn color(&self) -> &str;
    fn capabilities(&self) -> EngineCapabilities;
    fn search(&self, query: &str, page: usize, filters: &SearchFilters) -> SearchFuture;
    fn reverse_search_by_url(&self, image_url: &str) -> SearchFuture;
    fn reverse_search_by_file(&self, file_bytes: &[u8], mime_type: &str) -> SearchFuture;
}
```

### EngineCapabilities

```rust
pub struct EngineCapabilities {
    pub reverse_search: bool,
    pub filters_size: bool,
    pub filters_color: bool,
    pub filters_type: bool,
    pub safe_search: bool,
    pub pagination: bool,
}
```

---

## 6. Mecanismos de Pesquisa

### YandexEngine

- **Base URL**: `https://yandex.com/images/search`
- **Parâmetros**: `text`, `p` (página), `size`, `color`, `type`, `safe`
- **Reverse search**: Suportado (por URL e por arquivo)
- **Parsing**: Extração via HTML com select crate

### BingEngine

- **Base URL**: `https://www.bing.com/images/search`
- **Parâmetros**: `q`, `first` (offset), `qft` (filtros), `adlt` (SafeSearch)
- **Reverse search**: Não suportado (depende de JavaScript)
- **Parsing**: Extração via HTML com select crate

### available_engines()

```rust
pub fn available_engines() -> Vec<Arc<dyn SearchEngine>> {
    vec![
        Arc::new(YandexEngine::new().expect("falha ao criar YandexEngine")),
        Arc::new(BingEngine::new().expect("falha ao criar BingEngine")),
    ]
}
```

---

## 7. Interface Slint (main.slint)

### Propriedades necessárias

```slint
// Propriedades por mecanismo
in-out property <[SearchResult]> yandex-results-before: [];
in-out property <[SearchResult]> yandex-results-after: [];
in-out property <[SearchResult]> bing-results-before: [];
in-out property <[SearchResult]> bing-results-after: [];

in-out property <bool> yandex-loading: false;
in-out property <bool> bing-loading: false;
in-out property <string> yandex-error: "";
in-out property <string> bing-error: "";
in-out property <int> yandex-count: 0;
in-out property <int> bing-count: 0;
in-out property <bool> yandex-has-more: false;
in-out property <bool> bing-has-more: false;

in-out property <length> yandex-scroll-load-pos: 0px;
in-out property <length> bing-scroll-load-pos: 0px;

// Expansão
in-out property <int> expanded-yandex-index: -1;
in-out property <int> expanded-bing-index: -1;
in-out property <image> expanded-yandex-thumbnail;
in-out property <image> expanded-bing-thumbnail;
// ... (todas as propriedades expanded-* para ambos os motores)

// Cores
in-out property <color> accent-yandex: #ffcc00;
in-out property <color> accent-bing: #00a1f1;
```

### Layout de duas colunas

```slint
columns := HorizontalLayout {
    width: parent.width;
    height: parent.height - 64px - 1px - 48px - 1px;
    spacing: 0px;

    // Coluna Yandex — largura fixa de 50%
    engine-column := Rectangle {
        width: parent.width / 2;
        height: parent.height;
        background: Theme.bg;
        clip: true;
        // ... conteúdo da coluna Yandex
    }

    separator := Rectangle {
        width: 1px;
        height: parent.height;
        background: Theme.border;
    }

    // Coluna Bing — largura fixa de 50%
    engine-column-bing := Rectangle {
        width: parent.width / 2;
        height: parent.height;
        background: Theme.bg;
        clip: true;
        // ... conteúdo da coluna Bing
    }
}
```

---

## 8. main.rs — Funções Helper

### Funções de propriedades por mecanismo

```rust
fn set_engine_loading(w: &MainWindow, engine: usize, loading: bool) {
    if engine == ENGINE_YANDEX {
        w.set_yandex_loading(loading);
    } else {
        w.set_bing_loading(loading);
    }
}

fn set_engine_error(w: &MainWindow, engine: usize, msg: &str) {
    let msg: SharedString = msg.to_string().into();
    if engine == ENGINE_YANDEX {
        w.set_yandex_error(msg);
    } else {
        w.set_bing_error(msg);
    }
}

// ... (set_engine_count, set_engine_has_more, reset_scroll_load_pos, etc.)
```

### Loop de pesquisa

```rust
// Limpa resultados anteriores
set_column_models(&w, ENGINE_YANDEX, empty_results_model(), empty_results_model());
set_column_models(&w, ENGINE_BING, empty_results_model(), empty_results_model());

// Inicia pesquisa em paralelo
let jobs: Vec<(usize, u64)> = {
    let mut st = state.lock().unwrap();
    st.last_expanded = None;
    (0..2)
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
```

### Callbacks de ações

```rust
window.on_download_requested(move |engine: i32| {
    if engine < 0 || engine > 1 { return; }
    let engine_idx = engine as usize;
    download_for_engine(&weak_dl, state_dl.clone(), engine_idx);
});

window.on_favorite_requested(move |engine: i32| {
    if engine < 0 || engine > 1 { return; }
    let engine_idx = engine as usize;
    toggle_favorite_for_engine(&weak_fav, &state_fav, engine_idx);
});

// ... (copy_url, reverse_search, etc.)
```

---

## 9. Cor de motor

```rust
fn color_for_engine_name(engine: &str) -> slint::Color {
    if engine == "yandex" {
        slint::Color::from_rgb_u8(255, 204, 0)
    } else {
        slint::Color::from_rgb_u8(0, 161, 241)
    }
}
```

---

## 10. Download e Pasta Padrão

```rust
// Pasta padrão: ~/Downloads/Walabi
fn default_download_dir() -> PathBuf {
    let home = std::env::var("HOME").expect("HOME não definido");
    PathBuf::from(home).join("Downloads").join("Walabi")
}
```

---

## 11. Criptografia (Coleções Protegidas)

```rust
// Argon2id + XChaCha20-Poly1305
use argon2::Argon2;
use chacha20poly1305::{XChaCha20Poly1305, KeyInit, Aead};
use rand::RngCore;
use zeroize::Zeroize;
```

---

## 12. Banco de Dados (SQLite)

```rust
// Tabelas principais
CREATE TABLE IF NOT EXISTS images (
    id TEXT PRIMARY KEY,
    thumbnail_url TEXT,
    image_url TEXT,
    source_page TEXT,
    title TEXT,
    width INTEGER,
    height INTEGER,
    engine TEXT
);

CREATE TABLE IF NOT EXISTS favorites (
    image_id TEXT PRIMARY KEY,
    FOREIGN KEY (image_id) REFERENCES images(id)
);

CREATE TABLE IF NOT EXISTS collections (
    id TEXT PRIMARY KEY,
    name TEXT,
    hidden INTEGER DEFAULT 0,
    protected INTEGER DEFAULT 0,
    salt BLOB,
    password_hash TEXT
);

CREATE TABLE IF NOT EXISTS collection_items (
    collection_id TEXT,
    image_id TEXT,
    FOREIGN KEY (collection_id) REFERENCES collections(id),
    FOREIGN KEY (image_id) REFERENCES images(id)
);
```

---

## 13. Atalhos de Teclado

| Atalho | Ação |
|--------|------|
| `Enter` | Executar pesquisa |
| `F5` | Atualizar pesquisa |
| `Alt + ←` | Voltar |
| `Alt + →` | Avançar |
| `Esc` | Fechar expansão da imagem |
| `Ctrl + C` | Copiar URL da imagem selecionada |
| `Ctrl + S` | Salvar imagem selecionada |

---

## 14. Testes

```rust
#[test]
fn available_engines_returns_two() {
    let engines = available_engines();
    assert_eq!(engines.len(), 2);
    let ids: Vec<&str> = engines.iter().map(|e| e.id()).collect();
    assert!(ids.contains(&"yandex"));
    assert!(ids.contains(&"bing"));
}

#[test]
fn engine_capabilities_reverse() {
    let engines = available_engines();
    // Yandex suporta reverse search, Bing não
    assert!(engines[0].capabilities().reverse_search);
    assert!(!engines[1].capabilities().reverse_search);
}
```

---

## 15. Compilação e Execução

```bash
# Configurar PATH do Rust
export PATH="/home/sergio/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$PATH"

# Compilar
cargo build

# Executar
export DISPLAY=:0
cargo run
```

---

## 16. Notas Importantes

1. **Apenas 2 motores**: Yandex e Bing. Não implementar Google ou DuckDuckGo.
2. **2 colunas**: Largura de 50% cada.
3. **Barra lateral**: 182px (30% reduzida do original de 260px).
4. **Reverse search**: Apenas Yandex suporta. Bing não suporta (depende de JS).
5. **SafeSearch**: 3 estados (desativado, moderado, ativado) para Yandex; 2 estados (desativado, ativado) para Bing.
6. **Filtros**: Tamanho, cor, tipo de imagem e SafeSearch compartilhados.
7. **Download**: Pasta padrão `~/Downloads/Walabi`.
8. **Criptografia**: Argon2id + XChaCha20-Poly1305 para coleções protegidas.

---

**Princípio central:** Entregue comportamento real, verificável e seguro. Não esconda limitações, não simule recursos concluídos.