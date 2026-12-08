# Release v0.4.4 - 2026-12-07
Tag `v0.4.4` em `main` @ `993bc3f` (portao `release` OK). Release publicada pelo workflow Release:
https://github.com/emilianostack/litegif/releases/tag/v0.4.4

Escopo (1 item em `pronta`): H-024 (atalhos do macOS passam para Control+Option+1/2/3; painel de
atalhos do macOS sem caixas vazias). Bugs criticos/altos: 0.

| Verificacao | Resultado | Evidencia |
| --- | --- | --- |
| Portao `release` local | PASSOU | `LiteGif 0.4.4 check OK` |
| CI da branch e da tag nos 3 SOs | PASSOU | run 47961402664 (H-024) + CI 47963939847, Release 47963959174, Pages 47963939893 verdes |
| 10 artefatos + `SHA256SUMS.txt` | PASSOU | API da release (setup.exe 4,3 MB, .deb 6,2 MB, .dmg arm64 4,2 MB) |

Pendente: notas da release so tem o link automatico (navegador sem login no GitHub); colar a secao
0.4.4 do CHANGELOG. Atalhos do macOS sem teste em Mac real.

VEREDITO: APROVADO
