# Release v0.4.0 - 2026-12-05
Tag `v0.4.0` em `main` @ `1c6b5cd` (portao `release` OK). Release publicada pelo workflow
Release #5 (4m11s): https://github.com/emilianostack/litegif/releases/tag/v0.4.0 (marcada Latest).

Escopo (3 itens em `pronta`): H-016 (servidor MCP), H-017 (gravacao ~2x mais fluida), H-018
(segundo plano e atalhos globais). Bugs abertos criticos/altos: 0.

| Verificacao | Resultado | Evidencia |
| --- | --- | --- |
| Portao `release` local (instalar, lint, teste, build, aceitacao) | PASSOU | `LiteGif 0.4.0 check OK` |
| CI da branch H-018 nos 3 SOs (fmt, clippy, testes, `--check`) | PASSOU | CI run 47540076930 |
| Empacotamento + verificacao Windows/Linux/macOS arm64/x64 | PASSOU | Release #5 |
| 10 artefatos + `SHA256SUMS.txt` anexados a release | PASSOU | pagina da release (11 arquivos; setup.exe 4,08 MB, .deb 5,84 MB, .dmg arm64 4,03 MB) |

Limitacoes conhecidas: sem assinatura paga (avisos de SmartScreen/Gatekeeper); atalhos e bandeja
validados com teclado real so no Windows 10; Wayland sem atalhos globais (documentado).

VEREDITO: APROVADO
