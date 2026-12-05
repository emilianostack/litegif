# Release v0.4.1 - 2026-12-05
Tag `v0.4.1` em `main` @ `ed14ec5` (portao `release` OK). Release publicada pelo workflow Release:
https://github.com/emilianostack/litegif/releases/tag/v0.4.1 (marcada Latest, notas do CHANGELOG).

Escopo (2 itens em `pronta`): H-019 (editor mais intuitivo: anotacoes e remocao de trecho) e
H-020 (moldura da area durante a gravacao, Windows). Bugs abertos criticos/altos: 0.

| Verificacao | Resultado | Evidencia |
| --- | --- | --- |
| Portao `release` local | PASSOU | `LiteGif 0.4.1 check OK` |
| CI das branches nos 3 SOs | PASSOU | runs 47548801360 (H-019) e 47550728579 (H-020) |
| Teste manual da pessoa (portatil de teste) | PASSOU | editor e moldura conferidos no Windows 10 |
| 10 artefatos + `SHA256SUMS.txt` | PASSOU | pagina da release (setup.exe 4,1 MB, .deb 5,85 MB, .dmg arm64 4,04 MB) |

Limitacoes conhecidas: sem assinatura paga; moldura so no Windows (H-021); Wayland sem atalhos.

VEREDITO: APROVADO
