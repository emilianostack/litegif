# Notas da equipe

Decisoes, combinados com a pessoa e problemas conhecidos (mais recente em cima).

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
