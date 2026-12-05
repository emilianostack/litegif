# Arquitetura: LiteGif (Edicao Rust Multiplataforma — v0.4.1)

## Visao geral

O **LiteGif** e um aplicativo desktop nativo multiplataforma escrito 100% em **Rust**, 100% offline e sem conta, disponivel para **Linux (`x86_64`)**, **Windows (`x86_64`)**, **macOS Apple Silicon (`aarch64-apple-darwin`)** e **macOS Intel (`x86_64-apple-darwin`)**, tanto em **instaladores nativos** quanto em **versoes portateis** (sem instalacao, com isolamento local de configuracao).

> A implementacao anterior em Python (`v0.1.0`..`v0.2.0`) foi integralmente preservada na branch `legacy/python-v0.2` (tag `v0.2.0-python`). Na `main`, toda a aplicacao e compilada como binario unico nativo em Rust sem runtime externo.

A arquitetura utiliza um **Cargo Workspace** enxuto dividido em tres crates desacoplados:
- **`crates/litegif-core`**: dominio puro e deterministico (configuracoes com modo portatil, i18n PT-BR/EN embutido, sessoes temporarias em disco, linha do tempo nao destrutiva, anotacoes validadas, renderizador vetorial/tipografico, codificador GIF89a otimizado e servico de exportacao). Zero dependencia de janela grafica, SO especifico ou rede.
- **`crates/litegif-platform`**: contratos de sistema operacional (`ScreenCapturer`, `WindowProvider`, `PermissionChecker`, `ClipboardAdapter`), controlador de gravacao em thread dedicada (`RecordingController`) e adaptadores condicionais por `cfg` para Windows, Linux (X11/Wayland) e macOS (ARM64/Intel).
- **`crates/litegif-app`**: executavel desktop `litegif` com interface grafica nativa em modo imediato (`eframe`/`egui` + OpenGL `glow` + dialogos `rfd`) e autoverificacao headless (`litegif --check [--portable]`).

## Stack tecnologica

| Camada | Crate / Ferramenta | Versao | Justificativa |
| --- | --- | --- | --- |
| Linguagem e Toolchain | Rust (`cargo`, `rustfmt`, `clippy`) | Edition 2021 (`rustc >= 1.81`, local `1.100.1`) | Binario nativo unico, memoria segura sem GC, cold start instantaneo e suporte de primeira classe aos 4 alvos. |
| Interface grafica desktop | `eframe` + `egui` (`glow`, `default_fonts`, `x11`, `wayland`) | `0.31` | 100% Rust (sem compilador C no Windows GNU), compativel com GPUs antigas (OpenGL 2.1+ / Intel HD 3000) e ideal para timeline e canvas interativo. |
| Dialogos nativos de arquivo | `rfd` | `0.15` | Usa COM `IFileDialog` via `windows-sys` no Windows, XDG Portal/GTK no Linux e `NSSavePanel` no macOS. |
| Imagem, quantizacao e GIF89a | `image` (`png`, `gif`), `gif`, `color_quant` | `0.25` / `0.13` / `1.1` | 100% Rust puro, leitura/escrita rapida de quadros PNG, quantizacao NeuQuant / Floyd-Steinberg e compressao LZW GIF89a. |
| Renderizacao tipografica | `ab_glyph` + `epaint_default_fonts` (`UBUNTU_LIGHT`) | `0.2` / `0.31` | Fonte TrueType open-source embutida no binario, garantindo anotacoes de texto identicas nos 3 SOs sem depender de fontes proprietarias do sistema. |
| Serializacao e erros | `serde`, `serde_json`, `thiserror` | `1.0` / `2.0` | Persistencia tipada e resiliente de `config.json` e `manifest.json`; erros de dominio com codigos traduziveis. |
| Plataforma Windows | `windows-sys` (`Gdi`, `Dwm`, `WindowsAndMessaging`, `DataExchange`, `Shell`, `HiDpi`, `Globalization`) | `0.59` | Captura GDI `BitBlt`, `EnumWindows` + DWM, locale nativo e clipboard `CF_HDROP` UTF-16LE sem compilador C externo. |
| Plataforma Linux e macOS | `xcap` + FFI `CoreGraphics` (macOS) + `wl-copy`/`xclip` (Linux) / `osascript` (macOS) | `0.0.14` | Suporte a X11 e Wayland PipeWire no Linux, CoreGraphics/ScreenCaptureKit em macOS ARM64/Intel e clipboard nativo de arquivo `.gif`. |
| Automacao de portao e pacotes | Python 3 stdlib (`scripts/*.py`), Inno Setup 6, `dpkg-deb`/`rpmbuild`/`appimagetool`, `hdiutil` | stdlib | Orquestracao multiplataforma leve (`CARGO_BUILD_JOBS=4`) e geracao de instaladores + portables com `SHA256SUMS.txt`. |

## Diagrama de componentes

```
+-----------------------------------------------------------------------+
|                    crates/litegif-app (bin: litegif)                  |
|  CLI (--check / --portable) | MainShell | CaptureView | AreaOverlay   |
|  EditorView | TimelineWidget | AnnotationCanvas | QualityExportPanel  |
+-------------------+-----------------------------------+---------------+
                    |                                   |
                    v                                   v
+-----------------------------------+   +-------------------------------+
|        crates/litegif-core        |   |    crates/litegif-platform    |
|  LiteGifError | AppSettings       |<--|  ScreenCapturer               |
|  I18nCatalog (pt-BR / en embed)   |   |  WindowProvider               |
|  SessionManager (disk PNGs)       |   |  PermissionChecker            |
|  TimelineState (trim/cuts/undo)   |   |  ClipboardAdapter             |
|  AnnotationStore (text/arrow/rect)|   |  RecordingController (~15fps) |
|  FrameRenderer (ab_glyph + shapes)|   |  cfg(windows): GDI + CF_HDROP |
|  QualityProfile + GifEncoder      |   |  cfg(linux): xcap + uri-list  |
|  ExportService (atomic + cache)   |   |  cfg(macos): xcap + POSIX file|
+-----------------------------------+   +-------------------------------+
```

## Responsabilidades detalhadas

1. **Configuracoes e Modo Portatil (`litegif-core::settings`)**:
   - Ordem de resolucao de `config.json`:
     1. `LITEGIF_CONFIG_DIR` (testes automatizados e verificacao `--check` isolada).
     2. Modo portatil (`--portable` ou arquivo `portable.marker` ao lado do binario / `$APPIMAGE` / `.app`): grava exclusivamente em `<exe_dir>/data/config.json` sem tocar nas pastas do usuario no SO (RNF-07).
     3. Modo instalado padrao: `%APPDATA%\LiteGif\config.json` (Windows), `$XDG_CONFIG_HOME/litegif/config.json` ou `~/.config/litegif/config.json` (Linux) e `~/Library/Application Support/LiteGif/config.json` (macOS).
   - Leitura resiliente (nao-regressao `B-001`): bytes UTF-8 invalidos, JSON truncado ou `schema_version` divergente retornam `AppSettings` padrao com o idioma detectado do SO sem panic. Escrita sempre atomica via `.json.tmp` + `rename`.

2. **Internacionalizacao (`litegif-core::i18n`)**:
   - Catalogos `locales/pt-BR.json` e `locales/en.json` embutidos em tempo de compilacao (`include_str!`) com validacao de paridade 100% de chaves (101+ chaves), textos nao vazios e placeholders `{...}` equivalentes (RNF-06).
   - Deteccao automatica na primeira abertura (`pt*` -> `pt-BR`; demais -> `en`) e troca em tempo real na UI.

3. **Sessoes Temporarias e Captura (`litegif-core::session` + `litegif-platform::recording`)**:
   - Cada gravacao cria `<temp>/litegif-session-<id>/` contendo `frames/000001.png`... e `manifest.json` com timestamps e duracoes reais em milissegundos, mantendo consumo de RAM baixo em maquinas de 8 GB (RNF-04).
   - Limpeza automatica de sessoes orfas na abertura (validando prefixo `litegif-session-` dentro de `temp_dir()` sem seguir symlinks) e remocao imediata ao cancelar gravacao, descartar no editor ou fechar o app.
   - `RecordingController` executa contagem regressiva cancelavel de 3 s seguida de captura em thread dedicada (~15 FPS) comunicando estado via canais/atomicos para a UI.

4. **Linha do Tempo, Cortes e Anotacoes (`litegif-core::timeline` + `annotations` + `renderer`)**:
   - `TimelineState`: `trim_start_ms`, `trim_end_ms`, `cut_ranges` ordenados e mesclados quando adjacentes/sobrepostos, pilha `undo` e `restore_original`. Bloqueia cortes que zerem os quadros ativos (`error.timeline.empty`).
   - `AnnotationStore`: tipos `Text`, `Arrow`, `Rect`, paleta de 6 cores (`#EF4444`, `#EAB308`, `#22C55E`, `#3B82F6`, `#FFFFFF`, `#000000`), intervalo `[start_ms, end_ms]` ou `full_gif`. Rejeita texto em branco, rejeita `NaN`/`Inf` (ref. `B-007`) e normaliza coordenadas invertidas no redimensionamento (ref. `B-010`).
   - `FrameRenderer`: rasteriza retangulos com espessura proporcional, setas vetoriais com cabeca triangular preenchida e textos com contorno de alto contraste usando `UBUNTU_LIGHT` (`ab_glyph`).

5. **Perfis de Qualidade, Codificador GIF89a e Exportacao (`litegif-core::profiles` + `gif_encoder` + `export_service`)**:

| Perfil | Escala padrao | Largura max | FPS padrao | Paleta max | Dithering | Deduplicacao (MAE) |
| --- | --- | --- | --- | --- | --- | --- |
| `Light` (Leve) | 60% | 800 px | 8 fps | 64 cores | Sem dither (NeuQuant) | `MAE <= 2.5` |
| `Balanced` (Equilibrado) | 80% | 1080 px | 12 fps | 128 cores | Sem dither (NeuQuant) | `MAE <= 0.8` |
| `High` (Alta) | 100% | Original | 15 fps | 256 cores | Floyd-Steinberg | `MAE == 0.0` |

   - Overrides opcionais de FPS (`5, 8, 10, 12, 15`) e escala (`50%, 75%, 100%`).
   - Cancelamento cooperativo imediato via `Arc<AtomicBool>` removendo `.tmp` parcial.
   - `ExportService`: cache por hash deterministico do estado (`timeline + anotacoes + perfil/overrides`), escrita atomica preservando pontos intermediarios no nome do arquivo (`demo.v1` -> `demo.v1.gif`, ref. `B-014`), conversao de qualquer falha de `create_dir_all`/escrita em `LiteGifError("error.save.failed", ...)` (ref. `B-015`) e manutencao de `<session_dir>/clipboard.gif` vivo ate o fim da sessao.

## Estrutura de pastas

```
litegif/
├── .cargo/
│   └── config.toml               # [build] jobs = 4 (protecao para 8 GB de RAM)
├── .github/
│   └── workflows/                # CI (Linux/Win/macOS) e Release (4 alvos: instaladores + portables)
├── crates/
│   ├── litegif-core/
│   │   ├── Cargo.toml
│   │   ├── locales/
│   │   │   ├── pt-BR.json        # Catalogo PT-BR (101+ chaves)
│   │   │   └── en.json           # Catalogo EN (101+ chaves)
│   │   ├── src/                  # Dominio puro (errors, models, settings, i18n, session, timeline, ...)
│   │   └── tests/                # Testes de integracao e aceitacao do dominio
│   ├── litegif-platform/
│   │   ├── Cargo.toml
│   │   └── src/                  # Contratos, RecordingController e adaptadores Win/Linux/macOS
│   └── litegif-app/
│       ├── Cargo.toml
│       └── src/                  # Binario litegif (egui/eframe + modo headless --check)
├── docs/
│   ├── visao.md
│   ├── requisitos.md
│   ├── arquitetura.md
│   ├── instalacao.md             # Criado/atualizado em H-015 (PT-BR e EN)
│   └── decisoes/                 # ADRs 001..010
├── equipe/
│   ├── projeto.json              # Comandos do portao via scripts/cargo_gate.py
│   ├── backlog.json              # Historias H-001..H-015 e historico de bugs
│   ├── notas.md
│   ├── portao/
│   ├── revisoes/
│   └── qa/
├── packaging/
│   ├── assets/                   # litegif.png, litegif.ico, litegif.icns
│   ├── linux/                    # litegif.desktop e metadados Linux (H-015)
│   ├── macos/                    # Info.plist template (H-015)
│   └── windows/
│       └── litegif.iss           # Script Inno Setup 6 por usuario (PT-BR/EN)
├── scripts/
│   ├── cargo_gate.py             # Runner multiplataforma do portao (CARGO_BUILD_JOBS=4)
│   ├── generate_icons.py         # Gerador deterministico de icones PNG/ICO/ICNS
│   ├── checksums.py              # Geracao e verificacao de SHA256SUMS.txt
│   └── package_*.py              # Empacotamento Windows, Linux e macOS (H-015)
├── Cargo.toml
├── Cargo.lock
├── README.md
└── CHANGELOG.md
```

## Padroes de codigo, seguranca e qualidade

- **Formatacao e Lint**: `cargo fmt --all -- --check` e `cargo clippy --workspace --all-targets -- -D warnings` obrigatorios no portao.
- **Zero `unwrap`/`expect` em I/O e entrada de usuario**: todas as operacoes de disco, JSON, captura, janelas e clipboard retornam `litegif_core::errors::Result<T>` com codigos traduziveis.
- **Seguranca de FFI e Subprocessos**:
  - Blocos `unsafe` restritos a `crates/litegif-platform` (Win32 / CoreGraphics), sempre acompanhados de comentario `// SAFETY:` explicando invariantes de ponteiro, tamanho de buffer e liberacao RAII de handles (`ReleaseDC`, `DeleteDC`, `DeleteObject`, `CloseClipboard`).
  - Subprocessos (`osascript`, `wl-copy`, `xclip`) chamados exclusivamente via `std::process::Command::new(prog).arg(...)` (nunca `sh -c` ou interpolacao de caminho em script).
- **Restricao de Hardware (8 GB RAM)**: nunca rodar builds Cargo concorrentes; manter `CARGO_BUILD_JOBS=4` sempre ativo.

## Como rodar, testar e empacotar

### Desenvolvimento e Portao de Qualidade

```powershell
# Garantir cargo no PATH da sessao PowerShell (se necessario)
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

# Etapas individuais via runner do portao (aplica CARGO_BUILD_JOBS=4 automaticamente)
python scripts/cargo_gate.py instalar
python scripts/cargo_gate.py lint
python scripts/cargo_gate.py teste
python scripts/cargo_gate.py build
python scripts/cargo_gate.py aceitacao

# Executar o aplicativo desktop localmente
cargo run -p litegif-app --bin litegif

# Executar verificacao headless (inclusive em modo portatil)
cargo run -p litegif-app --bin litegif -- --check --portable

# Rodar o portao oficial da EquipeDev
python C:\Users\XPS\Documents\EquipeDev\ferramentas\devtool.py portao litegif --etapa dev
```

### Empacotamento de Release (Instaladores + Portables — H-015)

- **Windows x64**: `python scripts/package_windows.py` -> gera `setup.exe` (Inno Setup 6) + `portable.zip` (`litegif.exe` + `portable.marker`) + verificacao silenciosa de instalacao/desinstalacao.
- **Linux x64**: `python3 scripts/package_linux.py` -> gera `.deb`, `.rpm`, `.AppImage` e `portable.tar.gz`.
- **macOS (`aarch64-apple-darwin` e `x86_64-apple-darwin`)**: `python3 scripts/package_macos.py --arch <arm64|x64>` -> gera `.dmg` arrastavel para `/Applications` e `portable.zip` com `LiteGif.app`.
- **Checksums**: `python scripts/checksums.py` -> gera e valida `SHA256SUMS.txt`.
