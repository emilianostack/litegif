# ADR-004: Adaptadores nativos leves por SO para janelas, permissoes e clipboard

## Contexto

O LiteGif precisa listar janelas abertas, verificar permissao de gravacao de tela (critico no macOS — RNF-05) e copiar o arquivo `.gif` gerado para a area de transferencia de modo que possa ser colado como arquivo em chats, e-mails e documentos tanto no Windows quanto no macOS (RF-07).

## Decisao

Definir contratos (`Protocol`) em `src/litegif/platform/contracts.py` (`ScreenCapturer`, `WindowProvider`, `PermissionChecker`, `ClipboardAdapter`) com implementacoes isoladas por SO:
- **Captura de tela/monitores**: `mss` em ambas as plataformas.
- **Windows (`windows_os.py`)**:
  - Janelas: `ctypes` chamando `user32.EnumWindows`, `IsWindowVisible`, `GetWindowTextW` e `dwmapi.DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` para obter as coordenadas visiveis reais da janela.
  - Permissoes: grava tela diretamente sem bloqueio de permissao do SO (retorna permitido).
  - Clipboard de arquivo `.gif`: `ctypes` gravando estrutura `DROPFILES` em formato `CF_HDROP` (UTF-16LE) na area de transferencia do Windows.
- **macOS (`macos_os.py`)**:
  - Permissoes: `ctypes` sobre `/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics` chamando `CGPreflightScreenCaptureAccess` e `CGRequestScreenCaptureAccess`, retornando instrucao clara para habilitar em Ajustes do Sistema -> Privacidade e Seguranca -> Gravacao de Tela quando negada.
  - Janelas: listagem via `CoreGraphics` (`CGWindowListCopyWindowInfo`) ou script AppleScript/JXA seguro (`shell=False`) sem exigir `pyobjc`.
  - Clipboard de arquivo `.gif`: `subprocess.run(["osascript", "-e", "on run argv\nset the clipboard to (POSIX file (item 1 of argv))\nend run", str(gif_path)], shell=False)` — seguro contra injecao de comando e zero dependencias extras.

## Alternativas consideradas

1. **Dependencias pesadas especificas por SO (`pywin32` + `pyobjc`)**: aumentam complexidade de instalacao e build no PyInstaller. Evitadas usando `ctypes` e utilitarios nativos do SO.
2. **Copiar apenas o primeiro quadro como imagem estatica**: nao preserva animacao do GIF ao colar em chats e documentos. Rejeitada.

## Consequencias

- **Positivas**: zero dependencias externas adicionais; comportamento nativo de colar arquivo `.gif` animado em Windows e macOS; 100% testavel via mocks de adaptador no Windows.
- **Negativas / cuidados**: os adaptadores macOS precisam de validacao manual/QA em ambiente macOS (ou CI macOS) antes do release final para macOS.
