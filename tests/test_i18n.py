"""Testes de internacionalizacao dinamica (H-008, RF-08 e RNF-06)."""

from __future__ import annotations

import ast
import json
import re
import string
import tkinter as tk
from pathlib import Path
from tkinter import ttk

import pytest

from litegif.app import create_app_context
from litegif.core.errors import LiteGifError
from litegif.core.i18n import (
    FALLBACK_LANGUAGE,
    SUPPORTED_LANGUAGES,
    I18nService,
    detect_system_language,
    locales_directory,
)
from litegif.core.settings import AppSettings, SettingsStore
from litegif.ui.main_window import MainWindow

PLACEHOLDER_RE = re.compile(r"\{([a-zA-Z0-9_]+)\}")


def _extract_placeholders(template: str) -> set[str]:
    fields: set[str] = set()
    for _, field_name, _, _ in string.Formatter().parse(template):
        if field_name is not None:
            assert field_name.strip(), f"Placeholder vazio em: {template!r}"
            fields.add(field_name)
    return fields


def _collect_referenced_i18n_keys(src_root: Path) -> set[str]:
    """Coleta chaves literais passadas para t(), LiteGifError(), set_status() e show_error()."""
    keys: set[str] = set()
    target_methods = {"t", "set_status", "show_error"}

    for py_file in src_root.rglob("*.py"):
        tree = ast.parse(py_file.read_text(encoding="utf-8"), filename=str(py_file))
        for node in ast.walk(tree):
            if not isinstance(node, ast.Call) or not node.args:
                continue
            first_arg = node.args[0]
            if not isinstance(first_arg, ast.Constant) or not isinstance(first_arg.value, str):
                continue
            if isinstance(node.func, ast.Attribute) and node.func.attr in target_methods:
                keys.add(first_arg.value)
            elif isinstance(node.func, ast.Name) and node.func.id == "LiteGifError":
                keys.add(first_arg.value)
    return keys


def test_all_supported_locale_files_exist_and_load() -> None:
    loc_dir = locales_directory()
    for lang in SUPPORTED_LANGUAGES:
        path = loc_dir / f"{lang}.json"
        assert path.exists(), f"Arquivo de idioma ausente: {path}"
        data = json.loads(path.read_text(encoding="utf-8"))
        assert isinstance(data, dict) and data


def test_locales_have_exact_key_and_placeholder_parity() -> None:
    loc_dir = locales_directory()
    pt_br = json.loads((loc_dir / "pt-BR.json").read_text(encoding="utf-8"))
    en = json.loads((loc_dir / "en.json").read_text(encoding="utf-8"))

    assert set(pt_br.keys()) == set(en.keys())
    for key in pt_br:
        assert isinstance(pt_br[key], str) and pt_br[key].strip(), (
            f"Valor vazio em pt-BR para chave {key}"
        )
        assert isinstance(en[key], str) and en[key].strip(), (
            f"Valor vazio em en para chave {key}"
        )
        assert set(PLACEHOLDER_RE.findall(pt_br[key])) == set(PLACEHOLDER_RE.findall(en[key])), (
            f"Placeholders diferentes na chave {key}"
        )
        assert _extract_placeholders(pt_br[key]) == _extract_placeholders(en[key]), (
            f"Placeholders invalidos na chave {key}"
        )


def test_all_referenced_i18n_keys_exist_in_locales() -> None:
    loc_dir = locales_directory()
    pt_br = json.loads((loc_dir / "pt-BR.json").read_text(encoding="utf-8"))
    en = json.loads((loc_dir / "en.json").read_text(encoding="utf-8"))

    src_root = Path(__file__).resolve().parent.parent / "src" / "litegif"
    referenced = _collect_referenced_i18n_keys(src_root)
    assert referenced
    missing_pt = referenced - set(pt_br.keys())
    missing_en = referenced - set(en.keys())
    assert not missing_pt, f"Chaves ausentes em pt-BR.json: {sorted(missing_pt)}"
    assert not missing_en, f"Chaves ausentes em en.json: {sorted(missing_en)}"


@pytest.mark.parametrize(
    ("raw_locale", "expected"),
    [
        ("pt_BR", "pt-BR"),
        ("pt-BR", "pt-BR"),
        ("pt-PT", "pt-BR"),
        ("pt", "pt-BR"),
        ("pt_BR.UTF-8", "pt-BR"),
        ("Portuguese_Brazil", "pt-BR"),
        ("Portuguese_Portugal", "pt-BR"),
        ("en_US", "en"),
        ("en-GB", "en"),
        ("fr_FR", "en"),
        ("de_DE", "en"),
        ("ja_JP", "en"),
        ("", "en"),
    ],
)
def test_detect_system_language_portuguese_and_fallback(raw_locale: str, expected: str) -> None:
    assert detect_system_language(raw_locale) == expected


def test_first_launch_uses_system_language_pt_br_and_en_fallback(
    isolated_config_dir: Path,
) -> None:
    ctx_pt = create_app_context(isolated_config_dir, system_locale="pt_BR")
    assert ctx_pt.i18n.language == "pt-BR"
    assert ctx_pt.i18n.t("status.ready") == "Pronto para gravar"
    assert ctx_pt.settings.language is None

    ctx_en = create_app_context(isolated_config_dir, system_locale="fr_FR")
    assert ctx_en.i18n.language == "en"
    assert ctx_en.i18n.t("status.ready") == "Ready to record"
    assert ctx_en.settings.language is None


def test_manual_language_selection_persists_across_sessions(isolated_config_dir: Path) -> None:
    session1 = create_app_context(isolated_config_dir, system_locale="pt_BR")
    assert session1.i18n.language == "pt-BR"
    session1.i18n.set_language("en")

    # Reabre mesmo com SO em portugues: preferencia manual prevalece.
    session2 = create_app_context(isolated_config_dir, system_locale="pt_BR")
    assert session2.i18n.language == "en"
    assert session2.settings.language == "en"

    # Alterna de volta para pt-BR e reabre com SO em ingles.
    session2.i18n.set_language("pt-BR")
    session3 = create_app_context(isolated_config_dir, system_locale="en_US")
    assert session3.i18n.language == "pt-BR"
    assert session3.settings.language == "pt-BR"


def test_selecting_detected_language_manually_persists_preference(
    isolated_config_dir: Path,
) -> None:
    session1 = create_app_context(isolated_config_dir, system_locale="pt_BR")
    assert session1.settings.language is None
    session1.i18n.set_language("pt-BR")

    session2 = create_app_context(isolated_config_dir, system_locale="en_US")
    assert session2.i18n.language == "pt-BR"
    assert session2.settings.language == "pt-BR"


def test_invalid_saved_language_falls_back_to_system_locale(isolated_config_dir: Path) -> None:
    store = SettingsStore(isolated_config_dir)
    store.save(AppSettings(language="es-ES"))

    ctx = create_app_context(isolated_config_dir, system_locale="pt_BR")
    assert ctx.i18n.language == "pt-BR"

    ctx_en = create_app_context(isolated_config_dir, system_locale="de_DE")
    assert ctx_en.i18n.language == FALLBACK_LANGUAGE


def test_i18n_service_switching_unsubscribe_and_error_translation() -> None:
    i18n = I18nService(initial_language="pt-BR")
    events: list[str] = []
    unsubscribe = i18n.subscribe(events.append)

    assert i18n.t("profile.light") == "Leve"
    err = LiteGifError("error.save.failed", reason="Disk full")
    assert "Disk full" in i18n.translate_error(err)
    assert "Não foi possível salvar" in i18n.translate_error(err)

    i18n.set_language("en")
    assert i18n.t("profile.light") == "Light"
    assert i18n.translate_error(err) == "Could not save the GIF file: Disk full"
    assert events == ["en"]

    unsubscribe()
    i18n.set_language("pt-BR")
    assert events == ["en"]


def test_i18n_service_rejects_unsupported_language(isolated_config_dir: Path) -> None:
    ctx = create_app_context(isolated_config_dir, system_locale="pt_BR")
    events: list[str] = []
    ctx.i18n.subscribe(events.append)

    with pytest.raises(ValueError, match="Idioma nao suportado"):
        ctx.i18n.set_language("es")

    assert ctx.i18n.language == "pt-BR"
    assert events == []
    assert not (isolated_config_dir / "config.json").exists()


def test_i18n_service_missing_key_and_bad_format_params_are_safe() -> None:
    i18n = I18nService(initial_language="pt-BR")
    assert i18n.t("unknown.key.sample") == "unknown.key.sample"
    # Parametro faltando nao derruba a aplicacao.
    formatted = i18n.t("error.area.too_small", wrong_param=16)
    assert "{min_px}" in formatted


def test_i18n_service_handles_settings_save_oserror_gracefully(
    isolated_config_dir: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    store = SettingsStore(isolated_config_dir)

    def _fail_save(_settings: AppSettings) -> None:
        raise PermissionError("read-only")

    monkeypatch.setattr(store, "save", _fail_save)
    i18n = I18nService(settings_store=store, system_locale="pt_BR")
    events: list[str] = []
    i18n.subscribe(events.append)

    i18n.set_language("en")
    assert i18n.language == "en"
    assert events == ["en"]


def test_main_window_switches_language_immediately_across_labels_buttons_errors_and_views(
    isolated_config_dir: Path,
) -> None:
    try:
        root = tk.Tk()
    except tk.TclError as exc:
        pytest.skip(f"Ambiente sem display grafico para Tkinter: {exc}")

    root.withdraw()

    class SampleChildView(ttk.Frame):
        def __init__(self, master: ttk.Frame, i18n: I18nService) -> None:
            super().__init__(master)
            self._i18n = i18n
            self.mode_lbl = ttk.Label(self)
            self.record_btn = ttk.Button(self)
            self.mode_lbl.pack()
            self.record_btn.pack()

        def retranslate(self) -> None:
            self.mode_lbl.configure(text=self._i18n.t("capture.mode.title"))
            self.record_btn.configure(text=self._i18n.t("capture.action.record"))

    try:
        ctx = create_app_context(isolated_config_dir, system_locale="pt_BR")
        window = MainWindow(
            root=root,
            i18n=ctx.i18n,
            settings_store=ctx.settings_store,
            settings=ctx.settings,
        )
        child_view = SampleChildView(window.content_frame, ctx.i18n)
        child_view.pack()
        window.register_view(child_view)
        window.show_error(LiteGifError("error.area.too_small", min_px=16))

        # Estado inicial em Portugues (Brasil)
        assert root.title() == "LiteGif"
        assert window._lang_lbl.cget("text") == "Idioma"
        assert window._lang_var.get() == "Português (Brasil)"
        assert window._status_lbl.cget("text") == "Pronto para gravar"
        assert window._error_close_btn.cget("text") == "Fechar"
        assert "16x16 pixels" in window._error_lbl.cget("text")
        assert "Selecione uma área" in window._error_lbl.cget("text")
        assert child_view.mode_lbl.cget("text") == "Modo de captura"
        assert child_view.record_btn.cget("text") == "Gravar"

        # Troca imediata para English via seletor da UI sem reiniciar
        window._lang_var.set("English")
        window._lang_combo.event_generate("<<ComboboxSelected>>")
        root.update()

        assert ctx.i18n.language == "en"
        assert window._lang_lbl.cget("text") == "Language"
        assert window._lang_var.get() == "English"
        assert window._status_lbl.cget("text") == "Ready to record"
        assert window._error_close_btn.cget("text") == "Close"
        assert "Please select an area of at least 16x16 pixels." == window._error_lbl.cget("text")
        assert child_view.mode_lbl.cget("text") == "Capture mode"
        assert child_view.record_btn.cget("text") == "Record"
        assert SettingsStore(isolated_config_dir).load().language == "en"

        # Troca imediata de volta para Portugues (Brasil)
        window._lang_var.set("Português (Brasil)")
        window._lang_combo.event_generate("<<ComboboxSelected>>")
        root.update()

        assert ctx.i18n.language == "pt-BR"
        assert window._lang_lbl.cget("text") == "Idioma"
        assert window._status_lbl.cget("text") == "Pronto para gravar"
        assert window._error_close_btn.cget("text") == "Fechar"
        assert child_view.record_btn.cget("text") == "Gravar"
        assert SettingsStore(isolated_config_dir).load().language == "pt-BR"

        # Seleciona English novamente antes de fechar para validar persistencia na reabertura
        window._lang_var.set("English")
        window._lang_combo.event_generate("<<ComboboxSelected>>")
        root.update()
        assert SettingsStore(isolated_config_dir).load().language == "en"

        # Fechar banner de erro e desregistrar view filha
        window.clear_error()
        assert window._error_lbl.cget("text") == ""
        window.unregister_view(child_view)
    finally:
        root.destroy()

    # Apos destruir a janela, trocar o idioma no servico antigo nao levanta TclError.
    ctx.i18n.set_language("pt-BR", persist=False)

    # Reabre nova janela em SO pt_BR: mantem idioma persistido ("en").
    root2 = tk.Tk()
    root2.withdraw()
    try:
        ctx2 = create_app_context(isolated_config_dir, system_locale="pt_BR")
        window2 = MainWindow(
            root=root2,
            i18n=ctx2.i18n,
            settings_store=ctx2.settings_store,
            settings=ctx2.settings,
        )
        assert ctx2.i18n.language == "en"
        assert window2._lang_lbl.cget("text") == "Language"
        assert window2._lang_var.get() == "English"
        assert window2._status_lbl.cget("text") == "Ready to record"
    finally:
        root2.destroy()
