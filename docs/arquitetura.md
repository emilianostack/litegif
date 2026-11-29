# Arquitetura: LiteGif

## Visao geral

O **LiteGif** e um aplicativo desktop multiplataforma (Windows x64, macOS Apple Silicon ARM64 e macOS Intel x86_64), 100% offline, sem conta e focado em gravar telas com fluxo linear (`capturar -> editar -> salvar/copiar`) e gerar arquivos GIF realmente leves.

A arquitetura separa estritamente:
- **Nucleo de dominio (`core/`)**: modelos, linha do tempo com cortes, anotacoes, perfis de qualidade, motor de otimizacao GIF, preferencias e i18n — 100% testavel sem interface grafica nem hardware de tela.
- **Adaptadores de plataforma (`platform/`)**: captura de tela/monitores, enumeracao de janelas, checagem de permissao de gravacao no macOS e copia de arquivo `.gif` para a area de transferencia do sistema.
- **Interface grafica (`ui/`)**: telas enxutas em Tkinter (`ttk` + `tk.Canvas`), desacopladas do dominio via servicos e callbacks, permitindo troca de idioma imediata (`pt-BR` / `en`).

## Stack

| Camada | Tecnologia | Versao alvo | Justificativa |
| --- | --- | --- | --- |
| Linguagem / Runtime | Python | 3.12+ (verificado em 3.12.10) | Ja instalado na maquina de referencia; popular, gratuito, suporte nativo a Windows x64, macOS ARM64 e Intel x86_64 (Universal2). |
| Interface grafica (GUI) | Tkinter + `ttk` (stdlib) | Tcl/Tk 8.6+ | Zero dependencia pesada, abertura < 0,5 s, baixo consumo de RAM (~40-70 MB) em notebook de 8 GB; `tk.Canvas` atende selecao de area, timeline e anotacoes vetoriais. |
| Captura de tela e monitores | `mss` | >= 9.0, < 11.0 | Python puro (~25 KB), rapido, multi-monitor nativo (GDI no Windows, CoreGraphics no macOS ARM64/x86_64). |
| Processamento de imagem e GIF | `Pillow` (`PIL`) | >= 11.0, < 14.0 | Ja instalado (13.0.0), wheels nativos para Win/macOS ARM/Intel, 100% offline, renderizacao de anotacoes (`ImageDraw`) e codificacao GIF com quantizacao e compressao LZW. |
| Janelas, permissoes e clipboard | Adaptadores nativos via `ctypes` / `osascript` | stdlib | Zero binario externo pago ou compilacao C local: Win32 (`user32`/`dwmapi`) no Windows; `CoreGraphics` e `osascript` (`POSIX file`) no macOS. |
| Lint e formatacao | `ruff` | >= 0.9 | Unico binario leve (~11 MB), extremamente rapido em 8 GB RAM, cobre estilo, imports e bugs comuns. |
| Testes automatizados | `pytest` | >= 8.0 | Padrao de mercado em Python, fixtures limpas, execucao headless rapida. |
| Empacotamento nativo (release) | `PyInstaller` (extra opcional `packaging`) | >= 6.10 | Gera bundle nativo leve (~25-35 MB) para Windows x64 (`.exe`) e macOS ARM64/x86_64 (`.app`) usando `packaging/litegif.spec`. |

> **Nota sobre FFmpeg**: embora o notebook local tenha FFmpeg instalado, o motor padrao de GIF do LiteGif usa `Pillow` embutido para manter o app final pequeno (~25-35 MB, sem embutir ~90 MB de binario externo) e garantir comportamento identico e 100% deterministico em Windows, macOS ARM64 e macOS x86_64. A interface `GifEncoder` permite plugar um backend opcional futuramente sem quebrar o dominio.

## Componentes e responsabilidades

```
+-------------------------------------------------------------------+
|                         UI (Tkinter / ttk)                        |
|  MainWindow | CaptureView | AreaOverlay | RecordingBar | Editor   |
|  TimelineCanvas | AnnotationToolbar | ExportPanel | LanguageBar   |
+------------------------------+------------------------------------+
                               | chama servicos / observa eventos
+------------------------------v------------------------------------+
|                     Core (Dominio puro)                           |
|  SessionManager   | CaptureController  | TimelineModel (cortes)   |
|  AnnotationModel  | FrameRenderer      | GifEncoder + Profiles    |
|  ExportService    | SettingsStore      | I18nService              |
+------------------------------+------------------------------------+
                               | interfaces (Protocols)
+------------------------------v------------------------------------+
|                 Platform (Adaptadores por SO)                     |
|  ScreenCapturer (mss) | WindowProvider (Win32 / CoreGraphics)     |
|  PermissionChecker    | ClipboardAdapter (CF_HDROP / POSIX file)  |
+-------------------------------------------------------------------+
```

1. **Captura (`core/capture.py` + `platform/screen.py` + `platform/windows_os.py` + `platform/macos_os.py`)**:
   - Modos: `area` (retangulo livre com validacao minima de 16x16 px), `window` (lista janelas visiveis com titulo e retangulo real) e `screen` (lista monitores conectados).
   - Checa permissao de gravacao de tela antes de iniciar (`PermissionChecker`); no macOS usa `CGPreflightScreenCaptureAccess` / `CGRequestScreenCaptureAccess` e exibe orientacao clara no idioma ativo quando negada.
   - Contagem regressiva de 3 segundos cancelavel, seguida de loop de captura em thread dedicada (`CaptureWorker`) gravando quadros numerados em pasta temporaria da sessao com timestamps reais em milissegundos (`manifest.json`), evitando acumulo em RAM.
   - Ao clicar em **Cancelar** (na contagem ou durante gravacao), encerra a thread e apaga imediatamente a pasta temporaria.

2. **Editor, Linha do Tempo e Cortes (`core/timeline.py` + `ui/editor_view.py`)**:
   - `RecordingSession` representa os quadros gravados (indice, caminho do arquivo, timestamp_ms, duracao_ms, largura, altura).
   - `TimelineState` gerencia edicao nao destrutiva:
     - `trim_start_ms`, `trim_end_ms` (ajuste de inicio e fim).
     - `cut_ranges`: lista de intervalos removidos do meio (`CutRange(start_ms, end_ms)`).
     - Pilha de historico (`undo_stack`) para **Desfazer** e acao **Restaurar original**.
     - Regra de seguranca: bloqueia qualquer corte que deixe 0 quadros ativos ou duracao <= 0 ms, retornando `LiteGifError("error.timeline.empty")`.
   - A pre-visualizacao carrega sob demanda com cache LRU de ate 30 quadros dimensionados para a viewport, mantendo uso de RAM baixo em 8 GB.

3. **Anotacoes (`core/annotations.py` + `core/renderer.py`)**:
   - Tipos suportados na v1: `text`, `arrow` e `rect`.
   - Coordenadas em pixels da gravacao original (`x`, `y`, `x2`, `y2`), com `color` (hex), `stroke_width`, `text`, `font_size`, `full_gif: bool`, `start_ms`, `end_ms`.
   - Regras de validacao: anotacao `text` com texto vazio ou apenas espacos e rejeitada/descartada (nunca cria elemento vazio quebrado).
   - `FrameRenderer` renderiza as anotacoes ativas em cada quadro via `PIL.ImageDraw` na exportacao, mantendo fidelidade visual com o `tk.Canvas` da pre-visualizacao.

4. **Geracao e Otimizacao de GIF Leve (`core/gif_encoder.py` + `core/profiles.py`)**:
   - Tres perfis simples com parametros claros:

| Perfil | Escala padrao | Largura maxima | FPS alvo | Paleta max | Dithering | Deduplicacao |
| --- | --- | --- | --- | --- | --- | --- |
| `light` (Leve) | 60% | 800 px | 8 fps | 64 cores | `NONE` (otima compressao LZW em UI) | Tolerancia leve (MAE <= 2.5) |
| `balanced` (Equilibrado) | 80% | 1080 px | 12 fps | 128 cores | `NONE` | Tolerancia minima (MAE <= 0.8) |
| `high` (Alta) | 100% | Original | 15 fps | 256 cores | `FLOYDSTEINBERG` | Apenas identicos (MAE == 0) |

   - Ajustes basicos opcionais: taxa de quadros (`5`, `8`, `10`, `12`, `15` fps) e escala (`50%`, `75%`, `100%`).
   - Pipeline de exportacao:
     1. Filtra quadros ativos conforme `TimelineState`.
     2. Reamostra para o FPS escolhido preservando duracao real.
     3. Aplica redimensionamento (`LANCZOS`) mantendo proporcao (dimensao minima 16 px).
     4. Renderiza anotacoes ativas naquele timestamp.
     5. Funde quadros consecutivos iguais/quase-iguais somando suas duracoes (grande reducao em gravacoes de tela).
     6. Quantiza cada quadro com paleta adaptativa (`MEDIANCUT`/`FASTOCTREE`) respeitando `max_colors` e `dither`.
     7. Salva GIF animado com `save_all=True, optimize=True, loop=0, disposal=2` em arquivo temporario atomico.
   - **Cancelamento seguro**: o codificador verifica `threading.Event` (`cancel_event`) a cada quadro; ao cancelar, interrompe o loop imediatamente, remove arquivo parcial e retorna estado cancelado sem travar a UI.
   - **Tamanho exibido**: exibe estimativa rapida ao alterar perfil/ajustes e atualiza para o tamanho exato em bytes/KB/MB ao gerar (com cache por assinatura do estado de edicao+perfil para reutilizar entre Salvar e Copiar).

5. **Salvar e Copiar para Area de Transferencia (`core/export_service.py` + `platform/clipboard.py`)**:
   - **Salvar GIF**: escrita atomica (gera em `.tmp` e substitui), tratando `PermissionError` e `OSError` (disco cheio, pasta somente leitura) sem fechar o app, exibindo erro claro traduzido e permitindo escolher outro local. Persiste `last_save_dir` em `config.json`.
   - **Copiar GIF**:
     - Windows: `ctypes` nativo (`user32` / `kernel32`) gravando estrutura `DROPFILES` em formato `CF_HDROP` (UTF-16LE), permitindo `Ctrl+V` como arquivo `.gif` em Explorer, Teams, Slack, Discord e documentos.
     - macOS: `osascript` chamado com `shell=False` e caminho passado via `argv` (`set the clipboard to (POSIX file (item 1 of argv))`), permitindo `Cmd+V` no Finder, Slack, Messages e navegadores.
     - O arquivo copiado permanece em `<session_dir>/clipboard.gif` ate o fechamento do app (quando toda a pasta temporaria e apagada).

6. **Internacionalizacao (`core/i18n.py` + `i18n/locales/*.json`)**:
   - Arquivos `pt-BR.json` e `en.json` em UTF-8 com chaves hierarquicas planas.
   - Primeira abertura: detecta locale do SO (`pt*` -> `pt-BR`; demais -> `en`).
   - Troca manual atualiza o `I18nService`, notifica todos os observadores da UI em tempo real e salva em `config.json`.

## Dados e armazenamento local

O aplicativo nao possui banco de dados nem comunicacao de rede. Todos os dados sao locais:

1. **Configuracoes do usuario (`config.json`)**:
   - Windows: `%APPDATA%\LiteGif\config.json`
   - macOS: `~/Library/Application Support/LiteGif/config.json`
   - Testes/sobrescrita: variavel de ambiente `LITEGIF_CONFIG_DIR`.
   - Esquema:
     ```json
     {
       "schema_version": 1,
       "language": "pt-BR",
       "last_save_dir": "",
       "last_profile": "balanced"
     }
     ```
2. **Sessao temporaria de gravacao (`<temp>/litegif-session-<id>/`)**:
   - `manifest.json`: metadados da captura (`width`, `height`, `created_at`, lista de `{index, file, timestamp_ms, duration_ms}`).
   - `frames/000001.png`, ...: quadros individuais em disco (evita consumo excessivo de RAM).
   - `export_cache.gif` / `clipboard.gif`: artefato gerado para exibicao de tamanho exato e copia rapida.
   - Politica de limpeza: removida automaticamente ao cancelar gravacao, descartar no editor, iniciar nova gravacao ou encerrar o aplicativo (`atexit` + fechamento de janela). Na inicializacao, remove pastas `litegif-session-*` orfas de execucoes anteriores encerradas abruptamente.

## Seguranca e privacidade

- **100% offline**: zero chamadas HTTP, zero telemetria, zero contas ou tokens.
- **Validacao de entrada**: dimensoes de area (`>= 16x16`), intervalos de tempo dentro `[0, duracao]`, texto de anotacao nao vazio, caminhos validados.
- **Sem shell injection**: chamadas externas no macOS (`osascript`) usam obrigatoriamente lista de argumentos (`shell=False`) e passagem de caminho por `argv`, nunca interpolacao de string.
- **Permissoes minimas**: somente captura sob acao explicita da pessoa usuaria; leitura/escrita apenas na pasta temporaria propria, `config.json` e destino escolhido ao salvar.

## Estrutura de pastas

```
litegif/
├── docs/
│   ├── visao.md
│   ├── requisitos.md
│   ├── arquitetura.md
│   └── decisoes/
│       ├── 001-stack-python-tkinter-pillow-mss.md
│       ├── 002-armazenamento-sessao-disco-e-limpeza.md
│       ├── 003-pipeline-otimizacao-gif-leve.md
│       ├── 004-adaptadores-plataforma-captura-e-clipboard.md
│       ├── 005-internacionalizacao-dinamica-ptbr-en.md
│       └── 006-estrategia-build-portao-e-empacotamento-macos.md
├── equipe/
│   ├── projeto.json
│   ├── backlog.json
│   ├── notas.md
│   ├── portao/
│   ├── revisoes/
│   └── qa/
├── src/
│   └── litegif/
│       ├── __init__.py
│       ├── __main__.py
│       ├── app.py                # Ponto de entrada GUI e --check headless
│       ├── core/
│       │   ├── __init__.py
│       │   ├── errors.py         # Excecoes de dominio com codigos traduziveis
│       │   ├── models.py         # Dataclasses de dominio
│       │   ├── settings.py       # Leitura/escrita de config.json
│       │   ├── i18n.py           # Servico de traducao pt-BR / en
│       │   ├── session.py        # Gerenciamento de pasta temporaria e limpeza
│       │   ├── capture.py        # Controlador de gravacao (contagem, worker, cancel)
│       │   ├── timeline.py       # Cortes (trim + meio), desfazer e restaurar
│       │   ├── annotations.py    # Gestao e validacao de anotacoes
│       │   ├── renderer.py       # Desenho de anotacoes em quadros (Pillow)
│       │   ├── profiles.py       # Perfis Leve / Equilibrado / Alta e overrides
│       │   ├── gif_encoder.py    # Otimizacao, deduplicacao, quantizacao, cancelamento
│       │   └── export_service.py # Orquestra gerar, estimar, salvar atomico e copiar
│       ├── platform/
│       │   ├── __init__.py
│       │   ├── contracts.py      # Protocols para captura, janelas, permissao, clipboard
│       │   ├── screen.py         # Captura com mss
│       │   ├── windows_os.py     # Win32 EnumWindows + CF_HDROP clipboard
│       │   ├── macos_os.py       # CoreGraphics janelas/permissoes + osascript clipboard
│       │   └── factory.py        # Selecao do adaptador conforme sys.platform
│       ├── ui/
│       │   ├── __init__.py
│       │   ├── theme.py          # Estilo ttk leve e consistente (Win/macOS)
│       │   ├── main_window.py    # Janela principal, seletor de idioma e navegacao
│       │   ├── capture_view.py   # Selecao de modo (area/janela/tela) e gravacao
│       │   ├── area_overlay.py   # Overlay para arrastar retangulo de area recortada
│       │   ├── editor_view.py    # Pre-visualizacao, timeline, anotacoes e exportacao
│       │   └── widgets.py        # Controles reutilizaveis (timeline canvas, tooltips)
│       └── i18n/
│           └── locales/
│               ├── pt-BR.json
│               └── en.json
├── tests/
│   ├── conftest.py
│   ├── test_smoke.py
│   └── test_i18n.py
├── packaging/
│   └── litegif.spec              # Especificacao PyInstaller (Windows x64 e macOS)
├── scripts/
│   ├── setup_env.py              # Cria .venv e instala dependencias (Win/macOS)
│   ├── run_venv.py               # Executa comandos no Python da .venv (Win/macOS)
│   ├── build_check.py            # Verificacao rapida de build do portao (dev/qa)
│   └── build_bundle.py           # Empacotamento nativo de release via PyInstaller
├── pyproject.toml
├── README.md
└── CHANGELOG.md
```

## Padroes de codigo e testes

- **Estilo e formatacao**: PEP 8 validado por `ruff` (`line-length = 100`, target `py312`, regras `E`, `F`, `I`, `B`, `UP`, `W`).
- **Nomenclatura**: modulos e funcoes em `snake_case`, classes e `Protocol`/`dataclass` em `PascalCase`, constantes em `UPPER_SNAKE_CASE`. Codigo em ingles tecnico; textos exibidos ao usuario exclusivamente nos arquivos `pt-BR.json` e `en.json` (nunca strings hardcoded na UI).
- **Tipagem**: type hints obrigatorios em funcoes publicas e modelos (`from __future__ import annotations`).
- **Tratamento de erro**: excecoes especificas de dominio herdando de `LiteGifError(code, details)` em `core/errors.py`. A camada `ui/` converte `code` em mensagem localizada via `I18nService` — nenhuma excecao de IO/SO deve derrubar o app silenciosamente.
- **Logs**: `logging` padrao do Python (`INFO` por padrao, configuravel por `LITEGIF_LOG_LEVEL`), sem gravar conteudo de tela ou dados sensiveis em log.
- **Testes**:
  - Regras de dominio testadas de forma rapida e deterministica em `tests/` (sem depender de monitor fisico, rede ou janela aberta).
  - Adaptadores de SO (`platform/`) testados via mocks de chamadas de sistema (`ctypes`/`subprocess`) e testes de contrato.
  - RNF-03 (GIF leve <= 50% do perfil Alta) e RNF-06 (paridade 100% `pt-BR`/`en`) validados automaticamente no `pytest`.

## Como rodar, testar e buildar

### Ambiente local (Windows e macOS)

```powershell
# 1. Instalar ambiente virtual (.venv) e dependencias de desenvolvimento
python scripts/setup_env.py

# 2. Rodar o aplicativo
python scripts/run_venv.py -m litegif

# 3. Rodar os comandos do portao (lint, teste e build de verificacao)
python scripts/run_venv.py -m ruff check src tests scripts
python scripts/run_venv.py -m pytest -q
python scripts/run_venv.py scripts/build_check.py
```

### Empacotamento nativo para distribuicao (Release)

- **Windows x64** (executavel local):
  ```powershell
  python scripts/run_venv.py -m pip install -e ".[packaging]"
  python scripts/run_venv.py scripts/build_bundle.py
  # Saida: dist/LiteGif/LiteGif.exe
  ```
- **macOS Apple Silicon (`arm64`) e Intel (`x86_64`)**:
  - Por restricao nativa de binarios Mach-O e frameworks Tcl/Tk do macOS, o pacote `.app` nao pode ser compilado a partir do Windows.
  - O mesmo comando `python3 scripts/build_bundle.py` gera `dist/LiteGif.app` nativamente quando executado em macOS `arm64` e macOS `x86_64` (usando Python 3.12 oficial Universal2), seja em um Mac local ou em runners gratuitos de GitHub Actions (`macos-14` para ARM64 e `macos-13`/`macos-15-intel` para Intel x86_64) caso a pessoa autorize no futuro.

### Instaladores nativos e automacao de release (v0.2.0 — RF-11, ADR-007)

Para distribuir o LiteGif sem exigir Python instalado, a camada de empacotamento e separada do portao leve (`scripts/build_check.py`, que continua rodando em < 5 s no notebook de 8 GB):

- **Icones reproduziveis (`scripts/generate_icons.py`)**: gera `packaging/assets/litegif.png` (1024x1024), `litegif.ico` (16..256 px) e `litegif.icns` via Pillow, garantindo fonte versionavel e deterministica.
- **Windows x64 (`H-009`)**:
  - `scripts/build_bundle.py` + `packaging/litegif.spec`: gera `dist/LiteGif/LiteGif.exe` com icone, versao de `litegif.__version__` e traducoes PT-BR/EN embutidas, executando smoke test `--check` isolado.
  - `packaging/windows/litegif.iss` + `scripts/build_windows_installer.py`: compila via Inno Setup 6 (`ISCC.exe`) o instalador `dist/release/LiteGif-<versao>-windows-x64-setup.exe` (`PrivilegesRequired=lowest`, multiligue PT-BR/EN, atalho Menu Iniciar e desinstalador limpo), empacota `dist/release/LiteGif-<versao>-windows-x64-portable.zip` e gera `dist/release/SHA256SUMS.txt` (`scripts/checksums.py`).
  - `scripts/verify_windows_installer.py`: instala silenciosamente o `.exe` em pasta temporaria (`/VERYSILENT /DIR=<tmp>`), roda `<tmp>\LiteGif.exe --check`, desinstala silenciosamente e valida ausencia de lixo residual.
- **macOS ARM64 / Intel x86_64 e CI (`H-010`)**:
  - `packaging/litegif.spec` (bloco `darwin`) + `scripts/build_macos_dmg.py`: gera `dist/LiteGif.app` (com `litegif.icns`, `CFBundleShortVersionString`, `CFBundleVersion`, `NSHighResolutionCapable` e `NSScreenCaptureUsageDescription`), valida `--check` e `Info.plist`, e empacota `dist/release/LiteGif-<versao>-macos-<arch>.dmg` arrastavel para `/Applications` via `hdiutil create -format UDZO` + `SHA256SUMS.txt`.
  - `.github/workflows/release-installers.yml`: workflow disparado por `workflow_dispatch` ou tag `v*` gerando os 4 artefatos (`windows-x64-setup.exe`, `windows-x64-portable.zip`, `macos-arm64.dmg`, `macos-x86_64.dmg`) e `SHA256SUMS.txt` consolidado.
  - `docs/instalacao.md`: guia em PT-BR e EN cobrindo abertura inicial sem assinatura paga (SmartScreen no Windows e Gatekeeper/Gravacao de Tela no macOS), verificacao de checksum SHA-256 e geracao local de `.dmg` em um Mac.
