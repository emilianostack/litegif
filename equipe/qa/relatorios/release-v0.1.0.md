# QA Regressao Release v0.1.0 - rodada 1 - 2026-11-29
Branch/commit: `main` @ `4c6b06d` (portao `release`: `equipe/portao/20261129-161450-release.json`)

Escopo verificado (15 itens em `pronta`):
- Historias do MVP: `H-001` a `H-008` (8/8)
- Bugs medios corrigidos: `B-001`, `B-004`, `B-005`, `B-007`, `B-008`, `B-012`, `B-014` (7/7)
- Bugs abertos (nao bloqueantes, mantidos em `detalhada` por decisao de produto): 8 de severidade baixa (`B-002`, `B-003`, `B-006`, `B-009`, `B-010`, `B-011`, `B-013`, `B-015`) — 0 criticos, 0 altos, 0 medios abertos.

| Etapa / Fluxo | Resultado | Evidencia |
| --- | --- | --- |
| `instalar` | PASSOU | `python scripts/setup_env.py` -> `litegif 0.1.0` instalado em modo editable no `.venv` |
| `lint` | PASSOU | `ruff check src tests scripts` -> `All checks passed!` (0 erros) |
| `teste` | PASSOU | `pytest -q` -> 269 passaram, 0 falhas, 0 pulados |
| `build` | PASSOU | `scripts/build_check.py` -> `LiteGif 0.1.0 check OK (lang=pt-BR)` |
| `aceitacao` | PASSOU | `pytest -q tests/acceptance` -> 106 passaram, 0 falhas, 0 pulados |
| Smoke integrado ponta a ponta na `main` | PASSOU | Jornada completa (sessao -> editor -> trim + remover trecho -> texto/seta/retangulo -> `high` 40663 B vs `light` 7823 B [19%, RNF-03 OK] -> invalidacao B-012 -> salvar `release.v0.1.0` -> `release.v0.1.0.gif` B-014 -> copiar GIF -> troca ao vivo `pt-BR` <-> `English` -> fechamento sem `litegif-session-*` nem `.tmp` orfao) |

Observacoes / limitacoes conhecidas:
- Validacao visual interativa em monitor fisico e execucao/empacotamento nativo em macOS (ARM64/x86_64) permanecem fora do ambiente Windows atual.
- Os 8 bugs de severidade baixa seguem registrados em `equipe/backlog.json` (status `detalhada`) para futuras versoes.

Bugs abertos nesta regressao: nenhum.

VEREDITO: APROVADO