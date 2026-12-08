# Architecture decision records (ADR)

One file per decision: `NNN-title.md` with Context, Decision, Alternatives and Consequences.
(File names are kept in Portuguese so existing links keep working.)

## Rust cross-platform edition (`v0.3.0+` — current on `main`)

- [ADR-008: Native Rust rewrite with a Cargo workspace and cross-platform egui/eframe](008-reescrita-rust-workspace-egui-multiplataforma.md)
- [ADR-009: Native screen capture, window, permission and file-clipboard adapters (Windows, Linux and macOS)](009-captura-e-clipboard-nativos-windows-linux-macos.md)
- [ADR-010: Native installers, portable builds and CI/CD on the four platforms](010-instaladores-e-portables-quatro-plataformas.md)
- [ADR-011: Built-in MCP server (`litegif mcp`) for AI assistants](011-servidor-mcp.md)
- [ADR-012: Background mode and global shortcuts (`Ctrl+Shift+F1/F2/F3`, macOS `⌃⌥1/2/3`; revised in H-023 and H-024)](012-segundo-plano-e-atalhos-globais.md)

## Python cycle history (`v0.1.0`..`v0.2.0` — preserved on `legacy/python-v0.2`)

- [ADR-001: Choosing the Python 3.12 + Tkinter/ttk + Pillow + mss stack](001-stack-python-tkinter-pillow-mss.md) *(superseded by ADR-008)*
- [ADR-002: Storing temporary frames on disk per session](002-armazenamento-sessao-disco-e-limpeza.md) *(principles kept in Rust)*
- [ADR-003: Lightweight GIF optimization pipeline](003-pipeline-otimizacao-gif-leve.md) *(profiles and pipeline ported to Rust)*
- [ADR-004: Platform adapters for capture and clipboard](004-adaptadores-plataforma-captura-e-clipboard.md) *(extended to Linux/Rust in ADR-009)*
- [ADR-005: Dynamic PT-BR and EN internationalization](005-internacionalizacao-dinamica-ptbr-en.md) *(catalogs kept and embedded in Rust)*
- [ADR-006: Light local quality gate and packaging](006-estrategia-build-portao-e-empacotamento-macos.md) *(evolved in ADR-010)*
- [ADR-007: Windows/macOS installers and release CI](007-instaladores-windows-macos-e-workflow-release.md) *(expanded to 4 platforms + portable builds in ADR-010)*
