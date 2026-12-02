"""Servico de internacionalizacao dinamica (pt-BR e en)."""

from __future__ import annotations

import json
import locale
import logging
import os
import sys
from collections.abc import Callable
from importlib import resources
from pathlib import Path

from litegif.core.errors import LiteGifError
from litegif.core.settings import AppSettings, SettingsStore

logger = logging.getLogger(__name__)

SUPPORTED_LANGUAGES: tuple[str, ...] = ("pt-BR", "en")
FALLBACK_LANGUAGE = "en"
LANGUAGE_LABEL_KEYS: dict[str, str] = {
    "pt-BR": "lang.pt_br",
    "en": "lang.en",
}


def _windows_user_locale() -> str:
    """Consulta o locale do usuario no Windows via kernel32 quando necessario."""
    if sys.platform != "win32":
        return ""
    try:
        import ctypes

        buf = ctypes.create_unicode_buffer(85)
        length = ctypes.windll.kernel32.GetUserDefaultLocaleName(buf, len(buf))
        if length > 0:
            return buf.value
    except Exception:
        return ""
    return ""


def _read_system_locale() -> str:
    """Le o locale do sistema operacional sem falhar."""
    try:
        loc = locale.getlocale()[0]
    except ValueError:
        loc = None
    if loc:
        return loc
    for env_var in ("LC_ALL", "LC_MESSAGES", "LANG"):
        value = os.environ.get(env_var, "").strip()
        if value:
            return value
    return _windows_user_locale()


def detect_system_language(system_locale: str | None = None) -> str:
    """Detecta idioma inicial: portugues -> pt-BR; demais -> en."""
    loc = _read_system_locale() if system_locale is None else system_locale
    base = loc.strip().split(".", 1)[0].split("@", 1)[0]
    normalized = base.replace("_", "-").lower()
    if normalized == "pt" or normalized.startswith(("pt-", "portuguese")):
        return "pt-BR"
    return FALLBACK_LANGUAGE


def _load_locale_dict(lang: str) -> dict[str, str]:
    try:
        locales_pkg = resources.files("litegif.i18n.locales")
        text = (locales_pkg / f"{lang}.json").read_text(encoding="utf-8")
    except (FileNotFoundError, ModuleNotFoundError, OSError):
        text = (locales_directory() / f"{lang}.json").read_text(encoding="utf-8")
    data = json.loads(text)
    if not isinstance(data, dict):
        raise ValueError(f"Locale {lang} invalido")
    return {str(k): str(v) for k, v in data.items()}


def locales_directory() -> Path:
    """Retorna o caminho fisico da pasta de locales (compativel com bundle PyInstaller)."""
    meipass = getattr(sys, "_MEIPASS", None)
    if meipass:
        bundled = Path(str(meipass)) / "litegif" / "i18n" / "locales"
        if bundled.is_dir():
            return bundled
    return Path(__file__).resolve().parent.parent / "i18n" / "locales"


class I18nService:
    """Gerencia idioma ativo, persistencia, traducao com parametros e notificacao."""

    def __init__(
        self,
        initial_language: str | None = None,
        *,
        settings_store: SettingsStore | None = None,
        settings: AppSettings | None = None,
        system_locale: str | None = None,
    ) -> None:
        self._catalogs: dict[str, dict[str, str]] = {
            lang: _load_locale_dict(lang) for lang in SUPPORTED_LANGUAGES
        }
        self._settings_store = settings_store
        if settings is None and settings_store is not None:
            settings = settings_store.load()
        self._settings = settings

        chosen = self._resolve_initial_language(initial_language, settings, system_locale)
        self._language: str = chosen
        self._listeners: list[Callable[[str], None]] = []

    @staticmethod
    def _resolve_initial_language(
        initial_language: str | None,
        settings: AppSettings | None,
        system_locale: str | None,
    ) -> str:
        if initial_language in SUPPORTED_LANGUAGES:
            return initial_language
        if settings is not None and settings.language in SUPPORTED_LANGUAGES:
            return settings.language
        return detect_system_language(system_locale)

    @property
    def language(self) -> str:
        return self._language

    @property
    def supported_languages(self) -> tuple[str, ...]:
        return SUPPORTED_LANGUAGES

    @property
    def has_settings_store(self) -> bool:
        return self._settings_store is not None

    def language_label(self, lang: str) -> str:
        """Retorna o nome legivel do idioma informado."""
        if lang not in LANGUAGE_LABEL_KEYS:
            raise ValueError(f"Idioma nao suportado: {lang}")
        return self.t(LANGUAGE_LABEL_KEYS[lang])

    def language_options(self) -> list[tuple[str, str]]:
        """Retorna pares (codigo, rotulo) dos idiomas suportados."""
        return [(lang, self.language_label(lang)) for lang in SUPPORTED_LANGUAGES]

    def set_language(self, lang: str, *, persist: bool = True) -> None:
        if lang not in SUPPORTED_LANGUAGES:
            raise ValueError(f"Idioma nao suportado: {lang}")

        changed = lang != self._language
        self._language = lang

        if persist and self._settings_store is not None:
            if self._settings is None:
                self._settings = AppSettings()
            if self._settings.language != lang:
                self._settings.language = lang
                try:
                    self._settings_store.save(self._settings)
                except OSError:
                    logger.warning("Nao foi possivel salvar preferencia de idioma", exc_info=True)

        if not changed:
            return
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
        if not params:
            return template
        try:
            return template.format(**params)
        except (KeyError, ValueError, IndexError):
            fallback = self._catalogs[FALLBACK_LANGUAGE].get(key)
            if fallback and fallback != template:
                try:
                    return fallback.format(**params)
                except (KeyError, ValueError, IndexError):
                    pass
            logger.warning("Falha ao formatar chave i18n '%s' com parametros %s", key, list(params))
            return template

    def translate_error(self, error: LiteGifError) -> str:
        """Traduz uma excecao de dominio usando sua chave e parametros."""
        return self.t(error.code, **error.params)
