# Decisoes de arquitetura (ADR)

Um arquivo por decisao: `NNN-titulo.md` com Contexto, Decisao, Alternativas e Consequencias.

## Edicao Rust Multiplataforma (`v0.3.0+` — vigente na `main`)

- [ADR-008: Reescrita nativa em Rust com Cargo Workspace e egui/eframe multiplataforma](008-reescrita-rust-workspace-egui-multiplataforma.md)
- [ADR-009: Adaptadores nativos de captura de tela, janelas, permissoes e clipboard de arquivo (Windows, Linux e macOS)](009-captura-e-clipboard-nativos-windows-linux-macos.md)
- [ADR-010: Estrategia de instaladores nativos, versoes portateis e CI/CD nas quatro plataformas](010-instaladores-e-portables-quatro-plataformas.md)
- [ADR-011: Servidor MCP embutido (`litegif mcp`) para assistentes de IA](011-servidor-mcp.md)
- [ADR-012: Segundo plano e atalhos globais (`Alt+Shift+1/2/3`, macOS `⌃⇧1/2/3`)](012-segundo-plano-e-atalhos-globais.md)

## Historico do Ciclo Python (`v0.1.0`..`v0.2.0` — preservado em `legacy/python-v0.2`)

- [ADR-001: Escolha da stack Python 3.12 + Tkinter/ttk + Pillow + mss](001-stack-python-tkinter-pillow-mss.md) *(substituido por ADR-008)*
- [ADR-002: Armazenamento de sessao em disco e limpeza](002-armazenamento-sessao-disco-e-limpeza.md) *(principios mantidos em Rust)*
- [ADR-003: Pipeline de otimizacao de GIF leve](003-pipeline-otimizacao-gif-leve.md) *(perfis e pipeline portados para Rust)*
- [ADR-004: Adaptadores de plataforma para captura e clipboard](004-adaptadores-plataforma-captura-e-clipboard.md) *(expandido para Linux/Rust no ADR-009)*
- [ADR-005: Internacionalizacao dinamica PT-BR e EN](005-internacionalizacao-dinamica-ptbr-en.md) *(catalogos preservados e embutidos em Rust)*
- [ADR-006: Portao de qualidade leve local e empacotamento](006-estrategia-build-portao-e-empacotamento-macos.md) *(evoluido no ADR-010)*
- [ADR-007: Instaladores Windows/macOS e CI de release](007-instaladores-windows-macos-e-workflow-release.md) *(expandido para 4 plataformas + portables no ADR-010)*
