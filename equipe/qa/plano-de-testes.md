# Plano de testes: LiteGif

## Estrategia

- **Testes unitarios e de contrato (Desenvolvedor)**: localizados em `tests/` (ex.: `tests/test_smoke.py`, `tests/test_i18n.py`), validando regras de dominio, modelos, servicos e adaptadores de SO com mocks, de forma rapida e deterministica.
- **Testes de aceitacao automatizados (Analista de QA)**: localizados em `tests/acceptance/` e executados pelo comando `aceitacao` em `equipe/projeto.json` nos portoes `qa` e `release`. Validam cada criterio de aceite (Dado/Quando/Entao), casos de borda/erro e requisitos nao funcionais aplicaveis (ex.: RNF-02, RNF-04, RNF-05, RNF-06).
- **Testes exploratorios e manuais (Analista de QA)**: realizados a cada item em `em_qa` para exercitar entradas anomalas, sequencias rapidas/repetidas, arquivos corrompidos, estado da janela (oculta/minimizada) e fluxos reais na UI. Defeitos encontrados sao abertos via `devtool bug`.

## Ambientes

- **Referencia local (execucao atual)**: Windows x64 (Dell XPS L502X, 8 GB RAM), Python 3.12 em `.venv`, Tkinter/ttk, operacao 100% offline.
- **Alvos adicionais do produto**: macOS Apple Silicon (ARM64) e macOS Intel (x86_64) — cobertos por contrato/mocks no Windows e pendentes de validacao nativa em macOS quando disponivel.

## Casos de teste por historia

### H-008 — Alternar idioma da interface entre Portugues e Ingles (`RF-08`, `RNF-06`)

| ID | Tipo | Criterio / Requisito | Cenario (Dado / Quando / Entao) | Automatizado |
| --- | --- | --- | --- | --- |
| CT-H-008-01 | Caminho feliz | CA-1, RF-08 | Dado primeira abertura sem `config.json` em sistema com locale em portugues (`pt_BR`, `pt-PT`, `pt_BR.UTF-8`, `Portuguese_Brazil`), quando o app carrega, entao toda a interface abre em `pt-BR`. | `tests/acceptance/test_h008_i18n.py::test_ct_h008_01_first_launch_portuguese_system` |
| CT-H-008-02 | Caminho feliz / Fallback | CA-1, RF-08 | Dado primeira abertura sem `config.json` em sistema em outros idiomas (`en_US`, `fr_FR`, `de_DE`, `es_ES`, `ja_JP`, `C`, `POSIX`, vazio), quando o app carrega, entao a interface inicia em `en`. | `tests/acceptance/test_h008_i18n.py::test_ct_h008_02_first_launch_other_languages_fallback_en` |
| CT-H-008-03 | Caminho feliz | CA-2, RF-08 | Dado a `MainWindow` aberta com status, banner de erro parametrizado e view filha `Translatable`, quando a pessoa alterna o seletor entre `Português (Brasil)` e `English`, entao titulo, rotulos, botoes, status, erros e views filhas mudam imediatamente sem reiniciar. | `tests/acceptance/test_h008_i18n.py::test_ct_h008_03_immediate_ui_language_switch_without_restart` |
| CT-H-008-04 | Caminho feliz | CA-3, RF-08 | Dado que a pessoa selecionou manualmente um idioma (trocando para outro ou confirmando o idioma detectado), quando fecha e reabre o aplicativo (mesmo com locale do SO diferente), entao o idioma escolhido permanece ativo. | `tests/acceptance/test_h008_i18n.py::test_ct_h008_04_manual_selection_persists_across_restarts` |
| CT-H-008-05 | Erro / Validacao | RF-08 | Dado uma tentativa de definir locale nao suportado (`"es"`, `""`, `"pt-br"`, `"fr-FR"`), quando `set_language` ou `select_language` e chamado, entao levanta `ValueError`, mantem o idioma atual, nao notifica observadores e nao grava valor invalido. | `tests/acceptance/test_h008_i18n.py::test_ct_h008_05_rejects_invalid_locale` |
| CT-H-008-06 | Borda / Erro | CA-1, CA-3, RF-08 | Dado `config.json` ausente, JSON truncado/malformado, JSON nao-objeto (`[]`/`null`), ou campo `language` invalido (`"es-ES"`, `123`, `""`), quando o app inicia, entao carrega sem erro usando deteccao do sistema (fallback `en`). | `tests/acceptance/test_h008_i18n.py::test_ct_h008_06_corrupted_or_missing_config_falls_back_safely` |
| CT-H-008-07 | Erro / Permissoes | RF-08, RNF-05 | Dado falha de escrita em disco (`PermissionError`/`OSError`) ao salvar `config.json`, quando a pessoa troca o idioma na UI, entao a interface muda imediatamente sem fechar inesperadamente e erros de dominio (`LiteGifError`) continuam traduzidos no idioma ativo. | `tests/acceptance/test_h008_i18n.py::test_ct_h008_07_write_permission_error_keeps_ui_responsive` |
| CT-H-008-08 | Limites / Resiliencia | RF-08 | Dado chave inexistente, parametro de formatacao faltante/incorreto, texto com acentos/caracteres especiais em parametros ou fechamento da janela (`<Destroy>`), quando a traducao/troca ocorre, entao nao ocorre excecao nem `TclError` e os acentos sao preservados. | `tests/acceptance/test_h008_i18n.py::test_ct_h008_08_limits_special_chars_and_destroy_cleanup` |
| CT-H-008-09 | RNF | RNF-06 | Dado os catalogos `pt-BR.json` e `en.json` e o codigo-fonte em `src/litegif`, quando validados, entao ha 100% de paridade de chaves e placeholders `{...}`, zero valores vazios, UTF-8 valido e todas as chaves referenciadas no codigo existem nos dois idiomas. | `tests/acceptance/test_h008_i18n.py::test_ct_h008_09_rnf06_full_i18n_parity_and_references` |
| CT-H-008-10 | RNF | RNF-02, RNF-04 | Dado ambiente local offline sem configuracao previa, quando a `MainWindow` e inicializada com `I18nService`, entao a janela abre em ate 3 segundos sem exigir configuracao previa ou acesso a rede. | `tests/acceptance/test_h008_i18n.py::test_ct_h008_10_rnf04_fast_offline_startup` |
