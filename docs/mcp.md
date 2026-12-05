# LiteGif MCP — usar o LiteGif com assistentes de IA / using LiteGif from AI assistants

## Portugues (Brasil)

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

### Claude Desktop
Abra **Configuracoes > Desenvolvedor > Editar configuracao** (arquivo
`claude_desktop_config.json`) e adicione:

```json
{
  "mcpServers": {
    "litegif": {
      "command": "C:\\Users\\VOCE\\AppData\\Local\\Programs\\LiteGif\\litegif.exe",
      "args": ["mcp"]
    }
  }
}
```

No Linux use `"command": "/usr/bin/litegif"` e no macOS
`"command": "/Applications/LiteGif.app/Contents/MacOS/litegif"`. Reinicie o Claude Desktop.

### Claude Code
```sh
claude mcp add litegif -- "C:\Users\VOCE\AppData\Local\Programs\LiteGif\litegif.exe" mcp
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

## English

The LiteGif executable ships an **MCP** (Model Context Protocol) server. Claude Desktop,
Claude Code and other MCP clients can use it to see the screen, record and export GIFs through
LiteGif. Everything runs locally and offline over stdio.

Use the executable paths from the table above, then:

- **Claude Desktop**: Settings > Developer > Edit config, add the `mcpServers.litegif` entry shown
  above (`"args": ["mcp"]`) and restart the app.
- **Claude Code**: `claude mcp add litegif -- <path-to-litegif> mcp`.

Example prompts: "record the browser window for 6 seconds and save a light GIF to my Desktop";
"take a screenshot, then record the area around the Save button for 4 s with a red arrow
pointing at it and copy the GIF to the clipboard".

Permissions: on macOS grant **Screen Recording** to the app that launches the server; on
Wayland the desktop portal may ask for confirmation. Recordings live in the temp folder and are
deleted by `discard_session` or when the server stops.

## Ferramentas / Tools

| Ferramenta / Tool | O que faz / What it does |
| --- | --- |
| `list_capture_targets` | Monitores e janelas com ids e retangulos em pixels fisicos / monitors and windows with ids and physical-pixel rectangles |
| `screenshot` | PNG reduzido (padrao 1280 px de largura) de monitor, janela ou area + escala para converter coordenadas / downscaled PNG plus the scale to map image to screen coordinates |
| `record` | Grava `screen`/`window`/`area` por 0,5–60 s (1–30 fps, sem contagem regressiva) e devolve `session_id` / records and returns a `session_id` |
| `export_gif` | Gera o GIF (`light`/`balanced`/`high`, `fps` 5/8/10/12/15, `scale_percent` 50/75/100, `trim_start_ms`/`trim_end_ms`, `cuts`, `annotations`) e salva de forma atomica em `output_path` (absoluto) |
| `copy_gif_to_clipboard` | Mesmos parametros sem `output_path`; coloca o arquivo `.gif` na area de transferencia |
| `list_sessions` | Gravacoes mantidas pelo servidor |
| `discard_session` | Apaga os quadros temporarios de uma gravacao |

Anotacoes / annotations: `{"type": "text"|"arrow"|"rect", "text": "...", "color":
"red"|"yellow"|"green"|"blue"|"white"|"black", "x1", "y1", "x2", "y2", "start_ms", "end_ms"}` —
coordenadas em pixels do quadro gravado; na seta, `(x2, y2)` e a ponta; tempos em ms da gravacao
original (sem `start_ms`/`end_ms` = GIF inteiro).

Protocolo: JSON-RPC 2.0 por stdio, uma mensagem por linha; versoes `2025-06-18`, `2025-03-26` e
`2024-11-05`. O stdout transporta apenas JSON-RPC; mensagens de diagnostico vao para o stderr.
