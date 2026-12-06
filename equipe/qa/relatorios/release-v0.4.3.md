# Release v0.4.3 - 2026-12-06
Tag `v0.4.3` em `main` @ `dd84dcf` (portao `release` OK). Release publicada pelo workflow Release:
https://github.com/emilianostack/litegif/releases/tag/v0.4.3 (notas do CHANGELOG em ingles).

Escopo (1 item em `pronta`): H-023 (seletor de janela na tela pelo atalho, moldura na gravacao de
janela, atalhos padrao Ctrl+Shift+F1/F2/F3 no Windows/Linux). Bugs criticos/altos: 0.

| Verificacao | Resultado | Evidencia |
| --- | --- | --- |
| Portao `release` local | PASSOU | `LiteGif 0.4.3 check OK` |
| CI da branch e da tag nos 3 SOs | PASSOU | run 47682356965 (H-023) + CI/Release/Pages da tag verdes |
| 10 artefatos + `SHA256SUMS.txt` | PASSOU | pagina da release (setup.exe 4,3 MB, .deb 6,2 MB, .dmg arm64 4,25 MB) |

Limitacoes conhecidas: seletor de janela e moldura no macOS/Linux sem teste em maquina real;
Wayland sem moldura e sem atalhos globais; sem assinatura paga.

VEREDITO: APROVADO
