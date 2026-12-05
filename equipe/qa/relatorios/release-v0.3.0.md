# Release v0.3.0 - 2026-12-05
Tag `v0.3.0` em `main` @ `a439ca0` (portao `release` OK). Release publicada pelo workflow
Release run 47516341719: https://github.com/emilianostack/litegif/releases/tag/v0.3.0

Escopo (7 itens em `pronta`): H-011, H-012, H-013, H-014, H-015, B-016 (critica), B-017 (alta).
Bugs abertos criticos/altos: 0.

| Verificacao | Resultado | Evidencia |
| --- | --- | --- |
| Portao `release` local (instalar, lint, teste, build, aceitacao) | PASSOU | `equipe/portao/*-release.json` |
| CI da `main` nos 3 SOs (fmt, clippy, testes, `--check`) | PASSOU | CI run 47514015790 |
| Empacotamento + verificacao Windows/Linux/macOS arm64/x64 | PASSOU | Release run 47516341719 (instalacao silenciosa Windows, `apt install` do .deb, `--check` em todos) |
| 10 artefatos + `SHA256SUMS.txt` anexados a release | PASSOU | pagina da release (11 arquivos) |

Limitacoes conhecidas: sem assinatura paga (avisos de SmartScreen/Gatekeeper); GUI testada
manualmente so no Windows 10 (Intel HD 3000); Linux/macOS validados por `--check` nos runners.

VEREDITO: APROVADO
