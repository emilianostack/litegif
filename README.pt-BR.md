# LiteGif

[English](README.md) · **Português (Brasil)**

**Site oficial: [emilianostack.github.io/litegif](https://emilianostack.github.io/litegif/)** · [Releases](https://github.com/emilianostack/litegif/releases)

Aplicativo desktop nativo em **Rust**, ultraleve, gratuito e **100% offline** para gravar a tela (area recortada, janela ou monitor inteiro), fazer cortes nao destrutivos, adicionar anotacoes simples (texto, seta e retangulo) e exportar arquivos GIF realmente leves — com **instaladores nativos e versoes portateis** para **Linux (x64)**, **Windows (x64)**, **macOS Apple Silicon (ARM64)** e **macOS Intel (x86_64)**.

> A implementacao legada em Python (`v0.2.0`) permanece preservada na branch `legacy/python-v0.2` (tag `v0.2.0-python`).

## Principais recursos

- **Captura flexivel**: regiao recortada, janela especifica ou tela inteira (multi-monitor e HiDPI).
- **Edicao rapida e nao destrutiva**: apare inicio e fim com as alcas verdes, arraste na linha do tempo para remover um trecho do meio e clique num trecho removido para devolve-lo; Desfazer e Restaurar original.
- **Anotacoes integradas**: texto com contorno legivel, seta e retangulo em 6 cores desenhados direto na imagem, visiveis em intervalo especifico ou no GIF inteiro.
- **Moldura de gravacao**: uma moldura "● REC" mostra na tela a area sendo gravada, sem aparecer no GIF (Windows, macOS e Linux X11).
- **GIFs realmente leves**: perfis **Leve**, **Equilibrado** e **Alta** com quantizacao adaptativa, deduplicacao temporal e estimativa de tamanho.
- **Salvar e Copiar arquivo GIF**: salva em disco ou copia o arquivo `.gif` direto para a area de transferencia do sistema (`Ctrl+V` / `Cmd+V`).
- **Bilingue em tempo real**: Portugues (Brasil) e English embutidos no binario unico.
- **Atalhos globais e segundo plano**: `Ctrl+Shift+F1/F2/F3` (macOS `⌃⌥1/2/3`) gravam area, janela ou tela inteira com o LiteGif minimizado; aperte de novo para parar e abrir o editor ([docs/atalhos.md](docs/atalhos.md)).
- **Integracao com IA (MCP)**: `litegif mcp` expoe ferramentas para o Claude Desktop, Claude Code e outros clientes MCP listarem janelas, verem a tela, gravarem e exportarem GIFs ([docs/mcp.md](docs/mcp.md)).
- **Modo instalado ou portatil**: instaladores nativos (`.exe`, `.deb`, `.rpm`, `.dmg`) e pacotes portateis (`.zip`, `.AppImage`, `.tar.gz` com `portable.marker` gravando configuracoes em `./data/config.json`).

## Download e instalacao

Baixe pelo [site do LiteGif](https://emilianostack.github.io/litegif/) ou na pagina de [Releases](https://github.com/emilianostack/litegif/releases) o instalador ou a versao portatil da sua plataforma (Windows x64, Linux x64, macOS Apple Silicon ou Intel) e confira o `SHA256SUMS.txt`. O passo a passo em PT-BR e EN, incluindo os avisos do SmartScreen/Gatekeeper e a permissao de Gravacao de Tela do macOS, esta em [docs/instalacao.md](docs/instalacao.md).

No macOS, o jeito mais facil e o instalador pelo Terminal (evita o bloqueio do Gatekeeper em apps sem certificado pago da Apple):

```sh
curl -fsSL https://emilianostack.github.io/litegif/install.sh | bash
```

## Estrutura do Workspace Rust

- `crates/litegif-core`: nucleo de dominio puro (configuracoes, modo portatil, i18n PT-BR/EN, sessoes em disco, timeline, anotacoes, renderizador e codificador GIF89a).
- `crates/litegif-platform`: adaptadores nativos de captura, janelas, permissoes e clipboard por sistema operacional (Windows Win32/GDI, Linux X11/Wayland, macOS CoreGraphics).
- `crates/litegif-app`: executavel desktop `litegif` (`eframe`/`egui` + modo headless `--check`).

## Como compilar, testar e rodar

Requisitos de desenvolvimento: **Rust** (`rustup` stable, `rustc >= 1.81`) e **Python 3** (apenas stdlib, usado nos scripts auxiliares de portao e empacotamento).

```powershell
# Executar o aplicativo desktop
cargo run -p litegif-app --bin litegif

# Verificacao headless rapida (inclusive em modo portatil)
cargo run -p litegif-app --bin litegif -- --check --portable

# Rodar etapas do portao de qualidade (com CARGO_BUILD_JOBS=4)
python scripts/cargo_gate.py instalar
python scripts/cargo_gate.py lint
python scripts/cargo_gate.py teste
python scripts/cargo_gate.py build
python scripts/cargo_gate.py aceitacao
```

## Empacotamento (instaladores + portateis)

```powershell
python scripts/package_windows.py          # Windows: setup.exe (Inno Setup 6) + portable.zip, com verificacao silenciosa
python3 scripts/package_linux.py           # Linux: .deb, .rpm, .AppImage e portable.tar.gz
python3 scripts/package_macos.py --arch arm64   # macOS: .dmg + portable.zip (use --arch x64 para Intel)
```

Os artefatos ficam em `dist/release/`. No GitHub Actions, `.github/workflows/ci.yml` valida cada push/PR em Linux, Windows e macOS, e `.github/workflows/release.yml` gera e publica todos os pacotes ao criar uma tag `v*`.

## Documentacao

- [Visao do produto](docs/visao.md)
- [Requisitos](docs/requisitos.md)
- [Arquitetura](docs/arquitetura.md)
- [Instalacao (PT-BR/EN)](docs/instalacao.md)
- [Atalhos globais e segundo plano (PT-BR/EN)](docs/atalhos.md)
- [Servidor MCP para assistentes de IA (PT-BR/EN)](docs/mcp.md)
- [Decisoes de arquitetura (ADRs)](docs/decisoes/README.md)
