# ADR-009: Adaptadores nativos de captura de tela, janelas, permissoes e clipboard de arquivo (Windows, Linux e macOS)

## Contexto

O LiteGif precisa capturar regiao recortada, janela especifica ou monitor inteiro (~15 FPS) e copiar o arquivo `.gif` exportado diretamente para a area de transferencia do sistema operacional (permitindo `Ctrl+V` / `Cmd+V` como arquivo em gerenciadores de arquivos, chats e navegadores) em **Windows x64**, **Linux x64 (X11 e Wayland)** e **macOS (ARM64 e Intel x86_64)** (RF-01, RF-02, RF-07, RNF-01, RNF-05).

Crates genericas de clipboard (como `arboard`) copiam texto ou bitmap cru em memoria (que cola como PNG estatico, perdendo a animacao do GIF!), nao arquivo `.gif` nativo. Da mesma forma, APIs exclusivas do Windows 10 1903+ (`Windows.Graphics.Capture`) ou DXGI Desktop Duplication falham em GPUs antigas (ex.: Intel HD 3000 no Windows 10) ou sessoes remotas.

## Decisao

Isolar todas as integracoes de SO em `crates/litegif-platform` atras das traits `ScreenCapturer`, `WindowProvider`, `PermissionChecker` e `ClipboardAdapter`, com implementacoes nativas por `cfg`:

1. **Windows (`cfg(windows)` via `windows-sys`, zero compilador C)**:
   - **DPI e Monitores**: `EnumDisplayMonitors` + `GetMonitorInfoW` (e `GetDpiForMonitor` quando disponivel) com coordenadas virtuais multi-monitor completas (incluindo monitores secundarios em coordenadas negativas).
   - **Captura de quadros**: GDI `GetDC(NULL)` + `CreateCompatibleDC` + `CreateCompatibleBitmap` + `BitBlt(..., SRCCOPY)` + `GetDIBits` convertendo BGRA para RGBA — 100% compativel desde GPUs antigas (Intel HD 3000) ate sistemas modernos, rapido para ~15 FPS.
   - **Janelas**: `EnumWindows` filtrando `IsWindowVisible`, titulo UTF-16 nao vazio (`GetWindowTextW`), excluindo janelas cloaked (`DwmGetWindowAttribute` `DWMWA_CLOAKED`), usando bounds reais `DWMWA_EXTENDED_FRAME_BOUNDS` (fallback `GetWindowRect`) com tamanho minimo `16x16 px`.
   - **Clipboard de arquivo `.gif`**: `OpenClipboard` + `EmptyClipboard` + `GlobalAlloc(GMEM_MOVEABLE)` populando estrutura `DROPFILES` (`pFiles = 20`, `fWide = 1`) seguida do caminho absoluto UTF-16LE duplamente terminado em `0x0000` + `SetClipboardData(CF_HDROP, ...)`.

2. **Linux (`cfg(target_os = "linux")` via `xcap` + ferramentas padrao X11/Wayland)**:
   - **Monitores, Janelas e Captura**: `xcap` (`Monitor::all()`, `Window::all()`, `capture_image()`), suportando X11 (`xcb`) e Wayland (PipeWire / XDG Desktop Portal) e recortando a sub-regiao validada.
   - **Clipboard de arquivo `.gif`**: grava URI RFC 8089 (`file:///caminho/codificado/clipboard.gif\r\n`) e payload GNOME/GTK (`copy\nfile:///...`) invocando de forma segura sem shell (`Command::new`, nunca `sh -c`) `wl-copy` em sessoes Wayland (`WAYLAND_DISPLAY`) com fallback `xclip -selection clipboard -t text/uri-list` / `xsel` em X11, retornando `LiteGifError("error.clipboard.failed", ...)` claro caso nenhum utilitario de clipboard esteja disponivel.

3. **macOS (`cfg(target_os = "macos")` para `aarch64` e `x86_64`)**:
   - **Permissao de Gravacao de Tela**: FFI direto em `CoreGraphics` (`CGPreflightScreenCaptureAccess` / `CGRequestScreenCaptureAccess`), retornando `error.permission.screen_recording` amigavel quando negada sem travar o app.
   - **Monitores, Janelas e Captura**: `xcap` sobre CoreGraphics / ScreenCaptureKit, respeitando fator de escala Retina.
   - **Clipboard de arquivo `.gif`**: `Command::new("osascript")` passando `-e "on run argv"` / `-e "set the clipboard to (POSIX file (item 1 of argv))"` / `-e "end run"` e o caminho absoluto como argumento separado (`argv`), prevenindo qualquer injecao de comando.

4. **Ciclo de vida de `clipboard.gif` e testes deterministas**:
   - Ao copiar, `ExportService` mantem `<session_dir>/clipboard.gif` intacto enquanto a sessao estiver aberta (para que aplicativos de destino leiam o arquivo ao colar), removendo-o junto com a sessao ao encerrar/descartar.
   - Toda a logica de construcao de buffers (`DROPFILES` UTF-16LE, `file://` URI percent-encoded, argumentos `osascript`, filtragem de janelas `>= 16x16` e `RecordingController`) possui testes unitarios puros independentes de sessao grafica ativa.

## Alternativas consideradas

1. **Copiar imagem para clipboard via `arboard::Clipboard::set_image`**: cola apenas um unico quadro estatico bitmap (PNG/DIB), destruindo a animacao GIF89a. Rejeitada.
2. **Usar `Windows.Graphics.Capture` exclusivamente no Windows**: exige WinRT/Direct3D11 e falha em hardware antigo ou sessoes sem compositor D3D11 completo. Rejeitada como backend primario em favor de GDI `BitBlt`.
3. **Embutir servidor X11/Wayland persistente em background para clipboard Linux**: no X11/Wayland o dono da selecao precisa permanecer vivo servindo o alvo MIME mesmo se a pessoa fechar ou trocar a tela; delegar a `wl-copy`/`xclip` (ou manter o arquivo vivo na sessao) integra nativamente com GNOME Files, Dolphin, Slack, Discord e navegadores sem threads X11 bloqueantes.

## Consequencias

- **Positivas**: captura e `Ctrl+V`/`Cmd+V` de arquivo `.gif` animado funcionando nativamente nas 4 plataformas alvo; zero dependencia C no Windows; zero risco de shell injection.
- **Negativas / cuidados**: no Linux, ambientes minimos sem `wl-copy` (Wayland) ou `xclip` (X11) exibem mensagem clara orientando salvar o GIF em disco ou instalar o utilitario do ambiente grafico (documentado em `docs/instalacao.md`).
