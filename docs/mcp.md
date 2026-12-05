# LiteGif MCP — using LiteGif from AI assistants

**English** · [Português (Brasil)](#português-brasil)

## English

The LiteGif executable ships an **MCP** (Model Context Protocol) server. With it, Claude Desktop,
Claude Code and other MCP clients can see the screen, record and export GIFs through LiteGif.
Everything runs locally and offline: the server only talks to the client that started it, over
stdio.

### Where the executable is
| Install | Path |
| --- | --- |
| Windows (installer) | `%LOCALAPPDATA%\Programs\LiteGif\litegif.exe` |
| Windows (portable) | the folder where you extracted the `.zip` |
| Linux (.deb/.rpm) | `/usr/bin/litegif` |
| Linux (AppImage) | the path of the `.AppImage` (it accepts `mcp` as an argument) |
| macOS | `/Applications/LiteGif.app/Contents/MacOS/litegif` |

### Ready-made config (no path to edit)
In LiteGif, on the capture screen, open **Use with AI (MCP)** and click **Copy Claude Desktop
config** or **Copy Claude Code command**: the path of *this* LiteGif (installed or portable) is
already filled in. From a terminal, `litegif --mcp-config` prints both, e.g. on Windows (PowerShell):

```powershell
& "$env:LOCALAPPDATA\Programs\LiteGif\litegif.exe" --mcp-config
```

**Why not `%USERPROFILE%` / `%LOCALAPPDATA%` in the JSON?** Claude Desktop does not expand
environment variables in `claude_desktop_config.json`; the server would receive the literal text.
Letting `cmd` expand it works **only if your Windows user name has no spaces** (tested: with
"Ana Maria" the path breaks, and quoting it does not survive Claude Desktop's launcher):

```json
{
  "mcpServers": {
    "litegif": {
      "command": "cmd",
      "args": ["/c", "%LOCALAPPDATA%\\Programs\\LiteGif\\litegif.exe", "mcp"]
    }
  }
}
```

In a terminal the shell expands the variable before running the command, so the Claude Code
command below works for every user name.

### Claude Desktop
Open **Settings > Developer > Edit config** (the `claude_desktop_config.json` file), paste the
copied config — or, on macOS/Linux, add:

```json
{
  "mcpServers": {
    "litegif": {
      "command": "/Applications/LiteGif.app/Contents/MacOS/litegif",
      "args": ["mcp"]
    }
  }
}
```

On Linux use `"command": "/usr/bin/litegif"`. Restart Claude Desktop.

### Claude Code
```sh
claude mcp add litegif -- "$env:LOCALAPPDATA\Programs\LiteGif\litegif.exe" mcp   # Windows (PowerShell)
claude mcp add litegif -- /usr/bin/litegif mcp                                  # Linux
claude mcp add litegif -- /Applications/LiteGif.app/Contents/MacOS/litegif mcp  # macOS
claude mcp list                                                                 # check it
```

### Example prompts
- "Take a screenshot and tell me which windows are open."
- "Record the browser window for 6 seconds and save a light GIF to my Desktop."
- "Record the 800x600 area at (200, 150) for 4 s, trim the first second, add a red arrow
  pointing at the Save button and copy the GIF so I can paste it in the chat."

### Permissions
- **macOS**: the process that starts the server (e.g. Claude Desktop or Terminal) needs the
  **Screen Recording** permission in System Settings > Privacy & Security.
- **Linux/Wayland**: capture goes through the desktop portal and may ask for confirmation.
- Recordings live in the temporary folder and are deleted by `discard_session` or when the client
  stops the server. The GIF is only written to the absolute path the AI provides.

### Tools

| Tool | What it does |
| --- | --- |
| `list_capture_targets` | Monitors and windows with ids and rectangles in physical pixels |
| `screenshot` | Downscaled PNG (1280 px wide by default) of a monitor, window or area, plus the scale to map image coordinates back to the screen |
| `record` | Records `screen`/`window`/`area` for 0.5–60 s (1–30 fps, no countdown) and returns a `session_id` |
| `export_gif` | Builds the GIF (`light`/`balanced`/`high`, `fps` 5/8/10/12/15, `scale_percent` 50/75/100, `trim_start_ms`/`trim_end_ms`, `cuts`, `annotations`) and saves it atomically to `output_path` (absolute) |
| `copy_gif_to_clipboard` | Same parameters without `output_path`; puts the `.gif` file on the clipboard |
| `list_sessions` | Recordings kept by the server |
| `discard_session` | Deletes a recording's temporary frames |

Annotations: `{"type": "text"|"arrow"|"rect", "text": "...", "color":
"red"|"yellow"|"green"|"blue"|"white"|"black", "x1", "y1", "x2", "y2", "start_ms", "end_ms"}` —
coordinates in pixels of the recorded frame; for arrows, `(x2, y2)` is the tip; times in ms of the
original recording (no `start_ms`/`end_ms` = whole GIF).

Protocol: JSON-RPC 2.0 over stdio, one message per line; versions `2025-06-18`, `2025-03-26` and
`2024-11-05`. stdout carries only JSON-RPC; diagnostics go to stderr.

## Português (Brasil)

O executavel do LiteGif inclui um servidor **MCP** (Model Context Protocol). Com ele, o Claude
Desktop, o Claude Code e outros clientes MCP podem ver a tela, gravar e gerar GIFs pelo LiteGif.
Tudo roda localmente e offline: o servidor so conversa com o cliente que o iniciou, via stdio.

### Onde esta o executavel
| Instalacao | Caminho |
| --- | --- |
| Windows (instalador) | `%LOCALAPPDATA%\Programs\LiteGif\litegif.exe` |
| Windows (portatil) | pasta onde voce extraiu o `.zip` |
| Linux (.deb/.rpm) | `/usr/bin/litegif` |
| Linux (AppImage) | caminho do `.AppImage` (ele aceita `mcp` como argumento) |
| macOS | `/Applications/LiteGif.app/Contents/MacOS/litegif` |

### Configuracao pronta (sem caminho para editar)
No LiteGif, na tela de captura, abra **Usar com IA (MCP)** e clique em **Copiar configuracao do
Claude Desktop** ou **Copiar comando do Claude Code**: o caminho *deste* LiteGif (instalado ou
portatil) ja vem preenchido. No terminal, `litegif --mcp-config` mostra os dois; no Windows
(PowerShell):

```powershell
& "$env:LOCALAPPDATA\Programs\LiteGif\litegif.exe" --mcp-config
```

**Por que nao `%USERPROFILE%` / `%LOCALAPPDATA%` no JSON?** O Claude Desktop nao troca variaveis
de ambiente no `claude_desktop_config.json`; o servidor receberia o texto literal. Deixar o `cmd`
trocar funciona **so se o seu nome de usuario do Windows nao tiver espaco** (testado: com
"Ana Maria" o caminho quebra, e aspas nao passam pelo inicializador do Claude Desktop):

```json
{
  "mcpServers": {
    "litegif": {
      "command": "cmd",
      "args": ["/c", "%LOCALAPPDATA%\\Programs\\LiteGif\\litegif.exe", "mcp"]
    }
  }
}
```

No terminal quem troca a variavel e o proprio shell, antes de rodar o comando, entao o comando do
Claude Code abaixo funciona para qualquer nome de usuario.

### Claude Desktop
Abra **Configuracoes > Desenvolvedor > Editar configuracao** (arquivo
`claude_desktop_config.json`), cole a configuracao copiada — ou, no macOS/Linux, adicione:

```json
{
  "mcpServers": {
    "litegif": {
      "command": "/Applications/LiteGif.app/Contents/MacOS/litegif",
      "args": ["mcp"]
    }
  }
}
```

No Linux use `"command": "/usr/bin/litegif"`. Reinicie o Claude Desktop.

### Claude Code
```sh
claude mcp add litegif -- "$env:LOCALAPPDATA\Programs\LiteGif\litegif.exe" mcp   # Windows (PowerShell)
claude mcp add litegif -- /usr/bin/litegif mcp                                  # Linux
claude mcp add litegif -- /Applications/LiteGif.app/Contents/MacOS/litegif mcp  # macOS
```

### Exemplos de pedidos
- "Tire um print da tela e me diga quais janelas estao abertas."
- "Grave a janela do navegador por 6 segundos e salve um GIF leve na minha Area de Trabalho."
- "Grave a area 800x600 a partir de (200, 150) por 4 s, corte o primeiro segundo, coloque uma
  seta vermelha apontando para o botao Salvar e copie o GIF para eu colar no chat."

### Permissoes
- **macOS**: o processo que inicia o servidor (ex.: Claude Desktop ou o Terminal) precisa da
  permissao **Gravacao de Tela** em Ajustes do Sistema > Privacidade e Seguranca.
- **Linux/Wayland**: a captura passa pelo portal do sistema e pode pedir confirmacao.
- As gravacoes ficam na pasta temporaria e sao apagadas com `discard_session` ou quando o
  cliente encerra o servidor. O GIF so e gravado no caminho absoluto que a IA informar.

### Ferramentas

| Ferramenta | O que faz |
| --- | --- |
| `list_capture_targets` | Monitores e janelas com ids e retangulos em pixels fisicos |
| `screenshot` | PNG reduzido (padrao 1280 px de largura) de monitor, janela ou area + escala para converter coordenadas |
| `record` | Grava `screen`/`window`/`area` por 0,5–60 s (1–30 fps, sem contagem regressiva) e devolve `session_id` |
| `export_gif` | Gera o GIF (`light`/`balanced`/`high`, `fps` 5/8/10/12/15, `scale_percent` 50/75/100, `trim_start_ms`/`trim_end_ms`, `cuts`, `annotations`) e salva de forma atomica em `output_path` (absoluto) |
| `copy_gif_to_clipboard` | Mesmos parametros sem `output_path`; coloca o arquivo `.gif` na area de transferencia |
| `list_sessions` | Gravacoes mantidas pelo servidor |
| `discard_session` | Apaga os quadros temporarios de uma gravacao |

Anotacoes: mesmo formato da secao em ingles; coordenadas em pixels do quadro gravado, na seta
`(x2, y2)` e a ponta, tempos em ms da gravacao original (sem `start_ms`/`end_ms` = GIF inteiro).
Protocolo: JSON-RPC 2.0 por stdio, uma mensagem por linha; o stdout transporta apenas JSON-RPC.
