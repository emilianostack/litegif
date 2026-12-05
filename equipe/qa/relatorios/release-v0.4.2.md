# Release v0.4.2 - 2026-12-05
Tag `v0.4.2` em `main` @ `e25b619` (portao `release` OK). Release publicada pelo workflow Release:
https://github.com/emilianostack/litegif/releases/tag/v0.4.2 (notas do CHANGELOG em ingles).

Escopo (2 itens em `pronta`): H-021 (moldura no macOS e Linux X11) e H-022 (configuracao do MCP
sem placeholder: painel "Usar com IA (MCP)" e `litegif --mcp-config`). Bugs criticos/altos: 0.

| Verificacao | Resultado | Evidencia |
| --- | --- | --- |
| Portao `release` local | PASSOU | `LiteGif 0.4.2 check OK` |
| CI das branches nos 3 SOs | PASSOU | runs 47560081169 (H-021) e 47562316778 (H-022) |
| 10 artefatos + `SHA256SUMS.txt` | PASSOU | pagina da release (setup.exe 4,1 MB, .deb 5,88 MB, .dmg arm64 4,05 MB) |

Limitacoes conhecidas: moldura no macOS/Linux sem teste visual em maquina real; Wayland sem
moldura e sem atalhos globais; sem assinatura paga.

VEREDITO: APROVADO
