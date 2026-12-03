# ADR-008: Reescrita nativa em Rust com Cargo Workspace e egui/eframe multiplataforma

## Contexto

Com os ciclos `v0.1.0` e `v0.2.0` em Python concluidos e preservados na branch `legacy/python-v0.2` (tag `v0.2.0-python`), a pessoa usuaria aprovou a evolucao do **LiteGif** (`v0.3.0`) para uma arquitetura **100% nativa em Rust**, ampliando o suporte para **Linux (`x86_64`)**, **Windows (`x86_64`)**, **macOS Apple Silicon (`aarch64-apple-darwin`)** e **macOS Intel (`x86_64-apple-darwin`)**, sem depender de interpretador Python, Electron/WebView ou FFmpeg externo (RNF-01, RNF-02).

A maquina de desenvolvimento local e um Dell XPS L502X (Windows 10 x64, GPU Intel HD 3000 Sandy Bridge, 8 GB de RAM) equipada com `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu` + linker LLD autocontido, sem compilador C externo nem Visual Studio Build Tools pesados).

## Decisao

1. **Cargo Workspace modular (`resolver = "2"`, edicao `2021`, versao `0.3.0`)** dividido em 3 crates com fronteiras estritas:
   - `crates/litegif-core`: dominio puro e 100% deterministico — erros traduziveis (`thiserror`), configuracoes com modo portatil (`serde` / `serde_json`), catalogo bilingue embutido (`pt-BR.json` e `en.json` via `include_str!`), gerenciamento atomico de sessoes em disco (`litegif-session-*`), `TimelineState` nao destrutiva com undo/restore, `AnnotationStore`, `FrameRenderer` (com fonte open-source `UBUNTU_LIGHT` via `epaint_default_fonts` + `ab_glyph`), `GifEncoder` GIF89a (`image`, `gif`, `color_quant`) e `ExportService`. Zero dependencia de SO grafico ou rede.
   - `crates/litegif-platform`: contratos (`ScreenCapturer`, `WindowProvider`, `PermissionChecker`, `ClipboardAdapter`), `RecordingController` em thread dedicada (~15 FPS) e implementacoes condicionais por `cfg(target_os)` para Windows, Linux e macOS.
   - `crates/litegif-app` (`[[bin]] name = "litegif"`): interface desktop nativa imediata com `eframe` + `egui` (backend OpenGL `glow`, features `default_fonts`, `x11`, `wayland`) + dialogos nativos de arquivo via `rfd`, alem do modo CLI headless `--check` (`--portable`).
2. **Protecao de memoria e compilacao sem C externo no Windows GNU**:
   - Configurar `.cargo/config.toml` com `[build] jobs = 4` e `CARGO_BUILD_JOBS=4` em `scripts/cargo_gate.py` para manter o consumo de RAM confortavel nos 8 GB.
   - Selecionar crates 100% Rust no alvo `x86_64-pc-windows-gnu` (`image` sem features C, `gif`, `color_quant`, `ab_glyph`, `windows-sys`, `eframe`/`glow`, `rfd`), evitando falha por falta de `gcc.exe`/`cl.exe`.
   - Usar backend `glow` (OpenGL 2.1+/ES) no `eframe` em vez de `wgpu` para garantir compatibilidade com GPUs mais antigas (como Intel HD 3000 no Windows/Linux) e menor tempo de compilacao/tamanho binario.

## Alternativas consideradas

1. **Tauri 2 (Rust + WebView2/WebKitGTK)**: exige stack frontend Node/JS adicional, depende de `WebView2` no Windows e `webkit2gtk` pesado no Linux (dificultando binarios portateis enxutos e `.AppImage` pequenos). Rejeitada.
2. **iced ou Slint**: `iced` usa `wgpu` por padrao (maior tempo de build, consumo de RAM no linker e incompatibilidade ocasional com GPUs pre-DX12/Vulkan como Sandy Bridge sem fallback); `Slint` adiciona DSL propria e licenciamento especifico. Rejeitadas em favor de `egui`/`eframe` (`glow`, MIT/Apache-2.0, maduro para canvas customizado de timeline e anotacoes).
3. **Manter Python + PyInstaller adicionando Linux**: bundles de 30-50 MB com tempo de cold start maior e dependencia de Tcl/Tk do sistema ou empacotado. Substituida pela reescrita em Rust solicitada pela pessoa.

## Consequencias

- **Positivas**: binario nativo unico e leve (~5-12 MB stripped), cold start instantaneo (< 0,3 s), uso minimo de RAM, zero dependencia de runtime externo, renderizacao de texto identica nos 3 SOs via fonte TrueType embutida e compilacao limpa no toolchain `x86_64-pc-windows-gnu`.
- **Negativas / cuidados**: widgets customizados como `TimelineWidget` (alcas de trim + Shift-arraste) e canvas de anotacoes + overlay multi-monitor de recorte precisam ser desenhados sobre `egui::Painter` com conversao rigorosa de coordenadas fisicas/logicas (`pixels_per_point`).
