"""Servico de internacionalizacao dinamica (pt-BR e en)."""

from __future__ import annotations

import json
import locale
from collections.abc import Callable
from importlib import resources
from pathlib import Path

SUPPORTED_LANGUAGES = ("pt-BR", "en")
FALLBACK_LANGUAGE = "en"


def detect_system_language(system_locale: str | None = None) -> str:
    """Detecta idioma inicial: portugues -> pt-BR; demais -> en."""
    loc = system_locale
    if loc is None:
        loc = locale.getlocale()[0] or ""
    normalized = loc.replace("_", "-").lower()
    if normalized.startswith("pt"):
        return "pt-BR"
    return FALLBACK_LANGUAGE


def _load_locale_dict(lang: str) -> dict[str, str]:
    locales_pkg = resources.files("litegif.i18n.locales")
    text = (locales_pkg / f"{lang}.json").read_text(encoding="utf-8")
    data = json.loads(text)
    if not isinstance(data, dict):
        raise ValueError(f"Locale {lang} invalido")
    return {str(k): str(v) for k, v in data.items()}


def locales_directory() -> Path:
    """Retorna o caminho fisico da pasta de locales (util para verificacoes)."""
    return Path(__file__).resolve().parent.parent / "i18n" / "locales"


class I18nService:
    """Gerencia idioma ativo, traducao com parametros e notificacao de mudanca."""

    def __init__(self, initial_language: str | None = None) -> None:
        self._catalogs: dict[str, dict[str, str]] = {
            lang: _load_locale_dict(lang) for lang in SUPPORTED_LANGUAGES
        }
        chosen = initial_language if initial_language in SUPPORTED_LANGUAGES else None
        self._language: str = chosen or detect_system_language()
        self._listeners: list[Callable[[str], None]] = []

    @property
    def language(self) -> str:
        return self._language

    def set_language(self, lang: str) -> None:
        if lang not in SUPPORTED_LANGUAGES:
            raise ValueError(f"Idioma nao suportado: {lang}")
        if lang == self._language:
            return
        self._language = lang
        for callback in list(self._listeners):
            callback(lang)

    def subscribe(self, callback: Callable[[str], None]) -> Callable[[], None]:
        self._listeners.append(callback)

        def unsubscribe() -> None:
            if callback in self._listeners:
                self._listeners.remove(callback)

        return unsubscribe

    def t(self, key: str, **params: object) -> str:
        catalog = self._catalogs[self._language]
        template = catalog.get(key) or self._catalogs[FALLBACK_LANGUAGE].get(key) or key
        if params:
            return template.format(**params)
        return template
