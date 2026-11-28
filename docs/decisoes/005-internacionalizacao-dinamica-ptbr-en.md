# ADR-005: Internacionalizacao dinamica em JSON (pt-BR e en)

## Contexto

O aplicativo deve oferecer 100% da interface em Portugues (Brasil) e Ingles (RF-08), detectar automaticamente o idioma do sistema na primeira abertura (fallback para Ingles), permitir troca imediata sem reiniciar e garantir paridade completa de chaves via teste automatizado (RNF-06).

## Decisao

Armazenar todas as strings da interface em arquivos JSON UTF-8 versionados no pacote:
- `src/litegif/i18n/locales/pt-BR.json`
- `src/litegif/i18n/locales/en.json`

Criar `I18nService` em `src/litegif/core/i18n.py` com:
- `detect_system_language()` -> retorna `"pt-BR"` se o locale do sistema comecar com `pt`, senao `"en"`.
- `t(key, **params)` -> retorna string interpolada (com fallback seguro para `en` se algo falhar em runtime).
- `set_language(lang)` -> atualiza idioma ativo, salva em `SettingsStore` e notifica todos os observadores da UI (`retranslate()`) para atualizar rotulos, menus, tooltips e mensagens imediatamente sem reiniciar.
- Teste automatizado `tests/test_i18n.py` verificando que `pt-BR.json` e `en.json` tem exatamente o mesmo conjunto de chaves, sem valores vazios e com os mesmos placeholders `{...}`.

## Alternativas consideradas

1. **`gettext` (`.po`/`.mo`)**: exige passo extra de compilacao de arquivos `.mo` e tooling adicional no Windows. Desnecessario para 2 idiomas e ~100 strings. Rejeitada.
2. **Dicionarios inline em codigo Python**: mistura traducao com logica e dificulta revisao de texto. Rejeitada.

## Consequencias

- **Positivas**: edicao simples em UTF-8, zero etapa de compilacao, troca instantanea em runtime e verificacao automatica de 100% de paridade no portao de qualidade.
- **Negativas / cuidados**: toda nova tela ou mensagem de erro deve cadastrar sua chave nos dois arquivos antes de passar pelo `pytest`.
