# Notas da equipe

Decisoes, combinados com a pessoa e problemas conhecidos (mais recente em cima).

## 2026-12-01 — Aprovacao da reescrita em Rust + Linux/Windows/macOS (instaladores e portables) (Analista de Produto)
- A pessoa solicitou e aprovou o plano completo de reescrita do **LiteGif** em **Rust**:
  1. **Preservacao do Python**: ciclo Python consolidado (incluindo `H-009`) preservado na branch `legacy/python-v0.2` e tag `v0.2.0-python` no GitHub (`emilianostack/litegif`).
  2. **Escopo Rust na `main` (`H-011` a `H-015`)**: paridade funcional 100% com o LiteGif (incorporando correcoes de todos os defeitos historicos `B-001`..`B-015`), suporte nativo a **Linux x64 (X11/Wayland)**, **Windows x64**, **macOS ARM64** e **macOS Intel x86_64**, alem de **instaladores nativos + versoes portateis** para todas as 4 plataformas.
  3. **Toolchain local**: `rustup` (`rustc 1.100.1`, `stable-x86_64-pc-windows-gnu` com linker LLD autocontido) instalado e validado na maquina de 8 GB de RAM.
  4. **GitHub e CI/CD**: autorizado configurar GitHub Actions multiplataforma e sincronizar branches, tags e releases em `origin`.
  5. **Separacao de agentes**: operacao com subagentes dedicados (`Arquiteto`, `Desenvolvedor`, `Revisor de Codigo`, `Analista de QA`, `Engenheiro de Release`) passando obrigatoriamente pelo `ferramentas/devtool.py`, 1 agente/build por vez (8 GB RAM).

## 2026-11-29 — Arquitetura de instaladores v0.2.0 (H-009 e H-010) (Arquiteto)
- Definido `ADR-007` e atualizada `docs/arquitetura.md` para empacotamento da v0.2.0 (RF-11):
  - **Icones**: gerados deterministicamente via Pillow (`scripts/generate_icons.py` -> `.png`, `.ico`, `.icns`), sem binarios opacos sem fonte.
  - **H-009 (Windows x64)**: `PyInstaller` (`packaging/litegif.spec`) + Inno Setup 6 (`packaging/windows/litegif.iss`, `PrivilegesRequired=lowest`, PT-BR/EN, Menu Iniciar, desinstalador limpo) + portatil `.zip` + `SHA256SUMS.txt` + verificacao silenciosa em pasta temporaria (`scripts/verify_windows_installer.py`).
  - **H-010 (macOS + CI)**: `.app` com `Info.plist` (`NSScreenCaptureUsageDescription`) + `.dmg` arrastavel para `/Applications` via `hdiutil` (`scripts/build_macos_dmg.py`, `arm64` e `x86_64`) + `.github/workflows/release-installers.yml` (`workflow_dispatch` e tag `v*`) + guia PT-BR/EN em `docs/instalacao.md` para SmartScreen/Gatekeeper sem assinatura paga.
  - **Portao leve preservado**: `DT portao --etapa dev|qa|release` continua rapido (< 5 s) no XPS de 8 GB; builds pesados rodam apenas nos scripts de empacotamento.
- **Riscos tecnicos v0.2.0**:
  1. Sem certificado pago, Windows SmartScreen e macOS Gatekeeper exibem alerta na primeira abertura (mitigado por `SHA256SUMS.txt` e guia PT-BR/EN em `docs/instalacao.md`).
  2. Runners macOS Intel no GitHub Actions (`macos-13` / `macos-15-intel`) mudam conforme ciclo de suporte do GitHub — manter o nome do runner parametrizavel/documentado no workflow.
  3. Teste de instalacao silenciosa do Inno Setup deve sempre usar pasta temporaria controlada (`/DIR=<tmp>`) e desinstalar ao final para nao sujar o sistema local.

## 2026-11-28 — Arquitetura e detalhamento tecnico concluidos (Arquiteto)
- **Stack escolhida**: Python 3.12 + Tkinter (`ttk`/`Canvas`, stdlib) + `Pillow` + `mss`, com `ruff` (lint), `pytest` (testes) e `PyInstaller` opcional para empacotamento nativo de release. Nenhuma instalacao grande nem paga necessaria (dependencias totais do `.venv` ~16 MB).
- **Riscos tecnicos mapeados**:
  1. **Empacotamento macOS (ARM64 e Intel x86_64)**: nao existe cross-compile confiavel de Windows para `.app` macOS. O codigo, os adaptadores `macos_os.py` e o `packaging/litegif.spec` ficam prontos e testados por contrato/mocks no Windows, mas gerar os binarios finais de macOS exigira rodar `scripts/build_bundle.py` em um Mac ou em runners gratuitos de GitHub Actions (quando/se a pessoa autorizar repositorio remoto).
  2. **Permissao de gravacao de tela no macOS**: macOS exige autorizacao explicita em *Privacidade e Seguranca -> Gravacao de Tela*; `macos_os.py` checa `CGPreflightScreenCaptureAccess` e orienta a pessoa sem travar.
  3. **HiDPI / escala de tela (Windows DPI scaling e macOS Retina)**: coordenadas do overlay de recorte e de janelas precisam respeitar fator de escala para nao deslocar a regiao capturada (coberto nas tarefas da H-001).
  4. **Consumo de RAM em gravacoes longas (8 GB RAM)**: resolvido gravando quadros em disco por sessao (`litegif-session-*`) com cache LRU pequeno no editor e limpeza garantida ao cancelar/descartar/fechar (ADR-002).
  5. **Clipboard de arquivo `.gif` em apps diversos**: implementado via `CF_HDROP` no Windows e `POSIX file` via `osascript` no macOS, mantendo arquivo temporario da sessao ate o encerramento do app para permitir colar imediatamente (ADR-004).

## 2026-11-28 — Aprovacao explicita da v1 pela pessoa
- A pessoa aprovou integralmente o escopo da v1 do LiteGif ("pode fazer", via Engenheiro de Release), incluindo: 8 historias (H-001 a H-008), modos de captura (area recortada, janela e tela inteira), cortes (inicio/fim e trechos do meio), anotacoes simples (texto, seta e retangulo com cor e intervalo) e 3 perfis de qualidade (Leve, Equilibrado, Alta) com exibicao do tamanho do arquivo.
- Autorizado seguir para o Arquiteto desenhar a stack/arquitetura e detalhar as historias do MVP.
- Restricoes mantidas: tudo local em `C:\Users\XPS\Documents\EquipeDev\projetos\litegif`; nao criar repositorio remoto, nao fazer push nem publicar sem autorizacao explicita; rodar um agente por vez (8 GB de RAM).

## 2026-11-28 — Definicao inicial da v1 (aguardando aprovacao da pessoa)
- Projeto `litegif` (**LiteGif**) inicializado pelo Analista de Produto apos Fase 1 de descoberta (intermediada via Engenheiro de Release).
- Escopo proposto para o MVP (8 historias: H-001 a H-008): captura em area recortada, janela especifica ou tela inteira; gravacao simples 100% offline; pre-visualizacao com linha do tempo; cortes (inicio/fim e trechos do meio); anotacoes simples (texto, seta e retangulo com cor e intervalo); perfis de qualidade focados em GIF leve; salvar em pasta e copiar arquivo para area de transferencia; interface em Portugues (Brasil) e Ingles; suporte a Windows (x64) e macOS (ARM e Intel).
- Suposicoes marcadas em `docs/requisitos.md` para validacao antes de acionar o Arquiteto: recorte de anotacoes (texto/seta/retangulo), cortes (inicio/fim + meio) e 3 perfis de qualidade (Leve/Equilibrado/Alta).
- Restricao mantida: nao criar repositorio remoto, nao fazer push e nao publicar nada sem autorizacao explicita.
