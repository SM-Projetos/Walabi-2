# Walabi

Aplicativo desktop Linux de pesquisa e organização de imagens, construído em **Rust + Slint**. Permite pesquisar simultaneamente em **Yandex Images**, **Google Images** e **DuckDuckGo Images**, comparar resultados em três colunas independentes, expandir imagens dentro da própria coluna, baixar arquivos originais, fazer pesquisa reversa, organizar favoritos e coleções, e proteger coleções com criptografia real.

---

## 📋 Índice

1. [Sobre o projeto](#sobre-o-projeto)
2. [Funcionalidades](#funcionalidades)
3. [Tecnologias e dependências](#tecnologias-e-dependências)
4. [Pré-requisitos](#pré-requisitos)
5. [Instalação e compilação](#instalação-e-compilação)
6. [Execução](#execução)
7. [Arquitetura](#arquitetura)
8. [Estrutura de pastas](#estrutura-de-pastas)
9. [Roadmap de desenvolvimento](#roadmap-de-desenvolvimento)
10. [Segurança e privacidade](#segurança-e-privacidade)
11. [Restrições importantes](#restrições-importantes)
12. [Contribuição](#contribuição)
13. [Licença](#licença)

---

## 🖼️ Sobre o projeto

O **Walabi** é uma ferramenta de pesquisa e organização de imagens, não um navegador convencional, editor de imagens ou player de mídia. Seu foco é funcionar como uma central de pesquisa e organização de referências visuais.

Os mecanismos de pesquisa iniciais são **Yandex Images** (coluna esquerda, identificação em amarelo/laranja), **Google Images** (coluna central, identificação em azul) e **DuckDuckGo Images** (coluna direita, identificação em azul).

A pesquisa é feita por meio de requisições HTTP assíncronas e extração de HTML disponibilizado publicamente, sem depender de APIs pagas ou chaves comerciais.

---

## ✨ Funcionalidades

| Área | Recursos |
|------|----------|
| **Interface** | Janela sem moldura do sistema com borda customizada (cantos arredondados, estilo Gamefic), barra de título própria (minimizar/maximizar/fechar), tema escuro padrão, janela inicial 1920 × 1080, barra lateral recolhível e ajustável, três colunas lado a lado |
| **Pesquisa** | Barra de pesquisa compartilhada, Enter para executar, pesquisa simultânea em Yandex, Google e DuckDuckGo, exibição progressiva, estados de carregamento/erro/contador/paginação independentes |
| **Rolagem** | Cada coluna tem sua própria área de rolagem vertical; rolar uma não afeta as outras |
| **Resultados** | Grades responsivas de miniaturas, identificação visual por mecanismo (amarelo para Yandex, azul para Google, azul para DuckDuckGo) |
| **Expansão** | Clique em uma miniatura expande a imagem dentro da própria coluna, deslocando os demais itens para baixo (sem modal, sem nova janela) |
| **Ações na imagem** | Download original, pesquisa reversa, copiar URL, favoritar |
| **Download** | Imagem original validada salva por padrão em `~/Downloads/Walabi` (nunca usa miniatura como original) |
| **Favoritos** | Seção independente; favoritar não adiciona automaticamente a coleções |
| **Coleções** | Coleções normais, ocultas e protegidas por senha; uma imagem pode pertencer a várias coleções |
| **Criptografia** | Coleções protegidas usam Argon2id + XChaCha20-Poly1305, salt por coleção, nonce único, zeroize |
| **Banco de dados** | SQLite para referências, metadados, favoritos, coleções, histórico e configurações |
| **Histórico** | Termos pesquisados, data/hora, filtros, mecanismos consultados |
| **Configurações** | Aparência, pesquisa, downloads, segurança, armazenamento e histórico |
| **Exportação/Importação** | Formato versionado `.islib`; coleções protegidas permanecem criptografadas na exportação |
| **Atalhos** | Enter, F5, Alt + ←, Alt + →, Esc, Ctrl + C, Ctrl + S |

---

## 🎨 Identidade visual da janela

O Walabi segue a identidade visual do Gamefic:

- **Janela sem moldura do sistema:** não há barra de título, botões de minimizar/maximizar/fechar nem bordas do sistema operacional. Toda a janela é desenhada pelo próprio aplicativo.
- **Borda customizada:** container com `border-radius: 18px` e `clip: true`, conferindo cantos arredondados à janela.
- **Barra de título própria:** com o nome do aplicativo, botões de minimizar, maximizar e fechar com efeito de hover, e área de arraste para mover a janela.
- **Tema escuro padrão:** cores `#0d0d0d` (fundo), `#161616` (painéis), `#1e1e1e` (cards), com destaques amarelo (`#ffcc00` para Yandex), azul (`#4285F4` para Google) e azul (`#00ABEE` para DuckDuckGo).

---

## 🛠️ Tecnologias e dependências

### Principais

| Tecnologia | Função |
|------------|--------|
| **Rust** (edição 2024) | Lógica principal, processamento assíncrono, segurança |
| **Slint** 1.19.1 | Interface gráfica desktop |
| **Tokio** | Runtime assíncrono para rede e downloads |
| **Reqwest** | Requisições HTTP |
| **SQLite** | Banco de dados estruturado |
| **Select** | Extração de dados de HTML (scraping) |
| **Serde / serde_json** | Serialização e desserialização |
| **URL / urlencoding** | Manipulação e codificação de URLs |
| **Image** | Leitura e verificação de imagens |
| **Argon2** | Derivação de chaves (coleções protegidas) |
| **XChaCha20-Poly1305** | Criptografia autenticada (via dependências do ecossistema Rust) |
| **Rand / Zeroize** | Valores aleatórios criptograficamente seguros e limpeza de memória |

Todas as dependências são gratuitas e de código aberto. Não há dependência de APIs pagas nem de chaves comerciais obrigatórias.

---

## 📦 Pré-requisitos

- **Rust** toolchain estável (cargo 1.101.0 ou superior)
- **Linux** (plataforma alvo)
- Bibliotecas de sistema: `libfontconfig`, `libfreetype`, `libxcb`, `libxkbcommon`, `wayland` ou `x11` (dependendo do backend)

No Ubuntu/Debian, as bibliotecas de desenvolvimento podem ser instaladas com:

```bash
sudo apt-get install -y libfontconfig1-dev libfreetype6-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev
```

---

## 🚀 Instalação e compilação

### 1. Clone ou acesse o repositório

```bash
cd /home/sergio/Projetos_OpenCode/Walabi/walabi
```

### 2. Configure o PATH do Rust

O Rust está instalado em `/home/sergio/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/`. Adicione ao PATH:

```bash
export PATH="/home/sergio/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$PATH"
```

### 3. Compile

```bash
cargo build
```

### 4. Execute

```bash
export DISPLAY=:0
cargo run
```

A janela deve abrir em 1920 × 1080 (ou se adaptar ao ambiente disponível).

---

## 🏗️ Arquitetura

O Walabi segue uma arquitetura modular que separa a interface Slint do núcleo Rust:

```
src/
├── main.rs              # Ponto de entrada, runtime Tokio, janela Slint
├── lib.rs               # Declaração do módulo core
├── build.rs             # Compilação da interface Slint (.slint → Rust)
└── core/
    ├── mod.rs           # Módulos do núcleo
    ├── models.rs        # ImageResult, SearchEngine trait, SearchFilters, SearchError, EngineCapabilities
    ├── search_engine.rs # Adaptadores YandexEngine, GoogleEngine e DuckDuckEngine (scraping HTTP)
    ├── search.rs        # Orquestração concorrente (JoinSet), search_all, reverse_search_all_by_url
    └── ui/              # Interface Slint (arquivos .slint)
```

### Componentes conceituais

- **SearchEngine**: trait comum com `id()`, `name()`, `color()`, `capabilities()`, `search()`, `reverse_search_by_url()`, `reverse_search_by_file()`. Objeto-seguro (`dyn SearchEngine`) para permitir `Vec<Arc<dyn SearchEngine>>`.
- **ImageResult**: estrutura normalizada com `id`, `thumbnail_url`, `image_url` (opcional), `source_page` (opcional), `width`, `height`, `title`, `engine`.
- **SearchResponse**: resultados de um mecanismo, com paginação e `has_more`.
- **Orquestração concorrente**: `tokio::task::JoinSet` executa pesquisas em paralelo nos dois mecanismos, coletando resultados à medida que cada um responde.

### Interface Slint

- Tema escuro com paleta de cores definida globalmente (`Theme`)
- Barra lateral esquerda com navegação (Pesquisar, Favoritos, Coleções, Histórico, Configurações)
- Barra lateral recolhível/expansível com divisória arrastável
- Três colunas lado a lado (Yandex esquerda, Google centro, DuckDuckGo direita) com rolagem independente
- Expansão de imagem dentro da coluna de origem
- Botões de ação abaixo da imagem ampliada

---

## 📁 Estrutura de pastas

```
Walabi/
├── AGENTS.md                 # Instruções de trabalho para agentes de programação
├── instruções.md             # Especificação funcional detalhada
├── README.md                 # Este arquivo
├── walabi/
│   ├── Cargo.toml            # Dependências e configuração do projeto
│   ├── build.rs              # Script de compilação da interface Slint
│   ├── src/
│   │   ├── main.rs           # Ponto de entrada
│   │   ├── lib.rs            # Biblioteca do núcleo
│   │   └── core/
│   │       ├── mod.rs
│   │       ├── models.rs
│   │       ├── search.rs
│       │   └── search_engine.rs
│   └── ui/
│       └── main.slint        # Interface gráfica principal
└── target/                   # Diretório de build do cargo (gerado)
```

---

## 🗺️ Roadmap de desenvolvimento

A implementação segue a ordem recomendada no `AGENTS.md`, priorizando a validação de riscos técnicos antes de construir funcionalidades dependentes:

| Etapa | Descrição | Status |
|-------|-----------|--------|
| 1 | Fundação: projeto Rust + Slint, identidade visual, SQLite, estrutura modular | ✅ Concluído |
| 2 | Prova de conceito: Yandex e Bing via scraping HTTP | ✅ Concluído |
| 3 | Interface de pesquisa: barra, filtros, dois painéis, grades, rolagem independente | 🚧 Em andamento |
| 4 | Expansão e downloads: expansão na coluna, ações, download original validado | ⏳ Planejado |
| 5 | Favoritos: banco de dados, inclusão/remoção, galeria | ⏳ Planejado |
| 6 | Coleções normais: criação, edição, associação de imagens | ⏳ Planejado |
| 7 | Coleções protegidas: Argon2id, XChaCha20-Poly1305, bloqueio/desbloqueio | ⏳ Planejado |
| 8 | Pesquisa reversa: por URL e por arquivo local | ⏳ Planejado |
| 9 | Recursos complementares: histórico, configurações, exportação `.islib` | ⏳ Planejado |
| 10 | Testes e distribuição: testes funcionais, desempenho, segurança, empacotamento Linux | ⏳ Planejado |

---

## 🔒 Segurança e privacidade

- **Nenhuma senha é armazenada em texto puro.** Coleções protegidas usam derivação de chave com Argon2id e criptografia autenticada XChaCha20-Poly1305.
- **Salt aleatório e exclusivo por coleção.** Nonces únicos para cada operação de criptografia.
- **Zeroize** é usado para reduzir a permanência de segredos em memória.
- **Não armazene imagens permanentemente.** O banco de dados SQLite armazena apenas referências e metadados, não cópias dos arquivos de imagem.
- **Não contorne CAPTCHA, autenticação, paywalls ou mecanismos de proteção.** O scraping respeita os termos de uso dos serviços.
- **Não abra navegador externo** para pesquisa, visualização ou pesquisa reversa.

> **Limitação:** enquanto uma coleção protegida estiver desbloqueada, os dados estão acessíveis em memória. Criptografia não impede capturas de tela nem protege contra um sistema operacional comprometido.

---

## ⚠️ Restrições importantes

1. Não utilizar APIs pagas como dependência obrigatória.
2. Não abrir navegador externo para pesquisa, visualização ou pesquisa reversa.
3. Não armazenar permanentemente imagens apenas para montar a biblioteca.
4. Não realizar download silencioso de miniaturas como se fossem originais.
5. Não tratar ocultação visual como criptografia.
6. Não misturar favoritos com coleções.
7. Não compartilhar a rolagem entre Yandex, Google e DuckDuckGo.
8. Não reintroduzir o painel central permanente de imagem.
9. Não bloquear a interface durante operações de rede.
10. Não presumir que o scraping dos mecanismos será estável sem uma prova de conceito real.

> **Aviso:** a estabilidade do scraping depende da estrutura das páginas do Yandex e Bing, que pode mudar a qualquer momento. Antes de ampliar a interface, valide a obtenção real de resultados e URLs originais.

---

## 🤝 Contribuição

Este projeto segue as orientações definidas em `AGENTS.md`. Antes de contribuir:

1. Leia o `AGENTS.md` e o `instruções.md`.
2. Não faça commit, push ou releases sem solicitação explícita.
3. Não execute comandos destrutivos (`git reset --hard`, `git clean -fd`, force push).
4. Adicione ou atualize testes para o comportamento alterado.
5. Execute formatação e verificações estáticas disponíveis.
6. Atualize o README e documentação quando a mudança alterar instalação, configuração, uso, arquitetura ou requisitos.

---

## 📄 Licença

Este é um projeto de código aberto. Consulte os arquivos de licença do repositório para detalhes.

---

## 📎 Referências

- **AGENTS.md**: orientações gerais e regras do projeto
- **instruções.md**: especificação funcional detalhada do Walabi
- **Gamefic** (`https://github.com/SM-Projetos/Gamefic`, branch `Transparencia`): referência para identidade visual (não alterar esse repositório)

---

Desenvolvido com foco em software eficiente, organizado, modular, confiável e com interface profissional, evitando recursos simulados, dependências pagas obrigatórias e funcionalidades que não possam ser implementadas de verdade.
