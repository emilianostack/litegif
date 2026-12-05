# ADR-005: Dynamic JSON internationalization (pt-BR and en)

## Context

The app must offer 100% of the interface in Portuguese (Brazil) and English (RF-08), detect the system language on first launch (falling back to English), switch immediately without restarting and guarantee full key parity through an automated test (RNF-06).

## Decision

Keep every interface string in UTF-8 JSON files versioned inside the package:
- `src/litegif/i18n/locales/pt-BR.json`
- `src/litegif/i18n/locales/en.json`

Create an `I18nService` in `src/litegif/core/i18n.py` with:
- `detect_system_language()` -> returns `"pt-BR"` if the system locale starts with `pt`, otherwise `"en"`.
- `t(key, **params)` -> returns the interpolated string (with a safe fallback to `en` if anything fails at runtime).
- `set_language(lang)` -> updates the active language, saves it in `SettingsStore` and notifies every UI observer (`retranslate()`) to update labels, menus, tooltips and messages immediately, without restarting.
- An automated test `tests/test_i18n.py` checking that `pt-BR.json` and `en.json` have exactly the same set of keys, no empty values and the same `{...}` placeholders.

## Alternatives considered

1. **`gettext` (`.po`/`.mo`)**: needs an extra step to compile `.mo` files and more tooling on Windows. Unnecessary for 2 languages and ~100 strings. Rejected.
2. **Inline dictionaries in Python code**: mixes translation with logic and makes reviewing text harder. Rejected.

## Consequences

- **Positive**: simple UTF-8 editing, no compile step, instant switching at runtime and automatic 100% parity checks in the quality gate.
- **Negative / caveats**: every new screen or error message must add its key to both files before `pytest` passes.

> The catalogs were kept and embedded in the Rust binary (`litegif-core::i18n`).
